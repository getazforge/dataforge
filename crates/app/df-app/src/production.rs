//! What is asked before something is written to a data source marked as production, and
//! before a statement changes a whole table anywhere.

mod dialog;
mod typed_name;

use df_core::connection::Environment;
use df_core::query;
use df_driver_api::Engine;
use gpui_kit::App;

use crate::source_label;
pub use dialog::{Question, ask};
pub use typed_name::TypedName;

/// Whether writing to `source` is asked about first.
pub fn is_production(source: &str, cx: &App) -> bool {
    source_label::of(source, cx).environment == Some(Environment::Production)
}

/// What is asked before all of `script` runs on `source`, whatever it does.
pub fn script_question(source: &str, engine: Engine, script: &str, cx: &App) -> Question {
    let losing = query::losses(engine, script).into_iter();
    let losses = losing.flat_map(|(_, losses)| losses).collect();
    let question = if is_production(source, cx) {
        Question::production(source, script.to_owned())
    } else {
        Question::anywhere(source, script.to_owned())
    };
    question.about(losses)
}

/// What is asked before `script` runs on `source` if it may write, wherever that is.
pub fn write_question(source: &str, engine: Engine, script: &str, cx: &App) -> Option<Question> {
    let asks = query::may_write(engine, script) || !query::losses(engine, script).is_empty();
    asks.then(|| script_question(source, engine, script, cx))
}

/// What is asked before `script` runs on `source`, if anything: on production about every
/// write, and anywhere about a statement that updates or deletes without a `where`, or
/// empties or drops an object.
pub fn question(source: &str, engine: Engine, script: &str, cx: &App) -> Option<Question> {
    if is_production(source, cx) {
        return write_question(source, engine, script, cx);
    }
    let losing = query::losses(engine, script);
    if losing.is_empty() {
        return None;
    }
    let statements: Vec<_> = losing.iter().map(|(statement, _)| statement.text).collect();
    let statements = statements.join(";\n");
    let losses = losing.into_iter().flat_map(|(_, losses)| losses).collect();
    Some(Question::anywhere(source, statements).about(losses))
}
