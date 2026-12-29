//! Sequence statements from their definitions.

use df_driver_api::SequenceDefinition;
use df_sql::ddl::{self, Sequence};

use super::table::Named;

/// Creates the sequences, each with its comment. Their owners may not exist yet, so
/// ownership is [`ownership`].
pub fn statements(sequences: &[SequenceDefinition]) -> Vec<String> {
    sequences.iter().flat_map(created).collect()
}

fn created(sequence: &SequenceDefinition) -> impl Iterator<Item = String> {
    let SequenceDefinition { schema, name, .. } = sequence;
    let create = ddl::create_sequence(schema, name, &options(sequence));
    let comment = sequence
        .comment
        .as_deref()
        .map(|comment| ddl::comment_on_sequence(schema, name, comment));
    std::iter::once(create).chain(comment)
}

/// What `create sequence` is told about it.
pub(super) fn options(sequence: &SequenceDefinition) -> Sequence<'_> {
    Sequence {
        data_type: &sequence.data_type,
        start: sequence.start,
        increment: sequence.increment,
        min_value: sequence.min_value,
        max_value: sequence.max_value,
        cache: sequence.cache,
        cycle: sequence.cycle,
    }
}

/// Gives each owned sequence to its column, once `tables` exist. A sequence of a table
/// that the script does not create stays on its own.
pub fn ownership(sequences: &[SequenceDefinition], tables: &[Named<'_>]) -> Vec<String> {
    sequences
        .iter()
        .filter_map(|sequence| {
            let (table, column) = sequence.owned_by.as_ref()?;
            tables.iter().any(|t| t.name == table).then(|| {
                ddl::alter_sequence_owned_by(&sequence.schema, &sequence.name, table, column)
            })
        })
        .collect()
}
