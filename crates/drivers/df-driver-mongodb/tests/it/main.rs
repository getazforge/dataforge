//! The MongoDB driver's integration tests in one binary.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod catalog;
mod documents;
mod session;
mod stop;
mod support;
mod writes;
