# Electron-to-Native Verification Coverage Map

Factual inventory of every Electron-era verification asset and its native Rust + Rune equivalent on macOS.

Status legend:
- **carried over** — equivalent contract is automated and enforced for native.
- **partial** — some assertions exist (unit/mock/manual) but end-to-end or key assertions are missing.
- **missing** — no automated native equivalent yet.
- **not applicable** — Electron/Linux/CSS-only contract that does not apply to the native macOS build.

---

## 1. `verify-cadence` E2E Flows (`.agents/skills/verify-cadence/features/`)

The Electron-era harness (`cadence-verify`) runs on Linux with Xvfb + private PipeWire + WirePlumber. On macOS, `cadence-native-verify` provides `doctor`, `launch`, `drive`, `cleanup`, `apple-session-{status,copy}`, and the scripted PASS/FAIL runner `cadence-native-verify flow` (`helpers/flows.mjs`; the flows are listed in `SKILL.md`). `player-bar`, `overlays` and `labels` have no Electron counterpart.

| Electron Flow | Required Assertions | Native Equivalent | Status | Gap to Close |
|---|---|---|---|---|
| `smoke` | Launch + bridge, 5 fixture tracks indexed via `library.scan`, Library nav, Signal Atlas open, Beacon click-to-play, stream routed to private sink, >=1.5s audible PCM capture, pause | `cadence-native-verify flow library playback` + `cadence-backend` integration test (`plays_a_file_reports_the_output_and_restores_the_queue_paused`) | partial | Launch, indexing, navigation, playback, natural track advance, and pause are scripted in `flow library playback`. Real PCM capture on macOS requires a virtual loopback tap (`CADENCE_SILENT=1` uses null sink; engine DSP/PCM is covered by `services/audio` tests). |
| `audio` | Stereo PCM completeness, >=6s audible, level within 6 dB of reference, pause silence (>=15 dB drop), pre/post-seek cross-correlation (>0.25), +4s seek jump within 0.75s | `services/audio/tests/{decode,engine_gapless,engine_rebuild,rpc_e2e,transparency}.rs` + `cadence-engine` tests + `scripts/probe-audio.sh` | partial | Engine-level PCM fidelity and seek are tested in Rust (`services/audio`), but there is no live native-window loopback monitor capture on macOS (`CADENCE_SILENT=1` routes to null sink). |
| `navigate` | Sidebar rows (Home/Sources/Songs/Albums/Artists), sidebar search finds Meridian, album open + back/forward history, queue panel toggle, now-playing overlay, settings page, Sources route capabilities | `cadence-native-verify flow navigate` + `cadence-ui-shell` / `cadence-ui` unit tests | carried over | None for core navigation, the service switcher, sidebar collapse/responsive rail, history, Settings 7 sections, Now Playing collapsed-sidebar drawer, and Escape stack. |
| `playback` | Row-click play, position advances, transport pause/resume, spacebar toggle, seek-bar click, Repeat/Volume/Mute, natural track advance, queue reorder/drag/remove, shuffle guard, error toast | `cadence-native-verify flow playback` + `cadence-ui-player` / `cadence-ui-shell` tests | carried over | None for muted playback, Spacebar, Seek, Repeat, Volume/Mute, natural advance, Queue reorder/drag/remove/shuffle-guard/Lyrics exclusion, and deleted-file error toast dismissal. |
| `library` | 5 fixture tracks, 2 albums (Signal Atlas, Field Notes), 2 artists, Albums/Artists/Songs sidebar nav, DB filter, artist page, album pin/filter/sort, empty state, playlists | `cadence-native-verify flow library playlists` + `cadence-library` / `cadence-ui-library` / `cadence-ui-catalog` tests | carried over | None (`flow library` covers scan/tabs/search/artist/album pin+filter+sort/empty state; `flow playlists` covers Favourite Songs + live Browse playlist switching + Local-platform detail reload). |
| `restart` | Play track, persist on graceful quit, relaunch same user-data, track/paused/favourite restored without autoplay, single-instance guard | `cadence-native-verify flow restart` (plus `--break no-restore`) + `cadence-backend` / `cadence-coordinator` / `cadence-system` tests | carried over | None. |
| `providers` | Open Sources, `getCapabilities()`, require local route ready; record streaming route states (ready/unauthenticated/unavailable/degraded) | `cadence-backend` test (`every_route_is_listed_and_says_plainly_what_it_cannot_do`) + `cadence-providers` tests | partial | Add a dedicated `providers` flow to `helpers/flows.mjs` asserting Sources route cards and capabilities in a live window. |
| `apple-music` | Guarded `--profile-copy`, wait for `apple-musickit` ready, search `Daft Punk`, play first song, audible stream + advancing position, pause/resume within 3s, monitor PCM thresholds | `apple-session-status`, `apple-session-copy`, `--sidecar-status` (`anyAudible`, `allMuted`, `silentMode`), manual/scripted guarded runs | partial | Only runnable when user's profile is `inUse: false`; not bundled into default `flow all` so CI/automated runs never touch user profiles. |

