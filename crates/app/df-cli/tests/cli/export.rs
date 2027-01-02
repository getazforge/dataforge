use std::path::PathBuf;

use df_core::connection::Asked;
use df_driver_api::Engine;
use serde_json::{Value, json};

use super::Home;

impl Home {
    fn target(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    /// Exports from `source` to the file `name` and returns the answer.
    async fn export(&self, source: &str, name: &str, more: &[&str]) -> Result<String, String> {
        let to = self.target(name);
        let arguments = ["export", source, "--to", to.to_str().unwrap()];
        self.run(&[&arguments, more].concat()).await
    }

    fn exported(&self, name: &str) -> String {
        std::fs::read_to_string(self.target(name)).unwrap()
    }

    /// Files that were to replace another and are still there.
    fn leftovers(&self) -> usize {
        let files = std::fs::read_dir(&self.folder).unwrap();
        let names = files.map(|file| file.unwrap().path());
        names
            .filter(|path| path.extension().is_some_and(|end| end == "tmp"))
            .count()
    }
}

#[tokio::test]
async fn a_table_and_a_query_are_written_in_each_format() {
    let home = Home::with_shop("export-formats").await;
    let select = "select id, note from t order by id";
    let csv = "id,note\n1,one\n2,\n3,\"a,\"\"b\"\"\nc\"\n";
    for rows in [["--table", "main.t"], ["--query", select]] {
        let export = async |name: &str| {
            let _ = std::fs::remove_file(home.target(name));
            let answer = home.export("Shop", name, &rows).await.unwrap();
            let path = home.target(name);
            assert_eq!(answer, format!("Exported 3 rows to {}", path.display()));
        };
        export("out.csv").await;
        assert_eq!(home.exported("out.csv"), csv);
        export("out.json").await;
        let json: Value = serde_json::from_str(&home.exported("out.json")).unwrap();
        assert_eq!(json.as_array().unwrap().len(), 3);
        assert_eq!(json[1]["note"], Value::Null);
        export("out.md").await;
        assert!(home.exported("out.md").starts_with("| id | note |\n"));
        export("out.SQL").await;
        let inserts = home.exported("out.SQL");
        assert_eq!(inserts.to_lowercase().matches("insert into").count(), 3);
        // A query's rows come from no known table.
        assert_eq!(inserts.contains("main.t"), rows[0] == "--table");
        export("out.xlsx").await;
        let workbook = std::fs::read(home.target("out.xlsx")).unwrap();
        // A whole ZIP archive: it starts with a file and ends with the directory.
        assert!(workbook.starts_with(b"PK\x03\x04"));
        assert!(workbook.windows(4).any(|bytes| bytes == b"PK\x05\x06"));
    }

    let script = home.target("script.sql");
    std::fs::write(&script, format!("-- by id\n{select};\n")).unwrap();
    let file = ["--file", script.to_str().unwrap(), "--format=csv", "--json"];
    let answer = home.export("Shop", "rows.txt", &file).await.unwrap();
    let answer: Value = serde_json::from_str(&answer).unwrap();
    let path = home.target("rows.txt");
    assert_eq!(answer, json!({"rows": 3, "path": path.to_str().unwrap()}));
    assert_eq!(home.exported("rows.txt"), csv);
}

#[tokio::test]
async fn a_result_longer_than_a_page_is_exported_whole() {
    let home = Home::with_shop("export-pages").await;
    let numbers = "with recursive n(i) as (select 1 union all select i + 1 from n where \
                   i < 2500) select i from n";
    let rows = ["--query", numbers];
    home.export("Shop", "n.csv", &rows).await.unwrap();
    assert_eq!(home.exported("n.csv").lines().count(), 2501);
}

#[tokio::test]
async fn an_export_never_writes_to_the_data_source() {
    let home = Home::with_shop("export-writes").await;
    for sql in [
        "delete from t",
        "insert into t values (9, 'x') returning id",
    ] {
        let refused = home.export("Shop", "out.csv", &["--query", sql]).await;
        let error = refused.unwrap_err();
        assert!(error.contains("(an export never writes)"), "{error}");
    }
    let delete = ["--query", "delete from t", "--write"];
    let error = home.export("Shop", "out.csv", &delete).await.unwrap_err();
    assert!(error.contains("does not take --write"), "{error}");
    assert!(!home.target("out.csv").exists());
    assert_eq!(home.rows_of_t().await, "3");
}

#[tokio::test]
async fn an_existing_file_is_replaced_only_when_asked_and_by_a_whole_export() {
    let home = Home::with_shop("export-existing").await;
    std::fs::write(home.target("out.csv"), "old").unwrap();
    let table = ["--table", "main.t"];
    let error = home.export("Shop", "out.csv", &table).await.unwrap_err();
    assert!(error.contains("already exists (--overwrite"), "{error}");
    assert_eq!(home.exported("out.csv"), "old");

    // Each fails once its rows are being read, or before.
    let late = "with recursive n(i) as (select 1 union all select i + 1 from n where i < 2500) \
                select case when i < 2500 then i else abs(-9223372036854775807 - 1) end from n";
    for rows in [
        ["--query", late],
        ["--query", "select missing"],
        ["--table", "main.missing"],
    ] {
        let rows = [&rows[..], &["--overwrite"]].concat();
        home.export("Shop", "out.csv", &rows).await.unwrap_err();
        assert_eq!(home.exported("out.csv"), "old", "{rows:?}");
        assert_eq!(home.leftovers(), 0, "{rows:?}");
    }

    let table = [&table[..], &["--overwrite"]].concat();
    home.export("Shop", "out.csv", &table).await.unwrap();
    assert!(home.exported("out.csv").starts_with("id,note\n"));
    assert_eq!(home.leftovers(), 0);
}

#[tokio::test]
async fn what_cannot_be_exported_is_refused() {
    let home = Home::with_shop("export-refused").await;
    std::fs::create_dir(home.target("folder.csv")).unwrap();
    let table = "--table=main.t";
    for (name, more, words) in [
        ("out.csv", vec![], "give one of"),
        ("out.csv", vec![table, "--query", "select 1"], "give one of"),
        ("out.csv", vec!["--table", "t"], "needs the schema"),
        (
            "out.csv",
            vec!["--query", "select 1; select 2"],
            "exactly one",
        ),
        ("out.csv", vec![table, "--format", "pdf"], "unknown format"),
        ("out.txt", vec![table], "give --format"),
        ("out", vec![table], "give --format"),
        ("folder.csv", vec![table, "--overwrite"], "is not a file"),
        ("none/out.csv", vec![table], "could not write"),
    ] {
        let error = home.export("Shop", name, &more).await.unwrap_err();
        assert!(error.contains(words), "{name} {more:?}: {error}");
    }
    let no_target = home.run(&["export", "Shop", table]).await.unwrap_err();
    assert!(no_target.contains("--to is missing"), "{no_target}");
}

/// Ctrl-C while a statement that gives no row is running.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn an_interrupted_export_leaves_the_target_as_it_was() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let home = Home::with_shop("export-interrupted").await;
    std::fs::write(home.target("out.csv"), "old").unwrap();
    let endless = "with recursive n(i) as (select 1 union all select i + 1 from n where \
                   i < 1000000000) select count(*) from n";
    let to = home.target("out.csv");
    let to = to.to_str().unwrap();
    let arguments = ["export", "Shop", "--query", endless, "--to", to];
    let mut export = home
        .binary(&[&arguments[..], &["--overwrite"]].concat())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let within = Instant::now() + Duration::from_secs(30);
    // The new file is there once the export runs.
    while home.leftovers() == 0 && Instant::now() < within {
        std::thread::sleep(Duration::from_millis(10));
    }
    let interrupt = Command::new("kill")
        .args(["-INT", &export.id().to_string()])
        .status();
    assert!(interrupt.unwrap().success());
    while export.try_wait().unwrap().is_none() && Instant::now() < within {
        std::thread::sleep(Duration::from_millis(10));
    }
    // Does nothing to a process that has ended.
    export.kill().unwrap();
    let ended = export.wait_with_output().unwrap();
    assert_eq!(ended.status.code(), Some(1));
    let error = String::from_utf8(ended.stderr).unwrap();
    assert_eq!(error, "error: interrupted: nothing was exported\n");
    assert_eq!(home.exported("out.csv"), "old");
    assert_eq!(home.leftovers(), 0);
}

