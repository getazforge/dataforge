use super::*;

/// What `pg_dump --create` of version 18 writes for a database with commands in its data,
/// comments and functions.
const DUMP: &str = include_str!("pg_dump.sql");

/// The line refused and its command.
fn refused(script: &[u8]) -> Option<(usize, String)> {
    let mut scanner = Scanner::default();
    let mut lines = script.split(|&b| b == b'\n').enumerate();
    lines.find_map(|(at, line)| Some((at + 1, scanner.line(line).err()?)))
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
    for name in [
        "shop",
        "\"Shop\"",
        "-reuse-previous=on \"dbname='my shop'\"",
        "-reuse-previous=on \"dbname='año'\"",
    ] {
        assert_taken(&format!("\\connect {name}\n"));
    }
    for argument in [
        "",
        "shop audit evil.example 5432",
        "postgres://evil.example/shop",
        "\"host=evil.example\"",
        "-reuse-previous=on \"dbname='a' host='evil.example'\"",
        "-reuse-previous=on \"dbname='\\\\! id'\"",
        "`id`",
        "shop \\! id",
    ] {
        assert_refused(&format!("\\connect {argument}\n"), 1, "\\connect");
    }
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
        check(&path).await
    };
    assert!(checked(DUMP.as_bytes()).await.is_ok());
    let last = checked(b"select 1;\n\\! id").await;
    assert!(matches!(last, Err(CoreError::UnsafeScript { line: 2, .. })));
    let binary = checked(b"select 1;\n\0").await;
    assert!(matches!(
        binary,
        Err(CoreError::MalformedFile { line: 2, .. })
    ));
    std::fs::remove_file(&path).expect("it was written");
    assert!(check(&path).await.is_ok(), "psql says it is missing");
    assert!(check(&std::env::temp_dir()).await.is_err());
}
