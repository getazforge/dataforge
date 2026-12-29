//! What is asked before something is written to a data source marked as production.

#[cfg(test)]
mod tests;

use std::rc::Rc;

use df_core::connection::Environment;
use df_sql::Statement;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use crate::source_label;

/// The statement is scrolled when it is taller.
const STATEMENT_HEIGHT: Pixels = px(240.);

/// What makes a statement that starts by reading write after all.
const CHANGES: [&str; 6] = ["insert", "update", "delete", "merge", "into", "analyze"];

/// Whether writing to `source` is asked about first.
pub fn is_production(source: &str, cx: &App) -> bool {
    source_label::of(source, cx).environment == Some(Environment::Production)
}

/// Whether running `script` may change something. What cannot be told to only read counts
/// as a write: a question too many costs less than one too few.
pub fn may_write(script: &str) -> bool {
    df_sql::split(script).iter().any(statement_may_write)
}

fn statement_may_write(statement: &Statement) -> bool {
    match statement.first_keyword().as_deref() {
        Some("select" | "with" | "explain") => statement
            .leading_tokens(usize::MAX)
            .iter()
            .any(|token| CHANGES.contains(&token.as_str())),
        Some(
            "show" | "describe" | "desc" | "values" | "table" | "use" | "set" | "begin" | "start"
            | "commit" | "end" | "rollback" | "savepoint" | "release",
        ) => false,
        _ => true,
    }
}

/// Asks whether to run `what` on `source`, then does `run`; Cancel does nothing.
pub fn confirm(
    source: &str,
    what: impl Into<SharedString>,
    run: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let title = SharedString::from(format!("Run on {source}?"));
    let (what, run) = (what.into(), Rc::new(run));
    window.open_dialog(cx, move |dialog, _, cx| {
        let run = run.clone();
        let statement = div()
            .id("production-statement")
            .test_support()
            .role(Role::Label)
            .aria_label(what.clone())
            .max_h(STATEMENT_HEIGHT)
            .overflow_y_scroll()
            .p_2()
            .rounded_md()
            .bg(cx.theme().muted)
            .font_family(cx.theme().mono_font_family.clone())
            .text_sm()
            .child(what.clone());
        let buttons = h_flex()
            .justify_between()
            .child(source_label::environment_tag(Environment::Production))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("production-cancel")
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("production-run")
                            .danger()
                            .label("Run")
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                run(window, cx);
                            }),
                    ),
            );
        dialog
            .title(title.clone())
            .close_button(false)
            .overlay_closable(false)
            // Enter runs nothing: a write takes a click.
            .on_ok(|_, _, _| false)
            .child(v_flex().gap_3().child(statement).child(buttons))
    });
}
