# Cadence native verification map

This directory is the maintained source for verifying user-facing behavior and parity in Cadence native (`cadence-native`, Rust + Rune) against Electron Cadence. Read this index before driving either app, then follow the matching feature recipe.

## Baseline preconditions

- Run `node .agents/skills/verify-cadence-native/helpers/cadence-native-verify doctor` and confirm display unlocked/on-console, required binaries, VMP signature, and safe user profile state.
- Launch with isolated `CADENCE_USER_DATA` and `CADENCE_SILENT=1` via `cadence-native-verify launch --app <native|electron>`.
- Use `test/fixtures/library` for fast standard library/album/playback tests and `test/fixtures/generated` for large virtualized grid/list and filter stress checks.
- Keep `~/Library/Application Support/cadence`, `native/target/Cadence.app`, and system audio output untouched.

## Driving conventions

- Start from the preconditions stated in the feature file (`cadence-native-verify` handles `--music` seeding or `--keep-data` / `--user-data` reuse).
- Prefer semantic selectors (`--role`, `--label`, `--text`, `--key`) over raw coordinates. Drag/wheel/slider interactions use element `rect` centers returned by `find`.
- Wait for settled UI conditions (`wait --text`, `wait --key`, `wait --idle`, `wait --frame`) rather than blind sleeps whenever waiting for transitions or async scans.
- Capture both native and Electron screenshots/trees under `verify-runs/native/<timestamp>-<feature>/evidence/`.
- Always run `cadence-native-verify cleanup --run-dir <dir>` when finished; proof artifacts stay intact under `<run-dir>/evidence/`.

## Proof, parity statuses, and skip reporting

Every sub-feature records one parity status relative to Electron:

- `match` — verified in real background windows on both native and Electron; behavior, wording, keyboard handling, and layout match.
- `bug` — diverges materially from Electron (excluding intentional differences below); must be fixed with a flow check that fails first, then re-verified.
- `intentional difference` — approved difference listed below or in [DESIGN.md](../../../DESIGN.md).
- `blocked` — cannot currently run in this environment (e.g. missing user auth/credentials or external device); never claim as passing.
- `missing` — present in Electron, absent from the native implementation.
- `untested` — seeded in the map, pending real-window parity walkthrough.

Known intentional differences (do **not** file as bugs unless trivial):

- What floats is liquid glass (`native/crates/glass`), where Electron has frosted panels. Its limits are in `native/AGENTS.md`, Performance rules.
- Album cards do not glide/FLIP-animate when grid columns resize.
- Synced lyrics lines are not text-selectable.
- Opus decoding requires external `ffmpeg`.
- Windows and Linux targets are untested here (macOS verification scope).

When an entry point or precondition cannot be reached, report the exact attempted command and unmet precondition; never report an untested path as passing via another entry point.

## Feature entry contract

Each feature file begins with an H1 title and a one-paragraph user-level summary, followed by exactly four H2 sections in this order:

1. `Sub-features` — one line per sub-feature ID, behavior summary, and `[status: <state>]`.
2. `How to get to it (user POV)` — every user-facing entry point (sidebar, toolbar, shortcut, context menu, tray/OS integration).
3. `Driving it with cadence-native-verify` — starts with `Preconditions:`, then bold labeled steps pairing user actions, literal commands, and observable proof.
4. `Gotchas` — focus/scoping rules, timing/debounce notes, or intentional-difference notes that affect verification.

## Features

1. [Shell & navigation](./01-shell-navigation.md) — window controls, sidebar collapse, service switcher, collapsible sections, back/forward history, settings navigation, responsive breakpoints, the room and page changes.
2. [Home & local library](./02-home-and-local-library.md) — Home hero/shelves/refresh, Library Albums/Artists/Songs tabs, filter/sort/search, folder roots, scan progress, virtualized long lists.
3. [Album, artist & favourites](./03-album-artist-and-favorites.md) — Album view, TrackRow menu, Local Artist view, Favourite Songs, LibraryButton save/remove.
4. [Playback & PlayerBar](./04-playback-and-player-bar.md) — Transport controls, SeekBar, knobless VolumeControl & mute memory, TrackFavouriteButton, route badge, Now Playing trigger, playback errors/toasts.
5. [Queue & side panel](./05-queue-and-side-panel.md) — Queue toggle & `Q`, Up Next list reorder/remove/jump, Lyrics/Queue mutual exclusion, Escape priority, gapless & end-of-queue.
6. [Lyrics & Now Playing](./06-lyrics-and-now-playing.md) — Lyrics side panel (`L`), synced/word-timed/plain/instrumentals, timing offset, Now Playing full-screen stage, Ambient moving background.
7. [Keyboard shortcuts & motion](./07-keyboard-shortcuts-and-motion.md) — Global/scoped shortcuts (`Space`, arrows, `Ctrl+Up/Down`, `M`, `Q`, `L`, `Cmd/Ctrl+K`, layered `Escape`), reduced motion, instant transitions.
8. [Sources & providers](./08-sources-and-providers.md) — Sources route cards/capabilities/search, TopBar instant Spotlight search + recents + SearchPage, Apple Music Browse/Radio/Library/Detail/Artist views.
9. [Settings & devices](./09-settings.md) — All 7 settings sections (`Accounts`, `Library`, `Audio engine` EQ/Fidelity/ReplayGain/Output device, `Player`, `Appearance`, `Phone`, `About`) plus PlayerBar `Play on` DevicePicker.
10. [Desktop integration & persistence](./10-desktop-integration-and-persistence.md) — Tray menu, media keys, OS Now Playing, single-instance lock, quit guard/flush, restart restore without autoplay, Phone Remote HTTP/WS/mDNS.
11. [Apple Music authenticated](./11-apple-music-authenticated.md) — Safe read-only Apple Music session copy, VMP signature check, muted sidecar playback (`anyAudible && allMuted` + position advance) + negative control; Spotify/YTM status.
12. [YouTube Music](./12-youtube-music.md) — Sign-in that finishes by itself, library, playlists, search, artist and album pages, playback, errors, sign-out.
