//! The inputs of the form on screen: which texts of the draft each node has, what is
//! typed in them, which goes into the draft at once, and what they offer.

use df_core::{DraftColumn, Field, Part};
use df_driver_api::Engine;
use gpui_kit::*;

use super::identity::number_of;
use super::{Node, TableDesigner};
use crate::suggest::{SuggestEvent, SuggestInput};

/// A text of the draft that a form edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Slot {
    Name,
    Type,
    Default,
    /// Where an identity starts, which SQL Server calls its seed.
    Start,
    Seed,
    Step,
    Minimum,
    Maximum,
    Comment,
    RefSchema,
    RefTable,
    /// The table's column in a pair of a foreign key, by the pair's position.
    Column(usize),
    /// The column it points at.
    TargetColumn(usize),
    Expression,
}

impl Slot {
    fn id(self) -> SharedString {
        let id = match self {
            Self::Column(ix) => return format!("designer-column-{ix}").into(),
            Self::TargetColumn(ix) => return format!("designer-target-column-{ix}").into(),
            Self::Name => "designer-name",
            Self::Type => "designer-type",
            Self::Default => "designer-default",
            Self::Start | Self::Seed => "designer-start",
            Self::Step => "designer-step",
            Self::Minimum => "designer-minimum",
            Self::Maximum => "designer-maximum",
            Self::Comment => "designer-comment",
            Self::RefSchema => "designer-ref-schema",
            Self::RefTable => "designer-ref-table",
            Self::Expression => "designer-expression",
        };
        id.into()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Type => "Type",
            Self::Default => "Default",
            Self::Start => "Start",
            Self::Seed => "Seed",
            Self::Step => "Step",
            Self::Minimum => "Minimum",
            Self::Maximum => "Maximum",
            Self::Comment => "Comment",
            Self::RefSchema => "Schema",
            Self::RefTable => "Table",
            Self::Column(_) => "Column",
            Self::TargetColumn(_) => "Target column",
            Self::Expression => "Expression",
        }
    }

    /// What the draft marks when this text keeps the table from being created.
    pub fn field(self) -> Option<Field> {
        match self {
            Self::Name => Some(Field::Name),
            Self::Type => Some(Field::Type),
            Self::Start | Self::Seed => Some(Field::Start),
            Self::Step => Some(Field::Step),
            Self::Minimum => Some(Field::Minimum),
            Self::Maximum => Some(Field::Maximum),
            Self::RefTable => Some(Field::Target),
            Self::Column(ix) => Some(Field::PairColumn(ix)),
            Self::TargetColumn(ix) => Some(Field::PairTarget(ix)),
            Self::Expression => Some(Field::Expression),
            Self::Default | Self::Comment | Self::RefSchema => None,
        }
    }
}

/// The text of a column that `slot` edits.
pub(super) fn column_text(column: &DraftColumn, slot: Slot) -> &String {
    match slot {
        Slot::Type => &column.data_type,
        Slot::Default => &column.default,
        Slot::Comment => &column.comment,
        _ => &column.name,
    }
}

/// The inputs of the form on screen, each with the node it edits.
#[derive(Default)]
pub(super) struct Form {
    pub inputs: Vec<(Node, Slot, Entity<SuggestInput>)>,
    _events: Vec<Subscription>,
}

impl Form {
    fn input(&self, node: Node, slot: Slot) -> Option<&Entity<SuggestInput>> {
        let mut inputs = self.inputs.iter();
        let found = inputs.find(|(of, its, _)| (*of, *its) == (node, slot));
        found.map(|(_, _, input)| input)
    }
}

impl TableDesigner {
    /// The engine has no comments to give.
    pub(super) fn has_comments(&self) -> bool {
        self.engine != Engine::Sqlite
    }

    fn slots(&self) -> Vec<Slot> {
        let comment = self.has_comments().then_some(Slot::Comment);
        match self.selected {
            Node::Table => [Some(Slot::Name), comment].into_iter().flatten().collect(),
            Node::Item(Part::Column, at) => [Slot::Name, Slot::Type, Slot::Default]
                .into_iter()
                .chain(self.identity_slots(at).iter().copied())
                .chain(comment)
                .collect(),
            Node::Item(Part::ForeignKey, at) => {
                let schema = (self.engine != Engine::Sqlite).then_some(Slot::RefSchema);
                let key = self.draft.foreign_keys.get(at);
                let pairs = 0..key.map_or(0, |key| key.pairs.len());
                std::iter::once(Slot::Name)
                    .chain(schema)
                    .chain([Slot::RefTable])
                    .chain(pairs.flat_map(|ix| [Slot::Column(ix), Slot::TargetColumn(ix)]))
                    .collect()
            }
            Node::Item(Part::Key | Part::Index, _) => vec![Slot::Name],
            Node::Item(Part::Check, _) => vec![Slot::Expression],
            Node::Folder(_) | Node::Removed(..) => Vec::new(),
        }
    }

