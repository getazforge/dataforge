# df-app

The DataForge desktop app, built on GPUI and `gpui-kit`. It drives `df-core` and
holds no SQL, catalog query or driver logic.

It connects to one fixed development data source, the `dfaudit-pg-a` container
(`src/dev_source.rs`).

```sh
cargo run --release -p df-app
```

Building on Linux needs the xkbcommon, Wayland, XCB and fontconfig development
packages; `.github/workflows/ci.yml` lists them.
