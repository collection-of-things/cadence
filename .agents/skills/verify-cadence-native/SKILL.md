---
name: verify-cadence-native
description: Verify Cadence's native Rust + Rune macOS app in a real background window against the Electron reference. Use whenever driving the native UI, checking visual/behavioral parity with Electron, testing playback/audio/restart persistence/Apple Music safely on macOS, or maintaining the native feature map.
---

# Verify Cadence Native

Drive the real native macOS Cadence window (`cadence-native`) and the Electron Cadence window side-by-side without touching the user's running app, profile, speakers, or volume.

The maintained user-facing map lives in [features/README.md](features/README.md). When a feature changes, fix its line, its status and its evidence in the same change. For a periodic audit of the whole map, follow [maintain-verification-skill](../maintain-verification-skill/SKILL.md).

## Safety rules (non-negotiable)

- **Never touch the user's instance.** Never quit, signal, activate, focus, or move `native/target/Cadence.app` or any process using `~/Library/Application Support/cadence`. Never kill by process name (`pkill`/`killall`).
- **Always isolate `CADENCE_USER_DATA`.** Every launch uses a disposable temporary directory (except restart-restore checks that pass `--user-data <tmp>` or `--keep-data`). Confirm `<userData>/cadence-native-instance.lock` exists on native desktop runs.
- **Never overwrite `native/target/Cadence.app` during testing.** Build disposable test bundles via `native/scripts/bundle-macos.sh --out <path>`. Only rebuild `native/target/Cadence.app` once at the end when verified safe (not running).
- **Never play audible sound.** Local audio uses `CADENCE_SILENT=1` (`--null-sink` on Electron via `CADENCE_AUDIO_BIN` wrapper). Sidecar Apple Music mutes all `webContents` when `CADENCE_SILENT=1` and proves playback via `webContents.isCurrentlyAudible()` (`sidecar-status`) plus advancing position.
- **Never copy user sessions unguarded.** Check `apple-session-status` before touching `~/Library/Application Support/cadence`. Copy **only** `Partitions/provider-apple` (and optional `Local State`, `WidevineCdm`) read-only when `inUse: false`. Never copy Spotify or YouTube Music sessions.
- **Keep windows behind user work.** Both native (`--inspect-background`) and Electron (`CADENCE_BACKGROUND=1`) open real windows without stealing focus.

## Doctor

Run read-only environment checks before launching or whenever a run behaves unexpectedly:

```sh
node .agents/skills/verify-cadence-native/helpers/cadence-native-verify doctor [--json]
```

Confirms:
1. Console display is unlocked and on-console (`ioreg -n Root -d1 -l`). If locked or off-console, real-window tests are blocked — never fall back to offscreen results.
2. Free disk space (`df -k .`). Watch `native/target` carefully when disk drops near 2–3 GB.
3. Required builds exist: `native/target/debug/cadence-native`, Electron binary, `apps/ui/dist`, `apps/desktop/dist/{main,sidecar}.cjs`, `native/target/backend/{release,debug}/cadence-audio`, and `test/fixtures/library`.
4. Widevine VMP signature passes (`node scripts/vmp-sign.mjs --check`).
5. User profile lock status (`~/Library/Application Support/cadence` `SingletonLock`, `cadence-native-instance.lock`, and live processes).

To inspect or safely copy the Apple Music session while the user profile is idle:

```sh
node .agents/skills/verify-cadence-native/helpers/cadence-native-verify apple-session-status [--json]
node .agents/skills/verify-cadence-native/helpers/cadence-native-verify apple-session-copy --dest <temp-dir>
```

## Flows: the first thing to run

```sh
node .agents/skills/verify-cadence-native/helpers/cadence-native-verify flow              # everything, about 10 s
node .agents/skills/verify-cadence-native/helpers/cadence-native-verify flow player-bar   # one area, about 3 s
```

This builds the debug app, then runs the flows side by side, each on its own isolated, silent app. It exits 0 on `PASS` and 1 on `FAIL`. A failed check prints what it saw and leaves `<flow>/failed/<check>.png` and `.tree.json` in the run directory it names.

