//! Who may change the test database while a test runs. Each test declares its guard before
//! its `DropOnExit`, so that it is released after the objects are dropped.

use tokio::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

static TEST_DATABASE: RwLock<()> = RwLock::const_new(());

/// For a test that works in objects of its own: any number run together.
pub async fn shared_turn() -> RwLockReadGuard<'static, ()> {
    TEST_DATABASE.read().await
}

/// For a test that scripts the whole test database: nothing changes it meanwhile.
pub async fn exclusive_turn() -> RwLockWriteGuard<'static, ()> {
    TEST_DATABASE.write().await
}
