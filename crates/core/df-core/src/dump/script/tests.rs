use super::*;

/// What `pg_dump --create` of version 18 writes for a database with commands in its data,
/// comments and functions.
const DUMP: &str = include_str!("pg_dump.sql");
const DUMPED: &str = "df_restore_window";

/// The line refused and its command.
fn refused(script: &[u8]) -> Option<(usize, String)> {
    let mut scanner = Scanner::default();
    let mut lines = script.split(|&b| b == b'\n').enumerate();
    lines.find_map(|(at, line)| Some((at + 1, scanner.line(line).err()?)))
}

/// The databases a script that is taken connects to.
fn connected(script: &str) -> Vec<String> {
    let mut scanner = Scanner::default();
    for line in script.as_bytes().split(|&b| b == b'\n') {
        scanner.line(line).expect("it is taken");
    }
    scanner.databases
}

fn assert_refused(script: &str, line: usize, command: &str) {
    assert_eq!(
        refused(script.as_bytes()),
        Some((line, command.into())),
        "{script}"
    );
}

fn assert_taken(script: &str) {
    assert_eq!(refused(script.as_bytes()), None, "{script}");
}

#[test]
fn what_pg_dump_writes_is_taken() {
    // On Windows git may check the file out with carriage returns.
    let dump = DUMP.replace("\r\n", "\n");
    assert_taken(&dump);
    assert_taken(&dump.replace('\n', "\r\n"));
    // As the versions before `\restrict` wrote it, without what only looks like a command.
    let older: Vec<&str> = dump
        .lines()
        .filter(|line| !line.contains("restrict "))
        .collect();
    let older = older
        .join("\n")
        .replace(r"it''s \! echo", "it''s")
        .replace(r"second \i", "second")
        .replace(r"\w \d", r"\w\d");
    assert_taken(&older);
}

#[test]
fn every_other_command_is_refused_with_its_line() {
    for command in DANGEROUS.iter().filter(|name| **name != "unrestrict") {
        let script = format!("select 1;\n\n\\{command} x y\n");
        assert_refused(&script, 3, &format!("\\{command}"));
    }
    for (line, command) in [
        ("\\! touch x", "\\!"),
        ("\\copy t from program 'id'", "\\copy"),
        ("select 1 \\g |id", "\\g"),
        ("select 'id' \\gexec", "\\gexec"),
        ("\\o |id", "\\o"),
        ("\\echo `id`", "\\echo"),
        ("\\d", "\\d"),
        ("select 1 \\; select 2;", "\\;"),
        ("select 1 \\connect shop", "\\connect"),
        ("  \\! id", "\\!"),
        ("-- a comment ends here\r\\! id", "\\!"),
        ("/* one /* two */ */ \\! id", "\\!"),
        ("select 'a''b', \"c\"\"d\", $x$ $y$ $x$ \\! id", "\\!"),
        ("select e'a\\'' \\! id", "\\!"),
        ("select a$b$ \\! id $b$", "\\!"),
        ("\\restrict", "\\restrict"),
        ("\\restrict a b", "\\restrict"),
        ("\\encoding SJIS", "\\encoding"),
    ] {
        assert_refused(&format!("begin;\n{line}\n"), 2, command);
    }
}

#[test]
fn connect_only_names_a_database() {
    for (argument, name) in [
        ("shop", "shop"),
        ("Shop", "Shop"),
        ("\"Shop\"", "Shop"),
        ("-reuse-previous=on \"dbname='my shop'\"", "my shop"),
        ("-reuse-previous=on \"dbname='año'\"", "año"),
    ] {
        assert_eq!(connected(&format!("\\connect {argument}\n")), [name]);
        assert_eq!(connected(&format!("\\connect {argument}\r\n")), [name]);
    }
    for argument in [
        "",
        "shop audit evil.example 5432",
        "postgres://evil.example/shop",
        "\"host=evil.example\"",
        "-reuse-previous=on \"dbname='a' host='evil.example'\"",
        "-reuse-previous=on \"dbname='\\\\! id'\"",
        "-reuse-previous=on \"dbname=''\"",
        "`id`",
        "shop \\! id",
    ] {
        assert_refused(&format!("\\connect {argument}\n"), 1, "\\connect");
    }
}

#[test]
fn each_database_connected_to_is_told_once_and_the_last_one_last() {
    assert!(connected("select 1;").is_empty());
    let script = "\\connect a\nselect 1;\n\\connect \"B\"\n\\connect c\n\\connect a\n";
    assert_eq!(connected(script), ["B", "c", "a"]);
    let quoted = "select '\n\\connect a\n';\ncopy t from stdin;\n\\connect b\n\\.\n\\connect c";
    assert_eq!(connected(quoted), ["c"]);
}

/// Where a script that is taken runs, started on `shop`.
fn run_in(script: &str) -> Vec<String> {
    let mut scanner = Scanner::default();
    for line in script.as_bytes().split(|&b| b == b'\n') {
        scanner.line(line).expect("it is taken");
    }
    let script = Script {
        databases: scanner.databases,
        runs_first: scanner.runs_first,
        stamp: None,
    };
    script
        .databases("shop")
        .into_iter()
        .map(Into::into)
        .collect()
}

