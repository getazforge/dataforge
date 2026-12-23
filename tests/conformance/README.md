# DataForge conformance suite

Language-neutral test cases derived from the DataGrip audit (`docs/research/datagrip/`). They describe what DataForge must do, in a form a Rust integration test can load, and they can be checked today, before any DataForge code exists.

## Layout

| Path | Content |
|---|---|
| `cases/<module>/*.yaml` | Cases; several YAML documents per file |
| `schema/case.schema.json` | Format of a case |
| `golden/` | Expected output files (exports, generated SQL) |
| `manual/checklist.md` | Parity rows that can only be checked by looking at the UI |
| `runner/validate.py` | Checks structure and runs each case's oracle against the test databases |
| `runner/coverage.py` | Parity rows covered; writes `COVERAGE.md` |

## A case

- `parity_row`: row of `docs/product/FEATURE_PARITY.md`.
- `kind`: `parity` = DataForge must do what DataGrip was observed to do; `improvement` = DataForge must meet the row's acceptance criterion where DataGrip did something else (`datagrip` records what it did).
- `setup` / `teardown`: SQL run directly on the server by the harness, not through the app.
- `action`: the operation to perform through DataForge (`op` + `params`). The names are abstract; the Rust harness maps each `op` to an application command.
- `expect`: `emitted_sql` (regular expressions; each must match one statement sent, after collapsing whitespace and lower-casing keywords), `state` (queries and their rows after the action), `error` (substring of the server error to surface), `golden` (file to equal), `report` (facts the app must show; checked by the harness through the command's result object), `limits` (numeric bounds).
- `oracle.apply`: reference statements that reach the expected state without the app. Only `validate.py` uses them.
- `evidence`: where the behaviour was observed.

## Running

Test databases: `docker compose -p dfaudit -f tests/conformance/env/docker-compose.yml up -d`, then `tests/conformance/env/seed_post.sh`. All ports are on 127.0.0.1; the data is synthetic.

```
python3 tests/conformance/runner/validate.py --all      # needs PyYAML, psql, docker
python3 tests/conformance/runner/validate.py --static   # no database
python3 tests/conformance/runner/coverage.py
```

`validate.py` passing means every case is well formed, its setup and teardown work, its expected state is reachable and its declared error is the one the server returns.

## Using the cases from Rust

1. Load the files with `serde_yaml` into a struct mirroring `schema/case.schema.json` (one test per document; `id` is the test name).
2. Run `setup` with the engine's native driver, outside the code under test.
3. Dispatch `action.op` to the application core (no UI): the core API should return the statements it sent and a result object.
4. Assert `emitted_sql`, then run the `state` queries and compare rows as strings; compare `golden` files byte for byte; check `error` and `report` against the result object.
5. Run `teardown` even on failure.

Cases for an `op` that is not implemented yet should be reported as ignored, not passed. A parity row is "Tested" only when all its cases pass.

## Non-SQL engines

For `engine: mongodb` every `setup`, `oracle.apply`, `teardown` step and every `state.query` is one mongosh expression evaluated in database `shop`; a state row is the value as relaxed extended JSON in a single column. For `engine: redis` each step is one command line and each reply line is one row. `emitted_sql` then holds patterns for the shell command or Redis command the application sends.

## Operations

`action.op` names what the application must do; the adapter that drives DataForge implements one function per name. Used so far (cases):

`cancel` (2), `close_project` (1), `close_tab` (1), `compare_structure` (1), `complete` (2), `connect` (5), `connection_form` (1), `create_table` (5), `data_source_copy_paste` (1), `data_source_from_file` (1), `data_source_from_url` (1), `ddl_source_introspect` (1), `delete_ddl_source` (1), `diagram_close` (1), `diagram_new_column` (1), `disconnect` (1), `drop_object` (1), `dump` (1), `dump_restore` (3), `edit_routine_source` (1), `editor_duplicate_line` (1), `editor_find` (1), `editor_join_lines` (1), `editor_replace_all` (1), `editor_select_all_occurrences` (1), `editor_toggle_case` (1), `editor_toggle_line_comment` (1), `explain` (2), `explorer_paste` (1), `export` (3), `generate_ddl` (2), `goto_object` (1), `grid_aggregate` (1), `grid_edit` (11), `grid_filter_sort` (2), `grid_find` (1), `grid_goto_row` (1), `grid_navigate_related` (1), `grid_show_query` (1), `history` (1), `import` (2), `import_preview` (1), `inspect` (1), `introspect` (5), `key_edit` (1), `keymap_compare` (1), `layout_roundtrip` (1), `list_drivers` (1), `local_history` (1), `locate_setting` (1), `modify_index` (1), `modify_table` (4), `modify_view` (1), `object_actions` (1), `open_connections` (1), `open_table` (1), `open_value_panel` (1), `refactor_extract_cte` (1), `refactor_inline` (1), `refactor_rename` (1), `reformat` (1), `restart_app` (1), `run_script` (7), `run_statement` (5), `run_twice` (1), `save_connection` (1), `sessions` (1), `switch_schema` (2), `test_connection` (1).

## Manual checklist

`manual/checklist.md` holds the rows whose criterion is only visible in the UI (21 rows). `runner/coverage.py` accepts a P0/P1 row when it has a case or a checklist entry and writes `COVERAGE.md`.

`env/` holds the compose file, the synthetic seeds and `seed_post.sh`.

The Rust harness runs the cases against DataForge's core: `cargo run --release -p df-conformance -- [--case PATTERN]` (release, because the cases' time limits are for the shipped build). It starts only the containers it needs and reports cases whose operation is not implemented as pending.
