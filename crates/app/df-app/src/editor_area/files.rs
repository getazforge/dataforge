//! Consoles that edit a query file. Edits are saved by themselves after a pause in the
//! typing, and before the tab or the project goes away; a file that changed on disk
//! meanwhile is left for the user to settle.

use std::time::Duration;

use df_core::workspace::{Caret, OpenTab, QueryFile, QueryFileError, QueryFileStore, SavedTab};
use df_sql::Dialect;
use gpui_kit::component::dock::PanelId;
use gpui_kit::*;

use super::EditorArea;
use crate::backend::Backend;
use crate::notifications::{Level, Notice, notify};

/// How long the typing pauses before the text is saved.
const PAUSE: Duration = Duration::from_secs(1);

/// The query files on disk, or their names, changed.
pub struct FilesChanged;

impl EventEmitter<FilesChanged> for EditorArea {}

/// The query file a console edits.
pub(super) struct OpenFile {
    file: QueryFile,
    /// What the file held when it was last read or written.
    known: String,
    /// Saves the text when the typing pauses.
    pause: Option<Task<()>>,
    /// The user was told that the text is not saved.
    reported: bool,
}

impl OpenFile {
    pub(super) fn new(file: QueryFile, known: String) -> Self {
        Self {
            file,
            known,
            pause: None,
            reported: false,
        }
    }

    pub(super) fn file(&self) -> &QueryFile {
        &self.file
    }

    /// Whether `text` is what the file is known to hold.
    pub(super) fn holds(&self, text: &str) -> bool {
        self.known == text
    }

    pub(super) fn set_known(&mut self, text: String) {
        self.known = text;
        self.pause = None;
        self.reported = false;
    }
}

