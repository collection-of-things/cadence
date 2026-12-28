# Shell & navigation

Shell and navigation encompass the window chrome controls, collapsible sidebar, service switcher (Apple Music, YouTube Music, Local Files), collapsible sidebar sections, pinned albums and playlists, browser-style back/forward history, Settings entry point, responsive window widths, and the room the app is lit by.

## Sub-features

- `shell-window-controls` renders close/minimize/maximize controls in macOS or Windows placement and operates the window `[status: match]`. Evidence: traffic lights/AX (20261216-2250-desktop-native ax-check), layout parity (20261216-1720-parity-native/electron 01 screenshots); window-control clicks covered by unit tests.
- `shell-sidebar-toggle` collapses the sidebar to the narrow icon rail and restores it cleanly `[status: match]`. Evidence: 20261216-1720-parity-native/electron (02-sidebar-closed, 05-sidebar-open) + animation checks 1458/1510/1702/1705; shell tests.
- `shell-service-switcher` shows the open service (mark, name, account) at the head of the sidebar and opens a menu of all of them; `⌘1`–`⌘3` (`Ctrl` elsewhere) open one directly. It is an icon in the narrow rail and is also in the Now Playing drawer. An amber dot marks a service that needs a sign-in `[status: intentional difference]`: Electron has a two-way segmented control. Evidence: `flow navigate` → `switcher-pointer`, `switcher-keyboard`, `switcher-shortcut-and-back`.
- `shell-service-character` gives each service its own mark, sidebar glow, page names and home layout; the song's artwork still colours the page `[status: intentional difference]`.
- `shell-sidebar-styles` lets the listener choose Classic, Neat, Spaces or Stack in Settings › Appearance; each reaches every page, wide, as a rail and in the Now Playing drawer `[status: intentional difference]`: Electron has one sidebar. Flow: `sidebar`.
- `shell-sidebar-sections` expands/collapses `Music`, `Library`, `Pins`, and `Playlists` headings and shows pinned albums + `Favourite Songs` count badge `[status: match]`. Evidence: fixed collapsed chevron pointed left and stayed dim (test a_collapsed_sidebar_section_shows_a_bright_chevron); re-verified 20261216-2320-recheck-native 01-section-collapsed.
- `shell-history` returns to the page and the service it was in, tracks visited locations in `Go back` / `Go forward` buttons without duplicating identical pages `[status: match]`. Evidence: 20261216-1720-parity-native/electron 06-history/07-back; tests.
- `shell-settings-open` opens Settings from the top bar and replaces Settings sections in-place in history `[status: match]`. Evidence: 20261216-1720-parity-native/electron 08-settings; settings nav history test.
- `shell-responsive` adapts shell layout across desktop (`1280x820`) and compact (`820x640`) sizes without clipping `[status: match]`. Evidence: fixed compact settings nav height (ui-settings tests) and compact PlayerBar inner-width breakpoints (ui-player tests); 20261216-1720 parity 08-compact-settings-after-fix.
- `shell-appearance` follows the chosen room and is dark in every system appearance `[status: native design]`. Evidence: `the_shell_surface_persists_across_resizes_and_keeps_animating` in `ui-shell`.
- `shell-page-change` fades one page out quickly and the next one in, over a light that goes on, and Back halfway goes on from what is showing `[status: native design]`. Evidence: `first_listen_and_cover_flights` with `SIDEGLOW_MOVIE`.
- `shell-sidebar-playlists` populates the open service's playlists (Apple Music or YouTube Music, when signed in) under `Playlists` alongside `Favourite Songs`, clears on switch to Local/sign-out, and retries cleanly after transient errors `[status: match]`. Evidence: fixed single-shot `playlists_asked` failure & stale platform write with generation-guarded backoff retry (`ui-shell/tests/shell.rs::sidebar_playlists_retry_after_a_transient_error`); verified all 50 signed-in Apple library playlists loading side by side in guarded Apple session copy.
- `page-light` fills every page to its corners, softer and darker away from the cover, and not the sidebar: the playing cover's colours, an album's own on its page, the room's until something has played. It moves with the music, stays in place while a page scrolls, and starts moving and taking the next cover’s colour on the click. Flows: `light`, `light-scroll`. Electron has a calmer field there. [status: intentional difference]

## How to get to it (user POV)

- Click `Minimize window`, `Maximize window` / `Restore window`, or `Close window` in the title bar.
- Click the `Sidebar` button in the top bar (or open/close via Now Playing top strip).
- Click the service at the top of the sidebar and choose one, or press `⌘1`, `⌘2` or `⌘3`.
- Click section headers (`Music`, `Library`, `Pins`, `Playlists`) or sidebar destinations (`Home`, `Sources`, `Songs`, `Albums`, `Artists`, `Favourite Songs`, pinned album rows, `Listen Now` / `Browse` / `Radio` on Apple Music, or `Explore` / `Liked Songs` on YouTube Music).
- Click `Go back` / `Go forward` in the `History` toolbar group, or click `Settings` in the top bar.

