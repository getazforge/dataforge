//! What an object is used by, in the texts of the consoles and the query files too.

use std::ops::Range;

use gpui_kit::*;

use super::EditorArea;
use crate::explorer::Node;
use crate::usages::{self, Place, Text, TextAt};

impl EditorArea {
    /// Lists where the object is used, to go to one of the places.
    pub fn find_usages(&mut self, node: &Node, window: &mut Window, cx: &mut Context<Self>) {
        let explorer = self.explorer.clone();
        let Some(backend) = explorer.read(cx).backend_of(node).cloned() else {
            return;
        };
        let on_source = self.consoles.iter();
        let on_source =
            on_source.filter(|(_, console)| *console.panel.read(cx).backend() == backend);
        let mut texts: Vec<_> = on_source
            .map(|(number, console)| {
                let panel = console.panel.read(cx);
                Text {
                    name: panel.name().to_string(),
                    text: panel.editor().read(cx).value().to_string(),
                    at: TextAt::Console(*number),
                }
            })
            .collect();
        // What an open one holds may not be saved yet.
        let open = self
            .consoles
            .values()
            .filter_map(|console| console.file.as_ref());
        let open: Vec<_> = open.map(|open| open.file().clone()).collect();
        let (files, source) = (self.files.clone(), backend.source_name());
        let read = move || {
            // One that cannot be read says so when it is opened.
            let folders = files.as_ref().and_then(|files| files.list().ok());
            let folders = folders.into_iter().flatten();
            let of_source = folders.filter(|folder| folder.data_source == source);
            for file in of_source.flat_map(|folder| folder.files) {
                let text = files.as_ref().and_then(|files| files.read(&file).ok());
                if let Some(text) = text.filter(|_| !open.contains(&file)) {
                    texts.push(Text {
                        name: file.name().to_owned(),
                        text,
                        at: TextAt::File(file),
                    });
                }
            }
            texts
        };
        let go = |this: &mut Self, place: &Place, window: &mut Window, cx: &mut Context<Self>| {
            this.go_to(place, window, cx);
        };
        self.usages = Some(usages::open(
            node, &backend, &explorer, read, go, window, cx,
        ));
    }

    fn go_to(&mut self, place: &Place, window: &mut Window, cx: &mut Context<Self>) {
        match place {
            Place::Object(node) => self.reveal_object(node, window, cx),
            Place::Text(TextAt::Console(number), range) => {
                self.show_console(*number, window, cx);
                self.select_text(*number, range.clone(), cx);
            }
            Place::Text(TextAt::File(file), range) => {
                self.open_file(file, window, cx);
                if let Some(number) = self.console_of(file) {
                    self.select_text(number, range.clone(), cx);
                }
            }
        }
    }

    fn select_text(&mut self, number: u64, range: Range<usize>, cx: &mut Context<Self>) {
        let Some(console) = self.consoles.get(&number) else {
            return;
        };
        let editor = console.panel.read(cx).editor().clone();
        editor.update(cx, |editor, cx| {
            // The text may have changed since it was read.
            if editor.value().get(range.clone()).is_some() {
                editor.set_selected_range(range, cx);
            }
        });
    }
}
