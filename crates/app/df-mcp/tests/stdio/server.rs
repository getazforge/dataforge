//! The server side of this executable: `serve`, with every profile's password in memory.

use std::path::PathBuf;
use std::sync::Arc;

use df_core::connection::ProfileStore;
use forge_secrets::{MemoryStore, Secret, SecretStore};

pub const PASSWORD: &str = "DF_MCP_TEST_PASSWORD";

pub async fn run(config_dir: PathBuf) {
    let password = std::env::var(PASSWORD).unwrap();
    let keychain = Arc::new(MemoryStore::default());
    let store = ProfileStore::in_config_dir(&config_dir, keychain.clone());
    for saved in store.load_all().unwrap() {
        if let Some(reference) = &saved.profile.password {
            let password = Secret::new(password.clone());
            keychain.set(reference, password).unwrap();
        }
    }
    df_mcp::serve(&config_dir, keychain, rmcp::transport::stdio())
        .await
        .unwrap();
}
