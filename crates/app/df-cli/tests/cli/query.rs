use std::io;

use df_core::connection::{Asked, Environment, SourceLabel};
use df_core::connection_form::DataSourceEditor;
use df_driver_api::Engine;
use serde_json::{Value, json};

use super::{Home, Ran};

const CREATE: &str = "create table t (id integer primary key, note text);\n\
                      insert into t values (1, 'one'), (2, null), (3, 'a,\"b\"\nc');";

impl Home {
    /// With `Shop`, a SQLite file that holds the three rows of [`CREATE`].
    pub async fn with_shop(test: &str) -> Self {
        let home = Self::new(test);
        let file = home.folder.join("shop.sqlite");
        std::fs::write(&file, []).unwrap();
        let database = format!("--database={}", file.to_str().unwrap());
        let add = ["sources", "add", "Shop", "--engine", "sqlite", &database];
        home.run(&add).await.unwrap();
        let created = home.query(&["Shop", CREATE, "--write"]).await;
        assert_eq!(created.output, "0 rows affected\n\n3 rows affected\n");
        home
    }

    /// Runs a query that asks for nothing.
    async fn query(&self, arguments: &[&str]) -> Ran {
        self.query_on(arguments, "").await
    }

    async fn query_on(&self, arguments: &[&str], input: &str) -> Ran {
        let arguments = [&["query"], arguments].concat();
        let password = |_: &Asked<'_>| panic!("asked for a password");
        let mut type_name = |_: &str| panic!("asked for a name");
        self.run_on(&arguments, input, password, &mut type_name)
            .await
    }

    pub async fn rows_of_t(&self) -> String {
        let count = self
            .query(&["Shop", "select count(*) from t", "--csv"])
            .await;
        count.output.lines().last().unwrap().to_owned()
    }

    fn label(&self, environment: Environment) {
        let label = SourceLabel {
            environment: Some(environment),
            ..SourceLabel::default()
        };
        let store = self.store();
        let mut editor = DataSourceEditor::load(&store).unwrap();
        let (id, _) = editor.sources().next().unwrap();
        editor.set_label(id, label).unwrap();
        editor.apply(&store).unwrap();
    }

    fn make_read_only(&self, name: &str) {
        let store = self.store();
        let mut saved = store.load(name).unwrap();
        saved.profile.config.read_only = true;
        store.save(&saved, None).unwrap();
    }
}

#[tokio::test]
async fn a_select_is_printed_in_each_format() {
    let home = Home::with_shop("formats").await;
    let select = "select id, note from t order by id";
    let table = home.query(&["Shop", select]).await;
    assert_eq!(table.error, None);
    assert_eq!(
        table.output,
        "id  note\n\
         --  --------\n\
         1   one\n\
         2   NULL\n\
         3   a,\"b\"\\nc\n\
         (3 rows)\n"
    );
    let csv = home.query(&["Shop", select, "--csv"]).await;
    assert_eq!(csv.output, "id,note\n1,one\n2,\n3,\"a,\"\"b\"\"\nc\"\n");
    let json = home.query(&["Shop", select, "--json"]).await;
    let rows: Value = serde_json::from_str(&json.output).unwrap();
    assert_eq!(rows[1]["note"], Value::Null);
    assert_eq!(rows[2]["note"], "a,\"b\"\nc");

    let both = home.query(&["Shop", select, "--csv", "--json"]).await;
    assert!(both.error.unwrap().contains("exclude each other"));
}

#[tokio::test]
async fn a_result_longer_than_a_page_is_printed_whole() {
    let home = Home::with_shop("pages").await;
    let numbers = "with recursive n(i) as (select 1 union all select i + 1 from n where \
                   i < 2500) select i from n";
    let table = home.query(&["Shop", numbers]).await.output;
    assert_eq!(table.lines().count(), 2500 + 3);
    assert!(table.ends_with("\n2500\n(2500 rows)\n"), "{table}");
    let csv = home.query(&["Shop", numbers, "--csv"]).await.output;
    assert_eq!(csv.lines().count(), 2501);
}

#[tokio::test]
async fn statements_come_from_a_file_or_from_standard_input() {
    let home = Home::with_shop("inputs").await;
    let script = "select 1 as a;\n-- the second\nselect 2 as b;\n";
    let file = home.folder.join("script.sql");
    std::fs::write(&file, script).unwrap();
    let file = file.to_str().unwrap();

    let printed = "a\n1\n\nb\n2\n";
    let from_file = home.query(&["Shop", "--file", file, "--csv"]).await;
    assert_eq!(from_file.output, printed);
    let from_input = home.query_on(&["Shop", "-", "--csv"], script).await;
    assert_eq!(from_input.output, printed);

    for (arguments, words) in [
        (vec!["Shop"], "give the query once"),
        (vec!["Shop", "-", "--file", file], "give the query once"),
        (vec!["Shop", "select 1", "-"], "give the query once"),
        (vec!["Shop", "--file", "missing.sql"], "cannot read"),
        (vec!["Shop", " -- nothing"], "no statement"),
        (vec!["Other", "select 1"], "no connection called `Other`"),
    ] {
        let error = home.query(&arguments).await.error.unwrap();
        assert!(error.contains(words), "{arguments:?}: {error}");
    }
}

