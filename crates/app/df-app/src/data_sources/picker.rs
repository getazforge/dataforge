//! The engine picker that adds a data source, here and in the explorer: a search field over the engines with a
//! bundled driver. It adds nothing, and says which was chosen.

use df_core::connection::{BundledDriver, search_engines};
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::h_flex;
use gpui_kit::component::input::Escape;
use gpui_kit::*;

use crate::engine_icon::engine_icon;
use crate::palette::restart_highlight;

pub const PICKER_WIDTH: Pixels = px(360.);
const LIST_HEIGHT: Pixels = px(320.);

pub enum PickerEvent {
    Picked(BundledDriver),
    Dismiss,
}

pub struct EnginePicker {
    state: Entity<CommandState>,
    found: Vec<BundledDriver>,
    /// Queries searched so far.
    searches: usize,
}

impl EnginePicker {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            state: cx.new(|cx| CommandState::new(window, cx)),
            found: search_engines(""),
            searches: 0,
        }
    }

    fn search(&mut self, query: &str, cx: &mut Context<Self>) {
        self.found = search_engines(query);
        self.searches += 1;
        cx.notify();
    }

    /// Escape closes at once, where the list alone would first clear the query.
    fn dismiss(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        cx.emit(PickerEvent::Dismiss);
    }
}

impl EventEmitter<PickerEvent> for EnginePicker {}

impl Focusable for EnginePicker {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.focus_handle(cx)
    }
}

impl Render for EnginePicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (on_query, on_confirm) = (cx.entity().downgrade(), cx.entity().downgrade());
        let command = Command::new(&self.state)
            .filterable(false)
            .max_h(LIST_HEIGHT)
            .placeholder("Search")
            .on_query(move |query, _, cx| {
                // Nothing to search once the picker is gone.
                let _ = on_query.update(cx, |this, cx| this.search(query, cx));
            })
            .on_confirm(move |index, _, cx| {
                let _ = on_confirm.update(cx, |this, cx| {
                    if let Some(driver) = this.found.get(index.row) {
                        cx.emit(PickerEvent::Picked(*driver));
                    }
                });
            });
        let items = self.found.iter().map(|driver| {
            let (engine, name) = (driver.engine, driver.display_name());
            CommandItem::new().label(name.clone()).child(move |_, cx| {
                h_flex()
                    .gap_2()
                    .child(engine_icon(engine, cx))
                    .child(name.clone())
            })
        });
        div().capture_action(cx.listener(Self::dismiss)).child(
            restart_highlight(command, self.searches).group(CommandGroup::new().items(items)),
        )
    }
}
