//! The Redis driver's integration tests in one binary.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod keys;
mod session;
mod support;
mod tls;