/// A schema of its own, as the tests may run beside others.
#[tokio::test]
async fn exports_from_a_postgres() {
    let home = Home::new("export-pg");
    if home.add_server("pg", Engine::Postgres).await.is_none() {
        return;
    }
    let fresh = "drop schema if exists df_cli_export cascade; create schema df_cli_export; \
                 create table df_cli_export.t (id int primary key, note text); \
                 insert into df_cli_export.t select i, 'ñ' from generate_series(1, 2500) i; \
                 create sequence df_cli_export.s";
    let created = home.run(&["query", "pg", fresh, "--write"]).await;
    created.unwrap();

    let table = ["--table", "df_cli_export.t"];
    let answer = home.export("pg", "t.csv", &table).await.unwrap();
    assert!(answer.starts_with("Exported 2500 rows to "), "{answer}");
    let csv = home.exported("t.csv");
    assert!(csv.starts_with("id,note\n1,ñ\n2,ñ\n"));
    assert!(csv.ends_with("\n2500,ñ\n"));
    let select = ["--query", "select * from df_cli_export.t order by id"];
    home.export("pg", "q.csv", &select).await.unwrap();
    assert_eq!(home.exported("q.csv"), csv);

    // What the guard cannot tell from a read is stopped by the server.
    let to = format!("--to={}", home.target("s.csv").display());
    let sql = "select nextval('df_cli_export.s')";
    let moved = ["export", "pg", "--query", sql, &to, "--json"];
    let password = |_: &Asked<'_>| panic!("asked for a password");
    let mut type_name = |_: &str| panic!("asked for a name");
    let ran = home.run_on(&moved, "", password, &mut type_name).await;
    let error: Value = serde_json::from_str(&ran.error.unwrap()).unwrap();
    assert_eq!(error["error"]["code"], "25006");
    assert!(!home.target("s.csv").exists());
    assert_eq!(home.leftovers(), 0);

    let drop = "drop schema df_cli_export cascade";
    home.run(&["query", "pg", drop, "--write"]).await.unwrap();
}