---

## 2. Harness Selftest and Negative Controls

| Electron Asset | What It Checks | Native Equivalent | Status | Gap to Close |
|---|---|---|---|---|
| `cadence-verify selftest` (`analyze`, `evidence`, `isolation`, `lifecycle`, `restart-oracle`) | Analyzer math, transcript/verdict handling, env/profile isolation guards, signal cleanup, restart position bounds | None for `cadence-native-verify` | missing | Add a `selftest` subcommand or unit test suite for `cadence-native-verify` verifying profile guard (`assertNotUserProfile`), lock detection, verdict writing, and cleanup isolation. |
| `smoke --break mute` / `audio --break mute` | Proves audio capture gate fails when output is muted | None in native harness (`CADENCE_SILENT=1` always mutes/uses null sink) | not applicable (without loopback) | Would require a silent virtual audio loopback device on macOS to capture non-audible PCM and a `--break mute` fault injector. |
| `restart --break no-restore` | Deletes run's persisted settings before relaunch; proves restart flow fails when state is missing | `cadence-native-verify flow restart --break no-restore` | carried over | None — verified exiting non-zero when `cadence-ui.json`/`cadence-settings.json` are deleted before relaunch. |
| `apple-music --break mute` | Proves Apple Music audio proof fails when sidecar output is muted | Manual negative control: paused/idle sidecar reports `anyAudible: false`, `allMuted: true` | partial | Automate in an opt-in `apple-music` flow when an unused test profile is available. |

---

## 3. TLA+ Specs & Formal Trace Validation (`apps/desktop/spec/tla/`)

| Electron Asset | What It Checks | Native Equivalent | Status | Gap to Close |
|---|---|---|---|---|
| `CoordinatorChain.tla` (+ 2 `.cfg` mutants) | Command chain serialization, timeout recovery, no dropped/stuck links | `cadence-coordinator` (`tla_trace_tests.rs` + `check-specs.mjs --rust-traces`) | carried over | None — Rust traces are validated directly against the same TLA+ spec. |
| `CoordinatorLease.tla` (+ 2 `.cfg` mutants) | Generation-gated adapter events, single `ended` processing per (gen, track) | `cadence-coordinator` (`tla_trace_tests.rs` + `check-specs.mjs --rust-traces`) | carried over | None. |
| `CoordinatorHandoff.tla` (+ 2 `.cfg` & 8 text mutants) | Prepare -> outgoing-stop -> commit -> resile -> play, single audible, rollback, prefetch soundness, no stale/moved advance | `cadence-coordinator` (`tla_trace_tests.rs` + `check-specs.mjs --rust-traces`, 17 Rust guard mutants verified) | carried over | Keep `tla_trace_tests.rs` in CI / `verify.sh` alongside JS checks. |
| `CoordinatorRestore.tla` (+ 1 `.cfg` & 1 text mutant) | Persisted-state validation, no autoplay on restore, explicit start | `cadence-coordinator` (`tla_trace_tests.rs` + `persisted_compat_tests.rs` + `check-specs.mjs --rust-traces`) | carried over | None. |

---

## 4. Vitest Suites

### 4a. `apps/ui/src/__tests__/` (19 files) & `packages/protocol/test/` (1 file)

