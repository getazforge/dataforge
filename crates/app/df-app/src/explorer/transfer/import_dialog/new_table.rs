//! The table an import creates, as its form has it: its name, and for each of the file's
//! columns whether it is imported, and the name and type it gets.

use df_core::import::ProposedColumn;
use df_core::{Field, Part, Problem, TableDraft, column_types};
use df_driver_api::{Engine, SchemaObjects};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{ImportInto, ImportView};
use crate::dialog::message;
use crate::explorer::model::relations;
use crate::form_layout::{line, row};
use crate::suggest::{SuggestEvent, SuggestInput};
use crate::theme::row_height;
use crate::transfer::one_line;

/// Of a column's name in the file.
const FROM_WIDTH: Pixels = px(150.);
const INPUT_WIDTH: Pixels = px(160.);
const ROW: Pixels = px(30.);
const LIST_HEIGHT: Pixels = px(156.);
const NAME_CHARACTERS: usize = 60;

struct Column {
    /// What the file calls it.
    from: SharedString,
    imported: bool,
    name: Entity<InputState>,
    data_type: Entity<SuggestInput>,
    _typed: [Subscription; 2],
}

pub(super) struct NewTable {
    source: SharedString,
    engine: Engine,
    schema: String,
    pub name: Entity<InputState>,
    columns: Vec<Column>,
    /// The names the schema has already.
    taken: Vec<String>,
    /// What the server said of a field, until something changes.
    pub refused: Option<(Problem, SharedString)>,
    locked: bool,
    _typed: Subscription,
}

/// What is wrong with each field.
pub(super) struct Problems {
    name: Option<SharedString>,
    /// The name and the type of each of the file's columns.
    columns: Vec<[Option<SharedString>; 2]>,
}

impl Problems {
    pub fn any(&self) -> bool {
        self.name.is_some() || self.columns.iter().flatten().any(Option::is_some)
    }
}

impl NewTable {
    pub fn new(
        into: &ImportInto,
        name: String,
        window: &mut Window,
        cx: &mut Context<ImportView>,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let typed = follow(&name, cx);
        Self {
            source: format!("{} [{}]", into.schema, into.source.source_name()).into(),
            engine: into.source.engine(),
            schema: into.schema.clone(),
            name,
            columns: Vec::new(),
            taken: Vec::new(),
            refused: None,
            locked: false,
            _typed: typed,
        }
    }

    pub fn set_taken(&mut self, objects: &SchemaObjects) {
        self.taken = relations(objects).cloned().collect();
    }

    pub fn set_columns(
        &mut self,
        proposed: &[ProposedColumn],
        window: &mut Window,
        cx: &mut Context<ImportView>,
    ) {
        let types: Vec<SharedString> = column_types(self.engine)
            .into_iter()
            .map(Into::into)
            .collect();
        let columns = proposed.iter().enumerate().map(|(ix, column)| {
            let name = cx.new(|cx| InputState::new(window, cx).default_value(&column.name));
            let data_type = cx.new(|cx| {
                let value = column.sql_type.name(self.engine).to_owned();
                let id = format!("import-type-{ix}");
                let mut input = SuggestInput::new(id, "Type", value, window, cx);
                input.set_offers(types.clone(), cx);
                input
            });
            let retyped = cx.subscribe(&data_type, |this, _, event: &SuggestEvent, cx| {
                if matches!(event, SuggestEvent::Changed(_)) {
                    this.edited(cx);
                }
            });
            Column {
                from: one_line(&column.name, NAME_CHARACTERS),
                imported: true,
                _typed: [follow(&name, cx), retyped],
                name,
                data_type,
            }
        });
        self.columns = columns.collect();
        self.refused = None;
    }

    /// Keeps the fields as they are, or lets them be edited again.
    pub fn lock(&mut self, locked: bool, cx: &mut Context<ImportView>) {
        self.locked = locked;
        for column in &self.columns {
            column.data_type.update(cx, |input, cx| {
                input.disabled = locked;
                cx.notify();
            });
        }
    }

    /// The table with the columns that are imported.
    pub fn draft(&self, cx: &App) -> TableDraft {
        let mut draft = TableDraft::new(&self.schema);
        draft.name = self.name.read(cx).value().to_string();
        draft.remove(Part::Column, 0);
        for column in self.columns.iter().filter(|column| column.imported) {
            let at = draft.add(Part::Column);
            draft.columns[at].name = column.name.read(cx).value().to_string();
            draft.columns[at].data_type = column.data_type.read(cx).input.read(cx).value().into();
        }
        draft
    }

    /// The table's column for each of the file's.
    pub fn columns(&self, cx: &App) -> Vec<Option<String>> {
        let name = |column: &Column| column.name.read(cx).value().to_string();
        let columns = self.columns.iter();
        columns
            .map(|column| column.imported.then(|| name(column)))
            .collect()
    }

