mod delegate;
mod pages;

use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
use gpui_kit::*;

use crate::backend::Backend;
use delegate::{GridDelegate, Status};

pub struct GridPanel {
    focus_handle: FocusHandle,
    table: Entity<TableState<GridDelegate>>,
    _observe_table: Subscription,
}

impl GridPanel {
    pub fn new(backend: Backend, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let delegate = GridDelegate::new(backend);
        let table = cx.new(|cx| TableState::new(delegate, window, cx));
        // The status line above the table follows the delegate.
        let observe_table = cx.observe(&table, |_, _, cx| cx.notify());
        Self {
            focus_handle: cx.focus_handle(),
            table,
            _observe_table: observe_table,
        }
    }

    pub fn open_table(&mut self, schema: &str, table: &str, cx: &mut Context<Self>) {
        self.table.update(cx, |state, cx| {
            state.delegate_mut().open_table(schema, table, cx);
            state.refresh(cx);
        });
    }

    pub fn run(&mut self, sql: &str, cx: &mut Context<Self>) {
        self.table.update(cx, |state, cx| {
            state.delegate_mut().run(sql, cx);
            state.refresh(cx);
        });
    }

    /// The error shown above the table.
    #[cfg(test)]
    pub fn error(&self, cx: &App) -> Option<String> {
        match &self.table.read(cx).delegate().status {
            Status::Error(message) => Some(message.clone()),
            _ => None,
        }
    }

    fn status_line(&self, cx: &App) -> impl IntoElement {
        let delegate = self.table.read(cx).delegate();
        let (text, color) = match &delegate.status {
            Status::Idle(text) => (text.clone(), cx.theme().muted_foreground),
            Status::Busy(action) => (format!("{action}…"), cx.theme().muted_foreground),
            Status::Error(message) => (message.clone(), cx.theme().danger),
        };
        let rows = delegate.table_rows().map(|(held, known, more)| {
            let more = if more { "+" } else { "" };
            format!("{known}{more} rows read, {held} held")
        });
        h_flex()
            .gap_3()
            .px_2()
            .py_1()
            .child(delegate.title.clone())
            .children(rows)
            .child(div().text_color(color).child(text))
    }
}

impl EventEmitter<PanelEvent> for GridPanel {}

impl Focusable for GridPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for GridPanel {
    fn panel_name(&self) -> &'static str {
        "GridPanel"
    }
}

impl Panel for GridPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Output"
    }
}

impl Render for GridPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("output")
            .test_support()
            .size_full()
            .child(self.status_line(cx))
            .child(div().flex_1().min_h_0().child(DataTable::new(&self.table)))
    }
}
