#!/usr/bin/env bash
# Builds the .deb and the AppImage into a folder: scripts/package-linux.sh <folder>
# Needs cargo-packager 0.11.8 and cargo-about 0.9.3 (see "Packages" in README.md).
set -euo pipefail
mkdir -p "$1"
out=$(realpath "$1")
cd "$(dirname "$0")/.."

# The packager would download these itself, from release tags that move and unchecked. It
# keeps what it finds in its cache, so the versions checked here are the ones it runs.
cache="${XDG_CACHE_HOME:-$HOME/.cache}/.cargo-packager/AppImage"
mkdir -p "$cache"
fetch() {
    local file="$cache/$1" url="$2" sum="$3"
    curl --fail --silent --show-error --location --output "$file" "$url"
    echo "$sum  $file" | sha256sum --check --quiet
    chmod +x "$file"
}
fetch AppRun-x86_64 \
    https://github.com/tauri-apps/binary-releases/releases/download/apprun-old/AppRun-x86_64 \
    f30140a43a0a59e46db21bdefdf749b9e9f2c6946e92afabbacf98b8ae73fb4f
fetch linuxdeploy-x86_64.AppImage \
    https://github.com/tauri-apps/binary-releases/releases/download/linuxdeploy/linuxdeploy-x86_64.AppImage \
    e762bea85c8eb0d4b3508d46e5c1f037f717d0f9303ae3b4aafc8b04991fa1ef
fetch linuxdeploy-plugin-appimage.AppImage \
    https://github.com/linuxdeploy/linuxdeploy-plugin-appimage/releases/download/1-alpha-20250213-1/linuxdeploy-plugin-appimage-x86_64.AppImage \
    992d502a248e14ab185448ddf6f6e7d25558cb84d4623c354c3af350c25fccb3
fetch runtime-x86_64 \
    https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 \
    2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
# Without it, appimagetool downloads the newest one.
export LDAI_RUNTIME_FILE="$cache/runtime-x86_64"

cargo build --release --locked -p df-app -p df-mcp -p df-cli
cargo packager --release --packages df-app --formats deb,appimage --out-dir "$out"
