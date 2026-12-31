//! A field for the path of a file to write or to read, or of a program to run, with a button
//! to browse for it and, beside it, why it cannot be used.

use std::path::{Path, PathBuf};

use df_core::dump::find_tool;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex};
use gpui_kit::*;

use super::{Transfer, existing_file, new_file};
use crate::dialog::message;
use crate::icons::icon_button;

/// What the path is for, and the transfer that asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathFor {
    NewFile(Transfer),
    ExistingFile(Transfer),
    /// Its bare name also stands for it, when it is on the system's path.
    Program(Transfer),
}

/// What is at the path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Not looked at yet, or nothing is chosen.
    Unknown,
    /// Nothing yet for a new file, a file to read, or a program that can run.
    Ready,
    /// A file, which the new one replaces.
    Taken,
    Invalid(&'static str),
}

impl Place {
    fn of(path: &Path, path_for: PathFor) -> Self {
        match path_for {
            PathFor::NewFile(_) => Self::of_new_file(path),
            PathFor::ExistingFile(_) if path.as_os_str().is_empty() => Self::Unknown,
            PathFor::ExistingFile(_) if !path.is_absolute() => Self::Invalid("Not a full path"),
            PathFor::ExistingFile(_) if path.is_file() => Self::Ready,
            PathFor::ExistingFile(_) if path.is_dir() => Self::Invalid("This is a folder"),
            PathFor::ExistingFile(_) => Self::Invalid("File not found"),
            PathFor::Program(_) if find_tool(path).is_some() => Self::Ready,
            PathFor::Program(_) => Self::Invalid("Program not found"),
        }
    }

    fn of_new_file(path: &Path) -> Self {
        if !path.is_absolute() || path.file_name().is_none() {
            Self::Invalid("Not a full path")
        } else if path.is_dir() {
            Self::Invalid("This is a folder")
        } else if !path.parent().is_some_and(Path::is_dir) {
            Self::Invalid("No such folder")
        } else if path.exists() {
            Self::Taken
        } else {
            Self::Ready
        }
    }
}

/// The path is another. The field also notifies once it has looked at what is there.
pub struct PathChanged;

pub struct PathField {
    /// Names the field and its error for tests.
    id: &'static str,
    label: &'static str,
    path_for: PathFor,
    input: Entity<InputState>,
    place: Place,
    looking: Task<()>,
    _typed: Subscription,
}

impl EventEmitter<PathChanged> for PathField {}

impl PathField {
    pub fn new(
        id: &'static str,
        label: &'static str,
        path_for: PathFor,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let path = path.to_string_lossy().into_owned();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(path));
        let typed = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.changed(cx);
            }
        });
        let mut field = Self {
            id,
            label,
            path_for,
            input,
            place: Place::Unknown,
            looking: Task::ready(()),
            _typed: typed,
        };
        field.look(cx);
        field
    }

    pub fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    pub fn path(&self, cx: &App) -> PathBuf {
        PathBuf::from(self.input.read(cx).value().as_ref())
    }

    pub fn place(&self) -> Place {
        self.place
    }

    pub fn is_usable(&self) -> bool {
        matches!(self.place, Place::Ready | Place::Taken)
    }

    pub fn set_path(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let path = path.to_string_lossy().into_owned();
        self.input
            .update(cx, |input, cx| input.set_value(path, window, cx));
        self.changed(cx);
    }

    /// Gives the file the extension `to` if it has `from`.
    pub fn change_extension(
        &mut self,
        from: &str,
        to: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut path = self.path(cx);
        if path.extension().is_some_and(|extension| extension == from) {
            path.set_extension(to);
            self.set_path(&path, window, cx);
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(PathChanged);
        self.look(cx);
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        self.place = Place::Unknown;
        let (path, path_for) = (self.path(cx), self.path_for);
        // The folder may be on a slow disk.
        let place = cx.background_spawn(async move { Place::of(&path, path_for) });
        self.looking = cx.spawn(async move |this, cx| {
            let place = place.await;
            // The field goes with its dialog.
            let _ = this.update(cx, |this, cx| {
                this.place = place;
                cx.notify();
            });
        });
        cx.notify();
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = match self.path_for {
            PathFor::NewFile(transfer) => new_file(transfer, &self.path(cx), cx),
            PathFor::ExistingFile(transfer) | PathFor::Program(transfer) => {
                existing_file(transfer, cx)
            }
        };
        cx.spawn_in(window, async move |this, cx| {
            if let Some(path) = chosen.await {
                // The field goes with its dialog.
                let _ = this.update_in(cx, |this, window, cx| this.set_path(&path, window, cx));
            }
        })
        .detach();
    }
}

impl Render for PathField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let danger = cx.theme().danger;
        let error = |suffix: &str| SharedString::from(format!("{}-{suffix}", self.id));
        let invalid = match self.place {
            Place::Invalid(why) => Some(message(error("error"), why.into(), danger)),
            _ => None,
        };
        let input = Input::new(&self.input).small().aria_label(self.label);
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(div().id(self.id).test_support().flex_1().child(input))
            .child(
                icon_button(error("browse"), IconName::FolderOpen, "Browse")
                    .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
            )
            .children(invalid)
    }
}
