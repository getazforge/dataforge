//! The content of the compare dialogs: the other table, when two tables are compared, and
//! the columns that identify a row. It runs nothing.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme, v_flex};
use gpui_kit::*;

use super::picker::TablePicker;
use super::{TableAt, dialog_buttons};
use crate::backend::Sources;
use crate::dialog::{DialogBody, message};

/// What was chosen.
pub(super) enum Compared {
    Tables { right: TableAt, key: Vec<String> },
    Results { key: Vec<String> },
}

type RunTables = Box<dyn Fn(&TableAt, Compared, &mut Window, &mut App)>;
type RunResults = Box<dyn Fn(Compared, &mut Window, &mut App)>;

enum Sides {
    Tables {
        left: TableAt,
        right: Entity<TablePicker>,
        run: RunTables,
        _loading: Task<()>,
        _retargeted: Subscription,
    },
    Results(RunResults),
}

pub(super) struct CompareView {
    sides: Sides,
    /// Each column, and whether it is part of the key.
    columns: Vec<(String, bool)>,
    error: Option<SharedString>,
}

impl CompareView {
    /// Compares `left` with another table, keyed at first by its primary key.
    pub fn tables(
        left: TableAt,
        sources: Entity<Sources>,
        run: RunTables,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let right = cx.new(|cx| TablePicker::new(sources, &left, window, cx));
        let retargeted = cx.observe(&right, |_, _, cx| cx.notify());
        let TableAt { source, table } = &left;
        let details = source.table_details(&table.schema, &table.table);
        let loading = cx.spawn(async move |this, cx| {
            let details = details.await;
            // The view goes with its dialog.
            let _ = this.update(cx, |this, cx| {
                match details {
                    Ok(details) => {
                        let key = details.primary_key().map(|key| key.columns.clone());
                        let key = key.unwrap_or_default();
                        let columns = details.columns.into_iter();
                        this.columns = columns
                            .map(|column| {
                                let in_key = key.contains(&column.name);
                                (column.name, in_key)
                            })
                            .collect();
                    }
                    Err(error) => this.error = Some(error.into()),
                }
                cx.notify();
            });
        });
        Self {
            sides: Sides::Tables {
                left,
                right,
                run,
                _loading: loading,
                _retargeted: retargeted,
            },
            columns: Vec::new(),
            error: None,
        }
    }

    /// Compares two results, keyed at first by the first column they share.
    pub fn results(columns: Vec<String>, run: RunResults, _: &mut Context<Self>) -> Self {
        let columns = columns.into_iter().enumerate();
        Self {
            sides: Sides::Results(run),
            columns: columns.map(|(ix, name)| (name, ix == 0)).collect(),
            error: None,
        }
    }

    fn key(&self) -> Vec<String> {
        let chosen = self.columns.iter().filter(|(_, in_key)| *in_key);
        chosen.map(|(name, _)| name.clone()).collect()
    }

    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.key();
        match &self.sides {
            Sides::Tables {
                left, right, run, ..
            } => {
                if let Some(right) = right.read(cx).chosen(cx) {
                    run(left, Compared::Tables { right, key }, window, cx);
                }
            }
            Sides::Results(run) => run(Compared::Results { key }, window, cx),
        }
    }
}

impl DialogBody for CompareView {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        None
    }

    fn width() -> Option<Pixels> {
        Some(px(560.))
    }
}

impl Render for CompareView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (picker, named) = match &self.sides {
            Sides::Tables { right, .. } => (Some(right.clone()), right.read(cx).chosen(cx)),
            Sides::Results(_) => (None, None),
        };
        let ready = !self.key().is_empty() && (picker.is_none() || named.is_some());
        let columns = self.columns.iter().enumerate().map(|(ix, (name, in_key))| {
            Checkbox::new(("compare-key", ix))
                .label(name.clone())
                .checked(*in_key)
                .on_click(cx.listener(move |this, &checked, _, cx| {
                    this.columns[ix].1 = checked;
                    cx.notify();
                }))
        });
        let columns: Vec<_> = columns.collect();
        let danger = cx.theme().danger;
        v_flex()
            .gap_3()
            .children(picker)
            .child("Key")
            .child(
                v_flex()
                    .id("compare-columns")
                    .gap_1()
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .children(columns),
            )
            .children(
                self.error
                    .clone()
                    .map(|error| message("compare-error", error, danger)),
            )
            .child(dialog_buttons(
                Button::new("compare-run").primary().label("Compare"),
                ready,
                Self::run,
                cx,
            ))
    }
}
