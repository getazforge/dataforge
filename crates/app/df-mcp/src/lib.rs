//! The MCP server: the tools and their descriptions. What they may do is the core's
//! [`Assistant`]; nothing is logged, so no log can hold what a data source says.

mod tools;

use std::path::Path;
use std::sync::Arc;

use df_core::ai::Assistant;
use forge_secrets::SecretStore;
use rmcp::ServiceExt;
use tokio::io::{AsyncRead, AsyncWrite};

/// Serves one client on `transport`, a reader and a writer, until it goes away.
pub async fn serve(
    config_dir: &Path,
    keychain: Arc<dyn SecretStore>,
    transport: (
        impl AsyncRead + Send + Unpin + 'static,
        impl AsyncWrite + Send + Unpin + 'static,
    ),
) -> anyhow::Result<()> {
    let server = tools::Server::new(Assistant::new(config_dir, keychain));
    server.serve(transport).await?.waiting().await?;
    Ok(())
}
