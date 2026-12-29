//! How many schemas the tree shows, on the node that holds them, and the popover that
//! chooses which.

use std::collections::BTreeSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, Sizable, h_flex, v_flex};
use gpui_kit::*;

use super::ExplorerPanel;
use crate::backend::SourceKey;
use crate::icons::icon_button;

const WIDTH: Pixels = px(260.);
const LIST_HEIGHT: Pixels = px(320.);

pub(super) struct Open {
    source: SourceKey,
    chooser: Entity<SchemaChooser>,
    _dismissed: Subscription,
}

/// The badge of the node `id`; `None` where there are no schemas to choose from.
pub(super) fn badge(
    explorer: &Entity<ExplorerPanel>,
    id: &SharedString,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let panel = explorer.read(cx);
    let (root, id) = panel.located(id)?;
    if !root.model.holds_schemas(&id) || root.keys.is_some() {
        return None;
    }
    let (shown, listed) = root.model.schema_counts().filter(|(_, all)| *all > 0)?;
    let source = root.backend.key();
    let chooser = panel.chooser.as_ref().filter(|open| open.source == source);
    let chooser = chooser.map(|open| open.chooser.clone());
    let trigger = Button::new("schema-chooser")
        .label(format!("{shown} of {listed}"))
        .tooltip("Schemas")
        .ghost()
        .xsmall();
    let explorer = explorer.downgrade();
    let popover = Popover::new("schema-chooser-popover")
        .p_2()
        .trigger(trigger)
        .open(chooser.is_some())
        .on_open_change(move |open, window, cx| {
            // The explorer is gone only while the window closes.
            let _ = explorer.update(cx, |explorer, cx| {
                explorer.choose_schemas(source, *open, window, cx)
            });
        });
    Some(match chooser {
        Some(chooser) => popover
            .track_focus(&chooser.focus_handle(cx))
            .content(move |_, _, _| chooser.clone()),
        None => popover,
    })
}

impl ExplorerPanel {
    fn choose_schemas(
        &mut self,
        source: SourceKey,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chooser = open.then(|| {
            let explorer = cx.entity();
            let chooser = cx.new(|cx| SchemaChooser::new(&explorer, source, window, cx));
            chooser.focus_handle(cx).focus(window, cx);
            let dismissed = cx.subscribe(&chooser, |this, _, _: &DismissEvent, cx| {
                this.chooser = None;
                cx.notify();
            });
            Open {
                source,
                chooser,
                _dismissed: dismissed,
            }
        });
        cx.notify();
    }

    /// Changes which of the source's schemas are hidden.
    fn change_hidden(
        &mut self,
        source: SourceKey,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut BTreeSet<String>),
    ) {
        let Some(root) = self.root_mut(source) else {
            return;
        };
        let mut hidden = root.model.hidden().clone();
        change(&mut hidden);
        if hidden != *root.model.hidden() {
            root.model.set_hidden(hidden);
            root.save_hidden(cx);
            self.refresh_tree(cx);
            self.list_in_background(source, cx);
        }
    }

    pub(super) fn show_schema(&mut self, source: SourceKey, schema: &str, cx: &mut Context<Self>) {
        self.change_hidden(source, cx, |hidden| {
            hidden.remove(schema);
        });
    }
}

/// A search field over a checkbox per schema, which applies at once.
struct SchemaChooser {
    source: SourceKey,
    explorer: WeakEntity<ExplorerPanel>,
    search: Entity<InputState>,
    _changes: [Subscription; 2],
}

impl SchemaChooser {
    fn new(
        explorer: &Entity<ExplorerPanel>,
        source: SourceKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let changes = [
            cx.observe(explorer, |_, _, cx| cx.notify()),
            cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        Self {
            source,
            explorer: explorer.downgrade(),
            search,
            _changes: changes,
        }
    }

    /// Changes which schemas are hidden.
    fn change(&self, cx: &mut App, change: impl FnOnce(&mut BTreeSet<String>)) {
        // The explorer is gone only while the window closes.
        let _ = self.explorer.update(cx, |explorer, cx| {
            explorer.change_hidden(self.source, cx, change);
        });
    }

    fn all(&self, names: Vec<String>, shown: usize, cx: &mut Context<Self>) -> Checkbox {
        let every = shown == names.len();
        Checkbox::new("schemas-all")
            .label("All schemas")
            .checked(every)
            .indeterminate(!every && shown > 0)
            .on_change(cx.listener(move |this, _, _, cx| {
                this.change(cx, |hidden| {
                    if every {
                        hidden.extend(names.iter().cloned());
                    } else {
                        hidden.clear();
                    }
                });
            }))
    }

    fn one(&self, name: String, shown: bool, cx: &mut Context<Self>) -> Checkbox {
        Checkbox::new(SharedString::from(format!("schema-shown-{name}")))
            .label(name.clone())
            .checked(shown)
            .on_change(cx.listener(move |this, shown: &bool, _, cx| {
                this.change(cx, |hidden| {
                    if *shown {
                        hidden.remove(&name);
                    } else {
                        hidden.insert(name.clone());
                    }
                });
            }))
    }

    fn refresh(&self, cx: &mut Context<Self>) -> Button {
        icon_button("schemas-refresh", IconName::RefreshCw, "Refresh").on_click(cx.listener(
            |this, _, _, cx| {
                let _ = this
                    .explorer
                    .update(cx, |explorer, cx| explorer.list_schemas(this.source, cx));
            },
        ))
    }

    /// Escape closes at once, where the field alone would keep it.
    fn dismiss(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        cx.emit(DismissEvent);
    }
}

impl EventEmitter<DismissEvent> for SchemaChooser {}

impl Focusable for SchemaChooser {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.focus_handle(cx)
    }
}

impl Render for SchemaChooser {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let names = |cx: &App| -> Vec<(String, bool)> {
            let Some(explorer) = self.explorer.upgrade() else {
                return Vec::new();
            };
            let Some(root) = explorer.read(cx).root(self.source) else {
                return Vec::new();
            };
            let model = &root.model;
            let is_shown = |name: &str| !model.hidden().contains(name);
            let names = model.schema_names();
            names
                .map(|name| (name.to_owned(), is_shown(name)))
                .collect()
        };
        let schemas = names(cx);
        let shown = schemas.iter().filter(|(_, shown)| *shown).count();
        let every = schemas.iter().map(|(name, _)| name.clone()).collect();
        let query = self.search.read(cx).value().trim().to_lowercase();
        let found: Vec<Checkbox> = schemas
            .into_iter()
            .filter(|(name, _)| name.to_lowercase().contains(&query))
            .map(|(name, shown)| self.one(name, shown, cx))
            .collect();
        let field = Input::new(&self.search)
            .small()
            .prefix(Icon::new(IconName::Search).xsmall())
            .aria_label("Search");
        v_flex()
            .w(WIDTH)
            .gap_2()
            .capture_action(cx.listener(Self::dismiss))
            .child(
                h_flex()
                    .gap_1()
                    .child(div().flex_1().min_w_0().child(field))
                    .child(self.refresh(cx)),
            )
            .child(self.all(every, shown, cx))
            .child(
                v_flex()
                    .id("schemas")
                    .max_h(LIST_HEIGHT)
                    .gap_1p5()
                    .overflow_y_scroll()
                    .children(found),
            )
    }
}
