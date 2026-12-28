# cadence-widgets

Shared Rune controls for the native Cadence UI. Every widget is a plain function or small builder
returning `rune::El`; the state type is always `cadence_ui::Ui`.

## Installation

Use exactly one installation path:

```rust,ignore
cadence_widgets::art::install(&mut ui, cache_dir);
```

`art::install` installs both the artwork state and the shared widget/menu state. Do **not** also
call `cadence_widgets::install(ui)`. The plain `install` exists only for a test or tool that uses
menus but deliberately has no artwork cache.

Installing pushes a menu overlay hook into `ui.hooks.overlays`. Hooks are not magic: the shell must
draw those elements above the page, normally as the last children of the window root:

```rust,ignore
let mut root = el().w_full().h_full().child(page);
for overlay in &ui.hooks.overlays {
    if let Some(layer) = overlay(ui, cx) {
        root = root.child(layer);
    }
}
root
```

If the shell does not do this, `menu_button` and `context_menu` update state but no menu appears.
`cadence-ui-shell` draws this wrapper for the app.

## Widget map

| Widget | Replaces in the React app | Notes for callers |
|---|---|---|
| `Icon`, `icon`, `speaker_icon` | `icons.tsx` speaker and control glyphs | Same path data. Pass the final colour; icons do not inherit text colour. |
| `add_glyph` | `AddGlyph` | Plus/check completion glyph. Store the timed `added` boolean in the caller; the check entrance fades/scales only when `ui.moves()`. |
| `Icon::LibraryAdd`, `Icon::LibrarySaved` | `LibraryButton` glyph | Use inside `icon_button`/`round_button`; saved state is service-owned. Saved items use label “In your library”, unsaved “Add to Library”. |
| `icon_button` | `.icon-btn` / `.ctl-btn` | 32×32 quiet icon button. Pass `&Ui`; `on` uses the dynamic accent. |
| `round_button` | `.round-btn` | 34×34 quiet shell button. Pass `&Ui`; `on` uses the dynamic accent and it has an explicit `disabled` flag. |
| `capsule_button` | top-bar `.chrome-btn` capsules | 36×36 glass capsule. No persistent backdrop blur by design. |
| `button` | `.btn`, `.btn-primary`, `.btn-ghost` | `ButtonKind::{Primary,Secondary,Quiet}`. |
| `play_button` | transport `.play-pill` | 40×40 white play/pause button with hover scale. |
| `text_field` | shared text-input shell | Lens is required: `|ui| &mut ui.my_edit`. |
| `search_field` | `TopBar` search shell | Width is owned by the caller so the shell can animate it. |
| `switch` | settings/sidebar switch | Takes `&Ui` for the accent and `ui.moves()`. The knob glides with `motion::SPRING_UI` unless a shortcut made the change. |
| `segmented`, `Segment` | segmented library/settings picker | Selection state remains in the caller. |
| `select_button`, `menu_button` | select-style settings/menu trigger | Builds a 34-high select shell and opens a menu on press-down. |
| `MenuSpec`, `MenuItem` | data for `TrackRow` menus and other context menus | Supports icon, shortcut text, check, disabled, destructive, separators and a submenu chevron. Nested submenu opening is intentionally left to the caller. |
| `context_menu` | secondary-click row/card menus | Wrap any element. Opens at the pointer and focuses the first row. |
| `open_menu`, `close_menu` | custom anchored popovers | `open_menu` anchors to an existing stable element key; open it after that element has layout. |
| `DragSlider` | `SeekBar` and `VolumeControl` rails | Bind position to a `Live<f32>`. Pointer work is live-only and does not rebuild the view. |
| `SliderKind`, `SliderStep` | seek/volume geometry and keyboard steps | Volume is 76 wide in the player; steps default to arrow `.05`, page `.10`. |
| `value_from_x`, `rubber_band` | slider math in `VolumeControl` | Rubber band caps asymptotically at the supplied dimension (10 px in Cadence). |
| `TrackRow` | shared parts of `TrackRow.tsx` | Variants: `Album`, `Song`, `List`. `build(ui)` supplies artwork and accent. |
| `TrackRowVariant` | row column layouts | Use `List` for virtual library lists, `Song` for album/search-style rows, `Album` for numbered album rows. |
| `track_menu_items` | standard row menu contents | Returns `Vec<MenuItem>` so callers can append service/page actions. |
| `now_bars` | `NowBars` | Uses the default accent. `TrackRow` internally uses the dynamic `ui.theme.acc`; prefer `TrackRow` to drawing bars yourself. |
| `album_card` | Home poster card | 214×285, 3:4 cropped cover, bottom gradient and overlaid meta/title/subtitle. |
| `square_card` | shelf square media card | 168 artwork in a 188 hover well. |
| `CardActions` | what a card does | `CardActions::open(label, open)`; add `.play(play)` for the play disc over the cover. |
| `Shelf` | `Shelf` horizontal scroller | `build(ui)` reads measured edge state. Arrows appear only when the cards overflow, one layout after mount (as React measures post-mount), and disable for real at an end. The edge fade is the viewport's own mask. |
| `shelf_title` | shelf heading | Use inside custom shelf headers. |
| `page_title_row` | `.page-head` | Pass window width; it implements the responsive title sizing. |
| `section_heading` | section headings | 17 pt semibold. |
| `empty_state` | empty library/page state | Returns the outer column so a page can append its action. |
| `error_state` | error with retry | Wording is fixed to the React app: “Something went wrong”, “Try again”. |
| `skeleton` | static skeleton placeholders | Cadence skeletons intentionally do not shimmer. |
| `route_badge` | `RouteBadge` | Service-coloured uppercase pill. |
| `toggle_chip` | filter/source pills | Selected chip is solid near-white with dark ink. |
| `toolbar` | `TrackListToolbar` layout | Leading/trailing layout only; controls remain page-owned. |
| `art::artwork` | React artwork `<img>`/placeholder | Draws a cover or note placeholder, clipped to the requested radius. |
| `art::palette` | `palette.ts` | Extracts colours on the artwork pipeline and invokes the callback on the UI thread. |

