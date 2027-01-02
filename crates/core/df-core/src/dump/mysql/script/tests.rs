use super::*;

/// As `mysqldump --databases a b` writes, with a routine made under another `sql_mode`.
const DUMP: &str = r"-- MySQL dump 10.13  Distrib 8.4.13
/*M!999999\- enable the sandbox mode */ 

/*!40101 SET @OLD_CHARACTER_SET_CLIENT=@@CHARACTER_SET_CLIENT */;
/*!40101 SET @OLD_SQL_MODE=@@SQL_MODE, SQL_MODE='NO_AUTO_VALUE_ON_ZERO' */;

--
-- Current Database: `a`
--

CREATE DATABASE /*!32312 IF NOT EXISTS*/ `a` /*!40100 DEFAULT CHARACTER SET utf8mb4 */;

USE `a`;
INSERT INTO `t` VALUES (1,'it\'s;\nuse x;'),(2,'back\\'),(3,'
use x;
');
/*!50003 SET @saved_sql_mode       = @@sql_mode */ ;
/*!50003 SET sql_mode              = 'ANSI_QUOTES,NO_BACKSLASH_ESCAPES' */ ;
DELIMITER ;;
/*!50003 CREATE*/ /*!50020 DEFINER=`u`@`%`*/ /*!50003 PROCEDURE `p`()
BEGIN
  -- it's not use x;
  SELECT 'C:\';
END */;;
DELIMITER ;
/*!50003 SET sql_mode              = @saved_sql_mode */ ;

--
-- Current Database: `b`
--

CREATE DATABASE /*!32312 IF NOT EXISTS*/ `b`;

USE `b`;
INSERT INTO `t` VALUES ('\';use x;');
";

fn scanned(script: &str) -> Result<Found, (u64, String)> {
    let told = |err| match err {
        CoreError::MalformedFile { line, reason } => (line, reason),
        other => panic!("{other}"),
    };
    let mut scanner = Scanner::default();
    let mut number = 0;
    for line in script.split('\n') {
        number += 1;
        scanner.take_line(number, line.as_bytes()).map_err(told)?;
    }
    scanner.end(number).map_err(told)
}

/// The databases switched to, and whether a statement runs before the first switch.
fn switched(script: &str) -> (Vec<String>, bool) {
    let found = scanned(script).expect("it is read");
    (found.databases, found.runs_first)
}

#[test]
fn a_dump_of_two_databases_names_both() {
    for dump in [DUMP.to_owned(), DUMP.replace('\n', "\r\n")] {
        let (databases, runs_first) = switched(&dump);
        assert_eq!(databases, ["a", "b"]);
        assert!(runs_first, "`create database` runs before the first `use`");
    }
}

#[test]
fn use_is_read_as_the_server_reads_it() {
    for script in [
        "use shop;",
        "use shop",
        "  USE`shop`;",
        "use \"shop\";",
        "\\u shop",
        "use/**/shop ;",
        "use -- a\n# b\n/* c */ shop;",
        "use\nshop\n;",
        "/*!40101 use shop */;",
        "/*M!100100 USE shop */;",
        "\u{feff}use shop;",
        "delimiter //\nuse shop//",
        "delimiter $$\nuse shop$$",
        "delimiter ;;\nselect 1; use shop;;",
        "delimiter '//'\nuse shop//",
        "/* a */ delimiter //\nuse shop//",
    ] {
        assert_eq!(switched(script).0, ["shop"], "{script}");
    }
    assert_eq!(switched("use `my ``shop-1`;").0, ["my `shop-1"]);
    assert_eq!(switched("use a; use b; use a;").0, ["b", "a"]);
}

#[test]
fn use_anywhere_else_is_not_counted() {
    for script in [
        "select 'use x;';",
        "select \"a\\\"; use x;\";",
        "select `use x;`, `a\\`;",
        "select 'a''; use x; ''';",
        "-- use x;",
        "# use x;",
        "/* use x; */",
        "/*+ use x */ select 1;",
        "/*!999999 use x */;",
        "select * from t use index (i);",
        "select 1\nuse x;",
        "use 'x';",
        "delimiter ;;\nselect $$; use x; $$;;",
        "select 1\ndelimiter //\n;",
        "select '\ndelimiter //\n';",
    ] {
        assert_eq!(switched(script).0, [""; 0], "{script}");
    }
}

#[test]
fn only_statements_before_the_first_use_run_first() {
    for script in [
        "use a; insert into t values (1);",
        "set names utf8mb4; use a;",
        "-- c\n/*!40101 SET @x=1 */;\n;\nuse a;",
    ] {
        assert!(!switched(script).1, "{script}");
    }
    for script in [
        "insert into t values (1); use a;",
        "delimiter //\nselect 1//\nuse a//",
        "`t`; use a;",
        "(select 1); use a;",
    ] {
        assert!(switched(script).1, "{script}");
    }
}

#[test]
fn a_script_that_cannot_be_followed_is_refused() {
    let ends = "the script ends in a quote or a comment";
    for (script, line, reason) in [
        ("use a;\nselect 'b;\n", 3, ends),
        ("select `b", 1, ends),
        ("/* b", 1, ends),
        ("use `b", 1, "a database name without its end"),
        (
            "select 1; delimiter //",
            1,
            "`delimiter` does not start its line",
        ),
    ] {
        assert_eq!(scanned(script), Err((line, reason.into())), "{script}");
    }
    let mut scanner = Scanner::default();
    assert!(scanner.take_line(1, b"use \xff;").is_err());
}
