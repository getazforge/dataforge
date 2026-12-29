#!/usr/bin/env bash
# Prints the notes of the release a tag names, from CHANGELOG.md: scripts/release-notes.sh <tag>
# Fails if the tag does not name the workspace's version, or the version has no entry.
set -euo pipefail
tag="$1"
cd "$(dirname "$0")/.."

version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)
case "$tag" in
    # An .msi takes no suffix in its version, so a beta's is in the tag only.
    "v$version" | "v$version"-*) ;;
    *) echo "the tag is $tag and the version $version" >&2; exit 1 ;;
esac

# From after the version's heading to the next one.
notes=$(awk -v heading="## $version" '
    /^## / { inside = ($0 == heading || index($0, heading " ") == 1); next }
    inside' CHANGELOG.md)
if [ -z "${notes//[[:space:]]/}" ]; then
    echo "CHANGELOG.md has no entry for $version" >&2
    exit 1
fi
echo "$notes"
