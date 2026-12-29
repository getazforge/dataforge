use df_sql::mongo::Call;
use mongodb::bson::{Document, doc};

use super::{Refusal, Reply, arguments};

/// `find`, and the calls after it that shape its result.
pub(super) fn find(
    collection: &str,
    call: &Call,
    rest: &[Call],
    max_rows: usize,
) -> Result<(Document, Reply), Refusal> {
    let mut command = command(collection, call)?;
    for (at, call) in rest.iter().enumerate() {
        match call.name.as_str() {
            "sort" => {
                let sort = arguments::one_document(call, "a document of fields and directions")?;
                command.insert("sort", sort);
            }
            "project" | "projection" => {
                let projection = arguments::one_document(call, "a projection")?;
                command.insert("projection", projection);
            }
            "skip" => {
                command.insert("skip", arguments::whole_number(call)?);
            }
            "limit" => {
                let limit = arguments::whole_number(call)?;
                command.insert("limit", limit.saturating_abs());
            }
            "toArray" | "pretty" => arguments::none(call)?,
            "count" => {
                arguments::none(call)?;
                arguments::last(call, &rest[at + 1..])?;
                // As in the shell, `skip` and `limit` do not change it.
                let filter = command.get_document("filter").cloned().unwrap_or_default();
                return Ok((doc! {"count": collection, "query": filter}, Reply::Count));
            }
            _ => return Err(Refusal::unknown(call, "after `find`")),
        }
    }
    let limit = match command.get_i64("limit") {
        Ok(limit) if limit != 0 => limit.min(wanted(max_rows)),
        _ => wanted(max_rows),
    };
    command.insert("limit", limit);
    Ok((command, Reply::Documents))
}

pub(super) fn find_one(collection: &str, call: &Call) -> Result<(Document, Reply), Refusal> {
    let mut command = command(collection, call)?;
    command.insert("limit", 1_i64);
    Ok((command, Reply::Documents))
}

fn command(collection: &str, call: &Call) -> Result<Document, Refusal> {
    let mut args = arguments::documents(call, 0..=2, "a filter and a projection")?.into_iter();
    let mut command = doc! {"find": collection, "filter": args.next().unwrap_or_default()};
    if let Some(projection) = args.next() {
        command.insert("projection", projection);
    }
    Ok(command)
}

/// How many documents are read at most. Told as the limit, it lets the server sort only
/// that many; one more than is shown tells that there are more.
pub(super) fn wanted(max_rows: usize) -> i64 {
    i64::try_from(max_rows)
        .unwrap_or(i64::MAX)
        .saturating_add(1)
}
