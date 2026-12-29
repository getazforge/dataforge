//! What runs on a server or writes a file now, for the status bar to list and stop.

use std::rc::{Rc, Weak};

use gpui_kit::*;

type Stop = Rc<dyn Fn(&mut App)>;

#[derive(Clone)]
pub struct RunningTask {
    pub title: SharedString,
    stop: Stop,
    /// Gone when the answer arrived, or when nobody waits for it any more.
    waiting: Weak<()>,
}

impl RunningTask {
    /// Asks it to end; it stays listed until it has.
    pub fn stop(&self, cx: &mut App) {
        (self.stop)(cx);
    }
}

#[derive(Default)]
pub struct Tasks {
    tracked: Vec<RunningTask>,
}

impl Tasks {
    /// The oldest first.
    pub fn running(&self) -> impl Iterator<Item = &RunningTask> {
        self.tracked
            .iter()
            .filter(|task| task.waiting.strong_count() > 0)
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
        stop: Rc::new(stop),
        waiting: Rc::downgrade(&waiting),
    };
    let tasks = tasks(cx);
    tasks.update(cx, |tasks, cx| {
        tasks.tracked.retain(|task| task.waiting.strong_count() > 0);
        tasks.tracked.push(task);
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
