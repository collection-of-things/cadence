# Playback & PlayerBar

Playback and PlayerBar cover the docked bottom bar: track artwork & metadata (`Open now playing`), favourite heart/star button, transport controls (`Shuffle`, `Previous track`, `Play`/`Pause`, `Next track`, `Repeat: off/all/one`), smooth playhead & interactive `SeekBar`, knobless `VolumeControl` (stretch/settle visuals, mute/unmute, scroll-wheel or drag gain, per-route volume memory), queue & lyrics buttons, full-screen button, route badge, and error toasts.

## Sub-features

- `playerbar-transport` toggles `Play`/`Pause`, advances `Next track`, handles `Previous track` (restart at `>3s`, previous song at `<=3s`), and cycles `Shuffle` and `Repeat: off/all/one` `[status: match]`. Evidence: Play/Pause, Next, Previous and Repeat cycle (off/all/one) verified 20261216-1720 parity and 20261216-2000 lyrics runs; previous >3s logic covered by coordinator tests. The button stays on Pause while a song starts, so a quick Space or click pauses (`flow playback` → `playback-steady-start`); the engine reports buffering only after 150 ms without samples. Presses made while a slow song loads wait in line and still do what they say: Play does nothing more, and an Up Next row plays the song you picked even when another queue was on its way (`playback-play-while-loading`, `playback-up-next-while-loading`; `holdStart` in `flows.mjs` makes any local song load slowly).
- `playerbar-seek` scrubs/clicks `Seek` slider, updates elapsed time and coordinator position, and resumes cleanly without audio glitch `[status: match]`. Evidence: 50% seek 0:08 of 0:16 native vs 0:07 of 0:14 Electron; ArrowRight 5s / Shift 30s native (20261216-2000 lyrics run). The hover label shows the time under the pointer in a box that fits it, with the thicker track and the knob: `flow player-bar` → `seek-label`, `seek-hover-look`; same size and place as Electron to within 1 px.
- `playerbar-volume-knobless` drags/clicks `Volume` bar cleanly (per DESIGN.md: knobless 6/8/12px bar, stretches horizontally without vertical wobble, readout only on active drag/focus, `Mute`/`Unmute` toggle remembers level; picking a level while muted unmutes, which Electron does not) `[status: intentional difference]`. Evidence: release GPU pixel test `pixel_tests::volume_bar_pixels_match_the_react_states` passes; real-window drag + Mute/Unmute + `Ctrl+M` re-verified in scripted `cadence-native-verify flow playback`; earlier intermittent rest-readout never reproduced. The readout matches Electron's `.vol-tip` (30x20, tabular digits, centred over the value): `flow player-bar` → `volume-label`.
- `playback-slow-start` keeps a song that is slow to load (a streamed song, a file on a slow disk) from holding anything up: a newer song, `Next`, `Previous`, Up Next, `Stop` or removing it takes over at once, and Repeat, Shuffle, queue edits, volume and mute apply while it loads `[status: intentional difference]` (Electron finishes the load first; see native/AGENTS.md). Evidence: `flow playback` → `playback-newest-click-wins`, `playback-next-while-loading`, `playback-up-next-while-loading`, `playback-play-while-loading`; `explore` rules `chosenSongPlays`, `repeatGoesRound`, `shuffleToggles`, `muteToggles` and the queue edits, which allow one second even while a song is held loading.
- `playerbar-meta-actions` updates track title/artist/cover, route badge, `Add to Favourite Songs` toggle, and `Open now playing` trigger `[status: match]`. Evidence: title/artist/cover, favourite star, Open now playing re-verified in `flow playlists` & `flow playback`.
- `playerbar-playback-clock` advances playhead smoothly over real playback frames (`CADENCE_SILENT=1` null sink) and stops updating cleanly when paused `[status: match]`. Evidence: real muted local advance (`flow playback` track 1 → track 2) and real authenticated Apple Music muted playback (`flow` + guarded Apple session).
- `playerbar-surface` lies over the page without letting clicks, right-clicks, hover or scrolling through, and every control's tooltip names it `[status: match]`. Evidence: `flow player-bar` → `bar-blocks-what-is-behind`, `bar-tooltips`, `bar-tooltips-follow-state`. Play/Pause has a tooltip here and none in Electron.
- `playerbar-styles` offers six styles (Capsule, Islands, Classic, Slim, Pocket, Trail) in `Settings > Appearance > Player`, applied at once and kept over a restart. Every style reaches every control, on the bar or on the `More player controls` card, whatever the window's width `[status: intentional difference]` (Electron has one bar). Evidence: `flow player-bar` → `player-styles-reach-everything`, `player-style-kept`; `every_style_reaches_every_control_at_every_width` in `ui-player/tests/player.rs` (11 widths, nothing overlaps or leaves the bar).
- `playback-error-toasts` surfaces coordinator/adapter playback errors as dismissible toast notifications `[status: match]`. Evidence: fixed long error message overflowing `max_w(360)` and pushing `Dismiss` off-screen (`ui-shell/src/toasts.rs`); a deleted file says that it is missing, long words wrap, and the notice fits and dismisses: `flow playback` → `playback-error-toast-fits`, `playback-error-toast-dismiss`.
- `playerbar-toasts-actions` renders route badge, `Try again.` suffix for retriable errors, `Sign in` CTA for `unauthenticated` errors, manual `Dismiss`, and auto-dismiss `[status: match]`. Evidence: real deleted-file toast showed `Local files` badge, `Try again.`, and working `Dismiss` (`flow playback`); `Sign in` CTA and auto-dismiss covered by `ui-shell/tests/shell.rs`.