## Driving it with cadence-native-verify

Preconditions:

- Run `node .agents/skills/verify-cadence-native/helpers/cadence-native-verify doctor`.
- Launch both apps with `--music test/fixtures/library --size 1280x820` (`--run-dir` values `$RUN_NATIVE` and `$RUN_ELEC`).

- **Confirm default Local shell & capture baseline.** Run `cadence-native-verify drive --run-dir "$RUN_NATIVE" tree --out "$RUN_NATIVE/evidence/shell-home.json"` and `snap --out "$RUN_NATIVE/evidence/shell-home.png"` (and the same for `$RUN_ELEC`). `Sidebar`, `History`, `Settings`, and `Music service` switcher appear cleanly with no overlapping chrome.
- **Toggle sidebar rail.** Run `cadence-native-verify drive --run-dir "$RUN_NATIVE" click --role button --label "Sidebar"` and `snap --out "$RUN_NATIVE/evidence/shell-rail.png"`. Sidebar collapses to narrow rail while `Main navigation` icons stay interactive; clicking `Sidebar` again restores full width.
- **Collapse and expand sidebar sections.** Click `Library` section header (`click --text "Library"` or matching button) and verify `Albums`/`Artists`/`Songs` hide cleanly when expanded width is shown, then click again to restore.
- **Switch music service.** `click --key side-switcher`, `wait --key switch-youtube`, `click --key switch-youtube`. The sidebar changes to `Home`, `Explore`, `Liked Songs`, `Songs`, `Albums`, `Artists`, `Sources`; the switcher is named `Music service: YouTube Music, not signed in`.
- **Exercise history stack.** Navigate `Albums` -> `Artists` -> `Settings`, then run `click --role button --label "Go back"` twice (`Settings` -> `Artists` -> `Albums`) and `click --role button --label "Go forward"` (`Albums` -> `Artists`). `Go back`/`Go forward` disabled states match history bounds.
- **Check responsive width & light/dark appearance.** Run `resize --width 820 --height 640`, capture `shell-compact.png`, restore `1280x820`, then on native run `appearance --scheme light` -> `snap --out "$RUN_NATIVE/evidence/shell-light.png"` -> `appearance --scheme dark`.
- **Exercise window maximize/restore safely (only on isolated session window).** Inspect window bounds, click `Maximize window`, then click `Restore window` (do NOT click `Close window` until ready to end the session).

## Gotchas

- Never pass `--realtime` on native launches; real Cocoa window chrome and `ax-check` require non-realtime `--inspect-socket --inspect-background`.
- In native narrow rail mode, collapsed sections stay mounted in the rail (`!narrow` guard in `sidebar.rs`), matching React's CSS behavior where section rows stay visible as icons.
- Navigating between Settings sections replaces the active Settings history entry rather than pushing extra history items, so one `Go back` click leaves Settings cleanly.


## Round 2: resize live bindings and frame-synced slides

- Removed the window-size re-keying (`docked-bar-{w}x{h}`, `floating-bar-{w}x{h}`, `shell-surface-{w}x{h}`). The stale live bindings seen in the background window were not a Cadence misuse: Rune skips the live latch (`LiveLane::visible` false) when a window is occluded, and the old workaround forced a remount (an initial snap) on resize. Headless tests `the_shell_surface_persists_across_resizes_and_keeps_animating`, `the_player_bar_and_volume_tip_persist_across_window_resizes`, `the_time_readout_and_seek_fill_keep_updating_after_window_resizes` prove the elements persist and the live bindings keep updating across resize steps.
- `geometry_poll` (16 ms timer wake) replaced with Rune `smooth_with(Anim::new(DRAWER))` on the layout-driving `Live`s; pointer toggles animate, keyboard (`without_motion`), reduced motion, first layout and resize snap. The panel/float mount uses Rune presence transitions with the `--ease-drawer` / `--ease-out` curves. `pointer_slides_are_frame_synced_without_timer_wakes` samples every frame at 1280 and 820 for sidebar, panel and Now Playing and asserts no per-frame timer wake; the app test `every_slide_stays_inside_the_stage_and_clear_of_the_panel` asserts the docked player bar never spills past the moving stage and the floating bar stays in the window.
- Real-window resize evidence: `verify-runs/native/20261217-0245-final-native` (elapsed time advances after several resize steps). Live colour/volume visuals in the final-state real window are blocked by the user's foreground window (test window occluded); the earlier unoccluded run `20261217-0110-vol-states` and the headless tests cover them.
- Live resize frame cost (`resize_frame_cost`, songs playing, 1280x800 -> 820x640 over 120 frames): 3.90 ms median CPU / 4.34 ms p95 with the new persistent elements; 3.75 ms / 4.29 ms with the old window-size re-keying (a temporary env-gated run). The resize rebuild dominates; the change is about correctness and display-synced motion, not per-frame cost.
