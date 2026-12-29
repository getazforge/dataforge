use df_driver_api::KeyEntry;
use df_sql::command_line::shown;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::*;

use super::KeysPanel;

/// As the rows of the tree.
const HEIGHT: Pixels = px(22.);

impl KeysPanel {
    fn database_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let names = match &self.databases {
            Some(Ok(names)) => names.clone(),
            _ => Vec::new(),
        };
        let current = self.database.clone();
        let this = cx.weak_entity();
        Button::new("keys-database")
            .label(format!("db{current}"))
            .tooltip("Database")
            .dropdown_caret(true)
            .ghost()
            .small()
            .disabled(names.is_empty())
            .dropdown_menu(move |menu, _, _| {
                names.iter().fold(menu, |menu, name| {
                    let (this, name) = (this.clone(), name.clone());
                    let item = PopupMenuItem::new(format!("db{name}")).checked(name == current);
                    menu.item(item.on_click(move |_, _, cx| {
                        // The explorer is gone only while the window closes.
                        let _ = this.update(cx, |this, cx| this.choose_database(name.clone(), cx));
                    }))
                })
            })
    }

    fn search_row(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        h_flex()
            .flex_none()
            .gap_1()
            .px_1p5()
            .pb_1()
            .child(self.database_menu(cx))
            .child(
                div()
                    .id("keys-pattern")
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.pattern).small().aria_label("Pattern")),
            )
    }

    fn rows(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        uniform_list("keys", self.list.keys().len(), move |range, _, cx| {
            range.map(|ix| key_row(&this, ix, cx)).collect()
        })
        .flex_1()
        .min_h_0()
    }

    /// What there is to say under the keys, or in their place.
    fn footer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme();
        let refused = match &self.databases {
            None => return Some(note("keys-waiting", "connecting…", theme.muted_foreground)),
            Some(Err(error)) => Some(error),
            Some(Ok(_)) => self.error.as_ref(),
        };
        let error = refused.map(|error| {
            let text = format!("error: {error}");
            note("keys-error", text, theme.danger)
        });
        if self.loading {
            return Some(note("keys-waiting", "loading…", theme.muted_foreground));
        }
        let more = self.list.next().map(|_| {
            Button::new("keys-more")
                .label("Load more")
                .ghost()
                .small()
                .on_click(cx.listener(|this, _, _, cx| this.load_more(cx)))
        });
        let nothing = error.is_none() && more.is_none() && self.list.keys().is_empty();
        if nothing {
            return Some(note("keys-empty", "No keys", theme.muted_foreground));
        }
        if error.is_none() && more.is_none() {
            return None;
        }
        let footer = v_flex().flex_none().items_start().px_1();
        Some(footer.children(error).children(more).into_any_element())
    }
}

fn note(id: &'static str, text: impl Into<SharedString>, color: Hsla) -> AnyElement {
    let text = text.into();
    div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .flex_none()
        .px_2()
        .py_1()
        .text_sm()
        .text_color(color)
        .child(text)
        .into_any_element()
}

fn key_row(panel: &Entity<KeysPanel>, ix: usize, cx: &App) -> ListItem {
    let state = panel.read(cx);
    // The list is drawn with as many rows as it has keys.
    let KeyEntry { key, kind } = &state.list.keys()[ix];
    let selected = state.selected.as_ref() == Some(key);
    let name = SharedString::from(shown(key).into_owned());
    let panel = panel.clone();
    let row = h_flex()
        .id(("key", ix))
        .test_support()
        .aria_label(name.clone())
        .w_full()
        .h_full()
        .gap_2()
        .px_2()
        .child(div().flex_1().min_w_0().truncate().child(name))
        .child(
            div()
                .flex_none()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(kind.to_string()),
        );
    ListItem::new(ix)
        .h(HEIGHT)
        .p_0()
        .text_sm()
        .selected(selected)
        .on_click(move |_, _, cx| panel.update(cx, |panel, cx| panel.open(ix, cx)))
        .child(row)
}

impl Render for KeysPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let search = self.search_row(cx);
        let rows = (!self.list.keys().is_empty()).then(|| self.rows(cx));
        v_flex()
            .size_full()
            .child(search)
            .children(rows)
            .children(self.footer(cx))
    }
}
