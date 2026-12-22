//! Actions on a table from the database tree. Each one is shown as the exact statement
//! it will run, and nothing is sent until the user confirms it.

use df_sql::ddl;

use crate::query::{ParamValues, QueryTab, StatementResult};

/// What the user asked to do with a table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableAction {
    Drop {
        schema: String,
        table: String,
        if_exists: bool,
        cascade: bool,
    },
    Truncate {
        schema: String,
        table: String,
        restart_identity: bool,
    },
    Rename {
        schema: String,
        table: String,
        new_name: String,
    },
}

/// The confirmation of an action: the statement the user is asked about.
#[derive(Debug)]
pub struct Confirmation {
    statement: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmAnswer {
    Run,
    Cancel,
}

impl TableAction {
    pub fn preview(&self) -> Confirmation {
        let statement = match self {
            Self::Drop {
                schema,
                table,
                if_exists,
                cascade,
            } => ddl::drop_table(schema, table, *if_exists, *cascade),
            Self::Truncate {
                schema,
                table,
                restart_identity,
            } => ddl::truncate_table(schema, table, *restart_identity),
            Self::Rename {
                schema,
                table,
                new_name,
            } => ddl::rename_table(schema, table, new_name),
        };
        Confirmation { statement }
    }
}

impl Confirmation {
    pub fn statement(&self) -> &str {
        &self.statement
    }

    /// Runs the statement shown, in `tab`, so its transaction mode and read-only option
    /// apply. `None` when the user cancelled: nothing was sent.
    pub async fn answer(
        self,
        answer: ConfirmAnswer,
        tab: &mut QueryTab,
    ) -> Option<StatementResult> {
        match answer {
            ConfirmAnswer::Run => Some(
                tab.run_statement(&self.statement, &ParamValues::new())
                    .await,
            ),
            ConfirmAnswer::Cancel => None,
        }
    }
}
