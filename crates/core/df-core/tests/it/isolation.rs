//! What each engine's isolation tests share.

use df_core::{Isolation, QueryTab};
use df_driver_api::ExecOutcome;

/// Sets each level on `tab`, in manual mode, and checks what `read` answers inside the
/// transaction that follows. The default comes last, to prove it takes the others back.
pub async fn each_level_is_read_back(mut tab: QueryTab, read: &str, levels: &[(Isolation, &str)]) {
    for &(level, expected) in levels {
        tab.set_isolation(level).unwrap();
        let outcome = tab.run_statement(read, &Default::default()).await.outcome;
        let Ok(ExecOutcome::Rows(set)) = outcome else {
            panic!("`{read}` returned no rows: {outcome:?}");
        };
        assert_eq!(set.rows[0][0].as_deref(), Some(expected), "{level:?}");
        tab.rollback().await.unwrap();
    }
}
