//! "Copy to" and "Compare data" on a table, and "Compare" between a console's results
//! (GRD-019): their dialogs, and what runs once they are answered.

mod compare_dialog;
mod copy_dialog;
mod diff_view;
mod export;
mod export_dialog;
#[cfg(test)]
mod export_tests;
mod picker;
#[cfg(test)]
mod tests;

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use df_core::compare::data::compare_results;
use df_core::transfer::{CopyPlan, TableId};
use df_driver_api::{Engine, RowSet};
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, h_flex};
use gpui_kit::*;

use crate::backend::{Backend, CompareRequest, CopyRequest, SourceKey, Sources};
use crate::dialog::{DialogBody, open_dialog};
use crate::notifications::{Level, Notice, notify};
use crate::output::OutputPanel;
use crate::production::{self, Question};
use crate::tasks;
use crate::transfer::{self, Transfer};
use compare_dialog::{CompareView, Compared};
use copy_dialog::CopyView;
pub use diff_view::DiffView;
pub use export::{Destination, ExportSource, Exporting, export, start_export};

/// A table of a data source.
#[derive(Clone)]
pub struct TableAt {
    pub source: Backend,
    pub table: TableId,
}

impl TableAt {
    /// `schema.table`.
    pub fn name(&self) -> String {
        let TableId { schema, table } = &self.table;
        format!("{schema}.{table}")
    }

    /// `schema.table [source]`, as the tabs name things.
    fn label(&self) -> String {
        format!("{} [{}]", self.name(), self.source.source_name())
    }
}

/// What is told once a copy has stored rows, so the explorer can list its schema again.
type Copied = Rc<dyn Fn(SourceKey, String, &mut App)>;

/// Opens the dialog that copies `from`.
pub fn copy_to(
    from: TableAt,
    sources: &Entity<Sources>,
    copied: impl Fn(SourceKey, String, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let copied: Copied = Rc::new(copied);
    let view = cx.new(|cx| {
        let run = move |from: &TableAt, to: TableAt, plan, window: &mut Window, cx: &mut App| {
            confirm_copy(from.clone(), to, plan, copied.clone(), window, cx);
        };
        CopyView::new(from, sources.clone(), Box::new(run), window, cx)
    });
    open_dialog("Copy table".into(), &view, window, cx);
}

/// A production target is asked about first.
fn confirm_copy(
    from: TableAt,
    to: TableAt,
    plan: CopyPlan,
    copied: Copied,
    window: &mut Window,
    cx: &mut App,
) {
    let name = to.source.source_name();
    if !production::is_production(&name, cx) {
        return start_copy(&from, to, plan, copied, cx);
    }
    let what = format!("Copy {} into {}", from.label(), to.label());
    let question = Question::production(&name, what);
    let run = move |_: &mut Window, cx: &mut App| {
        start_copy(&from, to.clone(), plan.clone(), copied.clone(), cx);
    };
    production::ask(question, run, window, cx);
}

fn start_copy(from: &TableAt, to: TableAt, plan: CopyPlan, copied: Copied, cx: &mut App) {
    let cancel = Arc::new(AtomicBool::new(false));
    let lent = from.source.lend_session();
    let what = format!("{} to {}", plan.source.table, to.label());
    let stop = cancel.clone();
    let rows = cx.spawn(async move |cx| {
        let schema = to.table.schema.clone();
        let source = lent.await?;
        let answer = cx.update(|_| {
            to.source.copy_table(CopyRequest {
                source,
                plan,
                cancel: stop,
            })
        });
        let rows = answer.await?;
        cx.update(|cx| copied(to.source.key(), schema, cx));
        Ok(rows)
    });
    transfer::follow(Transfer::Copy, what, cancel, rows, cx).detach();
}

/// Opens the dialog that compares `left` with another table.
pub fn compare_with(
    left: TableAt,
    sources: &Entity<Sources>,
    output: Entity<OutputPanel>,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| {
        let run = move |left: &TableAt, compared: Compared, window: &mut Window, cx: &mut App| {
            if let Compared::Tables { right, key } = compared {
                start_compare(left.clone(), right, key, output.clone(), window, cx);
            }
        };
        CompareView::tables(left, sources.clone(), Box::new(run), window, cx)
    });
    open_dialog("Compare data".into(), &view, window, cx);
}

