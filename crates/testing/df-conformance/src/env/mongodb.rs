//! The MongoDB server and the environment of one case on it. It has no seed the cases need.

use anyhow::Result;

use super::{Env, sources};

impl Env {
    /// The environment whose default data source and native client are on MongoDB.
    pub async fn mongodb_case(&self) -> Result<Env> {
        self.case_on(sources::mongodb()).await
    }
}
