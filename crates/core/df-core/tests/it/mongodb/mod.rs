//! MongoDB, on a real server: `DF_TEST_MONGO_PORT` and the other variables of the driver's
//! tests. Each test works in a collection of its own.

// The driver's tests use the rest of it.
#[allow(dead_code)]
#[path = "../../../../../drivers/df-driver-mongodb/tests/it/support.rs"]
mod support;

mod completion;
mod grid;
