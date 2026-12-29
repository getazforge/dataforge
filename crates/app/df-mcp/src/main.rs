//! `dataforge-mcp`: offers the saved data sources to an AI assistant over MCP, on its
//! own stdin and stdout. It opens no port and needs no window.

use std::sync::Arc;

use df_core::config_dir;
use df_core::connection::KEYCHAIN_SERVICE;
use forge_secrets::KeychainStore;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config_dir = config_dir::from_env().map_err(anyhow::Error::msg)?;
    let keychain = Arc::new(KeychainStore::new(KEYCHAIN_SERVICE));
    df_mcp::serve(&config_dir, keychain, rmcp::transport::stdio()).await
}
