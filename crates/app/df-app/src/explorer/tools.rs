//! The buttons above the tree, and the filter they open.

use df_core::commands::{Command, commands};
use df_core::keymap::Action;
use df_sql::affected::Affected;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::*;

use super::model::{Node, TreeModel};
use super::{Connection, DataSourcesRequested, ExplorerPanel, NewQueryRequested};
use crate::backend::SourceKey;
use crate::icons::{action_button, icon_button};

/// The field that filters the tree, while it is open.
pub(super) struct Filter {
    input: Entity<InputState>,
    _typed: Subscription,
}

impl ExplorerPanel {
    pub(super) fn tools(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        let line = || div().flex_none().w_px().h_4().mx_1().bg(border);
        let buttons = h_flex()
            // Narrower than it opens, the dock keeps every button on a second row.
            .flex_wrap()
            .gap_0p5()
            .px_1p5()
            .py_0p5()
            .children(self.source_buttons(cx))
            .child(line())
            .children(self.object_buttons(cx))
            .child(line())
            .children(self.tree_buttons(cx));
        let field = self.filter.as_ref().map(|filter| {
            div()
                .id("explorer-filter-field")
                .test_support()
                .px_2()
                .pb_1()
                .child(
                    Input::new(&filter.input)
                        .small()
                        .prefix(Icon::new(IconName::Search).xsmall())
                        .aria_label("Filter"),
                )
        });
        v_flex().flex_none().child(buttons).children(field)
    }

    fn source_buttons(&self, cx: &mut Context<Self>) -> [AnyElement; 3] {
        [
            self.new_button(cx).into_any_element(),
            icon_button(
                "explorer-data-source",
                IconName::SlidersHorizontal,
                "Data source properties",
            )
            .on_click(cx.listener(|this, _, _, cx| {
                cx.emit(DataSourcesRequested(this.current(cx).source_name()));
            }))
            .into_any_element(),
            action_button(
                "explorer-refresh",
                IconName::RefreshCw,
                "Refresh",
                Action::Refresh,
                cx,
            )
            .disabled(!self.connects())
            .on_click(cx.listener(|this, _, _, cx| this.refresh_selected(cx)))
            .into_any_element(),
        ]
    }