    /// What keeps `draft`, which is this one's, from being created.
    pub fn problems(&self, draft: &TableDraft) -> Problems {
        let found = draft.problems();
        let wrong = |part, position, field, value: &str| -> Option<SharedString> {
            let at = Problem {
                part,
                position,
                field,
            };
            if value.trim().is_empty() {
                return Some("Required".into());
            }
            if found.contains(&at) {
                return Some("Name taken".into());
            }
            let (refused, why) = self.refused.as_ref()?;
            (*refused == at).then(|| why.clone())
        };
        let same = |taken: &String| match self.engine {
            Engine::Sqlite => taken.eq_ignore_ascii_case(&draft.name),
            _ => *taken == draft.name,
        };
        let taken = self.taken.iter().any(same);
        let name = wrong(None, 0, Field::Name, &draft.name);
        let mut imported = draft.columns.iter().enumerate();
        let columns = self.columns.iter().map(|column| {
            let Some((at, column)) = column.imported.then(|| imported.next()).flatten() else {
                return [None, None];
            };
            let part = Some(Part::Column);
            [
                wrong(part, at, Field::Name, &column.name),
                wrong(part, at, Field::Type, &column.data_type),
            ]
        });
        Problems {
            columns: columns.collect(),
            name: name.or_else(|| taken.then(|| "Name taken".into())),
        }
    }

    /// The script that creates the table, or why the engine takes none.
    pub fn script(&self, cx: &App) -> String {
        match self.draft(cx).script(self.engine) {
            Ok(confirmation) => confirmation.script().to_owned(),
            Err(refusal) => refusal.to_string(),
        }
    }

    /// The rows for the table itself.
    pub fn table_rows(&self, problems: &Problems, cx: &App) -> [Div; 2] {
        let danger = cx.theme().danger;
        let error = problems.name.clone();
        let input = Input::new(&self.name)
            .small()
            .aria_label("Table")
            .disabled(self.locked);
        let input = div().id("import-table").test_support().child(input);
        [
            row("Schema").child(line("import-schema", self.source.clone())),
            row("Table")
                .child(marked(error.is_some(), cx).w(px(320.)).child(input))
                .children(error.map(|error| message("import-table-error", error, danger))),
        ]
    }

    /// The list of the file's columns.
    pub fn column_list(&self, problems: Problems, cx: &mut Context<ImportView>) -> Div {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let head = h_flex()
            .px_2()
            .gap_2()
            .text_sm()
            .text_color(muted)
            .child(div().w(FROM_WIDTH).child("File column"))
            .child(div().w(INPUT_WIDTH).child("Column"))
            .child(div().w(INPUT_WIDTH).child("Type"));
        let height = row_height(ROW, cx);
        let list = uniform_list(
            "import-columns",
            self.columns.len(),
            cx.processor(
                move |this: &mut ImportView, range: std::ops::Range<usize>, _, cx| {
                    let rows = range.filter_map(|ix| {
                        let new = this.new.as_ref()?;
                        let wrong = problems.columns.get(ix).cloned().unwrap_or_default();
                        Some(new.column_row(ix, wrong, cx)?.h(height))
                    });
                    rows.collect::<Vec<_>>()
                },
            ),
        );
        v_flex().gap_1().child(head).child(
            div()
                .h(LIST_HEIGHT)
                .border_1()
                .border_color(border)
                .child(list.size_full()),
        )
    }

    fn column_row(
        &self,
        ix: usize,
        [name_error, type_error]: [Option<SharedString>; 2],
        cx: &mut Context<ImportView>,
    ) -> Option<Div> {
        let column = self.columns.get(ix)?;
        let danger = cx.theme().danger;
        let imported = Checkbox::new(SharedString::from(format!("import-column-{ix}")))
            .label(column.from.clone())
            .checked(column.imported)
            .disabled(self.locked)
            .on_click(cx.listener(move |this, &on, _, cx| {
                if let Some(column) = this.new.as_mut().and_then(|new| new.columns.get_mut(ix)) {
                    column.imported = on;
                }
                this.edited(cx);
            }));
        let name = Input::new(&column.name)
            .small()
            .aria_label("Column")
            .disabled(self.locked);
        let name = div()
            .id(SharedString::from(format!("import-name-{ix}")))
            .test_support()
            .child(name);
        let fields = column.imported.then(|| {
            [
                marked(name_error.is_some(), cx).child(name),
                marked(type_error.is_some(), cx).child(column.data_type.clone()),
            ]
            .map(|field| field.w(INPUT_WIDTH).flex_none())
        });
        let error = name_error.or(type_error).map(|error| {
            div()
                .id(SharedString::from(format!("import-column-error-{ix}")))
                .test_support()
                .role(Role::Label)
                .aria_label(error.clone())
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(danger)
                .child(error)
        });
        let row = h_flex()
            .px_2()
            .gap_2()
            .text_sm()
            .child(
                div()
                    .w(FROM_WIDTH)
                    .flex_none()
                    .overflow_hidden()
                    .child(imported),
            )
            .children(fields.into_iter().flatten())
            .children(error);
        Some(row)
    }
}

/// The frame of a field, which stands out when it is wrong.
fn marked(wrong: bool, cx: &App) -> Div {
    let danger = cx.theme().danger;
    div()
        .rounded_md()
        .when(wrong, |field| field.border_1().border_color(danger))
}

fn follow(input: &Entity<InputState>, cx: &mut Context<ImportView>) -> Subscription {
    cx.subscribe(input, |this, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
            this.edited(cx);
        }
    })
}