#[test]
fn the_chosen_database_is_named_when_something_runs_in_it() {
    for first in [
        "select 1;",
        "drop database a;",
        "set a = 1; drop table t;",
        "(select 1);",
        "select pg_catalog.set_config('search_path', '', false), now();",
        "copy t from stdin;\n1\n\\.",
    ] {
        let script = format!("{first}\n\\connect a\n");
        assert_eq!(run_in(&script), ["shop", "a"], "{script}");
    }
    let header = "--\n/* x\n */ ;\n\n\\restrict k\nSET a = 'b';\nset c = d;\r\n\
                  SELECT pg_catalog.set_config('search_path', '', false);\r\n\\unrestrict k\n";
    assert_eq!(run_in(&format!("{header}\\connect a\nselect 1;")), ["a"]);
    assert_eq!(run_in("select 1;"), ["shop"]);
    assert_eq!(run_in(""), ["shop"]);
    // Named once, and still the last one when the script ends there.
    assert_eq!(run_in("select 1;\n\\connect shop"), ["shop"]);
    assert_eq!(
        run_in("select 1;\n\\connect a\n\\connect shop"),
        ["a", "shop"]
    );
}

#[test]
fn a_command_that_is_data_is_taken() {
    for script in [
        "copy t (a, b) from stdin;\n\\! id\n\\i x\n\\.\nselect 1;",
        "COPY s.\"from\" FROM STDIN WITH (FORMAT csv);\n\\! 'id\n\\.\r\nselect 1;",
        "copy a from stdin; copy b from stdout;\n\\! 1\n\\.\n\\! 2\n\\.\n",
        "select 'one\n\\! id\ntwo';",
        "select $body$\n\\! id\n$body$;",
        "select \"\\! id\", E'\\\\! id', x'\\! id';",
        "/*\n\\! id\n*/ -- \\! id",
    ] {
        assert_taken(script);
    }
}

#[test]
fn only_a_copy_that_reads_the_script_has_data() {
    for statement in [
        "copy t to stdout;",
        "copy t from '/x' where a is distinct from stdin;",
        "copy (select a from stdin) to stdout;",
        "copy t from \"stdin\";",
        "select copy from stdin;",
        "copy t (a from stdin;",
        "copy t from stdin",
        "-- copy t from stdin;",
        "copy t from stdin;\n\\.",
    ] {
        let script = format!("{statement}\n\\! id\n");
        let line = script.lines().count();
        assert_refused(&script, line, "\\!");
    }
}

/// Each of these runs the command, or did, in a server or a version of `psql` that reads the
/// quotes otherwise.
#[test]
fn a_command_quoted_only_for_some_readings_is_refused() {
    for script in [
        "set standard_conforming_strings = off;\nselect 'a\\' , ' \\! id",
        "set client_encoding = 'GBK';\nselect '\u{65e5}' , ' \\! id",
        "create function f() returns int begin atomic select 1; copy t from stdin;\n\\! id",
        "create database \"'\";\nselect :DBNAME, ' \\! id'",
        "select 1;\nselect $1a$ ' $a$ \\! id '",
        "select 1;\nselect 1a$b$ ' $b$ \\! id '",
        "select 1;\nselect 1e'\\' , ' \\! id '",
        "select '\\';\nselect ' \\x\\\\\\! id'",
    ] {
        assert_refused(script, 2, "\\!");
    }
    assert_refused("select 'a\\';\nselect '\\reset `id`'", 2, "\\reset");
    // Harmless for each reading: `psql` stops at the first command, which is none.
    assert_taken("select 'a\\', '\\N `id`', '\\\\! id';");
}

#[test]
fn psql_itself_stops_a_hidden_command_in_a_restricted_script() {
    assert_taken("\\restrict k\nselect 'a\\' , ' \\! id';\n\\unrestrict k\n");
    assert_refused(
        "\\restrict k\nselect 'a\\' , ' \\unrestrict k';",
        2,
        "\\unrestrict",
    );
    assert_refused("\\restrict k\n\\! id", 2, "\\!");
    let after = "\\restrict k\nselect 'a\\';\n\\unrestrict k\nselect ' \\! id';";
    assert_refused(after, 4, "\\!");
    // Whether it is restricted is as doubtful as the rest.
    assert_refused("select 'a\\';\n\\restrict k\nselect ' \\! id';", 3, "\\!");
}

#[tokio::test]
async fn a_file_is_read_to_its_end() {
    let path = std::env::temp_dir().join(format!("df-script-{}.sql", std::process::id()));
    let checked = async |script: &[u8]| {
        std::fs::write(&path, script).expect("a writable folder");
        read(&path).await
    };
    let script = checked(DUMP.as_bytes()).await.expect("it is safe");
    // A "Create database" dump runs `create database` where `psql` is started.
    assert_eq!(script.databases("shop"), ["shop", DUMPED]);
    let last = checked(b"select 1;\n\\! id").await;
    assert!(matches!(last, Err(CoreError::UnsafeScript { line: 2, .. })));
    let binary = checked(b"select 1;\n\0").await;
    assert!(matches!(
        binary,
        Err(CoreError::MalformedFile { line: 2, .. })
    ));
    std::fs::remove_file(&path).expect("it was written");
    assert!(read(&path).await.is_ok(), "psql says it is missing");
    assert!(read(&std::env::temp_dir()).await.is_err());
}
