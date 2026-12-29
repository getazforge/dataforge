//! The client: starts a server, calls its tools and keeps everything it was told.

use std::path::Path;
use std::process::Stdio;

use rmcp::model::CallToolRequestParams;
use rmcp::service::RunningService;
use rmcp::transport::TokioChildProcess;
use rmcp::{RoleClient, ServiceExt};
use serde_json::Value;
use tokio::io::AsyncReadExt;
use tokio::process::{ChildStderr, Command};

pub struct Client {
    service: RunningService<RoleClient, ()>,
    stderr: ChildStderr,
    heard: String,
}

impl Client {
    pub async fn start(command: Command) -> Self {
        let (transport, stderr) = TokioChildProcess::builder(command)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let service = ().serve(transport).await.unwrap();
        let mut heard = format!("{:?}", service.peer_info());
        heard.push_str(&format!("{:?}", service.list_all_tools().await.unwrap()));
        Self {
            service,
            stderr: stderr.unwrap(),
            heard,
        }
    }

    /// The real binary, on the configuration folder `config_home/dataforge`.
    #[cfg(target_os = "linux")]
    pub async fn binary(config_home: &Path) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_dataforge-mcp"));
        command.env("XDG_CONFIG_HOME", config_home);
        Self::start(command).await
    }

    /// This executable as the server, holding `password` for its data sources.
    pub async fn in_memory(config_dir: &Path, password: &str) -> Self {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .env(crate::SERVE, config_dir)
            .env(crate::server::PASSWORD, password);
        Self::start(command).await
    }

    /// The tool's answer, or the error it gave.
    pub async fn call(&mut self, tool: &'static str, arguments: Value) -> Result<Value, String> {
        let arguments = arguments.as_object().unwrap().clone();
        let called = self
            .service
            .call_tool(CallToolRequestParams::new(tool).with_arguments(arguments))
            .await;
        let result = match called {
            Ok(result) => result,
            Err(error) => {
                let error = error.to_string();
                self.heard.push_str(&error);
                return Err(error);
            }
        };
        let text = result.content.first().and_then(|content| content.as_text());
        let text = text.map(|text| text.text.clone()).unwrap_or_default();
        self.heard.push_str(&text);
        if result.is_error == Some(true) {
            Err(text)
        } else {
            Ok(serde_json::from_str(&text).unwrap())
        }
    }

    /// Stops the server and checks that nothing it said or logged holds `secret`.
    pub async fn finish(mut self, secret: &str) {
        self.service.cancel().await.unwrap();
        let mut logged = String::new();
        self.stderr.read_to_string(&mut logged).await.unwrap();
        assert!(!self.heard.contains(secret), "a password was said");
        assert!(logged.is_empty(), "the server logged: {logged}");
    }
}
