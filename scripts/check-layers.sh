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
# The app reaches the servers it is told to and nothing else: no HTTP client, and so no
# telemetry, in what is shipped. The toolkit has one in its build for browsers only.
clients='(gpui-pre-)?reqwest|hyper|ureq|curl|isahc|surf|attohttpc|minreq|sentry|opentelemetry'
for target in x86_64-unknown-linux-gnu x86_64-pc-windows-msvc aarch64-apple-darwin; do
    tree=$(cargo tree -p df-app -p df-mcp -p df-cli -e normal --target "$target" --prefix none)
    if offending=$(grep -E "^($clients) v" <<<"$tree"); then
        echo "error: the app can make HTTP requests on $target through:" >&2
        sort -u <<<"$offending" >&2
        status=1
    fi
done
# The author of an action can move its tags and branches: workflows name a commit.
if offending=$(grep -rnE '^\s*(- )?uses:' .github/workflows | grep -vE '@[0-9a-f]{40}( |$)'); then
    echo "error: actions not pinned to a commit:" >&2
    echo "$offending" >&2
    status=1
fi
exit $status
