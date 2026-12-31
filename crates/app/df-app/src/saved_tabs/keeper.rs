//! Saves the open project shortly after it changes, off the UI thread, so that a crash
//! loses no more than the last moments. While nothing changes, nothing runs.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use df_core::workspace::{
    OpenTab, QueryHistory, SavedLayout, SavedSplit, WorkspaceError, WorkspaceStore,
};
use gpui_kit::component::dock::{DockArea, DockEvent};
use gpui_kit::*;

use crate::editor_area::{EditorArea, FilesChanged, TextEdited};

/// How long the changes pause before they are saved.
const PAUSE: Duration = Duration::from_secs(2);
/// How long a change waits for that pause.
const LONGEST: Duration = Duration::from_secs(5);

/// What is saved besides the history.
#[derive(PartialEq)]
struct Open {
    tabs: Vec<OpenTab>,
    split: Option<SavedSplit>,
    docks: Option<SavedLayout>,
}

pub(super) struct Keeper {
    editors: WeakEntity<EditorArea>,
    file: Arc<File>,
    /// How many times the project was read to be saved.
    taken: u64,
    history_changed: bool,
    /// A save is under way behind the UI thread.
    saving: bool,
    /// When the oldest change not saved yet was made.
    changed_at: Option<Instant>,
    pause: Option<Task<()>>,
    _changes: [Subscription; 4],
}

impl Keeper {
    /// Watches a project that is open as its file says.
    pub fn new(
        store: WorkspaceStore,
        project: String,
        editors: &Entity<EditorArea>,
        dock_area: &Entity<DockArea>,
        cx: &mut Context<Self>,
    ) -> Self {
        let history = editors.read(cx).history().clone();
        let changes = [
            cx.subscribe(editors, |this, _, _: &TextEdited, cx| this.changed(cx)),
            cx.subscribe(editors, |this, _, _: &FilesChanged, cx| this.changed(cx)),
            // A tab opened, closed or moved, and a dock resized, opened or closed.
            cx.subscribe(dock_area, |this, _, event: &DockEvent, cx| {
                if matches!(event, DockEvent::LayoutChanged) {
                    this.changed(cx);
                }
            }),
            cx.observe(&history, |this, _, cx| {
                this.history_changed = true;
                this.changed(cx);
            }),
        ];
        let open = Open {
            tabs: editors.read(cx).open_tabs(cx),
            split: editors.read(cx).saved_split(cx),
            docks: editors.read(cx).docks(cx),
        };
        Self {
            editors: editors.downgrade(),
            file: Arc::new(File {
                store,
                project,
                last: Mutex::new((0, open)),
            }),
            taken: 0,
            history_changed: false,
            saving: false,
            changed_at: None,
            pause: None,
            _changes: changes,
        }
    }

    /// Saves everything now, before it goes away.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        self.pause = None;
        self.changed_at = None;
        let (Some(editors), Some(open)) = (self.editors.upgrade(), self.read(cx)) else {
            return;
        };
        let history = editors.read(cx).history().read(cx);
        report(self.file.replace(self.taken, open, Some(history)));
    }

    /// Saves once the changes pause, and before the first has waited too long.
    fn changed(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let deadline = *self.changed_at.get_or_insert(now) + LONGEST;
        let wait = PAUSE.min(deadline.saturating_duration_since(now));
        self.pause = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            // The project may be closed, which saved it.
            let _ = this.update(cx, |this, cx| this.save_behind(cx));
        }));
    }

    fn save_behind(&mut self, cx: &mut Context<Self>) {
        self.changed_at = None;
        // One at a time: the disk is slower than the changes.
        if self.saving {
            return self.changed(cx);
        }
        let (Some(editors), Some(open)) = (self.editors.upgrade(), self.read(cx)) else {
            return;
        };
        // It only grows, so it is copied only when it did.
        let history = std::mem::take(&mut self.history_changed)
            .then(|| editors.read(cx).history().read(cx).clone());
        let (file, number) = (self.file.clone(), self.taken);
        self.saving = true;
        let save = cx.background_spawn(async move {
            report(file.replace_changed(number, open, history.as_ref()))
        });
        cx.spawn(async move |this, cx| {
            let saved = save.await;
            // The project may be closed, which saved it.
            let _ = this.update(cx, |this, _| {
                this.saving = false;
                this.history_changed |= !saved;
            });
        })
        .detach();
    }

    /// What is open now; `None` when the project is gone.
    fn read(&mut self, cx: &App) -> Option<Open> {
        let editors = self.editors.upgrade()?;
        self.taken += 1;
        Some(Open {
            tabs: editors.read(cx).open_tabs(cx),
            split: editors.read(cx).saved_split(cx),
            docks: editors.read(cx).docks(cx),
        })
    }
}

/// Whether it was saved.
fn report(saved: Result<(), WorkspaceError>) -> bool {
    saved
        .inspect_err(|error| eprintln!("workspace not saved: {error}"))
        .is_ok()
}

/// The project's file, with the number and the content of its last save.
struct File {
    store: WorkspaceStore,
    project: String,
    last: Mutex<(u64, Open)>,
}

impl File {
    fn replace(
        &self,
        number: u64,
        open: Open,
        history: Option<&QueryHistory>,
    ) -> Result<(), WorkspaceError> {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        // The way out does not wait for a save that has not started: that one is late.
        if number < last.0 {
            return Ok(());
        }
        let split = open.split.clone();
        self.store
            .save_open(&self.project, &open.tabs, split, open.docks, history)?;
        *last = (number, open);
        Ok(())
    }

    /// [`Self::replace`], unless the file already holds all of it.
    fn replace_changed(
        &self,
        number: u64,
        open: Open,
        history: Option<&QueryHistory>,
    ) -> Result<(), WorkspaceError> {
        let same = {
            let last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
            history.is_none() && last.1 == open
        };
        if same {
            return Ok(());
        }
        self.replace(number, open, history)
    }
}
