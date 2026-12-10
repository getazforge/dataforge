use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::*;

pub const ROWS: usize = 10_000_000;
const EXTRA_COLUMNS: usize = 196;
const STATUSES: [&str; 4] = ["new", "paid", "shipped", "cancelled"];

/// A grid over synthetic rows: every cell is computed from its coordinates,
/// standing in for a bounded window filled from the server.
pub struct GridDelegate {
    columns: Vec<Column>,
}

impl GridDelegate {
    fn new() -> Self {
        let mut columns = vec![
            Column::new("id", "id").width(px(90.)).text_right(),
            Column::new("customer", "customer").width(px(140.)),
            Column::new("amount", "amount").width(px(100.)).text_right(),
            Column::new("status", "status").width(px(90.)),
        ];
        columns.extend(
            (0..EXTRA_COLUMNS).map(|ix| Column::new(format!("c{ix}"), format!("col_{ix}")).width(px(110.))),
        );
        Self { columns }
    }

    fn cell(&self, row: usize, col: usize) -> SharedString {
        let mix = (row as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32;
        match col {
            0 => (row + 1).to_string(),
            1 => format!("customer_{:05}", mix % 50_000),
            2 => format!("{}.{:02}", mix % 10_000, mix % 100),
            3 => STATUSES[(mix % 4) as usize].to_string(),
            _ => format!("v{}_{}", col, mix % 1_000_000),
        }
        .into()
    }
}

impl TableDelegate for GridDelegate {
    fn columns_count(&self, _: &App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        ROWS
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        self.columns[col_ix].clone()
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        self.cell(row_ix, col_ix)
    }
}

pub struct GridPanel {
    focus_handle: FocusHandle,
    pub table: Entity<TableState<GridDelegate>>,
}

impl GridPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let table = cx.new(|cx| TableState::new(GridDelegate::new(), window, cx));
        Self {
            focus_handle: cx.focus_handle(),
            table,
        }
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
        "orders (10 M rows)"
    }
}

impl Render for GridPanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(DataTable::new(&self.table))
    }
}
