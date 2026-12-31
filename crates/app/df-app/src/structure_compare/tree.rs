//! The two trees: a row for each object, with the origin's on the left, the target's on the
//! right, and between them what differs and whether the script removes the difference.

use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex};
use gpui_kit::*;

use super::rows::{Kind, Row, State};
use super::{Reading, StructureCompare};
use crate::form_layout::list_row;

/// What each level is moved in by; the chevron takes as much.
const STEP: Pixels = px(16.);
/// The strip between the trees.
pub(super) const MIDDLE: Pixels = px(56.);

/// How much of what a row stands for the script takes on.
struct Tick {
    checked: bool,
    some: bool,
    /// Nothing of it can be scripted, or not without dropping something.
    disabled: bool,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            Self::Identical => "identical",
            Self::Missing => "missing",
            Self::Extra => "extra",
            Self::Changed => "changed",
            Self::NotCompared => "not compared",
        }
    }

    fn mark(self, cx: &App) -> Option<(IconName, Hsla)> {
        let theme = cx.theme();
        match self {
            Self::Identical | Self::NotCompared => None,
            Self::Missing => Some((IconName::Plus, theme.success)),
            Self::Extra => Some((IconName::Minus, theme.danger)),
            Self::Changed => Some((IconName::Pencil, theme.warning)),
        }
    }
}

fn icon(kind: Kind) -> IconName {
    match kind {
        Kind::Table | Kind::Other => IconName::Table2,
        Kind::Column => IconName::Columns3,
        Kind::Index => IconName::ListOrdered,
        Kind::Constraints => IconName::KeyRound,
    }
}

impl StructureCompare {
    /// Those of `differences` the script can remove, as it may drop or not. An index held
    /// back by a column is one only together with that column.
    fn scriptable(&self, differences: &[usize]) -> Vec<usize> {
        let Some(comparison) = self.comparison() else {
            return Vec::new();
        };
        let scriptable = |at: &usize| {
            let difference = comparison.differences.get(*at);
            difference.is_some_and(|difference| {
                difference.is_scripted() && (self.drops || !difference.is_destructive())
            }) && comparison
                .held_by(*at)
                .all(|column| differences.contains(&column))
        };
        differences.iter().copied().filter(scriptable).collect()
    }

    /// `None` where there is nothing to tick.
    fn tick(&self, differences: &[usize]) -> Option<Tick> {
        if differences.is_empty() {
            return None;
        }
        let comparison = self.comparison()?;
        let scriptable = self.scriptable(differences);
        let left_out = scriptable.iter();
        let left_out = left_out.filter(|at| comparison.is_left_out(**at));
        let taken = scriptable.len() - left_out.count();
        Some(Tick {
            checked: taken > 0 && taken == scriptable.len(),
            some: taken > 0 && taken < scriptable.len(),
            disabled: scriptable.is_empty(),
        })
    }

    /// Puts all of `differences` in the script, or takes them out once they are all there.
    pub(super) fn toggle(
        &mut self,
        differences: &[usize],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.running {
            return;
        }
        let scriptable = self.scriptable(differences);
        let Reading::Done(comparison) = &mut self.reading else {
            return;
        };
        let some_left_out = scriptable.iter().any(|&at| comparison.is_left_out(at));
        let left_out = &mut comparison.left_out;
        if some_left_out {
            for at in &scriptable {
                left_out.remove(at);
            }
        } else {
            left_out.extend(scriptable);
        }
        self.error = None;
        self.show_script(window, cx);
    }

    pub(super) fn select(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = row;
        self.tree_focus.focus(window, cx);
        self.show_ddl(window, cx);
    }

    /// The table of the row, when it can be opened.
    fn table_name(&self, row: usize) -> Option<String> {
        let row = self.rows.get(row).filter(|row| row.kind == Kind::Table)?;
        Some(row.name.clone())
    }

    fn set_expanded(
        &mut self,
        row: usize,
        expanded: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(name) = self.table_name(row) else {
            return;
        };
        if expanded {
            self.expanded.insert(name);
        } else {
            self.expanded.remove(&name);
        }
        self.show_rows(window, cx);
    }