#[tokio::test]
async fn a_write_is_refused_before_anything_runs() {
    let home = Home::with_shop("writes").await;
    let script = "select 1;\n  delete from t";
    let refused = home.query(&["Shop", script]).await;
    assert_eq!(refused.output, "");
    assert_eq!(
        refused.error.unwrap(),
        "error: line 2, column 3: refused: only statements that read are allowed \
         (--write allows others)"
    );
    assert_eq!(home.rows_of_t().await, "3");

    let written = home.query(&["Shop", script, "--write", "--json"]).await;
    assert!(
        written.output.ends_with("]\n{\"rows_affected\":3}\n"),
        "{written:?}"
    );
    assert_eq!(home.rows_of_t().await, "0");

    let insert = "insert into t values (7, 'x') returning id";
    let returned = home.query(&["Shop", insert, "--write", "--csv"]).await;
    assert_eq!(returned.output, "id\n7\n");
    let update = ["Shop", "update t set note = 'y'", "--write", "--csv"];
    let updated = home.query(&update).await;
    assert_eq!(
        (updated.output.as_str(), updated.remarks.as_str()),
        ("", "1 row affected\n")
    );

    home.make_read_only("Shop");
    let refused = home.query(&["Shop", "delete from t", "--write"]).await;
    let error = refused.error.unwrap();
    assert!(error.ends_with("(the data source is read-only)"), "{error}");
    assert_eq!(home.rows_of_t().await, "1");
}

#[tokio::test]
async fn a_transaction_is_kept_only_when_the_script_commits_it() {
    let home = Home::with_shop("transaction").await;
    let script = "begin; delete from t; commit";
    let open = home.query(&["Shop", "begin; delete from t", "--write"]);
    let error = open.await.error.unwrap();
    assert!(error.contains("rolled back"), "{error}");
    assert_eq!(home.rows_of_t().await, "3");
    let committed = home.query(&["Shop", script, "--write"]).await;
    assert_eq!(committed.error, None);
    assert_eq!(home.rows_of_t().await, "0");
}