## How to get to it (user POV)

- Choose the player's style: `Settings > Appearance > Player`.
- Start any track from `Home`, `Library`, `Album`, `Favourite Songs`, or `Queue`.
- Click `Play`, `Pause`, `Previous track`, `Next track`, `Shuffle`, or `Repeat: ...` in the `Player` footer bar.
- Click or drag across `Seek` or `Volume`, click `Mute` / `Unmute`, click `Add to Favourite Songs`, or click the artwork/title button (`Open now playing`).

## Driving it with cadence-native-verify

Preconditions:

- Real windows launched for native and Electron with `--music test/fixtures/library` and `CADENCE_SILENT=1` (null audio sink).

- **Start playback & observe live position advance.** Navigate to `Songs` (or an album) and double-click or click Play on track 1. Wait until `Pause` button appears (`find --role button --label "Pause"`), sleep 1.5s, inspect PlayerBar text/tree before and after to verify elapsed timestamp increases while speakers remain silent.
- **Test Previous >3s restart vs <=3s back.** After advancing past ~4s (or seeking to ~10s), click `Previous track` and verify position resets near `0:00` on the same track; immediately click `Previous track` again and verify it switches to the prior track (when track >0).
- **Scrub SeekBar.** Locate `Seek` (`find --label "Seek"`), click at `x = rect[0] + rect[2] * 0.5`, verify elapsed time jumps near half duration in `snap` and `tree`.
- **Exercise knobless VolumeControl & mute memory.** Locate `Volume` (`find --label "Volume"`), drag across width (`drag --x1 ... --x2 ...`), capture `vol-drag.png` (confirm no vertical jump and readout appears only during press/drag), release and wait 300ms for settle (`vol-settled.png`), click `Mute`, confirm `Unmute` button state, click `Unmute`, confirm volume bar returns to previous level.
- **Cycle Shuffle and Repeat modes.** Click `Shuffle`, click `Repeat: off` -> verify `Repeat: all` -> click again -> `Repeat: one` -> click again -> `Repeat: off`.
- **Verify zero idle work while paused.** Pause playback (`click --role button --label "Pause"`), capture `tree` at `t=0` and `t=1s` to confirm position stops advancing and UI settles cleanly.

## Gotchas

- `docked-playerbar` is the player itself; `docked-bar` is the empty row it stands in, up to the height of the tallest style. A control that is not on the bar is on the card that `docked-more` opens, under the same key.
- SeekBar dragging on real tracks only commits cleanly when duration > 0; wait for track metadata/Play state (`Pause` visible) before seeking.
- Per-route volume curve is perceptual (`volumeLevelToGain`, `x^2` for `<=1`, up to `1.5` gain). Always verify bar fill matches between Electron and Native at 25%, 50%, 100%.
- Never test playback without `CADENCE_SILENT=1`; check `doctor` output before running audio steps.


## Round 2: volume control

- The slider's painted state (`SliderVisuals`: bar rect, fill/tip offsets, colours, tip opacity/scale/translate, stretch, hover/held/focus cells) now lives in `PlayerUi` and is reused across view rebuilds; previously every volume echo rebuilt the view and reset the bar to rest and the readout to hidden, and the drag handlers wrote stale Lives.
- Bar geometry matches `VolumeControl.tsx`/`DESIGN.md`: 6 px rest, 8 px hover, 12 px held (160 ms ease-out tween), knobless; the stretch is a wrapper scale (`live_w_frac`/`live_h_frac`/`live_offset`, origin left-centre, 10 px rubber-band cap, vertical 1-0.2k) so caps scale with the bar; fill scales with the bar; tip scale 0.92/translateY 3px at rest, 1/0 when shown, centred on the fill end; `--spring-ui` settle; readout shows only while held or keyboard-focused (`Tx::focus_visible`) and hides on release/blur.
- Test: `volume_states_match_the_react_spec_frame_by_frame` (ui-player) walks rest, hover, press, 8 px drag, far/near overdrag, return and release and checks every geometry. Evidence: native `20261217-0110-vol-states` (unoccluded, screenshots + tree), Electron `20261217-0130-vol-electron` (DOM geometry and screenshots); final-state live capture is blocked while the test window is occluded.
- Mute and volume focus rings use `tokens().focus_ring` (handoff item 3); the floating volume readout is hidden at rest in the headless floating view.
- Handoff item 1: the floating bar now starts at the docked bar's rect and widens to span the window over 340 ms `--ease-drawer`, and follows the Now Playing sidebar; test `the_floating_bar_widens_from_the_docked_bars_place`. Handoff item 2: readout hidden at rest (`floating_controls_have_exit_and_do_not_confuse_the_play_order` asserts it); the earlier unoccluded screenshots and the focus-visible gating cover the old stuck-readout case.