| Vitest File | Contract Tested | Native Equivalent | Status | Gap to Close |
|---|---|---|---|---|
| `packages/protocol/test/volume.test.ts` | Exponential `volumeLevelToGain` / inverse mapping | `cadence-protocol` (`volume` unit tests) | carried over | None. |
| `api.test.ts` | `resolveApi` real vs mock selection | `cadence-app` Cargo features (`default` vs `mock`) | not applicable | Compile-time feature wiring in Rust. |
| `collection.test.ts` | Favourites & pins persistence, malformed storage tolerance | `cadence-ui` (`collection.rs` unit tests + `tests/ui.rs`) | carried over | None. |
| `keys.test.ts` | `ownsSpace` keyboard focus rules | `cadence-ui-shell` (`tests/shell.rs`) | carried over | None. |
| `lyric-audio.test.ts` | `LyricEnergy` FFT envelope math | `cadence-lyrics` (`tests/lyric_audio.rs`) | carried over | None. |
| `lyric-delivery.test.ts` | `lyricDelivery` cadence/pacing | `cadence-lyrics` (`tests/lyric_delivery.rs`) | carried over | None. |
| `lyric-lines.test.ts` | LRC/timed lyric parsing & line stepping | `cadence-lyrics` (`tests/lyric_lines.rs`) | carried over | None. |
| `lyrics-clock.test.ts` | Lyric clock smoothing & seek revision | `cadence-lyrics` (`tests/lyrics_clock.rs`) | carried over | None. |
| `mock.test.ts` | `MockCadenceApi` & canned library fixture | `cadence-mock` (`tests/backend.rs`, `tests/react_fixture.rs`) | carried over | None. |
| `motion-rules.test.ts` | Bans `ease-in` in UI CSS | `cadence-widgets` (`motion.rs` curves) | partial | No static lint/test asserting no `ease-in` curve exists across native UI crates. |
| `palette.test.ts` | `toHsl`, `paletteFromPixels`, `themeFromPalette`, `pageTheme` | `cadence-ui` (`color.rs`, `theme.rs`) + `cadence-widgets` (`art.rs`) | carried over | None. |
| `playerbar-build.test.ts` | Vite minified CSS regression check | Not applicable (CSS minifier bug) | not applicable | Rune uses Rust layout, not CSS. |
| `search-rank.test.ts` | Search normalization, ranking, highlighting, top hit | `cadence-ui-catalog` (`rank.rs`, `tests/catalog.rs`) | carried over | None. |
| `signin-gate.test.tsx` | Provider sign-in gate UI rendering | `cadence-ui-catalog` (`tests/catalog.rs`) + `cadence-ui-library` (`tests/library.rs`) | carried over | Verify sign-in gate parity in live window. |
| `smooth-playhead.test.ts` | Playhead interpolation & jump rejection | `cadence-ui` (`player_tests.rs`) | carried over | None. |
| `store.test.ts` | UI store event reduction, seeks, phone handoff, notices | `cadence-ui` (`player_tests.rs`, `tests/ui.rs`) | carried over | None. |
| `transport-names.test.tsx` | Accessible names on transport buttons | `cadence-ui-player` (`tests/player.rs`) | carried over | None. |
| `ux-regressions.test.tsx` | UI regression assertions (track rows, labels, empty states) | `cadence-ui-shell` / `cadence-ui-player` / `cadence-ui-library` / `cadence-widgets` tests | partial | Keep adding native regression tests for each newly discovered UX bug (e.g., playlists). |
| `window-controls.test.tsx` | Platform window control order & embedded controls | `cadence-ui-shell` (`controls.rs`, `tests/shell.rs`) | carried over | None. |
| `word-sync.test.ts` | Word-sync syllable/vowel/kerning/swell pose math | `cadence-lyrics` (`tests/word_sync.rs`, `tests/timeline*.rs`) + `native/app/src/lyrics_parity.rs` | carried over | None. |

### 4b. `apps/desktop/test/` (29 test files)