impl EditorArea {
    /// Creates a file for [`Self::source_of_new`] and opens it.
    pub fn new_query_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source = self.source_of_new(cx);
        self.new_query_file_on(&source, window, cx);
    }

    pub fn new_query_file_on(
        &mut self,
        source: &Backend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = &self.files else {
            return;
        };
        match store.create(&source.source_name()) {
            Ok(file) => {
                self.open_file(&file, window, cx);
                cx.emit(FilesChanged);
            }
            Err(error) => not_done("Query file not created", &error, cx),
        }
    }

    /// Opens the file in a tab of its own, or brings its tab forward.
    pub fn open_file(&mut self, file: &QueryFile, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = &self.files else {
            return;
        };
        let text = match store.read(file) {
            Ok(text) => text,
            Err(error) => {
                return not_done(&format!("{} not opened", file.name()), &error, cx);
            }
        };
        if let Some(number) = self.console_of(file) {
            self.refresh_unedited(number, text, window, cx);
            return self.show_console(number, window, cx);
        }
        // A file of an attached folder has no source of its own: it takes the one a new
        // console would, to be changed in its toolbar.
        let data_source = match file.directory() {
            Some(_) => self.source_of_new(cx).source_name(),
            None => file.data_source(),
        };
        let open = OpenTab {
            title: None,
            tab: SavedTab {
                data_source,
                text,
                caret: Caret { line: 1, column: 1 },
            },
            file: Some(file.clone()),
            dialect: store.dialect(file),
        };
        let number = self.open_tab(open, window, cx);
        self.focus(number, window, cx);
    }

    /// Reads the active console's text in `dialect`, and its file from now on.
    pub fn choose_dialect(&mut self, dialect: Dialect, cx: &mut Context<Self>) {
        let Some(console) = self.active.and_then(|number| self.consoles.get(&number)) else {
            return;
        };
        console
            .panel
            .update(cx, |panel, cx| panel.choose_dialect(dialect, cx));
        let (Some(store), Some(open)) = (&self.files, &console.file) else {
            return;
        };
        if let Err(error) = store.set_dialect(&open.file, dialect) {
            let name = open.file.name();
            not_done(&format!("Dialect of {name} not saved"), &error, cx);
        }
    }

    /// Shows what the file holds now in a tab without edits of its own.
    fn refresh_unedited(
        &mut self,
        number: u64,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let edited = self.unsaved_text(number, cx).is_some();
        let stale = self
            .open_file_of(number)
            .is_some_and(|open| !open.holds(&text));
        if stale && !edited {
            self.take_text(number, text, window, cx);
        }
    }

    /// Replaces the tab's text with what its file holds, as a step the user can undo.
    pub(super) fn take_text(
        &mut self,
        number: u64,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(console) = self.consoles.get_mut(&number) else {
            return;
        };
        if let Some(open) = &mut console.file {
            open.set_known(text.clone());
        }
        let editor = console.panel.read(cx).editor().clone();
        editor.update(cx, |editor, cx| editor.replace_all(text, window, cx));
    }

    /// Renames the file, and the tab it is open in or was closed in.
    pub fn rename_file(
        &mut self,
        file: &QueryFile,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), QueryFileError> {
        let Some(store) = &self.files else {
            return Ok(());
        };
        let renamed = store.rename(file, name)?;
        for closed in &mut self.closed {
            if closed.file.as_ref() == Some(file) {
                closed.title = Some(renamed.name().to_owned());
                closed.file = Some(renamed.clone());
            }
        }
        let console = self
            .console_of(file)
            .and_then(|number| self.consoles.get_mut(&number));
        if let Some(console) = console {
            let title = SharedString::from(renamed.name().to_owned());
            if let Some(open) = &mut console.file {
                open.file = renamed;
            }
            console
                .panel
                .update(cx, |panel, cx| panel.set_title(Some(title), cx));
        }
        cx.emit(FilesChanged);
        cx.notify();
        Ok(())
    }

    /// Deletes the file. The tab it is open in stays, as a console with its text.
    pub fn delete_file(
        &mut self,
        file: &QueryFile,
        cx: &mut Context<Self>,
    ) -> Result<(), QueryFileError> {
        let Some(store) = &self.files else {
            return Ok(());
        };
        store.delete(file)?;
        if let Some(number) = self.console_of(file) {
            self.unbind(number, cx);
        }
        cx.emit(FilesChanged);
        cx.notify();
        Ok(())
    }

    /// Makes the tab an ordinary console with its text.
    pub(super) fn unbind(&mut self, number: u64, cx: &mut Context<Self>) {
        if let Some(console) = self.consoles.get_mut(&number) {
            console.file = None;
            console
                .panel
                .update(cx, |panel, cx| panel.set_title(None, cx));
        }
    }

    /// The file the active console edits.
    pub fn active_file(&self) -> Option<&QueryFile> {
        self.open_file_of(self.active?).map(OpenFile::file)
    }

    pub(super) fn console_of(&self, file: &QueryFile) -> Option<u64> {
        self.consoles.iter().find_map(|(number, console)| {
            let open = console.file.as_ref()?;
            (open.file == *file).then_some(*number)
        })
    }

    pub(super) fn open_file_of(&self, number: u64) -> Option<&OpenFile> {
        self.consoles.get(&number)?.file.as_ref()
    }

    /// Brings the console's tab to the front of its group, with the focus.
    pub(super) fn show_console(
        &mut self,
        number: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.panel_id(number, cx) {
            self.show_tab(id, window, cx);
        }
    }

    /// [`Self::show_console`] in the view of the tab `id`.
    pub(super) fn show_tab(&mut self, id: PanelId, window: &mut Window, cx: &mut Context<Self>) {
        self.dock_area.update(cx, |area, cx| {
            area.set_zoomed_out(window, cx);
            area.select_panel(id, window, cx);
        });
        let Some(number) = self.number_of(id) else {
            return self.focus_diagram(id, window, cx);
        };
        if let Some(console) = self.consoles.get(&number) {
            console.look_at(id, cx);
        }
        self.focus(number, window, cx);
    }

    pub(super) fn file_edited(&mut self, number: u64, cx: &mut Context<Self>) {
        let open = self
            .consoles
            .get_mut(&number)
            .and_then(|console| console.file.as_mut());
        let Some(open) = open else {
            return;
        };
        open.pause = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            // The area is gone only with its project, which saves on its way out.
            let _ = this.update(cx, |this, cx| this.save_or_report(number, cx));
        }));
    }

    /// Saves the edits of every tab, as the project does on its way out.
    pub fn save_files(&mut self, cx: &mut Context<Self>) {
        let numbers: Vec<_> = self.consoles.keys().copied().collect();
        for number in numbers {
            self.save_or_report(number, cx);
        }
    }

    /// The console's text, unless its file is known to hold it or it has no file.
    fn unsaved_text(&self, number: u64, cx: &App) -> Option<String> {
        let console = self.consoles.get(&number)?;
        let text = console.panel.read(cx).editor().read(cx).value();
        let saved = console.file.as_ref()?.holds(&text);
        (!saved).then(|| text.to_string())
    }

    /// Saves the console's edits to its file, if it has both.
    pub(super) fn save_file(&mut self, number: u64, cx: &App) -> Result<(), QueryFileError> {
        self.write_file(number, cx, |store, open, text| {
            store.save(&open.file, &open.known, text)
        })
    }

    /// Saves the console's edits over whatever the file holds.
    pub(super) fn overwrite_file(&mut self, number: u64, cx: &App) -> Result<(), QueryFileError> {
        self.write_file(number, cx, |store, open, text| {
            store.overwrite(&open.file, text)
        })
    }

    fn write_file(
        &mut self,
        number: u64,
        cx: &App,
        write: impl FnOnce(&QueryFileStore, &OpenFile, &str) -> Result<(), QueryFileError>,
    ) -> Result<(), QueryFileError> {
        let Some(text) = self.unsaved_text(number, cx) else {
            return Ok(());
        };
        let open = self
            .consoles
            .get_mut(&number)
            .and_then(|console| console.file.as_mut());
        if let (Some(store), Some(open)) = (&self.files, open) {
            write(store, open, &text)?;
            open.set_known(text);
        }
        Ok(())
    }

    /// Saves the console's edits; the first failure in a row is told.
    fn save_or_report(&mut self, number: u64, cx: &mut Context<Self>) {
        let Err(error) = self.save_file(number, cx) else {
            return;
        };
        let open = self
            .consoles
            .get_mut(&number)
            .and_then(|console| console.file.as_mut());
        let Some(open) = open else {
            return;
        };
        if std::mem::replace(&mut open.reported, true) {
            return;
        }
        let name = open.file.name().to_owned();
        if !matches!(error, QueryFileError::Changed(_)) {
            return not_done(&format!("{name} not saved"), &error, cx);
        }
        let this = cx.weak_entity();
        let notice = Notice::new(Level::Error, format!("{name} changed on disk")).action(
            "Resolve",
            move |window, cx| {
                // The notice outlives the project in the log.
                let _ = this.update(cx, |this, cx| this.resolve(number, window, cx));
            },
        );
        notify(notice, cx);
    }
}

pub(super) fn not_done(what: &str, error: &QueryFileError, cx: &mut App) {
    let notice = Notice::new(Level::Error, what.to_owned()).detail(error.to_string());
    notify(notice, cx);
}
