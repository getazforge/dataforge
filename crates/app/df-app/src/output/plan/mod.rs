//! One plan of a console: its tree as a table, with the selected node's properties
//! beside it, or the server's text.

mod rows;
mod table;
#[cfg(test)]
mod tests;
mod text;

use df_core::plan::PlanNode;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::EditorState;
use gpui_kit::component::table::{DataTable, TableEvent, TableState};
use gpui_kit::component::{ActiveTheme, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::*;

use table::PlanTable;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanMode {
    Tree,
    Text,
}

struct Tree {
    table: Entity<TableState<PlanTable>>,
    /// The step whose properties are on screen.
    selected: usize,
    _table_events: Subscription,
}

pub struct PlanView {
    text: Entity<EditorState>,
    /// `None` when the plan could only be read as text.
    tree: Option<Tree>,
    mode: PlanMode,
}

impl PlanView {
    /// The tree comes up first, expanded, with its root selected.
    pub fn new(
        text: String,
        root: Option<PlanNode>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tree = root.map(|root| Tree::new(root, window, cx));
        Self {
            text: text::state(text, window, cx),
            mode: if tree.is_some() {
                PlanMode::Tree
            } else {
                PlanMode::Text
            },
            tree,
        }
    }

    #[cfg(test)]
    pub fn mode(&self) -> PlanMode {
        self.mode
    }

    #[cfg(test)]
    pub fn text(&self) -> &Entity<EditorState> {
        &self.text
    }

    fn switch(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |id: &'static str, label: &'static str, mode: PlanMode| {
            Button::new(id)
                .label(label)
                .ghost()
                .xsmall()
                .selected(self.mode == mode)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.mode = mode;
                    cx.notify();
                }))
        };
        h_flex()
            .gap_1()
            .px_2()
            .py_1()
            .child(button("plan-tree", "Tree", PlanMode::Tree))
            .child(button("plan-text", "Text", PlanMode::Text))
    }
}

impl Tree {
    fn new(root: PlanNode, window: &mut Window, cx: &mut Context<PlanView>) -> Self {
        let delegate = PlanTable::new(rows::steps(root));
        // The order of the rows is the plan's shape, so nothing sorts them.
        let table = cx.new(|cx| {
            TableState::new(delegate, window, cx)
                .sortable(false)
                .col_selectable(false)
                .row_header(false)
        });
        table.update(cx, |table, cx| table.set_selected_row(0, cx));
        let table_events = cx.subscribe(&table, |this: &mut PlanView, table, event, cx| {
            let TableEvent::SelectRow(row) = event else {
                return;
            };
            let step = table.read(cx).delegate().step_at(*row).map(|(ix, _)| ix);
            if let (Some(tree), Some(step)) = (&mut this.tree, step) {
                tree.selected = step;
                cx.notify();
            }
        });
        Self {
            table,
            selected: 0,
            _table_events: table_events,
        }
    }

    fn render(&self, cx: &App) -> impl IntoElement {
        h_flex()
            .size_full()
            .items_start()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(DataTable::new(&self.table).bordered(false)),
            )
            .child(self.properties(cx))
    }

    fn properties(&self, cx: &App) -> impl IntoElement {
        let step = self.table.read(cx).delegate().step(self.selected);
        let properties = step.map(|step| step.properties.as_slice());
        let rows = properties.unwrap_or_default().iter().enumerate();
        v_flex()
            .id("plan-properties")
            .test_support()
            .w(px(280.))
            .h_full()
            .flex_shrink_0()
            .overflow_y_scroll()
            .border_l_1()
            .border_color(cx.theme().border)
            .text_sm()
            .children(rows.map(|(ix, (name, value))| {
                let label = format!("{name}: {value}");
                h_flex()
                    .id(("plan-property", ix))
                    .test_support()
                    .role(Role::Label)
                    .aria_label(label)
                    .items_start()
                    .gap_2()
                    .px_2()
                    .py_0p5()
                    .child(
                        div()
                            .w(px(110.))
                            .flex_shrink_0()
                            .text_color(cx.theme().muted_foreground)
                            .child(name.clone()),
                    )
                    .child(div().flex_1().min_w_0().child(value.clone()))
            }))
    }
}

impl Render for PlanView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match (&self.tree, self.mode) {
            (Some(tree), PlanMode::Tree) => tree.render(cx).into_any_element(),
            _ => text::view(&self.text, cx).into_any_element(),
        };
        let switch = self.tree.is_some().then(|| self.switch(cx));
        v_flex()
            .size_full()
            .children(switch)
            .child(div().flex_1().min_h_0().child(body))
    }
}
