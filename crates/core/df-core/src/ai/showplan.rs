//! SQL Server's own word that a batch is one `select`: the plan it gives for the batch
//! without running it. A batch needs no `;` between statements, so only the server's
//! parser can say how many there are.

use df_driver_api::{ExecOutcome, RowSet, Session};
use df_sql::explain::{SET_MSSQL_SHOWPLAN_OFF, SET_MSSQL_SHOWPLAN_ON};
use roxmltree::Document;

use super::AiError;

const NOT_A_SELECT: &str = "SQL Server does not see a single plain select";

/// What the plan calls a `select`; the second is one that reads no table.
const SELECTS: [&str; 2] = ["SELECT", "SELECT WITHOUT QUERY"];

/// The estimated plan of `sql`, which is not run, once it shows exactly one `select`.
pub(super) async fn of_one_select(session: &mut dyn Session, sql: &str) -> Result<RowSet, AiError> {
    session.execute(SET_MSSQL_SHOWPLAN_ON, 1).await?;
    let planned = session.execute(sql, 2).await?;
    session.execute(SET_MSSQL_SHOWPLAN_OFF, 1).await?;
    let ExecOutcome::Rows(plan) = planned else {
        return Err(AiError::Refused(NOT_A_SELECT));
    };
    let xml = match plan.rows.as_slice() {
        [row] if !plan.has_more => row.first().and_then(Option::as_deref),
        _ => None,
    };
    if xml.is_some_and(is_one_select) {
        Ok(plan)
    } else {
        Err(AiError::Refused(NOT_A_SELECT))
    }
}

/// Whether the plan's batches hold one statement between them, and it is a `select`.
/// The statements of the functions it calls are inside its own element.
fn is_one_select(xml: &str) -> bool {
    let Ok(plan) = Document::parse(xml) else {
        return false;
    };
    let mut statements = plan
        .descendants()
        .filter(|node| {
            node.tag_name().name() == "Statements"
                && node
                    .parent_element()
                    .is_some_and(|parent| parent.tag_name().name() == "Batch")
        })
        .flat_map(|statements| statements.children().filter(|node| node.is_element()));
    let (Some(first), None) = (statements.next(), statements.next()) else {
        return false;
    };
    first.tag_name().name() == "StmtSimple"
        && first
            .attribute("StatementType")
            .is_some_and(|kind| SELECTS.contains(&kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(statements: &str) -> String {
        format!(
            "<ShowPlanXML xmlns=\"urn:x\"><BatchSequence><Batch><Statements>{statements}\
             </Statements></Batch></BatchSequence></ShowPlanXML>"
        )
    }

    #[test]
    fn only_one_select_statement_counts() {
        let select = "<StmtSimple StatementType=\"SELECT\"/>";
        assert!(is_one_select(&plan(select)));
        let no_table = "<StmtSimple StatementType=\"SELECT WITHOUT QUERY\"/>";
        assert!(is_one_select(&plan(no_table)));
        for refused in [
            "",
            "<StmtSimple StatementType=\"SELECT INTO\"/>",
            "<StmtSimple StatementType=\"DELETE\"/>",
            "<StmtSimple/>",
            "<StmtCond StatementType=\"COND\"/>",
            "<StmtSimple StatementType=\"SELECT\"/><StmtSimple StatementType=\"SELECT\"/>",
        ] {
            assert!(!is_one_select(&plan(refused)), "{refused}");
        }
        assert!(!is_one_select("not xml"));
    }
}