| Vitest File | Contract Tested | Native Equivalent | Status | Gap to Close |
|---|---|---|---|---|
| `apple-adapter.test.ts` | Apple MusicKit adapter events & queue logic | `apps/desktop` sidecar owns JS adapter; `cadence-providers` (`src/tests.rs`) tests Rust IPC client | carried over | Native uses the Electron `sidecar.cjs` for Apple MusicKit, so both JS tests and Rust sidecar-client tests apply. |
| `apple-catalog.test.ts` | Apple Music catalog/library/playlist response normalization | Shared via `sidecar.cjs` + `cadence-protocol` wire tests (`tests/wire.rs`) + `cadence-ui-catalog` tests | partial | Add cross-wire Rust tests for playlist/library catalog payloads (including library playlists, pagination, empty/error states). |
| `apple-coordinator.test.ts` | Apple route x Coordinator integration | `cadence-coordinator` (`tests/apple_coordinator_tests.rs`) | carried over | None. |
| `audio-client.test.ts` | `AudioServiceClient` RPC supervisor | `cadence-engine` (`tests/local_adapter.rs`) | carried over | Native embeds `cadence_audio` in-process (`cadence-engine`) instead of spawning a subprocess. |
| `clear-prefetch.test.ts` | Queue edits cancel installed prefetch | `cadence-coordinator` (`tests/clear_prefetch_tests.rs`) + `cadence-engine` (`tests/local_adapter.rs`) | carried over | None. |
| `coordinator-model.test.ts` | Randomized model checking of Coordinator invariants | `cadence-coordinator` (`tests/coordinator_model_tests.rs`) | carried over | None. |
| `coordinator-verify.test.ts` | TLA+ counterexample regressions | `cadence-coordinator` (`tests/coordinator_verify_tests.rs`) | carried over | None. |
| `coordinator.test.ts` | Core Coordinator queue/transport/persistence | `cadence-coordinator` (`tests/coordinator_tests.rs`, `tests/persisted_compat_tests.rs`) | carried over | None. |
| `eq-routing.test.ts` | EQ fan-out across routes | `cadence-backend` (`src/lib.rs` unit test + `tests/backend.rs`) | carried over | None. |
| `error-reporting.test.ts` | Single error emission per failed command | `cadence-coordinator` (`tests/error_reporting_tests.rs`) | carried over | None. |
| `gapless-promotion.test.ts` | Engine self-promotion without redundant play | `cadence-coordinator` (`tests/gapless_promotion_tests.rs`) | carried over | None. |
| `ipc-validation.test.ts` | IPC payload validation (`parsePlaybackCommand`, `parseLyricsRequest`) | Typed Rust `Backend` trait + `cadence-protocol` serde (`tests/wire.rs`) | carried over | None. |
| `launch.test.ts` | Cold launch Electron smoke test | Every `cadence-native-verify flow` starts the app from cold | carried over | None. |
| `library.test.ts` | SQLite library scanner, metadata, artwork, query | `cadence-library` (`tests/library.rs`, `tests/typescript_compat.rs`, `tests/perf.rs`) | carried over | None. |
| `lyrics-service.test.ts` | Lyrics provider lookup, scoring, caching | `cadence-lyrics` (`tests/lyrics_service.rs`) | carried over | None. |
| `lyricsfile.test.ts` | `.lyrics` file parser | `cadence-lyrics` (`tests/lyricsfile.rs`) | carried over | None. |
| `musickit-controller.test.ts` | Injected MusicKit controller script | Shared directly via `sidecar.cjs` | carried over | Executed unchanged inside the DRM sidecar. |
| `native-instance.test.ts` | Single-instance lock & socket handoff | `cadence-system` (`tests/instance.rs`) | carried over | None. |
| `netease.test.ts` | NetEase YRC/LRC parser & cleaner | `cadence-lyrics` (`tests/netease.rs`) | carried over | None. |
| `phone-handoff.test.ts` | Phone remote handoff | `cadence-remote` (`tests/phone_handoff.rs`) | carried over | None. |
| `provider-session-login.test.ts` | Apple sign-in cookie & window lifecycle | Shared directly via `sidecar.cjs` | carried over | Executed unchanged inside the DRM sidecar. |
| `providers.test.ts` | Provider manager & session lifecycle | `cadence-providers` (`src/tests.rs`) + `cadence-spotify` (`src/tests.rs`) | carried over | None. |
| `quit-guard.test.ts` | Window close handler not trapping `app.quit()` | `native/app/src/desktop.rs` window close/quit handling | missing | Add test verifying native quit flushes persisted playback state and closes cleanly without hanging. |
| `reachability-probe.test.ts` | Apple Music online reachability probe | Shared directly via `sidecar.cjs` | carried over | Executed unchanged inside the DRM sidecar. |
| `remote.test.ts` | LAN phone remote server & WebSocket protocol | `cadence-remote` (`tests/remote.rs`) | carried over | None. |
| `sidecar.test.ts` | Sidecar JSON-lines dispatcher contract | `cadence-providers` (`src/tests.rs`) + `sidecar.test.ts` | carried over | None. |
| `track-boundary.test.ts` | Track-end dedupe & 600ms promotion window | `cadence-coordinator` (`tests/track_boundary_tests.rs`) | carried over | None. |
| `ytm-controller.test.ts` | Injected YTM controller & account key | Shared directly via `sidecar.cjs` | carried over | Executed unchanged inside the DRM sidecar. |

