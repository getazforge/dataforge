# DataForge engineering rules

These rules apply to every change, by people and by agents.

## 1. Simplicity first

- Write the simplest code that makes the conformance case pass. Do not add speculative abstractions: no trait with one implementation "for later", no generic parameter or feature flag without a real consumer.
- Prefer plain functions and data over frameworks. Add a layer only when a second caller needs it.

## 2. Reuse before writing

- Search the workspace before adding a helper. Shared logic lives in one place:
  - identifier quoting, literals and statement splitting: `df-sql`
  - value conversion and result buffers: `df-data`
  - driver contracts and errors: `df-driver-api`
  - test fixtures and native helper clients: `df-conformance/src/env`
- Never duplicate a catalog query or a SQL builder. Extend the existing one.

## 3. Clean code

- Short functions with one purpose. Names say what the code does.
- Libraries return typed errors (`thiserror`). `anyhow` is allowed only at the edges: binaries and the test harness.
- No `unwrap`/`expect` outside tests unless an invariant makes failure impossible, and then the comment says which invariant.
- No dead code and no commented-out code. Comments explain *why*, not *what*.
- `cargo fmt` and `cargo clippy --all-targets -- -D warnings` must be clean.

## 4. Folder segmentation

- Crates are grouped by layer under `crates/<layer>/<crate>`: `app`, `core`, `drivers`, `sql`, `data`, `shared` (future `forge-kit`), `testing`.
- Inside a crate, one module per feature, in its own folder when it has more than one file (`session/`, `query/`, `introspection/`, ...). The module root exposes only its public API.
- Keep files under about 400 lines; split by responsibility when they grow.

## 5. Dependencies point downwards

- `app → core → {sql, data, drivers, shared}`. `core` and below never depend on the UI toolkit.
- `forge-*` crates never depend on `df-*` crates (checked in CI).

## 6. Definition of done

- A parity row or feature is done only when its conformance cases pass (`cargo run -p df-conformance`). Report which cases pass, fail and are pending, with the output.
- `kind: improvement` cases describe DataForge's target, not DataGrip's behaviour. Respect their `expect.limits`.
- Unimplemented operations are reported as pending, never as passed.

## 7. Safety and identity

- Tests use only the `dfaudit-*` containers and synthetic data.
- No DataGrip icons, brand text or code. DataForge has its own visual identity.
- Build output goes to disk, never to `/tmp`: `CARGO_TARGET_DIR=~/.cache/dataforge-target`.
