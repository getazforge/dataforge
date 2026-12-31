//! The sessions every data source has open, in the output dock: what each serves, whether
//! a transaction is open on it and since when, and a way to close one.

use df_core::TxState;
use gpui_kit::assets::IconName;
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::*;

use crate::backend::{Backend, OpenSession, Sources};
use crate::console::tx_tag;
use crate::editor_area::EditorArea;
use crate::icons::icon_button;
use crate::output::OutputPanel;
use crate::output::log::clock;

actions!(sessions, [CloseSession]);

const CONTEXT: &str = "Sessions";
const COLUMNS: [(&str, Pixels); 4] = [
    ("Data source", px(200.)),
    ("Opened by", px(280.)),
    ("Transaction", px(240.)),
    ("Open since", px(120.)),
];

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("delete", CloseSession, Some(CONTEXT))]);
}

/// What a session does, as its row says it.
#[derive(Clone, Debug, PartialEq)]
pub struct Use {
    pub name: SharedString,
    /// What is open or running on it.
    pub state: Option<(TxState, SharedString)>,
}

#[derive(Clone, PartialEq)]
struct Row {
    source: Backend,
    source_name: String,
    session: OpenSession,
    does: Use,
}

impl Row {
    fn is_of(&self, other: &Self) -> bool {
        self.source == other.source && self.session.id == other.session.id
    }
}

struct Rows(Vec<Row>);

pub struct SessionsPanel {
    sources: Entity<Sources>,
    /// It holds this panel, through the output dock.
    editors: WeakEntity<EditorArea>,
    table: Entity<TableState<Rows>>,
    _changes: Task<()>,
    _observe: [Subscription; 4],
}

impl SessionsPanel {
    pub fn new(
        sources: Entity<Sources>,
        editors: &Entity<EditorArea>,
        output: &Entity<OutputPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let table = cx.new(|cx| {
            TableState::new(Rows(Vec::new()), window, cx)
                .sortable(false)
                .col_selectable(false)
                .row_header(false)
        });
        let observe = [
            cx.observe(&sources, |this, _, cx| this.refresh(cx)),
            // The names and transactions of the consoles, and the table that is open.
            cx.observe(editors, |this, _, cx| this.refresh(cx)),
            cx.observe(output, |this, _, cx| this.refresh(cx)),
            // Whether a row is selected.
            cx.observe(&table, |_, _, cx| cx.notify()),
        ];
        let changed = sources.read(cx).sessions_changed();
        let changes = cx.spawn(async move |this, cx| {
            // The first time once the editor area, which opens this, can be read.
            while this.update(cx, |this, cx| this.refresh(cx)).is_ok() {
                changed.notified().await;
            }
        });
        Self {
            sources,
            editors: editors.downgrade(),
            table,
            _changes: changes,
            _observe: observe,
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(editors) = self.editors.upgrade() else {
            return;
        };
        let editors = editors.read(cx);
        let mut rows = Vec::new();
        for source in self.sources.read(cx).iter() {
            rows.extend(source.open_sessions().into_iter().map(|session| Row {
                source: source.clone(),
                source_name: source.source_name(),
                does: editors.use_of(source, session.owner, cx),
                session,
            }));
        }
        self.table.update(cx, |table, cx| {
            if table.delegate().0 == rows {
                return;
            }
            let selected = selected(table);
            table.delegate_mut().0 = rows;
            table.refresh(cx);
            // The selection stays on its session, or goes with it.
            let Some(selected) = selected else {
                return;
            };
            let mut rows = table.delegate().0.iter();
            match rows.position(|row| row.is_of(&selected)) {
                Some(position) => table.set_selected_row(position, cx),
                None => table.clear_selection(cx),
            }
        });
    }

    fn close_selected(&mut self, _: &CloseSession, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = selected(self.table.read(cx)) else {
            return;
        };
        // It is gone only while the window closes.
        let _ = self.editors.update(cx, |editors, cx| {
            editors.close_session(&row.source, &row.session, window, cx)
        });
    }

    #[cfg(test)]
    pub fn rows(&self, cx: &App) -> Vec<Vec<String>> {
        self.table.read(cx).dump(cx).1
    }

    #[cfg(test)]
    pub fn select(&self, row: usize, cx: &mut App) {
        self.table
            .update(cx, |table, cx| table.set_selected_row(row, cx));
    }
}

fn selected(table: &TableState<Rows>) -> Option<Row> {
    table.delegate().0.get(table.selected_row()?).cloned()
}

impl Focusable for SessionsPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.table.focus_handle(cx)
    }
}

impl Render for SessionsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let close = icon_button("close-session", IconName::Unplug, "Close session")
            .xsmall()
            .disabled(selected(self.table.read(cx)).is_none())
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_selected(&CloseSession, window, cx);
            }));
        v_flex()
            .id("sessions")
            .test_support()
            .size_full()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::close_selected))
            .child(
                h_flex()
                    .flex_none()
                    .px_2()
                    .py_0p5()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(close),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(DataTable::new(&self.table).small().bordered(false)),
            )
    }
}

impl TableDelegate for Rows {
    fn columns_count(&self, _: &App) -> usize {
        COLUMNS.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.0.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let (name, width) = COLUMNS[col_ix];
        Column::new(name, name).width(width).movable(false)
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let state = self.0.get(row_ix).and_then(|row| row.does.state.clone());
        let cell = div().size_full().truncate();
        match state {
            Some((state, text)) if col_ix == 2 => {
                cell.child(h_flex().h_full().child(tx_tag(state, text)))
            }
            _ => cell.child(self.cell_text(row_ix, col_ix, cx)),
        }
    }

    fn cell_text(&self, row_ix: usize, col_ix: usize, _: &App) -> String {
        let Some(row) = self.0.get(row_ix) else {
            return String::new();
        };
        match col_ix {
            0 => row.source_name.clone(),
            1 => row.does.name.to_string(),
            2 => {
                let state = row.does.state.as_ref();
                state.map_or_else(String::new, |(_, text)| text.to_string())
            }
            _ => clock(row.session.opened),
        }
    }
}