| Flow | Covers |
|---|---|
| `welcome` | First run, Escape, service sign-in and playback, room persistence, keyboard replay with Reduce Motion and the first local song |
| `player-bar` | Nothing behind the bar reacts to clicks, right-clicks, hover or scrolling; every tooltip; the seek and volume labels (value, place, not cut off); the hover look; every control within reach in each of the six player styles, and the style kept over a restart |
| `overlays` | The same sweep for the floating side panel and the search panel |
| `labels` | Every page, YouTube Music and the services menu included, at three window sizes: no text cut off, no overlapping tooltips |
| `navigate` | The service switcher by pointer, keyboard and shortcut, history across services, sidebar sections and rail, Settings, the Now Playing drawer, Escape order |
| `sidebar` | Every sidebar style, chosen in Settings: the service menu, every page of every service, a pinned album, shutting Pins, the rail, the Now Playing drawer, sign-in button, words at least 4.5:1, kept over a restart; in Spaces the two-finger swipe and the service tiles |
| `now-playing` | The five styles: their menu, quick changes, Shore's card opening for the pointer and the keyboard, where everything stands at four window sizes with lyrics, with the queue and alone, a cover in Deck playing its song, a paused page at rest, the choice kept over a restart and in Settings |
| `beat` | The liquid keeps the time of songs whose beats are known, local, from Apple Music (at 48 and 96 kHz) and from YouTube Music, as someone who nods along: every beat pushes once and about equally hard, also where the drums are silent for some beats, and the snares, kicks and hats beside the beat never do. Also how late a push is drawn, how long before it is heard the sound is known, that it is there at once after a pause and a jump, and no pulse in an ad, without a rhythm, with Reduce Motion, with the page closed or a still background. With looked-up tempos (stand-ins only): on the beat from the first one where Apple knows the beats, also after a restart, a start that waits for the beat where only a tempo is known, the right song among namesakes, and nothing asked with "Listen only". A push on every hit fails it. Needs a debug or `tooling` build |
| `beat-recorded` | The same on the starts of real songs as Apple Music's page heard them (`helpers/fake-services/apple-heard.json`: levels of 48 bands only, no sound): by when the pulse starts, that it is even from then on at the speed a head nods at and lies on the beat, none in an organ intro, and that it carries on after a jump to a quiet place. Then all of it again with Apple's beats looked up |
| `apple-seek` | Seeks with a MusicKit that never answers, answers late or does nothing: one, five quick ones, while paused, into the next song and to the end; the volume always comes back; the plain notice when one really fails |
| `apple-lossless` | Apple Music through the Music app, with a stand-in for its helper that takes as long as Music does and whose sound says its own place: off until switched on, lyrics within 30 ms of the sound, waiting in a hitch, lost captures and late news, seeks, quick presses, pause, the next song without a gap and by Next, the last of several choices, a helper that dies, and that it is let go at quit. The real helper is never used by flows; it would play in the listener's own Music app |
| `lossless-helper` | The helper's own code (`main.swift`) with a made-up Music in place of the Music app (`fake-music.swift`): each quick way of asking Music gives way to the older one when Music does not do as asked (`FAKE_MUSIC` names what it gets wrong), the end of a song, and the app with that helper |
| `library` | Scan, tabs, artist page, search (it shows Songs, but not over a page picked before it lands), album pin, filter and sort, the empty library |
| `playback` | Play, a steady Pause button while a song starts (always in a real window), a slow song never holding up a newer choice, Space, repeat, volume and mute, natural advance, the queue, the missing-file notice |
| `restart` | Quit flush, restore, single instance. `--break no-restore` is its negative control |
| `playlists` | Favourites and Apple Music playlists. Set `CADENCE_FAKE_CATALOG=1` for the local fixture |
| `youtube` | YouTube Music against a made-up service: sign-in cancelled, finishing by itself and signing out while a song plays, the seek bar with an ad in front, the library, a 230-song list, search, artist, album, failed and unreadable replies with Try again, the "Playing from" button |
| `cache` | Warm disk-cache restart and offline retention, owner-only permissions and zero leaked tokens, sign-out purge and account-switch isolation, corrupt cache recovery, Settings Clear cache, and Play / uniform Shuffle / Add to queue on partly loaded streaming playlists |
| `zoom` | The zoom keys step by step up to what the window has room for, no cut-off text at 175% and 50%, the Settings row, the keys while typing, a small window holding the zoom back, and the zoom kept over a restart |
| `covers` | Every look of the album covers, chosen in Settings, wide and narrow: covers under the page title's edge, words at least 4.5:1, the disc plays in place, the artist's name and the cover lead on, kept over a restart |
| `light` | The light behind the pages, read from pictures of the window: colour in every part of every page, corners included, and calm far from the cover, none in the sidebar, 4.5:1 for every text on it, and that it moves with the music only. `helpers/pixels.mjs` compares pictures and measures contrast |
| `light-scroll` | No part of the light behind an album is lost when it is scrolled out and back with a rest, a resize or a zoom in between |