    /// What is done with the selected object.
    fn object_buttons(&self, cx: &mut Context<Self>) -> [Button; 3] {
        let (open_data, generate_ddl) = (Action::OpenData.id(), "generate_ddl");
        [
            icon_button("explorer-new-query", IconName::SquareTerminal, "New query")
                .disabled(!self.connects())
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.emit(NewQueryRequested(this.current(cx)));
                })),
            action_button(
                "explorer-open-data",
                IconName::Table2,
                "Open data",
                Action::OpenData,
                cx,
            )
            .disabled(self.runnable(open_data, cx).is_none())
            .on_click(
                cx.listener(move |this, _, window, cx| this.run_on_selected(open_data, window, cx)),
            ),
            icon_button("explorer-ddl", IconName::FileCode, "Generate DDL")
                .disabled(self.runnable(generate_ddl, cx).is_none())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.run_on_selected(generate_ddl, window, cx)
                })),
        ]
    }

    /// How much of the tree is in sight.
    fn tree_buttons(&self, cx: &mut Context<Self>) -> [Button; 4] {
        let connects = self.connects();
        [
            icon_button(
                "explorer-locate",
                IconName::LocateFixed,
                "Locate open table",
            )
            .disabled(self.open_table(cx).is_none())
            .on_click(cx.listener(|this, _, window, cx| {
                if let Some(node) = this.open_table(cx) {
                    this.reveal(&node, window, cx);
                }
            })),
            icon_button("explorer-expand", IconName::ChevronsUpDown, "Expand all")
                .disabled(!connects)
                .on_click(
                    cx.listener(|this, _, _, cx| this.update_models(cx, TreeModel::expand_all)),
                ),
            icon_button(
                "explorer-collapse",
                IconName::ChevronsDownUp,
                "Collapse all",
            )
            .disabled(!connects)
            .on_click(
                cx.listener(|this, _, _, cx| this.update_models(cx, TreeModel::collapse_all)),
            ),
            icon_button("explorer-filter", IconName::Funnel, "Filter")
                .disabled(!connects)
                .selected(self.filter.is_some())
                .on_click(cx.listener(|this, _, window, cx| this.toggle_filter(window, cx))),
        ]
    }

    /// Whether the filter leaves something out.
    pub(super) fn is_filtered(&self, cx: &App) -> bool {
        let filter = self.filter.as_ref();
        filter.is_some_and(|filter| !filter.input.read(cx).value().trim().is_empty())
    }

    /// Whether there is a source to ask.
    pub(super) fn connects(&self) -> bool {
        !self.roots.is_empty()
    }

    /// The node of the table open in the output dock, while its schema is listed.
    fn open_table(&self, cx: &App) -> Option<Node> {
        let open = self.output.read(cx).table_opened(cx)?;
        let root = self.root(open.source.key())?;
        root.model.relation(&open.schema, &open.table)
    }

    /// The command `id` and the selected object, when it can run on it.
    fn runnable(&self, id: &str, cx: &App) -> Option<(&'static Command, &Node)> {
        let node = self.selected_node(cx)?;
        Some((self.accepted(id, node)?, node))
    }

    /// The command `id`, when it can run on `node`.
    fn accepted(&self, id: &str, node: &Node) -> Option<&'static Command> {
        let mut commands = commands().iter();
        commands.find(|command| command.id() == id && self.accepts(command, node))
    }

    /// Runs the command `id` on `node`; `false` when it cannot.
    pub fn run_by_id(
        &mut self,
        id: &str,
        node: &Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let command = self.accepted(id, node);
        if let Some(command) = command {
            self.run_command(command, node, window, cx);
        }
        command.is_some()
    }

    /// Opens the selected table's columns to change them.
    pub fn edit_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_on_selected(Action::EditTable.id(), window, cx);
    }

    pub(super) fn run_on_selected(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(node) = self.selected_node(cx).cloned() {
            self.run_by_id(id, &node, window, cx);
        }
    }

    /// Lists the schema of the selected node again; all of its source when it is in none.
    pub(super) fn refresh_selected(&mut self, cx: &mut Context<Self>) {
        let schema = self.selected(cx).and_then(|(root, id)| {
            let schema = root.model.schema_of(&id)?.to_owned();
            Some((root.backend.key(), schema))
        });
        if let Some((key, schema)) = schema {
            self.list_schema(key, schema, cx);
        } else if let Some(root) = self.current_root(cx) {
            self.refresh(root.backend.key(), cx);
        }
    }

    /// Lists the schemas of the source again, and the objects of those that were listed,
    /// or connects it.
    pub(super) fn refresh(&mut self, key: SourceKey, cx: &mut Context<Self>) {
        match self.connection(key) {
            Some(Connection::Closed) => return self.touch(key, cx),
            Some(Connection::Failed) => return self.connect(key, cx),
            _ => self.list_schemas(key, cx),
        }
        let listed: Vec<String> = self.listed(key).map(|(name, _)| name.to_owned()).collect();
        for schema in listed {
            self.list_schema(key, schema, cx);
        }
    }

    /// Lists again what `changes` may have changed, of what is listed of the source. One
    /// that is not connected lists everything when it is.
    pub fn follow_changes(&mut self, key: SourceKey, changes: &[Affected], cx: &mut Context<Self>) {
        if let None | Some(Connection::Closed | Connection::Failed) = self.connection(key) {
            return;
        }
        let mut named = Vec::new();
        for change in changes {
            match change {
                Affected::Schemas(schemas) => named.extend(schemas),
                Affected::Unknown => return self.refresh(key, cx),
            }
        }
        let changed: Vec<String> = self
            .listed(key)
            .map(|(schema, _)| schema)
            // An unquoted name is written in any case.
            .filter(|schema| named.iter().any(|name| name.eq_ignore_ascii_case(schema)))
            .map(str::to_owned)
            .collect();
        for schema in changed {
            self.list_schema(key, schema, cx);
        }
    }

    fn toggle_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.filter.is_some() {
            self.close_filter(cx);
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx));
        let typed = cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let text = input.read(cx).value();
                this.update_models(cx, |model| model.set_filter(&text));
            }
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        self.filter = Some(Filter {
            input,
            _typed: typed,
        });
        cx.notify();
    }

    /// Shows the whole tree again.
    pub(super) fn close_filter(&mut self, cx: &mut Context<Self>) {
        if self.filter.take().is_some() {
            self.update_models(cx, |model| model.set_filter(""));
        }
    }
}
