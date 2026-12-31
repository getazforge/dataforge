//! Copying a table to another source, and comparing two tables or two schemas. Each side's session comes from its
//! own source's core, so its password and tunnel are that source's.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use df_core::compare::data::{DataDiff, compare_tables};
use df_core::transfer::{CopyPlan, TableId, copy_table};
use df_core::{Comparison, CoreError, TxState, compare_schemas};
use df_driver_api::{Engine, Session};

use super::stop::stoppable;
use super::{Backend, BrowseCommand, Core, Opener};

/// A session of another source, and the engine it speaks.
pub type Lent = (Box<dyn Session>, Engine);

/// Copies from `source` into the source asked.
#[derive(Debug)]
pub struct CopyRequest {
    pub source: Lent,
    pub plan: CopyPlan,
    /// Set to stop it; the target then keeps the rows it had.
    pub cancel: Arc<AtomicBool>,
}

/// Compares a table of `left` with one of the source asked.
#[derive(Debug)]
pub struct CompareRequest {
    pub left: Lent,
    pub left_table: TableId,
    pub right_table: TableId,
    pub key: Vec<String>,
    pub cancel: Arc<AtomicBool>,
}

/// Compares the structure of two schemas of the source asked.
#[derive(Debug)]
pub struct StructureRequest {
    pub origin: String,
    pub target: String,
    pub cancel: Arc<AtomicBool>,
}

impl Backend {
    /// A session of its own, for work that reads here and is run by another source.
    pub fn lend_session(&self) -> impl Future<Output = Result<Lent, String>> + use<> {
        self.browse(BrowseCommand::LendSession)
    }

    /// Answers with the number of rows stored.
    pub fn copy_table(
        &self,
        request: CopyRequest,
    ) -> impl Future<Output = Result<u64, String>> + use<> {
        self.browse(move |reply| BrowseCommand::Copy(request, reply))
    }

    pub fn compare_tables(
        &self,
        request: CompareRequest,
    ) -> impl Future<Output = Result<DataDiff, String>> + use<> {
        self.browse(move |reply| BrowseCommand::Compare(request, reply))
    }

    pub fn compare_structure(
        &self,
        request: StructureRequest,
    ) -> impl Future<Output = Result<Comparison, String>> + use<> {
        self.browse(move |reply| BrowseCommand::CompareStructure(request, reply))
    }
}

impl Core {
    pub(super) async fn lend_session(&self) -> Result<Lent, CoreError> {
        self.transfer_session(false).await
    }

    async fn transfer_session(&self, writes: bool) -> Result<Lent, CoreError> {
        let session = self.session(Opener::Transfer { writes }).await?;
        Ok((session, self.config().engine))
    }

    pub(super) async fn copy_table(&self, request: CopyRequest) -> Result<u64, CoreError> {
        let CopyRequest {
            source: (mut source, from),
            plan,
            cancel,
        } = request;
        let (mut target, to) = self.transfer_session(true).await?;
        let cancellers = [source.canceller(), target.canceller()];
        let mut progress = |_| {};
        let copied = copy_table(
            (&mut *source, from),
            (&mut *target, to),
            &plan,
            &cancel,
            &mut progress,
        );
        stoppable(copied, &cancel, &cancellers).await
    }

    pub(super) async fn compare_tables(
        &self,
        request: CompareRequest,
    ) -> Result<DataDiff, CoreError> {
        let CompareRequest {
            left: (mut left, left_engine),
            left_table,
            right_table,
            key,
            cancel,
        } = request;
        let (mut right, right_engine) = self.lend_session().await?;
        let cancellers = [left.canceller(), right.canceller()];
        let compared = compare_tables(
            (&mut *left, left_engine, &left_table),
            (&mut *right, right_engine, &right_table),
            &key,
            &cancel,
        );
        stoppable(compared, &cancel, &cancellers).await
    }

    pub(super) async fn compare_structure(
        &self,
        request: StructureRequest,
    ) -> Result<Comparison, CoreError> {
        let StructureRequest {
            origin,
            target,
            cancel,
        } = request;
        let (mut session, engine) = self.lend_session().await?;
        let cancellers = [session.canceller()];
        // The session was just opened: nothing is open on it.
        let compared = compare_schemas(engine, &mut *session, TxState::Idle, &origin, &target);
        stoppable(compared, &cancel, &cancellers).await
    }
}
