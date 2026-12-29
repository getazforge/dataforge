#!/usr/bin/env bash
# Shared forge-* crates must never depend on DataForge's df-* crates (D-02), so that
# they can move to forge-kit unchanged.
set -euo pipefail
status=0
for manifest in crates/shared/*/Cargo.toml; do
    crate=$(basename "$(dirname "$manifest")")
    if offending=$(cargo tree -p "$crate" -e normal,build --prefix none | grep -E '^df-'); then
        echo "error: $crate depends on DataForge crates:" >&2
        echo "$offending" >&2
        status=1
    fi
done
# The UI toolkit stays in the app layer: core and below never depend on it.
for manifest in crates/*/*/Cargo.toml; do
    [[ $manifest == crates/app/df-app/* ]] && continue
    crate=$(basename "$(dirname "$manifest")")
    tree=$(cargo tree -p "$crate" -e normal,build,dev --all-features --prefix none)
    if grep -qE '^gpui-kit ' <<<"$tree"; then
        echo "error: $crate depends on gpui-kit; only df-app may" >&2
        status=1
    fi
done
exit $status
