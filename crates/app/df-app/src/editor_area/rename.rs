//! Renaming a console from its tab, and with it the query file it edits.

use df_core::workspace::{QueryFileError, checked_name};
use gpui_kit::*;

use super::files::OpenFile;
use super::{EditorArea, TextEdited};
use crate::layouts::prompt::{self, PromptView};

impl EditorArea {
    /// A file of an attached folder is renamed where it belongs.
    pub(super) fn can_rename(&self, number: u64) -> bool {
        let file = self.open_file_of(number).map(OpenFile::file);
        file.is_none_or(|file| file.directory().is_none())
    }

    /// Asks for the console's new name.
    pub(super) fn ask_to_rename(
        &mut self,
        number: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(console) = self.consoles.get(&number) else {
            return;
        };
        let title = match console.file {
            Some(_) => "Rename file",
            None => "Rename console",
        };
        let name = console.panel.read(cx).name();
        let view = cx.new(|cx| PromptView::name(&name, "Rename", window, cx));
        let ask = prompt::ask(
            title,
            &view,
            window,
            cx,
            move |this: &mut Self, name, cx| this.rename_console(number, name, cx),
        );
        self.renaming = Some(ask);
    }

    fn rename_console(
        &mut self,
        number: u64,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), QueryFileError> {
        if let Some(open) = self.open_file_of(number) {
            let file = open.file().clone();
            return self.rename_file(&file, name, cx);
        }
        let name = checked_name(name)?;
        if self.is_named(name, Some(number), cx) {
            return Err(QueryFileError::NameTaken(name.to_owned()));
        }
        if let Some(console) = self.consoles.get(&number) {
            let title = SharedString::from(name.to_owned());
            console
                .panel
                .update(cx, |panel, cx| panel.set_title(Some(title), cx));
        }
        cx.emit(TextEdited);
        cx.notify();
        Ok(())
    }

    /// Whether an open console other than `except` goes by `name`.
    pub(super) fn is_named(&self, name: &str, except: Option<u64>, cx: &App) -> bool {
        self.consoles.iter().any(|(number, console)| {
            Some(*number) != except && console.panel.read(cx).name().as_ref() == name
        })
    }
}
