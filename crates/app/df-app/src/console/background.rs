//! What the console's runs show beyond its output: the running statement in the status
//! bar's tasks, and a notice of one that ends out of the user's sight.

use std::time::{Duration, Instant};

use df_core::CoreError;
use df_driver_api::ErrorKind;
use gpui_kit::*;

use super::{ConsolePanel, Reveal};
use crate::backend::RunReport;
use crate::notifications::{Level, Notice, notify};
use crate::output::log;
use crate::tasks;

/// A run this long is worth a notice when the user has gone to another window.
const LONG: Duration = Duration::from_secs(3);

impl ConsolePanel {
    /// `answer`, listed among the running tasks until it arrives.
    pub(super) fn listing<T: 'static>(
        &self,
        sql: &str,
        answer: impl Future<Output = Result<T, String>> + 'static,
        cx: &mut Context<Self>,
    ) -> impl Future<Output = Result<T, String>> + 'static {
        let title = format!("{}: {}", self.name(), log::first_line(sql));
        let (backend, number) = (self.backend.clone(), self.number);
        tasks::track(title, move |_| backend.stop(number), answer, cx)
    }

    /// `answer`, announced when nobody saw it arrive: behind another tab, or after a
    /// long run behind another window.
    pub(super) fn announcing(
        &self,
        answer: impl Future<Output = Result<RunReport, String>> + 'static,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl Future<Output = Result<RunReport, String>> + 'static {
        let this = cx.weak_entity();
        let window = window.window_handle();
        let sent = Instant::now();
        let mut cx = cx.to_async();
        async move {
            let answer = answer.await;
            let away = window.update(&mut cx, |_, window, _| !window.is_window_active());
            // The console, or its window, may have closed while it ran.
            let _ = this.update(&mut cx, |this, cx| {
                let missed = !this.is_shown() || (away.unwrap_or(false) && sent.elapsed() >= LONG);
                if let Some(notice) = missed.then(|| this.notice(&answer, cx)).flatten() {
                    notify(notice, cx);
                }
            });
            answer
        }
    }

    /// `None` for a run the user stopped.
    fn notice(&self, answer: &Result<RunReport, String>, cx: &mut Context<Self>) -> Option<Notice> {
        let name = self.name();
        let failed = |why: String| Notice::new(Level::Error, format!("{name} failed")).detail(why);
        let notice = match answer {
            Err(error) => failed(error.clone()),
            Ok(report) => match report.run.first_error() {
                Some(error) if was_cancelled(error) => return None,
                Some(error) => failed(error.to_string()),
                None => Notice::new(Level::Success, format!("{name} finished"))
                    .detail(log::totals(report)),
            },
        };
        let this = cx.weak_entity();
        Some(notice.action("Show", move |_, cx| {
            // A console closed since has nothing to show.
            let _ = this.update(cx, |_, cx| cx.emit(Reveal));
        }))
    }
}

fn was_cancelled(error: &CoreError) -> bool {
    error
        .driver_error()
        .is_some_and(|error| error.kind == ErrorKind::Cancelled)
}