fn start_compare(
    left: TableAt,
    right: TableAt,
    key: Vec<String>,
    output: Entity<OutputPanel>,
    window: &mut Window,
    cx: &mut App,
) {
    let cancel = Arc::new(AtomicBool::new(false));
    let title = format!("{} ↔ {}", left.label(), right.label());
    let lent = left.source.lend_session();
    let stop = cancel.clone();
    let compared = cx.spawn(async move |cx| {
        let left_side = lent.await?;
        let answer = cx.update(|_| {
            right.source.compare_tables(CompareRequest {
                left: left_side,
                left_table: left.table,
                right_table: right.table,
                key,
                cancel: stop,
            })
        });
        answer.await
    });
    let stop = cancel.clone();
    let compared = tasks::track(
        format!("Compare {title}"),
        move |_| stop.store(true, Ordering::Relaxed),
        compared,
        cx,
    );
    window
        .spawn(cx, async move |cx| {
            let diff = compared.await;
            // The window may be gone.
            let _ = cx.update(|window, cx| match diff {
                Ok(diff) => {
                    output.update(cx, |output, cx| output.show_diff(title, diff, window, cx));
                }
                // The user asked for it to end.
                Err(_) if cancel.load(Ordering::Relaxed) => {}
                Err(error) => notify(compare_failed(error), cx),
            });
        })
        .detach();
}

fn compare_failed(error: String) -> Notice {
    Notice::new(Level::Error, "Compare failed").detail(error)
}

/// A result a console holds: its tab's title, its rows and the engine that sent them.
pub struct ResultSide {
    pub title: String,
    pub engine: Engine,
    pub rows: RowSet,
}

/// Asks for the key, then compares the rows both results hold.
pub fn compare_loaded(
    left: ResultSide,
    right: ResultSide,
    output: Entity<OutputPanel>,
    window: &mut Window,
    cx: &mut App,
) {
    let columns = left
        .rows
        .columns
        .iter()
        .filter(|column| {
            let others = &right.rows.columns;
            others.iter().any(|other| other.name == column.name)
        })
        .map(|column| column.name.clone())
        .collect();
    let view = cx.new(|cx| {
        let run = move |compared: Compared, window: &mut Window, cx: &mut App| {
            let Compared::Results { key } = compared else {
                return;
            };
            let title = format!("{} ↔ {}", left.title, right.title);
            let diff =
                compare_results((left.engine, &left.rows), (right.engine, &right.rows), &key);
            match diff {
                Ok(diff) => {
                    let title = title.clone();
                    output.update(cx, |output, cx| output.show_diff(title, diff, window, cx));
                }
                Err(error) => notify(compare_failed(error.to_string()), cx),
            }
        };
        CompareView::results(columns, Box::new(run), cx)
    });
    open_dialog("Compare results".into(), &view, window, cx);
}

/// Cancel, which asks the view as Escape does, and the button that goes ahead.
pub fn dialog_buttons<V: DialogBody>(
    action: Button,
    ready: bool,
    run: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> Div {
    h_flex()
        .justify_end()
        .gap_2()
        .child(cancel_button(cx))
        .child(closing_button(action, ready, run, cx))
}

pub fn cancel_button<V: DialogBody>(cx: &mut Context<V>) -> Button {
    Button::new("transfer-cancel")
        .label("Cancel")
        .on_click(cx.listener(|view: &mut V, _, window, cx| {
            if view.allows_close(cx) {
                window.close_dialog(cx);
            }
        }))
}

/// Asks, in the place of a dialog's buttons, whether to lose what was changed; `keep`
/// goes back to it.
pub fn discard_buttons<V: DialogBody>(keep: impl Fn(&mut V) + 'static, cx: &mut Context<V>) -> Div {
    h_flex()
        .gap_2()
        .child(div().flex_1().child("Discard changes?"))
        .child(
            Button::new("transfer-keep")
                .label("Keep editing")
                .on_click(cx.listener(move |view, _, _, cx| {
                    keep(view);
                    cx.notify();
                })),
        )
        .child(
            Button::new("transfer-discard")
                .label("Discard")
                .danger()
                .on_click(|_, window, cx| window.close_dialog(cx)),
        )
}

/// A button that closes the dialog before it goes ahead.
fn closing_button<V: DialogBody>(
    action: Button,
    ready: bool,
    run: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> Button {
    action
        .disabled(!ready)
        .on_click(cx.listener(move |view, _, window, cx| {
            window.close_dialog(cx);
            run(view, window, cx);
        }))
}
