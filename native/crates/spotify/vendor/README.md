# Vendored librespot 0.8.0

`librespot-core`, `librespot-audio`, `librespot-metadata` and `librespot-playback` are copies of the
crates.io 0.8.0 releases (MIT, see `LICENSE`). `librespot-oauth` and `librespot-protocol` are used as
published.

## Why

Upstream `librespot-core` calls `process::exit(1)` when the session reports a non-Premium account
(`Session::check_catalogue`, still there on `dev`, still marked `TODO: logout instead of exiting`).
In a library inside the Cadence process that kills the whole app, so the route could not report
"Premium required". No release or upstream revision has a fix.

The other three crates are copied only because they name `librespot-core` in their `Cargo.toml`: a
published `librespot-playback` links the published `librespot-core`, and then `Session` would be two
different types. The workspace-level `[patch.crates-io]` entry that would remove this lives in
`native/Cargo.toml`; with
`librespot-core = { path = "crates/spotify/vendor/librespot-core" }` there, the other three copies
can be deleted and `Cargo.toml` can name the published versions.

## What differs from upstream

- `librespot-core/src/session.rs`: `check_catalogue` logs the unsupported account type and returns
  instead of exiting; `Session::shutdown_watch()` returns a `tokio::sync::watch::Receiver<bool>` that
  turns `true` when `Session::shutdown()` runs, so the route can report a lost session without polling.
- `Cargo.toml` of core, audio, metadata, playback: `path = "../librespot-*"` on the sibling
  dependencies; core also drops the `[[test]]` target for its network test (`tests/` is not copied).
- `librespot-playback/Cargo.toml`: the audio-backend features (`rodio-backend`, `alsa-backend`, ...)
  and their optional dependencies are removed, so no audio backend can be linked and `Cargo.lock`
  does not carry them. `src/` is unchanged.

To update: copy the new release over each directory, then re-apply the list above.