Options: `--window` uses real background windows instead of Rune's headless host. Run it once before calling work done: timing differs there, and it has caught a bug the headless host never showed. Checks that read `Live` values (written with `t.checkLive`) stand still when another window covers the app, as T3 Code does here: they are listed as `--` and counted as NOT JUDGED, so a `--window` run never replaces the headless one. `--jobs N` (default 4) sets how many run at once; use 1 or 2 while the user is gaming. `--no-build`, `--bin <path>`, `--music <dir>`, `--json`, and `--run-dir <dir>` or `--keep-run-dir` to keep the results of a passing run.

Signed-in Apple playlists are checked by hand with `apple-session-copy`; see features/03 and 11.

`t.app({ fake: {} }, …)` puts made-up Apple Music and YouTube Music services behind the shipped sidecar (`helpers/fake-services/`): the adapters, their hidden pages, cookies and sign-in window are real, nothing leaves the Mac and no window appears. Pass `{ slow: true, accounts: { apple: "ada", youtube: "ada" } }` for realistic measured network delays and pre-seeded accounts; `app.signedInToYouTube()` skips to a signed-in account; `app.fake("fault", { match, as: "offline" | "busy" | "redesign" })` breaks the next matching reply. `{ drums: true }` gives Apple Music's and YouTube Music's songs and ads a beat instead of silence, `recorded: [names]` makes Apple Music's analyser hear those recordings, and `app.fake("seeks", { next: ["unanswered" | "lost" | "slow", …] })` says what its next seeks do.

`t.app({ rhythm: <file> }, …)` makes the app write a line of JSON whenever the liquid has moved: the place in the song, its tempo and drift, how many beats have pushed, the last one with its strength, the surge now and how far the liquid has flowed (`CADENCE_RHYTHM`). No new lines means that it stands still.

For repeatable latency, streaming, memory, idle CPU, and warm-restart A/B measurements across Apple Music, YouTube Music, and Local:

```sh
node .agents/skills/verify-cadence-native/helpers/cadence-native-verify speed --runs 5 --bin <new-bin> --sidecar <new-sidecar> --against-bin <base-bin> --against-sidecar <base-sidecar>
node .agents/skills/verify-cadence-native/helpers/cadence-native-verify speed --live --runs 3 --sidecar <new-sidecar> --against-sidecar <base-sidecar>
```

### When you fix or add something

Verify it end to end here. Do not add a unit test for a bug that was just fixed.

1. Reproduce it with a flow first. Prefer, in this order: a generic check in `helpers/ui-checks.mjs` pointed at one more place, one more page or overlay in a sweep (`labels`, `overlays`), then a new `t.check` in the flow that owns the area.
2. Confirm that the check fails on the broken app and passes on the fixed one. A check that cannot fail proves nothing.
3. Wait for the state a step leads to with `app.until` or `app.holds`, never for a fixed time. `app.click` already waits for its target to be visible and still, and moves the pointer there first.
4. Keep the whole run near 10 s. Every check prints its time, so a slow one is easy to find.

If a bug got past the flows, ask which generic check would have caught it, and add that one.

## Explore: random use, checked against promises