## Artwork pipeline

`art::install(ui, cache_dir)` creates:

- four parked fetch worker threads;
- two parked decode worker threads;
- bounded worker channels plus a waiting queue that holds only covers on the page;
- a 64 MB disk cache for HTTPS source bytes under `cache_dir`;
- a 24 MB decoded RGBA cache keyed by `(URL, device-pixel size)`.

Important behaviour:

- A cover is requested when it first comes on screen, newest first. If the last element drawing it
  has gone before a worker starts, the job is cancelled before fetch or decode; if an element came
  back meanwhile, the cover waits again.
- A full worker queue never blocks the UI thread; the job stays in `waiting` and the next completion
  sends it. Palettes go before covers.
- A cover that some element in the tree still draws is never evicted. Each such element holds a
  token, so a cover becomes evictable as soon as its page or row has gone. The memory cap applies to
  the rest.
- A failure is suppressed for 20 seconds per URL and size class, so rebuilding or re-entering a
  view does not hammer a missing file or dead HTTPS endpoint.
- HTTPS uses the workspace `reqwest` blocking client on the fetch workers only. No network, disk or
  image decode runs on the UI thread. Tests must not use real HTTPS.
- Covers are decoded to the device pixel. A new display scale drops them all, and the elements, whose
  key contains the pixel size, ask again.
- `cadence-art://artwork/<percent-encoded path>`, `file://`, `data:` and `https://` are supported.
  Other schemes draw the placeholder.
- The installed hooks take the app's theme from the playing track's cover, at launch and on each
  track change. Without artwork, or when the cover cannot be read, the default palette returns.

## Shelf scrolling

- The rail uses Rune's native `scroll_fade` (24 px left, 36 px right, linear), a true alpha mask:
  cards fade against whatever is behind the shelf, not against a flat colour overlay.
- Arrow presses glide with `tx.scroll_to` (the standard spring; instant under reduced motion),
  80% of the viewport per step — the React rail's "cards in view less one" for Cadence's card widths.
