//! Reading the arguments of a call. `takes` says, in an error, what the method expects.

use std::ops::RangeInclusive;

use df_sql::mongo::{Call, Value};
use mongodb::bson::{Bson, Document};

use super::Refusal;
use crate::value;

pub(super) fn wrong(call: &Call, takes: &str) -> Refusal {
    Refusal::new(call, format!("`{}` takes {takes}", call.name))
}

pub(super) fn none(call: &Call) -> Result<(), Refusal> {
    match call.args.is_empty() {
        true => Ok(()),
        false => Err(wrong(call, "no arguments")),
    }
}

/// Refuses any call after `call`.
pub(super) fn last(call: &Call, rest: &[Call]) -> Result<(), Refusal> {
    match rest.first() {
        None => Ok(()),
        Some(next) => Err(Refusal::unknown(next, &format!("after `{}`", call.name))),
    }
}

/// Every argument as a document, when there are as many as `count` allows.
pub(super) fn documents(
    call: &Call,
    count: RangeInclusive<usize>,
    takes: &str,
) -> Result<Vec<Document>, Refusal> {
    if !count.contains(&call.args.len()) {
        return Err(wrong(call, takes));
    }
    let document = |arg: &Value| match arg {
        Value::Object(fields) => object(call, fields),
        _ => Err(wrong(call, takes)),
    };
    call.args.iter().map(document).collect()
}

pub(super) fn object(call: &Call, fields: &[(String, Value)]) -> Result<Document, Refusal> {
    value::document(fields).map_err(|err| Refusal::new(call, err))
}

pub(super) fn one_document(call: &Call, takes: &str) -> Result<Document, Refusal> {
    let documents = documents(call, 1..=1, takes)?;
    Ok(documents.into_iter().next().unwrap_or_default())
}

/// The last argument of a call, when it is there: a document with no other names than
/// `known`. One that is not sent would change what the call does without saying so.
pub(super) fn options(call: &Call, args: &[Value], known: &[&str]) -> Result<Document, Refusal> {
    let takes = || wrong(call, &format!("options among {}", known.join(", ")));
    let options = match args {
        [] => return Ok(Document::new()),
        [Value::Object(fields)] => object(call, fields)?,
        _ => return Err(takes()),
    };
    match options.keys().all(|name| known.contains(&name.as_str())) {
        true => Ok(options),
        false => Err(takes()),
    }
}

pub(super) fn bson(call: &Call, arg: &Value) -> Result<Bson, Refusal> {
    value::write(arg).map_err(|err| Refusal::new(call, err))
}

pub(super) fn whole_number(call: &Call) -> Result<i64, Refusal> {
    match call.args.as_slice() {
        [Value::Int(number)] => Ok((*number).into()),
        [Value::Long(number)] => Ok(*number),
        _ => Err(wrong(call, "a whole number")),
    }
}