    /// The texts on screen: those of the selected node, or for the folder of the columns
    /// what its grid edits of each.
    fn fields(&self) -> Vec<(Node, Slot)> {
        if self.selected != Node::Folder(Part::Column) {
            let slots = self.slots().into_iter();
            return slots.map(|slot| (self.selected, slot)).collect();
        }
        let comment = self.has_comments().then_some(Slot::Comment);
        let slots = [Some(Slot::Type), Some(Slot::Default), comment];
        (0..self.draft.len(Part::Column))
            .flat_map(|at| {
                let slots = slots.into_iter().flatten();
                slots.map(move |slot| (Node::Item(Part::Column, at), slot))
            })
            .collect()
    }

    /// The input of a text of `node`, which the grid of the columns has for each.
    pub(super) fn input_of(&self, node: Node, slot: Slot) -> Option<&Entity<SuggestInput>> {
        self.form.input(node, slot)
    }

    fn value(&self, node: Node, slot: Slot) -> String {
        if let Some(number) = self.identity_number(node, slot) {
            return number;
        }
        let value = match (node, slot) {
            (Node::Table, Slot::Name) => Some(&self.draft.name),
            (Node::Table, Slot::Comment) => Some(&self.draft.comment),
            (Node::Item(Part::Column, at), _) => {
                let column = self.draft.columns.get(at);
                column.map(|column| column_text(column, slot))
            }
            (Node::Item(Part::Key, at), _) => self.draft.keys.get(at).map(|key| &key.name),
            (Node::Item(Part::ForeignKey, at), _) => {
                self.draft.foreign_keys.get(at).and_then(|key| match slot {
                    Slot::RefSchema => Some(&key.ref_schema),
                    Slot::RefTable => Some(&key.ref_table),
                    Slot::Column(ix) => {
                        let id = key.pairs.get(ix)?.column?;
                        self.draft.column(id).map(|column| &column.name)
                    }
                    Slot::TargetColumn(ix) => key.pairs.get(ix).map(|pair| &pair.target),
                    _ => Some(&key.name),
                })
            }
            (Node::Item(Part::Index, at), _) => self.draft.indexes.get(at).map(|index| &index.name),
            (Node::Item(Part::Check, at), _) => {
                self.draft.checks.get(at).map(|check| &check.expression)
            }
            _ => None,
        };
        value.cloned().unwrap_or_default()
    }

    fn write(
        &mut self,
        node: Node,
        slot: Slot,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let draft = &mut self.draft;
        match (node, slot) {
            (Node::Table, Slot::Name) => draft.name = value,
            (Node::Table, Slot::Comment) => draft.comment = value,
            (Node::Item(Part::Column, at), _) => {
                if let Some(column) = draft.columns.get_mut(at) {
                    if let (Some(of), Some(identity)) = (number_of(slot), &mut column.identity) {
                        value.trim().clone_into(of(identity));
                        return self.changed(cx);
                    }
                    match slot {
                        Slot::Type => column.data_type = value,
                        Slot::Default => column.default = value,
                        Slot::Comment => column.comment = value,
                        _ => column.name = value,
                    }
                }
            }
            (Node::Item(Part::Key, at), _) => {
                if let Some(key) = draft.keys.get_mut(at) {
                    key.name = value;
                }
            }
            (Node::Item(Part::ForeignKey, at), _) => {
                self.write_foreign_key(at, slot, value, window, cx);
            }
            (Node::Item(Part::Index, at), _) => {
                if let Some(index) = draft.indexes.get_mut(at) {
                    index.name = value;
                }
            }
            (Node::Item(Part::Check, at), _) => {
                if let Some(check) = draft.checks.get_mut(at) {
                    check.expression = value;
                }
            }
            _ => {}
        }
        if slot == Slot::Type {
            // On SQLite the type decides whether the column numbers its rows.
            self.lock_inputs(cx);
        }
        self.changed(cx);
    }

    fn write_foreign_key(
        &mut self,
        at: usize,
        slot: Slot,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let named = |column: &&DraftColumn| !value.is_empty() && column.name == value;
        let column = self.draft.columns.iter().find(named).map(|of| of.id);
        let Some(key) = self.draft.foreign_keys.get_mut(at) else {
            return;
        };
        match slot {
            Slot::RefSchema => key.ref_schema = value,
            Slot::RefTable => key.ref_table = value,
            Slot::Column(ix) => {
                if let Some(pair) = key.pairs.get_mut(ix) {
                    pair.column = column;
                }
            }
            Slot::TargetColumn(ix) => {
                if let Some(pair) = key.pairs.get_mut(ix) {
                    pair.target = value;
                }
            }
            _ => key.name = value,
        }
        if matches!(slot, Slot::RefSchema | Slot::RefTable) {
            // The columns picked belong to the table left.
            for (ix, pair) in key.pairs.iter_mut().enumerate() {
                pair.target.clear();
                let input = self.form.input(self.selected, Slot::TargetColumn(ix));
                if let Some(input) = input.map(|input| input.read(cx).input.clone()) {
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                }
            }
        }
        self.offer(window, cx);
    }

