//! What the app tells the user without being asked: a toast over the window, and a log
//! that keeps it.

mod log_view;
#[cfg(test)]
mod tests;
mod toast;

use std::rc::Rc;
use std::time::SystemTime;

use gpui_kit::*;

pub use log_view::bell;
pub use toast::show;

/// The oldest go when there are more.
const KEPT: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Success,
    /// Its toast stays until the user closes it.
    Error,
}

type Run = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone)]
pub struct Notice {
    pub level: Level,
    pub title: SharedString,
    pub detail: Option<SharedString>,
    pub at: SystemTime,
    /// What the user can do about it, and the button's label.
    pub action: Option<(&'static str, Run)>,
}

impl Notice {
    pub fn new(level: Level, title: impl Into<SharedString>) -> Self {
        Self {
            level,
            title: title.into(),
            detail: None,
            at: SystemTime::now(),
            action: None,
        }
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn action(
        mut self,
        label: &'static str,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.action = Some((label, Rc::new(run)));
        self
    }
}

/// Every notice, the oldest first. It emits each one as it arrives.
#[derive(Default)]
pub struct NoticeLog {
    notices: Vec<Notice>,
    /// How many arrived since the log was last open.
    unread: usize,
}

impl EventEmitter<Notice> for NoticeLog {}

impl NoticeLog {
    pub fn notices(&self) -> &[Notice] {
        &self.notices
    }

    pub fn unread(&self) -> usize {
        self.unread
    }

    pub fn mark_read(&mut self, cx: &mut Context<Self>) {
        self.unread = 0;
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.notices.clear();
        self.mark_read(cx);
    }
}

struct AppLog(Entity<NoticeLog>);

impl Global for AppLog {}

/// The app's one log.
pub fn log(cx: &mut App) -> Entity<NoticeLog> {
    if !cx.has_global::<AppLog>() {
        let log = cx.new(|_| NoticeLog::default());
        cx.set_global(AppLog(log));
    }
    cx.global::<AppLog>().0.clone()
}

/// Logs `notice`; the window shows it as a toast.
pub fn notify(notice: Notice, cx: &mut App) {
    log(cx).update(cx, |log, cx| {
        if log.notices.len() == KEPT {
            log.notices.remove(0);
        }
        log.notices.push(notice.clone());
        log.unread = (log.unread + 1).min(KEPT);
        cx.emit(notice);
        cx.notify();
    });
}