Flows check the paths someone wrote down. `explore` finds the ones nobody did: [Bombadil](https://github.com/antithesishq/bombadil) picks actions at random (clicks, keys, slides, drags, typing, resizes, restarts, and songs that are slow to load) and after every step checks the promises in [explore/cadence.spec.ts](helpers/explore/cadence.spec.ts): the app stays up, no notice appears, the song chosen last plays, toggles toggle, queue edits change exactly the rows they name, Escape closes one layer, clicks do not fall through, a restart keeps what it should, and so on.

```sh
node .agents/skills/verify-cadence-native/helpers/cadence-native-verify explore                      # 2 minutes, 4 apps at once
node .agents/skills/verify-cadence-native/helpers/cadence-native-verify explore --time 3m --jobs 8    # about 4,000 actions
node .agents/skills/verify-cadence-native/helpers/cadence-native-verify explore --replay <trace.bin>  # again, with a screenshot per step
```

Each run gets its own silent offscreen app, throwaway profile and copy of the music folder. YouTube Music is the made-up one. Pickers, sign-in, Apple Music, phone sync, output devices and removing the music folder are off limits. It exits 0 when nothing broke. Otherwise it prints each broken promise once, cut down to the fewest steps that still break it (`--shrink-time`, default 60 s each; `--no-shrink` to skip), with the command that replays it. Other options: `--run-time` (default 20 s per app), `--no-build`, `--bin`, `--run-dir`. Bombadil 0.9.0 is downloaded once into `native/target/bombadil/` and checked against its SHA-256.

Run it after playback, queue or UI changes, with `--jobs 1` or `2` while the user is gaming.

Triage each finding before fixing anything. About half of the first ones were the rule's mistake, not the app's:

1. Read the steps, or replay them and look at the screenshots. `bombadil trace <file> --json` gives every state the rules saw.
2. Decide whose mistake it is. The promise must follow from the feature map or the control's own label. Typical rule mistakes so far: reading a state from before the press instead of the label at the press, a deadline shorter than the gap between two looks, judging a screen that was still moving, and a guess at how search matches.
3. A rule mistake: fix the rule, and keep it able to fail.
4. An app bug: fix the cause, then run `explore` again. If a flow can pin the behaviour down cheaply, add the check there too.

## Gotchas that look like app bugs

- **A covered window does not redraw.** Rune pauses live updates while the window is occluded, and this Mac runs T3 Code full-screen. Answers from the network (catalog pages, search results, `Load more`) then sit in state and show `Loading…` or nothing until a frame is requested. Call `drive … wait --frame <current+3>` after an action before reading the tree; the flows do this themselves. Two earlier "bugs", Apple Library stalling at 50 and an album from search showing no tracks, were this.
- **A covered window keeps part of its layout at the old size after a zoom.** The viewport changes, but the stage's rects stay put until the window shows again; then they are right in the first frame. Do not click by position there: use `clickSemantic`. The client converts the tree's zoomed points to window points by itself, provided it connected at 100%.
- **A headless window at rest does not redraw on backend news.** Rune's headless host wakes the app's loop but draws nothing until asked, so a finished load or a pause can look stuck; real windows draw within about 0.1 s. `until`, `holds`, `nextFrame` and `drive … wait` ask for frames. Never read `tree()` after a plain sleep. A `playlists` timeout at "Loading Browse" and an Apple Music song that "stayed paused" were this.
- **Headless Tab reaches everything, a real window only what the app allows.** macOS lets Tab visit text fields only unless the app opts in (`tab_visits_controls`). Headless passed while the real window failed, so run `flow navigate --window` after keyboard changes.
- **`Load more` is below the fold.** Library pages end with a `catalog-library-more` button (Electron has the same button, no infinite scroll). Scroll to it with `wheel`, or the real click lands outside the window.
- **Lyrics rest while covered.** Use `launch --offscreen` (Rune's headless host, never occluded) for lyrics loading, follow/seek and timing. It proves behaviour only; layout and paint claims still need a real window or release scene tests. Lyrics sidecars (`Song.lrc`) are indexed during the library scan, so create them before the first launch.

## Launch

### Native real window

```sh
node .agents/skills/verify-cadence-native/helpers/cadence-native-verify launch \
  --app native \
  --music test/fixtures/library \
  --run-dir verify-runs/native/run-native \
  --size 1280x820
```

- Launches `native/target/debug/cadence-native --inspect-socket <tmp-sock> --inspect-background` (do **not** pass `--realtime`, which runs Rune offscreen instead of opening a real window).
- Exports `CADENCE_USER_DATA=<fresh tmp dir>`, `CADENCE_SILENT=1`, `CADENCE_SIDECAR_ELECTRON`, and `CADENCE_SIDECAR_SCRIPT`. When `--music <dir>` is given, seeds `settings.json` with `library.roots` before startup; omitting `--music` tests first-run empty state.
- Optional flags: `--bin <path>`, `--user-data <dir>`, `--keep-data` (for restart-restore checks), `--mock <mode>`, `--sidecar-status` (enables `CADENCE_VERIFY_SIDECAR_STATUS` JSON snapshots).
- **Readiness:** `hello` RPC returns `backgroundLocked: true`, frame `>= 1` settles via `wait --frame 1`, and `<userData>/cadence-native-instance.lock` exists.

### Electron reference real window

```sh
node .agents/skills/verify-cadence-native/helpers/cadence-native-verify launch \
  --app electron \
  --music test/fixtures/library \
  --run-dir verify-runs/native/run-electron \
  --size 1280x820
```

- Launches `apps/desktop` in Electron with `--remote-debugging-port=<free-port> --user-data-dir=<fresh tmp dir>`, `CADENCE_USER_DATA=<fresh tmp dir>`, `CADENCE_SILENT=1`, `CADENCE_BACKGROUND=1` (`show: false`, `dock.hide()`, `showInactive()`), and a `CADENCE_AUDIO_BIN` wrapper adding `--null-sink` to `cadence-audio`.
- **Readiness:** `cadence-app://` target answers over CDP and `document.querySelector('.sidebar')` is present.

## Drive

### Harness options evaluated

1. **Rune `--inspect-socket` + `--inspect-background` (primary for native real-window)**
   - Built into debug builds (`native/target/debug/cadence-native`; release builds require `--features tooling`, never in distributed bundles).
   - Opens a real background Metal/Cocoa window and serves semantic trees (`tree`, `tree-diff`, `find`), input injection (`tap`, `double-click`, `type`, `key`, `wheel`, `drag`, `move`/`down`/`up`, `power`), semantic clicks (`action`), window resize/appearance controls, `wait`, and compositor PNG `snap`.
   - **Rule:** Never pass `--realtime` for real-window verification — Rune enters offscreen headless mode when `--realtime` is set alongside `--inspect-socket`.
2. **macOS Accessibility (`ax-check`)**
   - Rune registers real Cocoa windows in macOS AX. `cadence-native-verify drive --run-dir <dir> ax-check` queries `System Events` by PID to prove an actual Cocoa window exists and inspect its title/count. Coarser and slower than Rune's socket tree, so use it as an OS-level window presence check rather than primary UI driving.
3. **Release scene / kept / cost tests (`native/app/src/{scenes,pages,kept_tests,cost}.rs`)**
   - Headless Rust UI tests (`scenes.rs` visual scenarios, `kept_tests.rs` retained-layer correctness & resting-window wakeup checks, `cost.rs` `frame_cost` GPU time check). Fast regression and performance gate after UI fixes, **not** a substitute for real-window parity checks.
4. **Electron reference tooling**
   - `cadence-native-verify` CDP harness is primary for driving the live desktop Electron app silently in the background.
   - Other repo scripts: `scripts/drive-app.mjs` (interactive CDP runner, note Windows-specific `powershell` `SHOT` path), `scripts/shoot.mjs` + `apps/desktop/scripts/capture.cjs` (mock-mode Vite preview capture), `test/e2e/{smoke,apple-music,cdp,debug-browse}.mjs`, and `apps/desktop/test/launch.test.ts`.

### `cadence-native-verify drive` commands

Prefer stable semantic selectors (`--role`, `--label`, `--text`, `--key`, `--within`, `--nth`) over raw `--x`/`--y` coordinates:

```sh
# Query elements / semantic tree
cadence-native-verify drive --run-dir <dir> find [--role R] [--label L] [--text T] [--key K] [--within W] [--nth N] [--selector CSS]
cadence-native-verify drive --run-dir <dir> tree [--out evidence/tree.json]
cadence-native-verify drive --run-dir <dir> tree-diff [--since N]   # native only

# Click, type, keys, waits
cadence-native-verify drive --run-dir <dir> click [--role R] [--label L] [--text T] [--key K] [--selector CSS] [--within W] [--nth N] [--double] [--semantic] [--x X --y Y]
cadence-native-verify drive --run-dir <dir> type [--key K | --label L | --role R | --selector CSS] --value "text"
cadence-native-verify drive --run-dir <dir> key --name <Escape|Space|ArrowRight|k|l|q|m|...> [--cmd] [--ctrl] [--shift] [--alt]
cadence-native-verify drive --run-dir <dir> wait [--text T] [--key K] [--selector CSS] [--idle] [--frame N] [--timeout S]

# Window, appearance, wheel/drag, power, diagnostics
cadence-native-verify drive --run-dir <dir> resize --width 1280 --height 820
cadence-native-verify drive --run-dir <dir> appearance [--scheme dark|light] [--reduce-motion true|false] [--text-scale 1.0]  # native only
cadence-native-verify drive --run-dir <dir> wheel --x 640 --y 400 --dx 0 --dy -240
cadence-native-verify drive --run-dir <dir> drag --x1 X1 --y1 Y1 --x2 X2 --y2 Y2 [--dur 0.3]
cadence-native-verify drive --run-dir <dir> move|down|up --x X --y Y
cadence-native-verify drive --run-dir <dir> power --event <sleep|wake>   # native only
cadence-native-verify drive --run-dir <dir> snap --out verify-runs/native/.../evidence/shot.png
cadence-native-verify drive --run-dir <dir> ax-check                      # native only
cadence-native-verify drive --run-dir <dir> sidecar-status
cadence-native-verify drive --run-dir <dir> eval --expr "<js>"          # electron read/probe only
```

## Evidence

- Store every run under `verify-runs/native/<timestamp>-<slug>/evidence/` (gitignored, persists across reboots; never put evidence in `/tmp` or the scratchpad).
- **Proof standards:**
  - Drive real UI actions and real user entry points — never use internal setters or test-only endpoints to skip a step.
  - Capture **before/after** state: action transcript (`evidence/transcript.jsonl` written automatically), PNG screenshots (`snap`), semantic/DOM trees (`tree`), and disk/side-effect checks (`settings.json`, `cadence-native-instance.lock`, `sidecar-status.json`).
  - For Apple Music, include both a **negative control** (paused/idle sidecar reports `anyAudible: false`, `allMuted: true`, `silentMode: true`, static position) and **positive proof** (`anyAudible: true`, `allMuted: true`, `silentMode: true`, advancing position over time).

## Cleanup

Always clean up after every run (including failed runs) so no verification windows or temp profiles linger:

```sh
node .agents/skills/verify-cadence-native/helpers/cadence-native-verify cleanup --run-dir <dir>
```

Cleanup sends a graceful quit, terminates only the recorded session PID and child processes referencing that session's temp `userData`, removes the socket, audio wrapper, and scratch `userData` (unless `--keep-data` / `--user-data` was used — remove explicit temporary `--user-data` dirs yourself once restart verification completes), and **preserves `<run-dir>/evidence/`**.

## Helpers

- [cadence-native-verify](helpers/cadence-native-verify) — the command line: `flow`, `explore`, `doctor`, `launch`, `drive`, `cleanup` and the Apple Music session commands.
- [explore/](helpers/explore) — `cadence.spec.ts` (the promises and the actions a listener can take), `driver.mjs` (performs them and reports the screen, judging nothing), `campaign.mjs` (runs, shrinks and replays).
- [flows.mjs](helpers/flows.mjs) — the flows; [runner.mjs](helpers/runner.mjs) runs and reports them; [ui-checks.mjs](helpers/ui-checks.mjs) has the checks that fit any part of the UI.
- [client.mjs](helpers/client.mjs) — one lasting connection to the app (a few ms per step), [app.mjs](helpers/app.mjs) — common Cadence steps on top of it, [session.mjs](helpers/session.mjs) — starting and stopping isolated apps. For a one-off probe, import these in a short script instead of calling `drive` many times.
- [native/scripts/bundle-macos.sh](../../../native/scripts/bundle-macos.sh) — Build an isolated test app bundle with `--out <path>` without touching `native/target/Cadence.app`:
  ```sh
  ./native/scripts/bundle-macos.sh --out /tmp/Cadence-verify.app
  ```
- [features/README.md](features/README.md) — Complete native-vs-Electron feature map and parity ledger.
