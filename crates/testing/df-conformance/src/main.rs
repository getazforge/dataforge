//! Runs the conformance cases of `tests/conformance/cases` against DataForge's core.
//!
//! ```text
//! cargo run -p df-conformance -- [--case PATTERN[,PATTERN...]] [--no-containers]
//! ```
//!
//! A pattern matches a case id or parity row; `*` matches any text. Cases whose
//! operation, parameters or engine are not implemented yet are reported PENDING, never
//! PASS. The exit code is non-zero only when a case FAILS.

mod case;
mod check;
mod env;
mod ops;
mod runner;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};

use case::Case;
use runner::Verdict;

#[derive(Debug, Default)]
struct Args {
    patterns: Vec<String>,
    manage_containers: bool,
}

#[tokio::main]
async fn main() -> Result<ExitCode> {
    let args = parse_args()?;
    let root = repo_root();
    let cases_dir = root.join("tests/conformance/cases");
    if !cases_dir.is_dir() {
        println!(
            "No conformance cases at {}; nothing to run.",
            cases_dir.display()
        );
        return Ok(ExitCode::SUCCESS);
    }
    let cases: Vec<Case> = case::load_all(&cases_dir)?
        .into_iter()
        .filter(|c| args.selects(c))
        .collect();
    if cases.is_empty() {
        bail!("no case matches {:?}", args.patterns);
    }
    let servers = env::Servers {
        mysql: cases.iter().any(runner::needs_mysql),
        mariadb: cases.iter().any(runner::needs_mariadb),
        mssql: !env::mssql_skipped() && cases.iter().any(runner::needs_mssql),
        redis: cases.iter().any(runner::needs_redis),
        mongodb: cases.iter().any(runner::needs_mongodb),
    };
    let env = env::Env::start(&root, args.manage_containers, servers).await?;

    let mut totals = [0usize; 3];
    for case in &cases {
        let verdict = runner::run_case(&env, case).await;
        print_verdict(case, &verdict);
        totals[match verdict {
            Verdict::Pass { .. } => 0,
            Verdict::Fail { .. } => 1,
            Verdict::Pending { .. } => 2,
        }] += 1;
    }
    let [passed, failed, pending] = totals;
    println!(
        "\n{passed} passed, {failed} failed, {pending} pending ({} cases)",
        cases.len()
    );
    Ok(if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn print_verdict(case: &Case, verdict: &Verdict) {
    let kind = match case.kind {
        case::Kind::Parity => "parity",
        case::Kind::Improvement => "improvement",
    };
    let (label, lines) = match verdict {
        Verdict::Pass { notes } => ("PASS   ", notes.clone()),
        Verdict::Fail { reasons } => ("FAIL   ", reasons.clone()),
        Verdict::Pending { reason } => ("PENDING", vec![reason.clone()]),
    };
    println!(
        "{label} {}  [{}, {kind}] {}",
        case.id, case.parity_row, case.title
    );
    for line in lines {
        println!("          {line}");
    }
}

impl Args {
    fn selects(&self, case: &Case) -> bool {
        self.patterns.is_empty()
            || self
                .patterns
                .iter()
                .any(|p| matches_pattern(p, &case.id) || matches_pattern(p, &case.parity_row))
    }
}

fn parse_args() -> Result<Args> {
    let mut args = Args {
        manage_containers: true,
        ..Args::default()
    };
    let mut raw = std::env::args().skip(1);
    while let Some(arg) = raw.next() {
        match arg.as_str() {
            "--case" => {
                let value = raw.next().context("--case needs a pattern")?;
                args.patterns.extend(value.split(',').map(str::to_owned));
            }
            "--no-containers" => args.manage_containers = false,
            other => bail!("unknown argument `{other}`"),
        }
    }
    Ok(args)
}

/// `*` matches any text, including none; everything else matches itself.
fn matches_pattern(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

#[cfg(test)]
mod tests {
    use super::matches_pattern;

    #[test]
    fn wildcard_patterns() {
        assert!(matches_pattern(
            "GRD-001*",
            "GRD-001-open-table-first-page-postgres"
        ));
        assert!(matches_pattern("*postgres", "EDT-002-stop-postgres"));
        assert!(matches_pattern(
            "EXP-*-postgres",
            "EXP-008-lazy-details-no-levels-postgres"
        ));
        assert!(matches_pattern("DG-GRD-001", "DG-GRD-001"));
        assert!(!matches_pattern("GRD-001", "GRD-001-open"));
        assert!(!matches_pattern("EXP-*-mysql", "EXP-008-x-postgres"));
    }
}