---

## 5. `test/e2e/` Scripts

| Script | Purpose | Native Equivalent | Status | Gap to Close |
|---|---|---|---|---|
| `test/e2e/smoke.mjs` | Unauthenticated Electron + live Apple Music catalog browse/search/radio + platform persistence | `cadence-native-verify flow playlists` (unauthenticated live Apple Music Browse + playlist switching + Local-platform detail reload) | partial | Extend with unauthenticated live search and radio checks if desired. |
| `test/e2e/apple-music.mjs` | Legacy (unsafe host sink) full Apple Music E2E (sign-in, search, library, album/playlist detail, playback, transport, queue ops, natural end, radio station, lyrics, restart) | `cadence-native-verify` (`apple-session-copy` + `--sidecar-status`) | missing | No safe automated native script covering playlists, stations, natural end, and restart on Apple Music. |
| `test/e2e/debug-browse.mjs` | Diagnostic probe of `__cadenceCtl.amp` on `music.apple.com` | `cadence-native-verify drive sidecar-status` (coarser) | not applicable | Ad-hoc developer debug script. |
| `test/e2e/cdp.mjs` | Shared CDP client helper for `test/e2e/` | Embedded `CdpClient` in `cadence-native-verify` | carried over | None. |

---

## 6. Mock-UI Screenshot, Drive & Top-Level Scripts

| Script | Purpose | Native Equivalent | Status | Gap to Close |
|---|---|---|---|---|
| `scripts/shoot.mjs` + `apps/desktop/scripts/capture.cjs` | Headless Vite preview + Electron offscreen mock screenshots | `cadence-native --scene <name> --snap <png>` (`native/app/src/scenes.rs`), `pixel_tests.rs`, `lyrics_parity.rs`, `kept_tests.rs`, `cost.rs` | carried over | Native headless GPU scene renders and pixel parity tests are stronger and faster than Electron's capture script. |
| `scripts/drive-app.mjs` + `scripts/drive/*.js` | Ad-hoc CDP runner for Electron playback/chrome probes (Windows screenshot path) | `cadence-native-verify drive` (supports both native Rune socket and Electron CDP) | carried over | None. |
| `scripts/verify.sh` | Master CI/local verification script (pnpm build/test, TLA+, `services/audio` cargo test + loom, audio probe, Linux E2E smoke) | None wired into `scripts/verify.sh` for `native/` | missing | `scripts/verify.sh` does not run `native/` crate tests, `cadence-coordinator --features tla-trace` + `--rust-traces`, release mock GPU tests, or macOS `cadence-native-verify` flows. |
| `scripts/probe-audio.sh` / `scripts/null-test.sh` / `scripts/device-null-test.sh` | Standalone `cadence-audio` headless playback & null-sink DSP verification | Shared `services/audio` crate (compiled into `cadence-engine`) | carried over | `services/audio` is shared; `cadence-engine` tests cover the in-process adapter boundary. |