/// A table through the grid and the same rows through a query, where reading works in its
/// own way.
#[tokio::test]
async fn exports_from_a_mysql_and_a_sql_server() {
    for (name, engine, table) in [
        ("my", Engine::MySql, "shop.customers"),
        ("ms", Engine::SqlServer, "sales.customers"),
    ] {
        let home = Home::new(&format!("export-{name}"));
        if home.add_server(name, engine).await.is_none() {
            continue;
        }
        home.export(name, "t.csv", &["--table", table])
            .await
            .unwrap();
        let select = format!("select * from {table} order by id");
        home.export(name, "q.csv", &["--query", &select])
            .await
            .unwrap();
        assert!(home.exported("t.csv").lines().count() > 1);
        assert_eq!(home.exported("t.csv"), home.exported("q.csv"));
    }
}

/// Its driver gives a result whole.
#[tokio::test]
async fn exports_a_query_of_a_mongodb() {
    let home = Home::new("export-mongo");
    if home.add_server("mongo", Engine::MongoDb).await.is_none() {
        return;
    }
    let count = ["--query", "db.df_cli_none.countDocuments({})"];
    home.export("mongo", "n.csv", &count).await.unwrap();
    assert_eq!(home.exported("n.csv"), "count\n0\n");
    let inserts = home.export("mongo", "n.sql", &count).await.unwrap_err();
    assert!(inserts.contains("no SQL inserts"), "{inserts}");
}