- The rail opts into horizontal proximity scroll snap; each child gets `scroll_snap_align(Start)`.
- Edge measurements live in `WidgetsState::shelves` keyed by shelf key. Entries are tiny and never
  evicted; use stable shelf keys, not per-row ephemeral ones.

## Motion rules

Use `cadence_widgets::motion` rather than inventing curves. The important rules for screen crates:

- When mutating something from a keyboard shortcut, wrap it in `ui.without_motion(tx, ...)` as
  `crates/ui` already does for app shortcuts.
- Widgets that animate shortcut-affected state use `ui.moves()`: switch layout gets
  `motion::SPRING_UI` only when moves are allowed, and menus use no entrance transition in a
  no-motion frame.
- Slider keyboard/AT writes snap their `Live` values. Do not rebuild the slider from `on_change`;
  forward the value and call no view-state mutation. The slider already marks transactions
  `tx.live_only()`.
- `now_bars` motion is nonessential under Rune reduced-motion rules. It must exist only while the
  row is actually playing; do not keep playing rows mounted offscreen in a non-virtual list.
- Rune's `LoopSpec::scale` is uniform. The bars are narrow enough that the horizontal component is
  visually negligible, but it is not a mathematically exact CSS `scaleY` port.

## Rune gotchas hit while building this crate

- **The top-level element fills the window.** Returning a 100-wide slider directly as the root makes
  it stretch to the window. In tests and examples, put widgets in a sized/padded parent before
  clicking or measuring them.
- **Overlays are shell composition.** Menu hooks return elements, but the shell must place them.
  See Installation above.
- **Anchors need layout.** An anchored menu opened before its trigger's first committed frame has
  nowhere to anchor. Real presses cannot happen that early; tests/examples that open one
  programmatically must wait a frame.
- **Hit testing follows interactive elements, not visual intuition.** Children painted inside a
  control do not replace the parent's handler, but clipped or transparent regions can be surprising.
  Test with `Runtime::find` and pointer events, not coordinates copied from the authored layout.
- **`Tx::live_only` is not optional for scrubbing.** Without it every pointer move rebuilds the view.
  Keep transient thickness, fill offset, knob and tooltip state in `Live` values.
- **Text and flex wrapping are different builders.** `.wrap()` is for text; use `.flex_wrap()` for a
  row of controls. Use `.truncate()` for one-line titles, `.wrap()` for body copy, and fixed heights
  or `single_line()` where the React CSS uses `white-space: nowrap`.
- **Focus is data.** Every control needs a stable key, role and label; keyboard menu behaviour comes
  from `focus_group`, focusable rows and `tx.focus_when_shown` when opening.
- **Clone `MenuSpec`/actions, not rows.** Actions are shared `Rc`s. This keeps context-menu data
  cheap when virtual rows appear and disappear.
- **Shelf arrows are measured, not guessed.** The first frame has no arrows; a layout observer
  measures overflow and rebuilds exactly once when an edge answer flips (never per scroll frame).
  Do not read arrow presence as a bug in one-frame `--snap` renders — use `--at 0.3` or later.
- **Poster cards carry their own `ml(10)`.** In the React shelf the first poster is offset 10 px
  and later ones 4 px via a sibling rule a Rust builder cannot see. `album_card` always uses the
  first-card 10 px, so adjacent posters sit 2 px wider apart than the CSS. If a design needs exact
  spacing, wrap the cards rather than editing the card.
- **Do not call widget install twice.** `Ui::install` panics when a feature type already exists.

## Verification

Useful commands from `native/`:

```sh
cargo clippy -p cadence-widgets --all-targets -- -D warnings
cargo test -p cadence-widgets
cargo fmt -p cadence-widgets --check
cargo run -p cadence-native -- --scene home --snap /tmp/home.png --size 1280x800 --scale 1 --at 5 --realtime
```

The scenes are the app's own (`app/src/scenes.rs`). `--at 5 --realtime` waits for covers, which
decode on a worker, and for the palette to settle; a one-frame snapshot can correctly show
placeholders.