    /// Makes the inputs of the selected node.
    pub(super) fn open_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut form = Form::default();
        for (node, slot) in self.fields() {
            let value = self.value(node, slot);
            let id = match node {
                Node::Item(_, at) if node != self.selected => format!("{}-{at}", slot.id()).into(),
                _ => slot.id(),
            };
            let input = cx.new(|cx| SuggestInput::new(id, slot.label(), value, window, cx));
            form._events.push(cx.subscribe_in(
                &input,
                window,
                move |this, _, event: &SuggestEvent, window, cx| match event {
                    SuggestEvent::Changed(value) => {
                        this.write(node, slot, value.to_string(), window, cx);
                    }
                    SuggestEvent::Enter => this.enter(window, cx),
                },
            ));
            form.inputs.push((node, slot, input));
        }
        self.form = form;
        self.lock_inputs(cx);
        self.offer(window, cx);
    }

    /// What the server has of the selected node that the designer cannot write again.
    pub(super) fn locked(&self) -> Option<&str> {
        let server = match self.selected {
            Node::Item(Part::Key, at) => &self.draft.keys.get(at)?.server,
            Node::Item(Part::ForeignKey, at) => &self.draft.foreign_keys.get(at)?.server,
            Node::Item(Part::Index, at) => &self.draft.indexes.get(at)?.server,
            Node::Item(Part::Check, at) => &self.draft.checks.get(at)?.server,
            _ => return None,
        };
        server.as_ref()?.locked.as_deref()
    }

    /// Whether this text cannot be changed. Of a table of the server, neither its name
    /// nor comments are among the changes a script makes.
    fn read_only(&self, node: Node, slot: Slot) -> bool {
        if self.locked().is_some() {
            return true;
        }
        // MySQL calls every primary key the same.
        if let (Node::Item(Part::Key, at), Engine::MySql | Engine::MariaDb) = (node, self.engine) {
            return self.draft.keys.get(at).is_some_and(|key| key.primary);
        }
        if let Node::Item(Part::Column, at) = node
            && let Some(column) = self.draft.columns.get(at)
        {
            if number_of(slot).is_some() {
                return self.draft.identity_refusal(self.engine, column).is_some();
            }
            if slot == Slot::Default && self.draft.has_identity(self.engine, column) {
                return true;
            }
        }
        if !self.draft.is_existing() {
            return false;
        }
        match (node, slot) {
            (Node::Table, _) | (_, Slot::Comment) => true,
            (Node::Item(Part::Column, at), Slot::Default) => {
                let column = self.draft.columns.get(at);
                column.is_some_and(|column| column.fixed_default)
            }
            _ => false,
        }
    }

    /// Disables the inputs that cannot be typed in: all of them while the script runs.
    pub(super) fn lock_inputs(&mut self, cx: &mut Context<Self>) {
        for (node, slot, input) in &self.form.inputs {
            let disabled = self.running || self.read_only(*node, *slot);
            input.update(cx, |input, cx| {
                input.disabled = disabled;
                cx.notify();
            });
        }
    }

    /// Gives each input what can be typed in it, and reads what a foreign key on screen
    /// needs for that.
    pub(super) fn offer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Node::Item(Part::ForeignKey, at) = self.selected
            && let Some(key) = self.draft.foreign_keys.get(at)
        {
            let schema = key.ref_schema.clone();
            self.load_tables(&schema, window, cx);
            self.load_columns(at, window, cx);
        }
        for (node, slot, input) in &self.form.inputs {
            let offers = match slot {
                Slot::Type => self.catalog.types.clone(),
                Slot::RefSchema => self.catalog.schemas.clone(),
                Slot::Column(_) | Slot::TargetColumn(_) => self.pair_offers(*slot),
                Slot::RefTable => {
                    let schema = self.value(*node, Slot::RefSchema);
                    let schema = match self.engine {
                        Engine::Sqlite => self.draft.schema.clone(),
                        _ => schema,
                    };
                    let mut tables = self
                        .catalog
                        .tables
                        .get(&schema)
                        .cloned()
                        .unwrap_or_default();
                    // A table may point at itself.
                    if schema == self.draft.schema && !self.draft.name.is_empty() {
                        tables.push(self.draft.name.clone().into());
                    }
                    tables
                }
                _ => continue,
            };
            input.update(cx, |input, cx| input.set_offers(offers, cx));
        }
    }

    pub(super) fn input(&self, slot: Slot) -> Option<&Entity<SuggestInput>> {
        self.form.input(self.selected, slot)
    }

    pub(super) fn focus_slot(&self, slot: Slot, window: &mut Window, cx: &mut App) {
        if let Some(input) = self.input(slot) {
            input.read(cx).focus_handle(cx).focus(window, cx);
        }
    }
}
