//! What runs on a server or writes a file now, for the status bar to list and stop.

use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use gpui_kit::*;

/// How often the time of what runs is shown again.
const TICK: Duration = Duration::from_secs(1);

type Stop = Rc<dyn Fn(&mut App)>;

#[derive(Clone)]
pub struct RunningTask {
    pub title: SharedString,
    started: Instant,
    stop: Stop,
    /// Gone when the answer arrived, or when nobody waits for it any more.
    waiting: Weak<()>,
}

impl RunningTask {
    /// Asks it to end; it stays listed until it has.
    pub fn stop(&self, cx: &mut App) {
        (self.stop)(cx);
    }

    /// How long it has run, in whole seconds; `None` during the first.
    pub fn elapsed(&self, cx: &App) -> Option<SharedString> {
        let elapsed = cx.background_executor().now() - self.started;
        (elapsed >= TICK).then(|| in_seconds(elapsed.as_secs()).into())
    }
}

#[derive(Default)]
pub struct Tasks {
    tracked: Vec<RunningTask>,
    /// Only while something runs.
    ticking: Option<Task<()>>,
}

impl Tasks {
    /// The oldest first.
    pub fn running(&self) -> impl Iterator<Item = &RunningTask> {
        self.tracked
            .iter()
            .filter(|task| task.waiting.strong_count() > 0)
    }

    /// Has the times shown again every second until nothing runs.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.ticking.is_some() {
            return;
        }
        self.ticking = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let running = this.update(cx, |this, cx| {
                    let running = this.running().next().is_some();
                    if running {
                        cx.notify();
                    } else {
                        this.ticking = None;
                    }
                    running
                });
                // The list goes with the app.
                if !running.unwrap_or(false) {
                    return;
                }
            }
        }));
    }
}

struct AppTasks(Entity<Tasks>);

impl Global for AppTasks {}

/// The app's one list.
pub fn tasks(cx: &mut App) -> Entity<Tasks> {
    if !cx.has_global::<AppTasks>() {
        let tasks = cx.new(|_| Tasks::default());
        cx.set_global(AppTasks(tasks));
    }
    cx.global::<AppTasks>().0.clone()
}

/// `answer`, listed as `title` from now until it arrives. `stop` asks for it to end early.
pub fn track<T>(
    title: impl Into<SharedString>,
    stop: impl Fn(&mut App) + 'static,
    answer: impl Future<Output = T> + 'static,
    cx: &mut App,
) -> impl Future<Output = T> + 'static {
    let waiting = Rc::new(());
    let task = RunningTask {
        title: title.into(),
        started: cx.background_executor().now(),
        stop: Rc::new(stop),
        waiting: Rc::downgrade(&waiting),
    };
    let tasks = tasks(cx);
    tasks.update(cx, |tasks, cx| {
        tasks.tracked.retain(|task| task.waiting.strong_count() > 0);
        tasks.tracked.push(task);
        tasks.tick(cx);
        cx.notify();
    });
    let mut cx = cx.to_async();
    async move {
        let answer = answer.await;
        drop(waiting);
        tasks.update(&mut cx, |_, cx| cx.notify());
        answer
    }
}

/// `12 s`, `1:05` or `1:02:03`.
fn in_seconds(seconds: u64) -> String {
    let (hours, minutes, rest) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match (hours, minutes) {
        (0, 0) => format!("{rest} s"),
        (0, _) => format!("{minutes}:{rest:02}"),
        _ => format!("{hours}:{minutes:02}:{rest:02}"),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    use gpui_kit::TestAppContext;
    use tokio::sync::oneshot;

    use super::{in_seconds, tasks, track};

    #[test]
    fn a_time_reads_as_a_clock_from_a_minute_on() {
        let shown = [1, 59, 60, 125, 3723].map(in_seconds);
        assert_eq!(shown, ["1 s", "59 s", "1:00", "2:05", "1:02:03"]);
    }

    #[gpui_kit::test]
    fn the_time_is_shown_again_each_second_and_never_when_nothing_runs(cx: &mut TestAppContext) {
        let shown = Rc::new(Cell::new(0));
        let list = cx.update(tasks);
        let count = shown.clone();
        let _watch = cx.update(|cx| cx.observe(&list, move |_, _| count.set(count.get() + 1)));
        let pass = |time, cx: &mut TestAppContext| {
            shown.set(0);
            // In small steps, as each tick starts the next one's wait.
            for _ in 0..time {
                cx.executor().advance_clock(Duration::from_millis(100));
                cx.run_until_parked();
            }
            shown.get()
        };
        assert_eq!(pass(50, cx), 0);

        let (reply, answer) = oneshot::channel::<()>();
        let task = cx.update(|cx| {
            let answer = track("one", |_| {}, answer, cx);
            cx.spawn(async move |_| answer.await)
        });
        cx.run_until_parked();
        assert_eq!(pass(30, cx), 3);
        let elapsed = cx.update(|cx| {
            let task = list.read(cx).running().next().cloned();
            task.expect("it runs").elapsed(cx)
        });
        assert_eq!(elapsed.as_deref(), Some("3 s"));

        reply.send(()).expect("it is waited for");
        cx.run_until_parked();
        assert_eq!(pass(50, cx), 0);
        drop(task);
    }
}