#[tokio::test]
async fn production_asks_for_its_name_before_a_write() {
    let home = Home::with_shop("production").await;
    home.label(Environment::Production);
    // Reading asks for nothing.
    assert_eq!(home.rows_of_t().await, "3");

    let delete = ["query", "Shop", "delete from t where id = 1", "--write"];
    let answer = async |answer: io::Result<&str>| {
        let mut answer = Some(answer.map(str::to_owned));
        let mut type_name = |source: &str| {
            assert_eq!(source, "Shop");
            answer.take().unwrap()
        };
        let password = |_: &Asked<'_>| panic!("asked for a password");
        home.run_on(&delete, "", password, &mut type_name).await
    };
    let other = answer(Ok("shop\n")).await.error.unwrap();
    assert!(other.contains("not the name"), "{other}");
    let closed = answer(Err(io::Error::other("no terminal"))).await;
    let closed = closed.error.unwrap();
    assert!(closed.contains("no terminal"), "{closed}");
    assert_eq!(home.rows_of_t().await, "3");
    assert_eq!(answer(Ok("Shop\n")).await.error, None);
    assert_eq!(home.rows_of_t().await, "2");
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn the_binary_refuses_production_without_a_terminal() {
    use std::process::Stdio;

    let home = Home::with_shop("terminal").await;
    home.label(Environment::Production);
    let run = |arguments: &[&str]| {
        let mut binary = home.binary(arguments);
        binary.stdin(Stdio::null()).output().unwrap()
    };
    let refused = run(&["query", "Shop", "delete from t", "--write", "--json"]);
    assert!(!refused.status.success());
    assert!(refused.stdout.is_empty());
    let error: Value = serde_json::from_slice(&refused.stderr).unwrap();
    let message = error["error"]["message"].as_str().unwrap();
    assert!(message.contains("not a terminal"), "{message}");

    let read = run(&["query", "Shop", "select count(*) as n from t", "--csv"]);
    assert!(read.status.success());
    assert_eq!(read.stdout, b"n\n3\n");
}

/// A schema of its own, as the tests may run beside others.
#[tokio::test]
async fn queries_a_postgres() {
    let home = Home::new("query-pg");
    if home.add_server("pg", Engine::Postgres).await.is_none() {
        return;
    }
    let fresh = "drop schema if exists df_cli_query cascade; create schema df_cli_query; \
                 create table df_cli_query.t (id int, note text)";
    assert_eq!(home.query(&["pg", fresh, "--write"]).await.error, None);
    let insert = "insert into df_cli_query.t values (1, 'ñ'), (2, null) returning id";
    let refused = home.query(&["pg", insert]).await.error.unwrap();
    assert!(refused.contains("--write"), "{refused}");
    let inserted = home.query(&["pg", insert, "--write", "--csv"]).await;
    assert_eq!(inserted.output, "id\n1\n2\n");

    let select = "select * from df_cli_query.t order by id; select 1 as one";
    let rows = home.query(&["pg", select, "--json"]).await;
    assert_eq!(rows.remarks, "");
    let arrays = serde_json::Deserializer::from_str(&rows.output).into_iter();
    let arrays: Vec<Value> = arrays.map(Result::unwrap).collect();
    assert_eq!(
        arrays,
        [
            json!([{"id": 1, "note": "ñ"}, {"id": 2, "note": null}]),
            json!([{"one": 1}]),
        ]
    );

    // What the guard cannot tell from a read is stopped by the server.
    let sequence = "create sequence df_cli_query.s";
    home.query(&["pg", sequence, "--write"]).await;
    let moved = home.query(&["pg", "select nextval('df_cli_query.s')"]);
    let moved = moved.await.error.unwrap();
    assert!(moved.contains("[25006]"), "{moved}");

    let wrong = "select 1;\nselect 'ñ',\n  missing";
    let text = home.query(&["pg", wrong]).await.error.unwrap();
    assert!(
        text.starts_with("error: line 3, column 3: [42703]"),
        "{text}"
    );
    let as_json = home.query(&["pg", wrong, "--json"]).await.error.unwrap();
    let error: Value = serde_json::from_str(&as_json).unwrap();
    assert_eq!(error["error"]["code"], "42703");
    assert_eq!(error["error"]["line"], 3);
    assert_eq!(error["error"]["column"], 3);

    let notice = "do $$ begin raise notice 'hello'; end $$";
    let notice = home.query(&["pg", notice, "--write"]).await;
    assert_eq!(notice.remarks, "notice: hello\n");

    let drop = "drop schema df_cli_query cascade";
    assert_eq!(home.query(&["pg", drop, "--write"]).await.error, None);
}

/// Reading two statements, and one that writes, where reading works in its own way.
#[tokio::test]
async fn reads_a_mysql_and_a_sql_server() {
    for (name, engine, catalog) in [
        ("my", Engine::MySql, "show databases like 'shop'"),
        (
            "ms",
            Engine::SqlServer,
            "select name from sys.schemas where name = 'dbo'",
        ),
    ] {
        let home = Home::new(&format!("query-{name}"));
        if home.add_server(name, engine).await.is_none() {
            continue;
        }
        let script = format!("select 1 as one; {catalog}; select 2 as two");
        let read = home.query(&[name, &script, "--csv"]).await;
        assert_eq!(read.error, None);
        assert_eq!(read.output.matches("\n\n").count(), 2, "{read:?}");
        assert!(read.output.ends_with("\n\ntwo\n2\n"), "{read:?}");

        home.make_read_only(name);
        let again = home.query(&[name, &script, "--write", "--csv"]).await;
        assert_eq!(again.output, read.output);
        let refused = home.query(&[name, "drop table nothing", "--write"]).await;
        assert!(refused.error.unwrap().contains("read-only"));
        let wrong = home.query(&[name, "select 1;\nselect 1 frm x y"]).await;
        let wrong = wrong.error.unwrap();
        assert!(wrong.starts_with("error: line 2, column "), "{wrong}");
        println!("{wrong}");
    }
}

/// Its driver gives a result whole, and says what reads in its own way.
#[tokio::test]
async fn reads_a_mongodb() {
    let home = Home::new("query-mongo");
    if home.add_server("mongo", Engine::MongoDb).await.is_none() {
        return;
    }
    let none = "db.df_cli_none.countDocuments({})\ndb.df_cli_none.find()";
    let read = home.query(&["mongo", none, "--csv"]).await;
    assert_eq!(read.error, None);
    assert!(read.output.starts_with("count\n0\n"), "{read:?}");
    let drop = home.query(&["mongo", "db.df_cli_none.drop()"]).await;
    assert!(drop.error.unwrap().contains("--write"));
}
