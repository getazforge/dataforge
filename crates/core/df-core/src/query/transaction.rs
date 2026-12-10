/// Who ends transactions: the server after each statement, or the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxMode {
    Auto,
    Manual,
}

/// The session's transaction as the tab and status bar show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxState {
    Idle,
    InTransaction,
    /// A statement failed inside the transaction; PostgreSQL rejects everything but
    /// a rollback until it ends.
    Failed,
}

impl TxState {
    pub fn is_open(self) -> bool {
        self != Self::Idle
    }
}

/// What a statement does to the transaction, judged from its first keywords.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TxEffect {
    Begins,
    Ends,
    None,
}

pub(super) fn effect_of(statement: &df_sql::Statement<'_>) -> TxEffect {
    match statement.first_keyword().as_deref() {
        Some("begin" | "start") => TxEffect::Begins,
        // `rollback to savepoint` and `commit ... and chain` keep the transaction open.
        Some("commit" | "end" | "rollback" | "abort") if !keeps_transaction(statement.text) => {
            TxEffect::Ends
        }
        _ => TxEffect::None,
    }
}

fn keeps_transaction(text: &str) -> bool {
    let words: Vec<String> = text
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    words.iter().any(|w| w == "to") || words.windows(2).any(|w| w[0] == "and" && w[1] == "chain")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn effect(sql: &str) -> TxEffect {
        effect_of(&df_sql::split(sql)[0])
    }

    #[test]
    fn recognises_transaction_control() {
        assert_eq!(effect("BEGIN"), TxEffect::Begins);
        assert_eq!(
            effect("start transaction isolation level serializable"),
            TxEffect::Begins
        );
        assert_eq!(effect("commit"), TxEffect::Ends);
        assert_eq!(effect("rollback"), TxEffect::Ends);
        assert_eq!(effect("insert into t values (1)"), TxEffect::None);
    }

    #[test]
    fn savepoint_rollback_and_chained_commit_keep_it_open() {
        assert_eq!(effect("rollback to savepoint a"), TxEffect::None);
        assert_eq!(effect("commit and chain"), TxEffect::None);
    }
}
