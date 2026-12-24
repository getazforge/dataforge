//! The plan's steps as the rows of a table, indented under the step they belong to.

use std::collections::HashSet;

use gpui_kit::component::table::{Column, TableDelegate, TableState};
use gpui_kit::component::{Icon, IconName, Sizable, h_flex};
use gpui_kit::*;

use super::rows::{Step, visible};

const INDENT: Pixels = px(16.);

pub(super) struct PlanTable {
    steps: Vec<Step>,
    collapsed: HashSet<usize>,
    /// The step of each row on screen.
    visible: Vec<usize>,
}

impl PlanTable {
    pub fn new(steps: Vec<Step>) -> Self {
        let collapsed = HashSet::new();
        Self {
            visible: visible(&steps, &collapsed),
            steps,
            collapsed,
        }
    }

    /// The step shown on `row`, and its index among all of them.
    pub fn step_at(&self, row: usize) -> Option<(usize, &Step)> {
        let ix = *self.visible.get(row)?;
        Some((ix, &self.steps[ix]))
    }

    pub fn step(&self, ix: usize) -> Option<&Step> {
        self.steps.get(ix)
    }

    fn toggle(&mut self, ix: usize) {
        if !self.collapsed.remove(&ix) {
            self.collapsed.insert(ix);
        }
        self.visible = visible(&self.steps, &self.collapsed);
    }

    /// The indentation, the chevron of a step with others under it, and its name.
    fn operation(&self, ix: usize, cx: &mut Context<TableState<Self>>) -> impl IntoElement + use<> {
        let step = &self.steps[ix];
        let chevron = (step.descendants > 0).then(|| {
            let icon = if self.collapsed.contains(&ix) {
                IconName::ChevronRight
            } else {
                IconName::ChevronDown
            };
            // The click goes on to the row, which selects the step it toggled.
            div()
                .id(("plan-toggle", ix))
                .test_support()
                .child(Icon::new(icon).small())
                .on_click(cx.listener(move |table, _, _, cx| {
                    table.delegate_mut().toggle(ix);
                    cx.notify();
                }))
        });
        h_flex()
            .gap_1()
            .pl(INDENT * step.depth)
            .child(div().w(INDENT).flex_shrink_0().children(chevron))
            .child(div().min_w_0().truncate().child(step.operation.clone()))
    }
}

impl TableDelegate for PlanTable {
    fn columns_count(&self, _: &App) -> usize {
        5
    }

    fn rows_count(&self, _: &App) -> usize {
        self.visible.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let number = |key, name, width| Column::new(key, name).width(px(width)).text_right();
        let column = match col_ix {
            0 => Column::new("operation", "Operation").width(px(250.)),
            1 => Column::new("object", "Object").width(px(260.)),
            2 => number("rows", "Rows", 70.),
            3 => number("startup-cost", "Startup cost", 100.),
            _ => number("total-cost", "Total cost", 100.),
        };
        column.movable(false)
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some((ix, step)) = self.step_at(row_ix) else {
            return Empty.into_any_element();
        };
        let text = match col_ix {
            0 => return self.operation(ix, cx).into_any_element(),
            1 => &step.object,
            2 => &step.rows,
            3 => &step.startup_cost,
            _ => &step.total_cost,
        };
        SharedString::from(text.clone()).into_any_element()
    }
}
