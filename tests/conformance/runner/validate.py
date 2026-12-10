#!/usr/bin/env python3
"""Validate the conformance cases and run their oracle against the test databases.

  validate.py --all            every case
  validate.py --static         structure, parity ids, golden files only (no database)
  validate.py cases/x/y.yaml   selected files

A case passes when: it has the required fields; its parity row exists; setup
runs; every `oracle.apply` step behaves as declared (succeeds, or fails with
the declared error); every `expect.state` query returns the declared rows;
`expect.error`, if any, was produced by a step; teardown runs. This proves the
case is coherent and reproducible before any DataForge code exists.
"""
import json, os, re, sys, glob
import yaml
sys.path.insert(0, os.path.dirname(__file__))
from engines import connect, SqlError

ROOT = os.path.normpath(os.path.join(os.path.dirname(__file__), ".."))
REPO = os.path.normpath(os.path.join(ROOT, "..", ".."))
SCHEMA = json.load(open(os.path.join(ROOT, "schema", "case.schema.json")))
PARITY = os.path.join(REPO, "docs", "product", "FEATURE_PARITY.json")
PERSONAL = re.compile(r"/home/|/Users/|[A-Za-z]:\\Users\\")


def load_cases(paths):
    files = paths or sorted(glob.glob(os.path.join(ROOT, "cases", "**", "*.yaml"), recursive=True))
    for f in files:
        for doc in yaml.safe_load_all(open(f)):
            if doc:
                yield f, doc


def static_check(case, rows, seen):
    errs = []
    props = SCHEMA["properties"]
    for k in SCHEMA["required"]:
        if k not in case:
            errs.append("missing field " + k)
    for k in case:
        if k not in props:
            errs.append("unknown field " + k)
    for k in ("id", "parity_row"):
        if k in case and not re.match(props[k]["pattern"], str(case[k])):
            errs.append("bad " + k)
    for k in ("kind", "priority", "engine"):
        if k in case and case[k] not in props[k]["enum"]:
            errs.append("bad " + k)
    if case.get("id") in seen:
        errs.append("duplicate id")
    seen.add(case.get("id"))
    if rows is not None and case.get("parity_row") not in rows:
        errs.append("unknown parity row")
    exp = case.get("expect") or {}
    if not exp:
        errs.append("empty expect")
    for k in exp:
        if k not in props["expect"]["properties"]:
            errs.append("unknown expect." + k)
    for rx in exp.get("emitted_sql", []):
        try:
            re.compile(rx)
        except re.error as e:
            errs.append("bad regex: %s" % e)
    g = exp.get("golden")
    if g:
        p = os.path.join(ROOT, "golden", g)
        if not os.path.isfile(p):
            errs.append("golden file missing: " + g)
        elif PERSONAL.search(open(p, "rb").read().decode("utf-8", "replace")):
            errs.append("golden file contains a personal path: " + g)
    if case.get("kind") == "improvement" and "datagrip" not in case:
        errs.append("improvement case without `datagrip` (what the reference tool did)")
    if PERSONAL.search(yaml.safe_dump(case)):
        errs.append("case contains a personal path")
    return errs


def norm(rows):
    return [["" if v is None else str(v) for v in (r if isinstance(r, list) else [r])] for r in rows]


def oracle_check(case):
    errs, seen_errors = [], []
    exp = case.get("expect") or {}
    needs_db = case.get("setup") or case.get("oracle") or exp.get("state")
    if not needs_db:
        return errs, "static"
    try:
        run = connect(case["engine"])
    except SqlError as e:
        return [str(e)], "oracle"
    try:
        for sql in case.get("teardown", []):  # leftovers of an aborted run
            try:
                run(sql)
            except SqlError:
                pass
        try:
            for sql in case.get("setup", []):
                run(sql)
            for step in (case.get("oracle") or {}).get("apply", []):
                sql, want = (step, None) if isinstance(step, str) else (step["sql"], step.get("expect_error"))
                try:
                    run(sql)
                    if want:
                        errs.append("step did not fail with %r: %s" % (want, sql[:60]))
                except SqlError as e:
                    seen_errors.append(str(e))
                    if not want or want not in str(e):
                        errs.append("step failed: %s -> %s" % (sql[:60], str(e)[:200]))
            for st in exp.get("state", []):
                try:
                    got = run(st["query"])
                except SqlError as e:
                    errs.append("state query failed: %s" % str(e)[:200])
                    continue
                if norm(got) != norm(st["rows"]):
                    errs.append("state mismatch for %r: got %r, want %r" % (st["query"], got, st["rows"]))
            if exp.get("error") and not any(exp["error"] in e for e in seen_errors):
                errs.append("declared error %r was not produced by the oracle" % exp["error"])
        finally:
            for sql in case.get("teardown", []):
                try:
                    run(sql)
                except SqlError as e:
                    errs.append("teardown failed: %s" % str(e)[:200])
    finally:
        if hasattr(run, "close"):
            run.close()
    return errs, "oracle"


def main(argv):
    static_only = "--static" in argv
    paths = [a for a in argv if not a.startswith("--")]
    rows = {r["id"] for r in json.load(open(PARITY))} if os.path.isfile(PARITY) else None
    seen, bad, n, modes = set(), 0, 0, {}
    for f, case in load_cases(paths):
        n += 1
        errs = static_check(case, rows, seen)
        mode = "static"
        if not errs and not static_only:
            more, mode = oracle_check(case)
            errs += more
        modes[mode] = modes.get(mode, 0) + 1
        if errs:
            bad += 1
            print("FAIL %s (%s)" % (case.get("id"), os.path.relpath(f, ROOT)))
            for e in errs:
                print("     " + e)
    print("cases: %d; failed: %d; checked against a database: %d; structure only: %d"
          % (n, bad, modes.get("oracle", 0), modes.get("static", 0)))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
