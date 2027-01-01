# DataForge engineering rules

These rules apply to every change, by people and by agents.

## 1. Simplicity first

- Write the simplest code that makes the conformance case pass. Do not add speculative abstractions: no trait with one implementation "for later", no generic parameter or feature flag without a real consumer.
- Prefer plain functions and data over frameworks. Add a layer only when a second caller needs it.
- Between two solutions that work, take the one with less code and fewer parts. Fix the cause instead of adding a special case on top.

## 2. Reuse before writing

- Search the workspace before adding a helper. Shared logic lives in one place:
  - identifier quoting, literals and statement splitting: `df-sql`
  - value conversion and result buffers: `df-data`
  - driver contracts and errors: `df-driver-api`
  - test fixtures and native helper clients: `df-conformance/src/env`
- Never duplicate a catalog query or a SQL builder. Extend the existing one.
- When a second copy of some logic appears, move it to the crate it belongs to in the same change.

## 3. Clean code

- Short functions with one purpose. Names say what the code does.
- Libraries return typed errors (`thiserror`). `anyhow` is allowed only at the edges: binaries and the test harness.
- No `unwrap`/`expect` outside tests unless an invariant makes failure impossible, and then the comment says which invariant.
- No dead code and no commented-out code. Comments explain *why*, not *what*.
- `cargo fmt` and `cargo clippy --all-targets -- -D warnings` must be clean.

## 4. Light and fast

- Justify a new dependency in the pull request. Try the standard library or a crate already in the workspace first, and enable only the features in use.
- Review a library before adding it, always: it must be safe, have no telemetry and nothing odd
  (what opens connections, starts programs, runs at build time or carries binaries). The pull
  request says what was read.
- Read large data by pages or as a stream, never whole into memory.
- Nothing blocks the UI thread, and nothing polls while the app is idle.
- Optimise with a measurement before and after, not by guessing.

## 5. Folder segmentation

- Crates are grouped by layer under `crates/<layer>/<crate>`: `app`, `core`, `drivers`, `sql`, `data`, `shared` (future `forge-kit`), `testing`.
- Inside a crate, one module per feature, in its own folder when it has more than one file (`session/`, `query/`, `introspection/`, ...). The module root exposes only its public API.
- Keep files under about 400 lines; split by responsibility when they grow.

## 6. Dependencies point downwards

- `app → core → {sql, data, drivers, shared}`. `core` and below never depend on the UI toolkit.
- `forge-*` crates never depend on `df-*` crates (checked in CI).

## 7. Definition of done

- A parity row or feature is done only when its conformance cases pass (`cargo run --release -p df-conformance`; the time limits are for the release build). Report which cases pass, fail and are pending, with the output.
- `kind: improvement` cases describe DataForge's target, not DataGrip's behaviour. Respect their `expect.limits`.
- Unimplemented operations are reported as pending, never as passed.
- A change to a saved format keeps opening the files of the published versions; `saved_formats` in `df-core`'s integration tests proves it.

## 8. Safety and identity

- Tests use only the `dfaudit-*` containers and synthetic data.
- No DataGrip icons, brand text or code. DataForge has its own visual identity.
- Build output goes to disk, never to `/tmp`: `CARGO_TARGET_DIR=~/.cache/dataforge-target`.
- Build output stays small:
  - One build folder per working copy. Do not make another one for a single check.
  - A build folder is capped at 6 GB. Past that, delete its `debug`, then its `release` if that is not enough.
  - Automated builds set `CARGO_INCREMENTAL=0`.
  - A new test goes into an existing test binary: every file directly under `tests/` links one more whole binary.

## graphify

This project has a knowledge graph at graphify-out/ with god nodes, community structure, and cross-file relationships.

The CLI is installed in the repo's virtualenv: run it as `.venv/bin/graphify` (set up with `uv venv .venv && uv pip install --python .venv/bin/python graphifyy`).

Rules:
- When graphify-out/graph.json exists, use the graph before your first grep, search or source-file read for a codebase question, and put this rule in every subagent prompt that explores code. For a precise structural lookup, run a terse `file:line` command — `graphify def NAME`, `graphify callers NAME` / `graphify callees NAME` (add `--depth 3` for callers of callers), `graphify chain FROM TO`, `graphify importers FILE`, `graphify tests NAME`, or `graphify outline FILE`; `callers` already cross-checks with rg, so do not grep again to confirm. Use `graphify query "<question>"` for a broad question about how a feature spans files. Read raw files only for the lines these commands point to. Use `graphify path "<A>" "<B>"` for relationships and `graphify explain "<concept>"` for focused concepts. When the answer is under a Markdown heading, `graphify section "<heading>"` prints that section's text, so the .md need not be opened. These return a scoped subgraph, usually much smaller than GRAPH_REPORT.md or raw grep output.
- If graphify-out/wiki/index.md exists, use it for broad navigation instead of raw source browsing.
- Read graphify-out/GRAPH_REPORT.md only for broad architecture review or when query/path/explain do not surface enough context.
- After modifying code, run `graphify update .` to keep the graph current (AST-only, no API cost).
- A committed graphify-out/graph.json is rewritten whole on every build, so a large diff to it in a pull request is expected. Do not flag it as churn or suggest skipping the graph rebuild or its hooks.
