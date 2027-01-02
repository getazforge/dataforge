//! The test server and the collection that each live test has for itself.

use std::env::var;
use std::time::{Duration, Instant};

use df_driver_api::{ConnectionConfig, DriverError, Engine, ExecOutcome, RowSet, Session, SslMode};
use df_driver_mongodb::{MongoSession, connect};
use mongodb::bson::{Bson, Document, doc};
use mongodb::options::{ClientOptions, Credential, ServerAddress};
use mongodb::{Client, Collection, Database};

/// The server of `DF_TEST_MONGO_PORT`; `None` skips the test.
pub fn test_server() -> Option<ConnectionConfig> {
    let Ok(port) = var("DF_TEST_MONGO_PORT") else {
        eprintln!("DF_TEST_MONGO_PORT is not set; skipping");
        return None;
    };
    Some(ConnectionConfig {
        name: "test".into(),
        engine: Engine::MongoDb,
        host: var("DF_TEST_MONGO_HOST").unwrap_or_else(|_| "127.0.0.1".into()),
        host_addr: None,
        port: port.parse().expect("DF_TEST_MONGO_PORT is a port number"),
        database: var("DF_TEST_MONGO_DB").unwrap_or_else(|_| "shop".into()),
        user: var("DF_TEST_MONGO_USER").ok(),
        read_only: false,
        ssl_mode: SslMode::Disable,
        properties: Vec::new(),
        trusted_certificate: None,
    })
}

pub fn password() -> Option<String> {
    var("DF_TEST_MONGO_PASSWORD").ok()
}

pub async fn open(config: &ConnectionConfig) -> MongoSession {
    let session = connect(config, password().as_deref()).await;
    session.expect("connects")
}

/// The crate itself, for what the statement language cannot do.
fn client(config: &ConnectionConfig) -> Client {
    let mut options = ClientOptions::default();
    options.hosts = vec![ServerAddress::Tcp {
        host: config.host.clone(),
        port: Some(config.port),
    }];
    options.direct_connection = Some(true);
    options.credential = config.user.clone().map(|user| {
        let mut credential = Credential::default();
        credential.username = Some(user);
        credential.password = password();
        credential
    });
    Client::with_options(options).expect("the options are valid")
}

/// A collection of one test, dropped when it ends, also when an assertion fails.
pub struct Fixture {
    pub session: MongoSession,
    pub config: ConnectionConfig,
    pub name: String,
    pub database: Database,
}

impl Fixture {
    pub async fn new(test: &str) -> Option<Self> {
        let config = test_server()?;
        let fixture = Self {
            session: open(&config).await,
            name: format!("df_it_{test}"),
            database: client(&config).database(&config.database),
            config,
        };
        // What a run that was killed left behind.
        drop_collections(&fixture.database, &fixture.name).await;
        kill_cursors(&fixture).await;
        Some(fixture)
    }

    pub fn collection(&self) -> Collection<Document> {
        self.database.collection(&self.name)
    }

    /// The statement `db.<collection>.<calls>`.
    pub fn sql(&self, calls: &str) -> String {
        format!("db.{}.{calls}", self.name)
    }

    pub async fn run(&mut self, calls: &str, max_rows: usize) -> Result<ExecOutcome, DriverError> {
        let sql = self.sql(calls);
        self.session.execute(&sql, max_rows).await
    }

    pub async fn rows(&mut self, calls: &str) -> RowSet {
        match self.run(calls, 1000).await {
            Ok(ExecOutcome::Rows(set)) => set,
            other => panic!("`{calls}` gave {other:?}"),
        }
    }

    pub async fn changed(&mut self, calls: &str) -> u64 {
        match self.run(calls, 1000).await {
            Ok(ExecOutcome::Command { rows_affected }) => rows_affected,
            other => panic!("`{calls}` gave {other:?}"),
        }
    }
}

/// Drops the test's collection and those named after it, such as its views.
async fn drop_collections(database: &Database, name: &str) {
    let names = database.list_collection_names().await.expect("the names");
    for found in names {
        let derived = found
            .strip_prefix(name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with("__"));
        if derived {
            let dropped = database.collection::<Document>(&found).drop().await;
            dropped.expect("the collection is dropped");
        }
    }
}

/// Kills the open cursors on the test's collection, which outlive it and their client.
async fn kill_cursors(fixture: &Fixture) {
    let listed = listed(fixture).await;
    let cursors = listed.iter().filter_map(|left| {
        let cursor = left.as_document()?.get_document("cursor").ok()?;
        cursor.get_i64("cursorId").ok()
    });
    for cursor in cursors {
        let kill = doc! {"killCursors": &fixture.name, "cursors": [cursor]};
        let killed = fixture.database.run_command(kill).await;
        killed.expect("the cursor is killed");
    }
}

impl Drop for Fixture {
    /// On its own thread and runtime: `drop` cannot await the test's.
    fn drop(&mut self) {
        let (config, name) = (self.config.clone(), self.name.clone());
        let cleanup = std::thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().expect("a runtime");
            runtime.block_on(async {
                let database = client(&config).database(&config.database);
                drop_collections(&database, &name).await;
            });
        });
        // A second panic while unwinding would abort the test run.
        if cleanup.join().is_err() && !std::thread::panicking() {
            panic!("the test's collection was not dropped");
        }
    }
}

/// The operations and open cursors of any user that the server still has on the test's
/// collection. A cursor that was given up is killed in the background, so they get a moment
/// to end.
pub async fn running(fixture: &Fixture) -> Vec<Bson> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let listed = listed(fixture).await;
        if listed.is_empty() || Instant::now() >= deadline {
            return listed;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn listed(fixture: &Fixture) -> Vec<Bson> {
    let command = doc! {
        "aggregate": 1,
        "pipeline": [
            {"$currentOp": {"allUsers": true, "idleCursors": true}},
            {"$match": {"ns": format!("{}.{}", fixture.config.database, fixture.name)}},
            {"$project": {"type": 1, "command": 1, "cursor": 1, "microsecs_running": 1}},
        ],
        "cursor": {},
    };
    let admin = fixture.database.client().database("admin");
    let reply = admin.run_command(command).await.expect("$currentOp");
    let cursor = reply.get_document("cursor").expect("a cursor");
    cursor.get_array("firstBatch").expect("a batch").clone()
}
