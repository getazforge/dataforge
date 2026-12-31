//! The page of the shortcuts: the commands that can have one, found by name or by key, and
//! what changes their keys.

mod dialog;
mod keys_field;
mod troubles;

use df_core::Settings;
use df_core::commands::{commands, search};
use df_core::keymap::{Action, Chord, Desktop, Keymap, Shortcut};
use df_core::settings::{SHORTCUTS, settings};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use super::SettingsPanel;
use super::view::search_field;
use crate::dialog::open_dialog;
use crate::form_layout::{group, line};
use crate::icons::icon_button;
use crate::layouts::prompt::{PromptView, Submitted};
use crate::preferences;
use crate::theme::row_height;
use dialog::{Chosen, KeysDialog};
use keys_field::KeysField;
use troubles::{Troubles, title};

const ROW: Pixels = px(22.);
const KEYS_WIDTH: Pixels = px(180.);
/// Three small buttons, so that the keys line up whichever a row has.
const BUTTONS_WIDTH: Pixels = px(72.);

pub(super) struct Shortcuts {
    search: Entity<InputState>,
    /// The search by pressing keys.
    pressed: Entity<KeysField>,
    /// Listens to the dialog that records keys.
    editing: Option<Subscription>,
    /// Listens to the dialog that asks before keys change hands or are reset.
    confirming: Option<Subscription>,
    _searched: [Subscription; 2],
}

impl Shortcuts {
    pub fn new(window: &mut Window, cx: &mut Context<SettingsPanel>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let pressed = cx.new(|cx| KeysField::new("shortcuts-by-keys", cx));
        let searched = [
            cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.observe(&pressed, |_, _, cx| cx.notify()),
        ];
        Self {
            search,
            pressed,
            editing: None,
            confirming: None,
            _searched: searched,
        }
    }
}

