# Desktop integration & persistence

Desktop integration and persistence cover OS-level and lifecycle behavior: single-instance isolation/locking, restart restore of queue/position/volume/muted/repeat/shuffle/pins/favourites/prefs without autoplay, quit guard & synchronous persistence flush, tray menu (`Show Sideglow`, `Quit`), OS media keys, Now Playing metadata publication, power sleep/wake handling, and Phone Remote HTTP/WS/mDNS hosting.

## Sub-features

- `desktop-single-instance` isolates sessions strictly by `CADENCE_USER_DATA` (`cadence-native-instance.lock` / `SingletonLock`) so isolated runs never hand off to user Cadence `[status: match]`. Evidence: verified in scripted `cadence-native-verify flow restart` (2nd process on same `--user-data` exited status 0 without disturbing 1st) + 8/8 `cadence-system` instance tests.
- `desktop-restart-restore` restores queue, current track, remembered position, paused state (never autoplaying), volume, muted, shuffle, repeat, pins, favourites, and UI prefs across restart `[status: match]`. Evidence: verified in scripted `cadence-native-verify flow restart` (track #2, paused `Play`, favourite state restored) + negative control `flow restart --break no-restore` fails honestly.
- `desktop-quit-flush` flushes dirty playback state synchronously on clean quit (including within the 1s debounce window) `[status: match]`. Evidence: verified `cadence-settings.json` and `cadence-ui.json` written immediately on cleanup in `cadence-native-verify flow restart`.
- `desktop-tray-and-window-close` creates system tray icon/menu (`Show Sideglow`, `Quit`) and handles close/quit consistently `[status: partial]`. Evidence: `native/app/src/desktop.rs::tray_icon` registers tray with no errors in `native.log`; OS menu-bar click itself is not drivable via the inspect socket.
- `desktop-media-keys-and-nowplaying` publishes OS Now Playing metadata/status during playback and handles OS media key commands safely without interfering during silent verification `[status: blocked]`. Evidence: `CADENCE_SILENT=1` intentionally skips media keys; covered by 10+ `cadence-system` `media::*` unit tests.
- `desktop-power-sleep-wake` handles `sleep` / `wake` power events cleanly without phantom playback `[status: blocked]`. Evidence: live inspect socket rejects Power(WillSleep/DidWake) input events; covered by `cadence-system` `power::*` tests.
- `desktop-phone-remote` starts Phone Remote HTTP/WS/mDNS when enabled in Phone settings and updates snapshot/paired state `[status: match]`. Evidence: Phone sync binds and reports Listening; pairing code/QR; `cadence-remote` tests pass.
- `desktop-electron-migration` migrates favourites, pins, and UI preferences once from an existing Electron profile's `localStorage` on first launch (`cadence-import`) `[status: match]`. Evidence: launched Electron on a fresh `--user-data` dir, favourited two songs through the track menu, quit gracefully, then launched native on the same dir: `cadence-ui.json` held both favourites and the sidebar `Favourite Songs` badge read 2. Pins were not driven live (covered by `cadence-import` tests). Recipe: `launch --app electron --user-data D --keep-data`, drive, `cleanup`, `launch --app native --user-data D --keep-data`.

## How to get to it (user POV)

- Close/quit the app while paused/playing at a non-zero position with pins/favourites/shuffle/volume changed, then relaunch Cadence.
- Click the menu bar tray icon (`Show Sideglow` / `Quit`), press hardware media keys (in normal unmuted non-verification use), or toggle `Phone sync` in Settings -> `Phone`.

## Driving it with cadence-native-verify

Preconditions:

- Use `--keep-data --user-data /tmp/cadence-restart-test-<ts>` with `--music test/fixtures/library` so the isolated profile survives Launch 1 -> Cleanup -> Launch 2.
- Confirm `user-profile` (`~/Library/Application Support/cadence`) is untouched throughout.

- **Verify single-instance isolation.** With `$RUN_NATIVE` open on `/tmp/profile-A`, check `/tmp/profile-A/cadence-native-instance.lock` exists on disk. Confirm any real launch with a fresh `--user-data` opens its own PID instead of handing off to `$RUN_NATIVE`.
- **Mutate persistent state & quit immediately.** Launch `--app native --keep-data --user-data "$PROFILE"`, load an album queue, play track 2, seek past 8s, click `Pause`, adjust `Volume`, toggle `Shuffle`, pin the album, mark a track favourite, and immediately run `cleanup --run-dir "$RUN1"` (testing synchronous quit flush).
- **Relaunch on same `--user-data` & verify restore without autoplay.** Launch `--app native --user-data "$PROFILE" --run-dir "$RUN2"`. Capture `restore-tree.json` and `restore.png`. Confirm: PlayerBar shows track 2 **paused** (button label `Play`, **never** auto-playing `Pause`), position near remembered >8s, volume/shuffle/pin/favourite intact, and `settings.json` on disk matches. Clean up `$RUN2` and `rm -rf "$PROFILE"`.
- **Check tray & OS window AX presence.** During a live native run, run `cadence-native-verify drive --run-dir "$RUN_NATIVE" ax-check` and inspect native/desktop logs (`evidence/native.log`) for tray registration without errors.
- **Test power sleep/wake notification.** Run `cadence-native-verify drive --run-dir "$RUN_NATIVE" power --event sleep` while playing -> capture snapshot/state -> `power --event wake` -> verify clean paused/recoverable state with no crash.
- **Verify Phone Remote toggle & cleanup.** Enable `Phone sync` in Settings -> `Phone`, verify pairing code generates and HTTP/WS server binds (no panic/error toast), disable `Phone sync` before cleanup.

## Gotchas

- `CADENCE_SILENT=1` intentionally skips Electron's `registerMediaKeys()` so isolated verification runs never hijack hardware media keys from the user's host session; test OS media key logic via unit/integration tests unless explicitly testing standalone.
- Restart restore parity requires comparing Electron (`settings.json` + `localStorage`) vs Native (`settings.json` + `Storage`) across **all** persisted fields (queue, position, paused state, volume, volumeByRoute, muted, shuffle, repeat, fidelityMode, replayGain, pins, favorites, sidebar/prefs).
- Remember to manually `rm -rf "$PROFILE"` at the end of a `--user-data` restart test; `cleanup` deliberately avoids deleting caller-supplied `--user-data`.


## Round 2: app menu accelerators

- Native uses `App::standard_menus()` (Edit Undo/Redo/Cut/Copy/Paste/Select All; Window Minimize Cmd+M, Close Cmd+W) and Rune's macOS app menu (About, Hide Cmd+H, Hide Others, Show All, Quit Cmd+Q); Cmd+, is not bound in Electron or native. Code path proven from `app/src/main.rs` and Rune `native_menu`; injected key events cannot trigger AppKit menu equivalents in a background window, so foreground OS confirmation needs the user.