    pub(super) fn expand_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tables = self.comparison().map(|comparison| {
            let tables = comparison.tables.iter();
            tables.map(|table| table.name.clone()).collect()
        });
        self.expanded = tables.unwrap_or_default();
        self.show_rows(window, cx);
    }

    pub(super) fn collapse_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.expanded.clear();
        self.show_rows(window, cx);
    }

    /// The arrows walk the tree, open and close its tables, Space ticks and Enter opens the
    /// script.
    pub(super) fn tree_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let selected = self.selected;
        match event.keystroke.key.as_str() {
            "up" => self.move_to(selected.saturating_sub(1), window, cx),
            "down" => self.move_to(selected + 1, window, cx),
            "right" => self.set_expanded(selected, true, window, cx),
            "left" if self.table_name(selected).is_some() => {
                self.set_expanded(selected, false, window, cx);
            }
            "left" => {
                let above = self.rows.iter().take(selected);
                if let Some(table) = above.clone().rposition(|row| row.kind == Kind::Table) {
                    self.move_to(table, window, cx);
                }
            }
            "space" => {
                let differences = self.rows.get(selected).map(|row| row.differences.clone());
                self.toggle(&differences.unwrap_or_default(), window, cx);
            }
            "enter" => self.open_in_console(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn move_to(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        if row < self.rows.len() {
            self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
            self.select(row, window, cx);
        }
    }

    /// The box over the ticks, for every difference at once.
    pub(super) fn tick_all(&self, cx: &mut Context<Self>) -> Option<Checkbox> {
        let every: Vec<usize> = (0..self.comparison()?.differences.len()).collect();
        self.checkbox("compare-tick-all".into(), "All".into(), every, cx)
    }

    fn checkbox(
        &self,
        id: ElementId,
        name: SharedString,
        differences: Vec<usize>,
        cx: &mut Context<Self>,
    ) -> Option<Checkbox> {
        let tick = self.tick(&differences)?;
        let checkbox = Checkbox::new(id)
            .accessibility_label(name)
            // Space does it from the tree.
            .tab_stop(false)
            .checked(tick.checked)
            .indeterminate(tick.some)
            .disabled(tick.disabled || self.running)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.toggle(&differences, window, cx);
            }));
        Some(checkbox)
    }

    pub(super) fn row(&self, ix: usize, row: &Row, cx: &mut Context<Self>) -> ListItem {
        let said = [&row.name, &row.details[0], &row.details[1]].map(String::as_str);
        let said: Vec<_> = said.into_iter().filter(|text| !text.is_empty()).collect();
        let label = format!("{} ({})", said.join(" "), row.state.name());
        let middle = h_flex()
            .flex_none()
            .w(MIDDLE)
            .gap_1p5()
            .children(self.checkbox(
                ("compare-tick", ix).into(),
                row.name.clone().into(),
                row.differences.clone(),
                cx,
            ))
            .children(
                row.state
                    .mark(cx)
                    .map(|(icon, color)| Icon::new(icon).xsmall().text_color(color)),
            );
        let content = h_flex().w_full();
        let content = if row.state == State::NotCompared {
            let name = row.state.name();
            let detail = match row.details[0].as_str() {
                "" => name.to_owned(),
                reason => format!("{name}: {reason}"),
            };
            content.child(self.cell(ix, 0, row, detail, cx))
        } else {
            let [origin, target] = &row.details;
            let blank = || div().flex_1().min_w_0();
            let left = match row.state {
                State::Extra => blank(),
                _ => self.cell(ix, 0, row, origin.clone(), cx),
            };
            let right = match row.state {
                State::Missing => blank(),
                _ => self.cell(ix, 1, row, target.clone(), cx),
            };
            content.child(left).child(middle).child(right)
        };
        list_row(("compare-row", ix), ix == self.selected, cx)
            .accessibility_label(label)
            // The list lays its rows out as wide as what they hold.
            .w_full()
            .child(content)
            .on_click(cx.listener(move |this, _, window, cx| this.select(ix, window, cx)))
    }

    /// An object as one side has it.
    fn cell(
        &self,
        ix: usize,
        side: usize,
        row: &Row,
        detail: String,
        cx: &mut Context<Self>,
    ) -> Div {
        let muted = cx.theme().muted_foreground;
        let chevron = (row.kind == Kind::Table).then(|| {
            let expanded = self.expanded.contains(&row.name);
            let icon = if expanded {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            };
            div()
                .id((["compare-open-origin", "compare-open-target"][side], ix))
                .test_support()
                .child(Icon::new(icon).xsmall().text_color(muted))
                .on_click(cx.listener(move |this, _, window, cx| {
                    // The row would only be selected.
                    cx.stop_propagation();
                    this.set_expanded(ix, !expanded, window, cx);
                }))
        });
        let color = match row.state.mark(cx) {
            Some((_, color)) => color,
            None if row.state == State::NotCompared => muted,
            None => cx.theme().foreground,
        };
        let within = row.table.is_some() && row.kind != Kind::Table;
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_1p5()
            .text_color(color)
            .child(
                div()
                    .flex_none()
                    .w(if within { STEP * 2. } else { STEP })
                    .children(chevron),
            )
            .child(Icon::new(icon(row.kind)).small())
            .child(
                div()
                    .flex_none()
                    .max_w_full()
                    .truncate()
                    .child(row.name.clone()),
            )
            .child(div().min_w_0().truncate().text_color(muted).child(detail))
    }
}