/// The commands of `keymap` that `query` finds by name or by keys, of those that take
/// `stroke`: the app's, then those that only the data grid takes, where they may repeat
/// another's keys.
pub(super) fn shortcuts(
    query: &str,
    stroke: Option<Chord>,
    keymap: &Keymap,
) -> [(&'static str, Vec<Action>); 2] {
    let text = query.trim().to_lowercase();
    let by_name: Vec<_> = search(query, &[], keymap)
        .iter()
        .map(|found| found.command.id())
        .collect();
    let finds = |action: &Action| {
        let keys = keymap.shortcut(*action);
        let written = || keys.is_some_and(|keys| keys.to_string().to_lowercase().contains(&text));
        let takes = |stroke| keys.is_some_and(|keys| keys.strokes().any(|of| of == stroke));
        (by_name.contains(&action.id()) || written()) && stroke.is_none_or(takes)
    };
    let (grid, general) = commands()
        .iter()
        .filter_map(|command| Action::from_id(command.id()))
        .filter(finds)
        .partition(|action| action.in_table_grid());
    [("General", general), ("Data grid", grid)]
}

impl SettingsPanel {
    pub(super) fn shortcuts_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let query = self.shortcuts.search.read(cx).value();
        let stroke = self
            .shortcuts
            .pressed
            .read(cx)
            .keys()
            .map(|keys| keys.first);
        let search = h_flex()
            .gap_2()
            .child(search_field("shortcuts-search", &self.shortcuts.search, cx))
            .child(
                div()
                    .flex_none()
                    .w(KEYS_WIDTH)
                    .child(self.shortcuts.pressed.clone()),
            );
        let keymap = preferences::keymap(cx).clone();
        let troubles = Troubles::of(&keymap);
        let groups: Vec<_> = shortcuts(&query, stroke, &keymap)
            .into_iter()
            .filter(|(_, found)| !found.is_empty())
            .map(|(title, found)| {
                let rows = found.into_iter();
                let rows = rows.map(|action| {
                    let trouble = troubles.text(action);
                    shortcut_row(action, keymap.shortcut(action), trouble, cx)
                });
                let rows: Vec<_> = rows.collect();
                group(title, cx).child(v_flex().children(rows))
            })
            .collect();
        let theme = cx.theme();
        let none = groups.is_empty().then(|| {
            div()
                .text_color(theme.muted_foreground)
                .child("Nothing found")
        });
        let error = self.error_of(SHORTCUTS).cloned();
        let error = error.map(|error| line("settings-error", error).text_color(theme.danger));
        v_flex()
            .p_3()
            .gap_4()
            .child(search)
            .child(self.scheme_row(cx))
            .children(error)
            .children(groups)
            .children(none)
            .into_any_element()
    }

    /// The scheme, where there is one to choose, and the way back to it.
    fn scheme_row(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let scheme = settings().iter().find(|s| s.key == "keymap_scheme");
        let scheme = scheme.filter(|_| Desktop::current().is_some());
        let changed = !preferences::get(cx).shortcuts.is_empty();
        let reset = changed.then(|| {
            Button::new("reset-shortcuts")
                .label("Reset all")
                .small()
                .on_click(cx.listener(|this, _, window, cx| this.reset_all(window, cx)))
        });
        h_flex()
            .justify_between()
            .children(scheme.map(|scheme| self.field(scheme, cx)))
            .children(reset)
    }

    fn edit_keys(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.new(|cx| KeysDialog::new(action, cx));
        open_dialog(title(action).into(), &view, window, cx);
        view.focus_handle(cx).focus(window, cx);
        let chosen = cx.subscribe_in(
            &view,
            window,
            move |this, _, chosen: &Chosen, window, cx| {
                this.give_keys(action, chosen.0, window, cx);
            },
        );
        self.shortcuts.editing = Some(chosen);
    }

    /// Gives `action` these keys, once the user agrees to take them from who has them.
    fn give_keys(
        &mut self,
        action: Action,
        keys: Shortcut,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keymap = preferences::keymap(cx).clone().with(action, Some(keys));
        let users = Troubles::of(&keymap).users(action);
        if users.is_empty() {
            self.save_keys(action, Some(keys), window, cx);
            return;
        }
        let question = format!("Take {keys} from {}?", users.join(", "));
        self.confirm(
            (title(action), question, "Take"),
            move |this, window, cx| this.save_keys(action, Some(keys), window, cx),
            window,
            cx,
        );
    }

    fn save_keys(
        &mut self,
        action: Action,
        keys: Option<Shortcut>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let set = |settings: &mut Settings| {
            settings.set_shortcut(action, keys, Desktop::current());
            Ok(())
        };
        self.try_save(SHORTCUTS, set, cx);
        window.close_all_dialogs(cx);
    }

    fn reset_keys(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let scheme = preferences::get(cx).keymap_scheme;
        match Keymap::of_scheme(scheme, Desktop::current()).shortcut(action) {
            Some(keys) => self.give_keys(action, keys, window, cx),
            None => self.save_keys(action, None, window, cx),
        }
    }

    fn reset_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let question = "Every change to the shortcuts will be lost.".to_owned();
        let reset = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let clear = |settings: &mut Settings| {
                settings.shortcuts.clear();
                Ok(())
            };
            this.try_save(SHORTCUTS, clear, cx);
            window.close_all_dialogs(cx);
        };
        self.confirm(("Reset all", question, "Reset"), reset, window, cx);
    }

    /// Asks the question of this title and answer, over any other dialog.
    fn confirm(
        &mut self,
        (title, question, answer): (&'static str, String, &'static str),
        does: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.new(|_| PromptView::confirm(question, answer));
        open_dialog(title.into(), &view, window, cx);
        let agreed = cx.subscribe_in(&view, window, move |this, _, _: &Submitted, window, cx| {
            does(this, window, cx);
        });
        self.shortcuts.confirming = Some(agreed);
    }
}

fn shortcut_row(
    action: Action,
    keys: Option<Shortcut>,
    trouble: Option<SharedString>,
    cx: &mut Context<SettingsPanel>,
) -> impl IntoElement + use<> {
    let (id, name) = (action.id(), title(action));
    let changed = preferences::get(cx).shortcuts.contains_key(id);
    let button = |does: &str, icon, name| {
        icon_button(SharedString::from(format!("{does}-{id}")), icon, name).xsmall()
    };
    let edit = button("edit", IconName::Pencil, "Edit")
        .on_click(cx.listener(move |this, _, window, cx| this.edit_keys(action, window, cx)));
    let remove = keys.map(|_| {
        button("remove", IconName::Trash, "Remove").on_click(
            cx.listener(move |this, _, window, cx| this.save_keys(action, None, window, cx)),
        )
    });
    let reset = changed.then(|| {
        button("reset", IconName::Undo2, "Reset")
            .on_click(cx.listener(move |this, _, window, cx| this.reset_keys(action, window, cx)))
    });
    let keys = keys.map(|keys| keys.to_string()).unwrap_or_default();
    let theme = cx.theme();
    h_flex()
        .id(name)
        .test_support()
        .role(Role::ListItem)
        .aria_label(format!("{name}, {keys}"))
        .h(row_height(ROW, cx))
        .gap_2()
        .child(div().flex_1().min_w_0().truncate().child(name))
        .children(trouble.map(|text| div().flex_none().text_color(theme.warning).child(text)))
        .child(
            div()
                .flex_none()
                .text_color(theme.muted_foreground)
                .child(keys),
        )
        .child(
            h_flex()
                .flex_none()
                .w(BUTTONS_WIDTH)
                .child(edit)
                .children(remove)
                .children(reset),
        )
}
