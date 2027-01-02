//! The test server and the cleanup that the live tests share.

use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, Session, SslMode};
use df_driver_redis::{RedisSession, connect};

/// The server of `DF_TEST_REDIS_PORT`, which asks for no login; `None` skips the test.
pub fn test_server() -> Option<ConnectionConfig> {
    let Ok(port) = std::env::var("DF_TEST_REDIS_PORT") else {
        eprintln!("DF_TEST_REDIS_PORT is not set; skipping");
        return None;
    };
    Some(ConnectionConfig {
        name: "test".into(),
        engine: Engine::Redis,
        host: std::env::var("DF_TEST_REDIS_HOST").unwrap_or_else(|_| "127.0.0.1".into()),
        host_addr: None,
        port: port.parse().expect("DF_TEST_REDIS_PORT is a port number"),
        database: String::new(),
        user: None,
        read_only: false,
        ssl_mode: SslMode::Disable,
        properties: Vec::new(),
        trusted_certificate: None,
    })
}

/// Keys of one test, all starting with its prefix and deleted when it ends, also when an
/// assertion fails.
pub struct Keys {
    pub session: RedisSession,
    prefix: String,
}

impl Keys {
    pub async fn new(test: &str) -> Option<Self> {
        let session = connect(&test_server()?, None).await.expect("connects");
        let mut keys = Self {
            session,
            prefix: format!("df_it:{test}:"),
        };
        // What a run that was killed left behind.
        keys.delete().await;
        Some(keys)
    }

    pub fn name(&self, key: &str) -> String {
        format!("{}{key}", self.prefix)
    }

    pub async fn run(&mut self, command: &str) -> Vec<Option<String>> {
        let outcome = self.session.execute(command, 1000).await;
        match outcome.unwrap_or_else(|err| panic!("`{command}` failed: {err}")) {
            ExecOutcome::Rows(set) => set.rows.into_iter().flatten().collect(),
            ExecOutcome::Command { .. } => panic!("`{command}` has no reply"),
        }
    }

    pub async fn one(&mut self, command: &str) -> Option<String> {
        self.run(command).await.remove(0)
    }

    async fn delete(&mut self) {
        let script = "for _, key in ipairs(redis.call('KEYS', ARGV[1])) do \
                      redis.call('DEL', key) end";
        let command = format!("EVAL \"{script}\" 0 {}*", self.prefix);
        self.run(&command).await;
    }
}

impl Drop for Keys {
    /// On its own thread and runtime: `drop` cannot await the test's.
    fn drop(&mut self) {
        let prefix = self.prefix.clone();
        let cleanup = std::thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().expect("a runtime");
            runtime.block_on(async {
                let config = test_server().expect("the test ran on it");
                let session = connect(&config, None).await.expect("connects");
                let mut keys = std::mem::ManuallyDrop::new(Keys { session, prefix });
                keys.delete().await;
            });
        });
        // A second panic while unwinding would abort the test run.
        if cleanup.join().is_err() && !std::thread::panicking() {
            panic!("the test's keys were not deleted");
        }
    }
}
