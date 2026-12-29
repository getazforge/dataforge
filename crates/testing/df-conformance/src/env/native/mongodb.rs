//! `mongosh`, inside the server's container: the cases are written in its language, and it
//! shares nothing with the driver under test.

use anyhow::Result;
use df_core::ConnectionProfile;

use super::TextRows;
use crate::env::{compose, sources::MONGODB_SERVICE};

#[derive(Debug)]
pub struct Shell {
    /// The server's address on the container's network, never loopback: a new container loads
    /// its seed into a temporary server that listens on loopback only, then restarts it.
    /// Reached here, the server is the final one and its seed is loaded.
    host: String,
    database: String,
    /// The options that log in. The password is the test stack's own.
    login: Vec<String>,
}

pub(super) async fn connect(profile: &ConnectionProfile, password: Option<&str>) -> Result<Shell> {
    let config = &profile.config;
    let login = match (&config.user, password) {
        (Some(user), Some(password)) => {
            let options = [
                "--username",
                user,
                "--password",
                password,
                "--authenticationDatabase",
                "admin",
            ];
            options.map(str::to_owned).to_vec()
        }
        _ => Vec::new(),
    };
    let host = compose::output(MONGODB_SERVICE, &["hostname"]).await?;
    let shell = Shell {
        host: host.trim().to_owned(),
        database: config.database.clone(),
        login,
    };
    shell.rows("db.runCommand({ping: 1})").await?;
    Ok(shell)
}

impl Shell {
    /// One row with the value of `expression`, as relaxed extended JSON.
    pub(super) async fn rows(&self, expression: &str) -> Result<TextRows> {
        let script = format!("print(EJSON.stringify({expression}, {{relaxed: true}}))");
        let mut command = vec!["mongosh", "--quiet", "--host", &self.host];
        command.extend(self.login.iter().map(String::as_str));
        command.extend([self.database.as_str(), "--eval", &script]);
        let printed = compose::output(MONGODB_SERVICE, &command).await?;
        Ok(vec![vec![Some(printed.trim().to_owned())]])
    }
}
