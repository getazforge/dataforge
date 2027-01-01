//! The diagram of a schema in a tab of the editor area: a card per table or view, a line per
//! foreign key and the user's notes. Cards and notes can be moved. The database is only
//! changed by a new column, once its script is confirmed.

mod camera;
mod cards;
mod export;
mod geometry;
mod menu;
mod mouse;
mod new_column;
mod notes;
#[cfg(test)]
mod output_tests;
#[cfg(test)]
mod parts_tests;
mod routes;
mod svg;
#[cfg(test)]
mod tests;
mod toolbar;
mod view;
mod zoom;

use std::cell::OnceCell;

use df_core::{Diagram, DiagramCloseOutcome, DiscardAnswer};
use gpui_kit::assets::IconName;
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent, PanelState};
use gpui_kit::*;

use crate::backend::{Backend, SourceKey};
use crate::console::{CloseRequested, Displayed};
use crate::editor_area::{TabTitle, tab_list};
use crate::notifications::{Level, Notice, notify};
use crate::popup::list_icon;
use crate::source_label;
use crate::table_designer::TableApplied;
use camera::Camera;
use geometry::{Layout, Shown};
use routes::Line;
pub use zoom::bind_keys;

/// The name the tab goes by in a captured layout.
pub const PANEL_NAME: &str = "DiagramPanel";
pub const ICON: IconName = IconName::Workflow;

enum Reading {
    Loading,
    Failed(SharedString),
    Done(Diagram),
}

pub struct DiagramPanel {
    backend: Backend,
    schema: String,
    reading: Reading,
    /// Waits for the diagram; the read ends when it is dropped.
    waiting: Task<()>,
    /// The diagram on screen is being read again.
    refreshing: bool,
    camera: Camera,
    /// What the cards show.
    parts: Shown,
    /// Where everything goes, until the diagram or what its cards show changes.
    drawn: OnceCell<(Layout, Vec<Line>)>,
    drag: Option<mouse::Drag>,
    /// Where the canvas was last drawn in the window.
    canvas: Bounds<Pixels>,
    /// The tab is the one its group shows.
    shown: bool,
    /// Listens to the open dialog.
    dialog: Option<Subscription>,
    focus_handle: FocusHandle,
}

impl DiagramPanel {
    /// Starts reading the schema.
    pub fn new(backend: Backend, schema: String, cx: &mut Context<Self>) -> Self {
        Self {
            reading: Reading::Loading,
            waiting: Self::read(&backend, &schema, cx),
            refreshing: false,
            backend,
            schema,
            camera: Camera::default(),
            parts: Shown::default(),
            drawn: OnceCell::new(),
            drag: None,
            canvas: Bounds::default(),
            shown: false,
            dialog: None,
            focus_handle: cx.focus_handle(),
        }
    }

    fn read(backend: &Backend, schema: &str, cx: &mut Context<Self>) -> Task<()> {
        let diagram = backend.diagram(schema);
        cx.spawn(async move |this, cx| {
            let diagram = diagram.await;
            // The tab may have been closed.
            let _ = this.update(cx, |this, cx| {
                this.refreshing = false;
                match (diagram, this.diagram().is_some()) {
                    (Ok(read), true) => this.change(|diagram| diagram.refresh(read), cx),
                    (Ok(read), false) => this.reading = Reading::Done(read),
                    (Err(error), true) => {
                        let title = format!("{} could not be read again", this.schema);
                        notify(Notice::new(Level::Error, title).detail(error), cx);
                    }
                    (Err(error), false) => this.reading = Reading::Failed(error.into()),
                }
                cx.notify();
            });
        })
    }

    fn retry(&mut self, cx: &mut Context<Self>) {
        self.reading = Reading::Loading;
        self.waiting = Self::read(&self.backend, &self.schema, cx);
        cx.notify();
    }

    /// Reads the schema again, with the diagram on screen meanwhile.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refreshing = true;
        self.waiting = Self::read(&self.backend, &self.schema, cx);
        cx.notify();
    }

    /// Whether it is the diagram of this schema.
    pub fn is_of(&self, backend: &Backend, schema: &str) -> bool {
        self.backend == *backend && self.schema == schema
    }

    pub fn source(&self) -> SourceKey {
        self.backend.key()
    }

    pub fn name(&self) -> SharedString {
        self.schema.clone().into()
    }

    /// [`Diagram::close`]; one that is not read yet has nothing to lose, and is read no more
    /// once discarded.
    pub fn close(&mut self, answer: Option<DiscardAnswer>) -> DiagramCloseOutcome {
        if answer == Some(DiscardAnswer::Discard) {
            self.waiting = Task::ready(());
        }
        self.diagram_mut()
            .map_or(DiagramCloseOutcome::Closed, |diagram| diagram.close(answer))
    }

    fn diagram(&self) -> Option<&Diagram> {
        match &self.reading {
            Reading::Done(diagram) => Some(diagram),
            Reading::Loading | Reading::Failed(_) => None,
        }
    }

    fn diagram_mut(&mut self) -> Option<&mut Diagram> {
        self.drawn.take();
        match &mut self.reading {
            Reading::Done(diagram) => Some(diagram),
            Reading::Loading | Reading::Failed(_) => None,
        }
    }

    /// Does something to the diagram on screen. A card may be gone with it, so none is
    /// dragged any more.
    fn change(&mut self, does: impl FnOnce(&mut Diagram), cx: &mut Context<Self>) {
        if let Some(diagram) = self.diagram_mut() {
            does(diagram);
            self.drag = None;
            cx.notify();
        }
    }

    /// The place of the cards, the notes and the lines of `diagram`, the one of the panel.
    fn drawn(&self, diagram: &Diagram) -> &(Layout, Vec<Line>) {
        self.drawn.get_or_init(|| {
            let layout = Layout::of(diagram, self.parts);
            let lines = layout.lines(diagram);
            (layout, lines)
        })
    }

    fn layout(&self) -> Option<&Layout> {
        let (layout, _) = self.drawn(self.diagram()?);
        Some(layout)
    }
}

impl EventEmitter<PanelEvent> for DiagramPanel {}

impl EventEmitter<CloseRequested> for DiagramPanel {}

impl EventEmitter<Displayed> for DiagramPanel {}

/// A column was added to a table of the schema.
impl EventEmitter<TableApplied> for DiagramPanel {}

impl Focusable for DiagramPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for DiagramPanel {
    fn panel_name(&self) -> &'static str {
        PANEL_NAME
    }

    fn set_active(&mut self, active: bool, _: &mut Window, cx: &mut Context<Self>) {
        self.shown = active;
        if active {
            cx.emit(Displayed);
        }
        cx.notify();
    }

    fn dump(&self, _: &App) -> PanelState {
        PanelState::new(PANEL_NAME)
    }
}

impl Panel for DiagramPanel {
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let source = self.backend.source_name();
        let title = TabTitle {
            icon: list_icon(ICON).into_any_element(),
            name: self.name(),
            tint: source_label::color_of(&source, cx),
            source: Some(source.into()),
            mark: None,
            shown: self.shown,
        };
        let close_id = ("close-diagram", cx.entity_id()).into();
        title.render(close_id, |cx| cx.emit(CloseRequested), cx)
    }

    fn title_suffix(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        tab_list(cx)
    }
}
