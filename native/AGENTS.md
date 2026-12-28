# Cadence native (Rune) instructions

This branch is the Sideglow design experiment. Use Electron for behaviour
and compatibility. For appearance, follow the native choices in `DESIGN.md`.
Keep the display name in `cadence_ui::NAME`. The bundle script reads it from
there. Keep internal names, app data, the bundle identifier and Bonjour intact.

## Layout

| Crate | What it owns | Ports |
|---|---|---|
| `crates/protocol` | Types, `RouteAdapter`, `Backend` | `packages/protocol` |
| `crates/settings` | `cadence-settings.json`, atomic writes | `settings-store.ts` |
| `crates/coordinator` | Coordinator, queue ops, saved playback state | `apps/desktop/src/coordinator` |
| `crates/engine` | In-process `cadence_audio`, local route | `apps/desktop/src/audio`, `local-route-adapter.ts` |
| `crates/library` | `library.db`, scanner, watcher, thumbnails | `apps/desktop/src/library` |
| `crates/lyrics` | Lyrics sources and all lyric timing logic | `apps/desktop/src/lyrics`, lyric logic in `apps/ui/src/components` |
| `crates/remote` | Phone LAN server, pairing, mDNS | `apps/desktop/src/remote` |
| `crates/system` | Media keys, Now Playing, sleep/wake, single instance | `main.ts`, `useMediaSession` |
| `crates/providers` | DRM sidecar client and its adapters | `apps/desktop/src/adapters/providers` |
| `crates/spotify` | librespot route | `spotify-librespot.ts` |
| `crates/music-app` | Apple Music through Apple's own Music app, for lossless; wraps the sidecar's Apple route | native's own |
| `crates/backend` | Wires the crates above into one `Backend` | `main.ts`, `ipc.ts` |
| `crates/import` | First launch: favourites, pins and preferences from the Electron window | `localStorage` |
| `crates/mock` | `Backend` with canned data | `apps/ui/src/mock` |
| `crates/ui` | `Ui` state, session actions, navigation, prefs, theme | `apps/ui/src/*.ts` |
| `crates/widgets` | Shared controls, icons, artwork | shared components and CSS |
| `crates/ambient` | The moving colours: the light behind the pages, and the liquid field behind Now Playing | `visuals/Ambient.tsx`; the liquid field is native's own |
| `crates/glass` | Liquid glass: the one material of everything that floats | native's own |
| `crates/ui-shell` | Window frame, sidebar, service switcher, top bar, side panel, notices, app-wide keys | `App.tsx`, `Sidebar`, `TopBar`, `SidePanel`, `Toasts`, `WindowControls` |
| `crates/ui-player` | Player bar, transport, seek, volume, devices, Up Next | `PlayerBar`, `SeekBar`, `VolumeControl`, `QueuePanel` |
| `crates/ui-library` | Local library pages | `HomeView`, `LibraryView`, `AlbumView`, `LocalArtistView`, `FavoritesView`, `SourcesView` |
| `crates/ui-lyrics` | Lyrics and Now Playing | `Lyrics`, `NowPlayingFull`, `wordSync` |
| `crates/ui-catalog` | Streaming pages and search | `components/provider`, `components/search`, `search` |
| `crates/ui-settings` | Settings | `SettingsView` |
| `app` | `main`: window, tray, launch order, crate wiring | `main.ts`, `App.tsx` |

## Building

```sh
cd native
cargo build -p cadence-native                                        # the app
cargo build -p cadence-native --no-default-features --features mock  # canned data, no services
scripts/bundle-macos.sh                                              # target/Sideglow.app, the slow, small `dist` build
```

There are exactly two target directories; another one costs gigabytes. Always pass `-p`, and format
one crate at a time: `cargo fmt -p <crate>` (`--all` also rewrites `services/audio`).

```sh
# crates without Rune
CARGO_TARGET_DIR=target/backend cargo clippy -p <crate> --all-targets -- -D warnings
CARGO_TARGET_DIR=target/backend cargo test -p <crate>
# crates that use Rune
cargo clippy -p <crate> --all-targets -- -D warnings
cargo test -p <crate>
# the app's own tests run on canned data, and time frames, so in release
cargo test --release -p cadence-native --no-default-features --features mock
```

## Rules

- TLS is rustls. No GPL, LGPL or AGPL dependencies. MPL-2.0 is allowed only as an unmodified
  dependency (Symphonia is one).
- Never touch the user's app, profile or audio. Do not start or stop their Cadence, do not read
  `~/Library/Application Support/Cadence*`, and do not play sound: tests use the null sink, a
  temporary directory and fake servers. No test may reach the internet or the system's Now Playing.
- The Electron app must keep building and passing its tests. `services/audio` belongs to both apps.
- Files on disk and on the wire stay compatible with the Electron app in both directions: a user
  can open either app on the same profile.
- Verify behaviour end to end with `cadence-native-verify flow` (the verify-cadence-native skill, about
  10 s), not with a unit test for each fix. When something slips through, extend a generic check
  there. `cadence-native-verify explore` uses the app at random for a few minutes and checks it
  against the promises in `explore/cadence.spec.ts`; run it after playback or UI changes.

## Where native deliberately differs from Electron

Fixes the explorer found in shared behaviour. `apps/desktop/src/coordinator/coordinator.ts` still has
the old behaviour.

- A song that is slow to load holds nothing up. Choosing another song, Next, Previous, Stop or
  removing the loading song gives that start up at once; queue edits, Repeat, Shuffle, volume and
  mute apply while it loads. Electron runs every command after the load finishes.
- A newer choice also cuts short a seek, pause or resume still waiting on its adapter.
- Picking a volume level unmutes, as the slider already shows. Electron keeps the mute.
- A play request naming a song that has left the queue meanwhile does nothing, instead of the
  "queueId not in queue" notice.
- A library search jumps to Songs only if the listener is still on the page they typed on. Electron
  also jumps from a page picked within the 250 ms debounce when the search was typed on another tab.

Apple Music lossless (Settings, Audio; off by default, macOS 26 or later): `helpers/music-bridge/main.swift` queues
songs in the Music app, mutes it with a Core Audio process tap and sends its samples to `crates/music-app`, which
plays them through the engine as the ordinary Apple Music route. Build it with `scripts/build-music-bridge.sh`.
- The helper opens Music without a Dock icon or window and quits it on its way out. A Music that already runs, or that
  the listener opens meanwhile, is a normal app: leave it running.
- Never write its sound to a file, and never change Music's own volume: that would change the samples.
- The tap follows the output device's own stream, so samples come at the device's rate and unmixed. A mixdown tap
  is always 48 kHz; it is used for Bluetooth and AirPlay only, which are not lossless anyway.
- Music does not set the device's rate, so the helper does, and gives the old one back. The song's rate comes from
  Music's log (`log stream`, administrators only). Music has two players there, `RP/XX.NN` and `RP/XX.2.NN`, which take turns;
  the one that is not heard gets the next song ready.
- After a cold start Music opens its first song in AAC and joins the lossless version a moment later, which is never
  exact. The helper keeps that try back and asks for the song again. Do not jump in a song to mend it: it repeats the AAC.
- Commands reach Music through `AMPSystemPlayerAgent`, which holds each one for 10 s until Music has connected. A Music
  that is still starting misses the agent's notification, so the helper repeats it.
- Music's player API tells the position only when its state changes. Its log tells its own clock at every start, stop and
  song change (`faqrp_…`, some 3 ms late): which place sounds at which moment. The helper puts that against its captured frames
  and sends a `place` whenever the song no longer follows from the frame before. `timeline.rs` applies each one when its
  frame is *heard*. Never count from the first sound: many songs begin with silence.
- The song's place and the status follow the output, not Music: `Buffering` while it stands still, so the lyrics rest.
- The next song is put into Music three seconds into the current one, and Next skips to it instead of asking for a new queue.
- Four quick ways of asking Music (start at a place, put the next song in early, skip to it, jump without a pause) each have an
  older one behind them. `Trust` in the helper drops a quick way for good the first time Music does not do as asked.
  `flow lossless-helper` drives the helper's own code with a made-up Music (`fake-music.swift`) that gets each one wrong.
- Until its first sound Music forgets pauses and positions, and its news of pauses and stops is often stale.
- The log names each song's rate and whether its samples are the original's 16- or 24-bit steps, times one factor
  for the whole song (Sound Check, Music's volume) (`[music-app]`).
- The real helper plays in the listener's own Music app and account. Flows use a stand-in (`flow apple-lossless`).

Native treats YouTube Music as a service of its own, which Electron's window does not. `crates/ui/src/services.rs`
lists the services with their names, colours and page words; views ask it instead of naming one, so
another service is one more entry there. History remembers the service of each page. The switcher
(`ui-shell/src/switcher.rs`) and what sets the services apart are native's own design; see `DESIGN.md`.

The artist page is native's own design, for the catalog and for the local library: a picture across
the stage (`cadence_widgets::hero_page`), then what a listener comes for, in this order: the newest
release beside the top songs, the discography by kind, playlists, similar artists, appearances and
the biography. Electron's page is a list of sections and is not its specification.

Now Playing is native's own design too: five styles in `ui-lyrics/src/now_playing/`, with the rules in
`DESIGN.md`. `plan.rs` says where everything stands for a style, a window and what is open; add or change
a layout there, and its test sweeps every window size and zoom. `covers.rs` draws the same cover elements
for all styles, so they can travel. Shore and Atrium are in `rooms.rs`, with their players in `ui-player/src/now_playing/rooms.rs`;
`melt.rs` draws their melted cover over the one that travels, once that has landed. `StageKey::arc` bends the lyrics' column. The players are in `ui-player/src/now_playing.rs`. A page tells the
field where its light and its words are with `cadence_ambient::pour`. Electron's page is not its
specification, but the lyrics' timing and word motion still are.

## Glass and the player's styles

- Everything that floats over a page is `cadence_glass::Glass`: `THIN` for a button, `BAR`, `THICK` for a
  menu or panel. `.on(el, name)` makes an element out of it, `.from(el, name, key)` opens it out of the
  element `key`, `.flowing(el, name, shape)` lets it flow whenever the number `shape` changes. Give the
  element its corners and no fill, border or shadow. Its look is in `look.rs` and `glass.wgsl`, and
  nowhere else: change the material, never one surface.
- What lies on glass uses `on_glass` for quiet ink and `glass_hover` and `glass_on` for its patches.
  Put no glass on glass. A field or pill that scrolls with a page is not glass, it has `capsule`.
- A menu is `menu::surface` with its content in `menu::contents`, which comes up after the glass. The
  layer around them must have no entrance of its own, or theirs do not run.
- `glazing.rs` runs in the ambient compositor. It copies what is painted before a piece at a sixteenth of the
  size, and only when that changed. Glass in a group that fades keeps its last picture; glass that
  arrives in one shows what the group lies on. Reduce Transparency draws it solid without looking:
  `RUNE_REDUCE_TRANSPARENCY=1` shows that.
- `crates/glass/examples/beside.rs` draws panes over any picture, to compare with Apple's own over the same one.
- The docked player is `ui-player/src/styles.rs`. `Fit::of` decides what a style shows at a width, in the order
  of worth; the rest goes on the card in `more.rs`, so that nothing is ever out of reach. A new style needs a
  `PlayerStyle`, its arm there, and its picture in `widgets/src/player_choice.rs`. Its room and how far it is from
  the edge are `metrics::PLAYER_H` and `PLAYER_INSET`; whatever must clear it uses `PLAYER_CLEAR`.
  `every_style_reaches_every_control_at_every_width` and `flow player-bar` cover it from then on.
- The sidebar's styles are in `ui-shell/src/sidebar/`, one file each; Classic is `sidebar.rs`. What they show
  comes from `kit.rs` (pages, pins, playlists, `Recent`), with the keys `flow sidebar` presses. A new style needs a
  `SidebarStyle`, its arm in `sidebar_with`, and its picture in `widgets/src/sidebar_choice.rs`.
- An `on_wheel` that lets one step of a gesture pass has lost the gesture to the scroller under it. Take the
  first step and give it back with `release_wheel_owner`, as Spaces does.
- In the docked player layout lands at once (`instant_changes`); the glass flows and the cover
  travels. A part that fades or swaps by itself asks for it with `animated_changes`.
- `film_a_journey` can scroll (`wheel=-22`), hover, and put the player in awkward states (`state=long`, `state=phone`…).

## First listen and identity

- `ui-shell/src/welcome.rs` presents the welcome only for a fresh profile or
  on request. Test it with `cadence-native-verify flow welcome`. A seeded music
  root already counts as an existing library.
- `ui/src/room.rs` stores a room separately in `cadence-ui.json`. Use
  `widgets/src/record.rs` for the mark, previews, sleeve and cover flights.
  Run `swift scripts/icons.swift` from `native` to regenerate Dock and tray art.
- Colour has one owner per thing; `DESIGN.md` says which. `Ui::accent()` and `Ui::light()` are the
  room's (the cover's while Now Playing is open), `Ui::page_light()` is the open page's cover,
  `Ui::field_light()` is what lights the pages from behind (the open page's cover, else the playing one), and `ServiceInfo` is the service's. Never read `ui.theme.acc` outside Now Playing. A page gets its
  cover's light with `cadence_widgets::art::light_page`, and `TrackRow::light` passes it to a list.
- The frame is black: `tokens().bg` for the window, `Room::frame()` and `stage()` are the same,
  `cadence_widgets::light::chosen` is the row you are on. Pages have no ground of their own: don't fill one.
  Nothing on a page stands on a tile but a cover in the styles that have one (see below). Don't draw another kind of card. Text is white with an alpha (`t1` to `t4`), so that it takes on the
  light. A sleeve without a picture is `blank`, which is opaque, or its record shows through it.
- `app/src/backlight.rs` says where the light behind each page stands (`PageLook`), `ambient/src/page.rs` moves it
  there and dims it, `page.wgsl` draws its folds in the colours that `ui/src/light.rs` finds on a cover.
  How lit the far parts are is `FAR`, `LAST` and `CALM` in `page.wgsl`, and for each page `far` in its head, `under`
  below it and `head_ends`, which goes up with the scroll.
  `MOST` in `page.rs` is the brightest that words stand on and `HEAD` the brightest there is; the text tiers are chosen
  for them, so change them together and run `flow light`, which reads the contrast from the picture. A page's
  scroller tells `Ui::scrolled` how far it is, or the light stays where rows come.
- `cadence_widgets::silk` is for pictures made of light, with a preset for each (`Silk::card`, `cover`, `window`).
- Never put `.cache()` around a shader element that can scroll. Rune keeps the parent's whole picture but draws an
  uncached shader inside it only as far as the window shows it, so a picture drawn anew while part of it is
  outside stays black there, until something else changes it. It is drawn anew after a resize, a zoom, and ten
  seconds without a frame. Only the welcome's, which always fills the window, is kept.
- Album, playlist and favourites pages are `cadence_widgets::sleeve_page`, artists are `hero_page`, the
  first card of a home page is `lead_card`, shelves take their card width from `cards::fit_side`, and grids their
  columns and width from `cards::grid`. A card is as wide as its cover.
- How covers look is a `CardStyle`. Its measures and type are in `widgets/src/card_look.rs`, what it draws in `cards.rs`,
  its picture in `card_choice.rs`. Take gaps and corners from `card_look::look(ui)`, never a number of your own, and put the
  style's slug in the version of virtual rows of cards. `flow covers` checks all of them.
- Pages stack by `History::depth` and have no ground: `ui-shell`'s stage fades one out quickly and the other in.
  Key everything beside a page's scroller. An element that arrives late, such as an artist's picture,
  otherwise moves its unkeyed siblings and mounts them anew, which loses focus and scroll.
- To start the mock build in another room, or with other preferences, put a `cadence-ui.json` such as
  `{"room":"grove"}` in a folder and set `CADENCE_MOCK_PROFILE` to it. `CADENCE_MOCK_COVERS` swaps the
  demo covers for files of the same names in another folder.
- A cover travels with `record::sleeve(cover, id)` and its record with `record::inside(disc, id)`, with
  the same id on both pages. Both ends need both: a card whose record is hidden still has an empty one,
  or the record stays behind while its sleeve flies. `Sleeve::flight` does it for a page.
- Play, the button of an empty page and the chosen tab are paper: `ui.paper()`,
  `ButtonKind::Primary(ui.paper())` and `toggle_chip`. Nothing else is.
- Put a menu's surface in `cadence_widgets::menu::layer`: the outermost element that goes decides how it
  goes. For something that folds, use `fold_glide` in a `growth` column, as the sidebar's sections do.
- To inspect the flights and the mid-flight reversal, run the release mock
  test `first_listen_and_cover_flights`. Set `SIDEGLOW_MOVIE` to a new absolute
  MP4 path to capture its rendered frames with ffmpeg. It records no audio.
- `film_a_journey` films any other clicks, 60 frames a second, from two seconds after a scene opens:
  `JOURNEY="home 10:shelf-currents-open 60:topbar-back 110" SIDEGLOW_MOVIE=<mp4> cargo test --release
  -p cadence-native --no-default-features --features mock -- --ignored film_a_journey`.
  `REDUCED=1` turns on Reduce Motion, `SCALE=2` makes a sharp film, and the key `keys` prints the keys on the page.
- `film_a_song` films Now Playing with a real file's spectrum, in time with the file's sound, and prints every
  push of a beat (`push`: beat, moment, strength) and the liquid's way (`flow`: moment, surge, distance).
  Write the spectrum down first with `cargo run --release -p cadence-engine --example spectrum -- <out-dir> <seconds> <song>`, then
  set `SONG=<out-dir>/<song>.txt COVER=<picture> STYLE=gallery|verse|deck|shore|atrium` and `SIDEGLOW_MOVIE` with `FROM` and `TO`, or `AT` for pictures.

## Performance rules

- Zero work at idle: no polling loops, no timers while paused or hidden, no repaint without a
  visible change. Park threads on a channel or Condvar.
- Never block the UI thread on disk, network, locks held across I/O, or decoding.
- Clone pointers, not data: tracks are `Arc<TrackRef>`, queues `Arc<QueueState>`.
- Bound every cache and every channel that a fast producer feeds.
- Backdrop blur is `crates/glass` and nothing else, never Rune's own `backdrop_blur`, which copies the whole
  window for each piece. Its limits: it looks at a region only when something painted there changed (every
  second step of the colour field at most), at a sixteenth of the size; a resting window looks at nothing; pieces
  that do not overlap share a look. Every state in `frame_cost`, menus opening and a 2560x1440 window at 2x
  included, stays under 8.3 ms of GPU time:
  on an Apple M6 2.7 ms at 1280x800 at 2x, 4 ms while a menu opens and 7 ms in the largest window, where
  the glass is about 0.4 ms of it. Compare before and after a change to the material.
- Continuous motion shares one clock, the ambient field's: 30 Hz in Now Playing, 15 Hz behind the pages and 5 Hz
  there while the window has no focus or nobody has touched anything for a while. A looping marker of its own needs
  `.fps(30.0)`: without it the whole window draws at the display's rate.
- The light behind the pages is one small pass into the field's texture (0.24 of the window's points). It is drawn
  while music plays and while the light is on its way to another place or colour, and not otherwise.
- The liquid field is a second small pass into the same texture, on the same clock, and runs
  only while Now Playing shows. Keep it small and blurred by design; never draw it at window size. To see it
  on real covers without the app: `cargo run -p cadence-ambient --example liquid -- out.png COVER…`.
  Only while a beat carries it is it drawn twice as often.
- The spectrum has one owner, `Ui::ear`. Whoever needs it says so with `ui.listen(Listener::…, on)` and reads its
  own place in it with `ui.next_frame`; nothing is analysed while nobody listens. `ambient/src/hearing.rs`,
  a small network with its weights in `hearing.bin`, says where beats fall and which of them a head nods on;
  `beat.rs` keeps an even clock by it; `memory.rs` knows the beats of songs heard before;
  `online.rs` looks songs up ahead of time (Apple's `Beats` catalogue request, else ReccoBeats; `CADENCE_TEMPO_API` is a stand-in for
  it, and flows always set one) and `guide.rs` pushes by that and slides onto what `beat.rs` hears; `pulse.rs`
  turns the clock's beats into surges of the flow. Never push for a single sound, however clear it is.
  `state.rs` moves the field on. The pulse is only ever speed: add to how far the liquid flows, never set its
  clock, or it jumps. `ui/src/tones.rs` picks the
  cover's core colours.
- Sound has to be known before it is heard, or the first beats after a start come late. So every source tells its
  spectrum ahead of the sound: a file's is taken where it goes into the output's ring (some 100 ms), and Apple Music's page holds
  its sound back in a delay line (`aheadMs` in `apps/desktop/src/sidecar/main.ts`, 100 ms, sample for sample the
  same sound). YouTube Music's page can only do about 40 ms. `FftFrame::at_ms` is when a frame is *heard*. With
  `CADENCE_SILENT=1` the output keeps the same ring, so silent runs have the same lead.
- `CADENCE_RHYTHM=<file>` works in the shipped app too and writes only numbers: use it before tuning anything on
  "the pulse is off" with a real service.
- A wheel step must draw from kept parts. A clip that cuts a rounded clip around it, or a shadow
  under a clip, makes Rune paint the part again; `kept_tests.rs` catches it. Pages now paint little but words over
  the field, so a frame is only drawn from kept parts where those spare a tenth of the window's painting
  (`WORTH_WINDOWS`); the tests keep everything they can.

Measure before and after. `frame_cost` times the frames of a scene, `SCROLL=1` while it scrolls, and
`STAGES=1` splits the time into update, layout, paint and encode:

```sh
SCENE=songs,albums SCROLL=1 cargo test --release -p cadence-native --no-default-features \
  --features mock -- --ignored --nocapture frame_cost
```

For memory, CPU and GPU, add the `tooling` feature to a release build and drive it without a window:
`CADENCE_USER_DATA=<empty directory> CADENCE_SILENT=1 cadence-native --inspect-socket <path>
--realtime`. That host never rests, so it shows more memory at idle than a real window.

## UI crates

Keep the existing actions, accessible names and keyboard behaviour across visual changes.
Read `DESIGN.md`
first, then `crates/ui/src/ui.rs` (state and every action), `crates/ui/src/tokens.rs`, the public
API of `crates/widgets`, and Rune's `crates/rune/README.md`, `docs/api-index.md`, `docs/memory.md` and
`docs/rust-best-practices.md` in `~/.cargo/git/checkouts/rune-*/81a5ed2`.

- Views are `fn(&Ui, &mut Cx<Ui>) -> El`. A crate's own state is one struct it gives to `Ui::install`,
  read with `ui.feature::<T>()`. `install` also fills `ui.hooks`. Add no globals.
- Everything the listener does goes through a `Ui` method.
- Use the shared widget when there is one, and change it rather than copy it. Colours, type, radii
  and measures come from `tokens()`, `font`, `radius`, `metrics` `ui.theme`, and `ui.room`.
- Load data with `ui.run(ui.backend()…)` from a `navigated`, `track_changed` or `poll` hook, never from
  a view. Keep what you asked for beside the answer, and drop an answer nobody wants any more.
  Keep the last page's data while the next loads; show a skeleton only where React does.
- The page fills the stage and scrolls by itself under the top bar and above the player bar, with
  the paddings of `.stage-scroll`. Lay out for `ui.stage_w(cx.window_size().0)`: it already has the
  width a sliding panel will leave. `@container stage` rules compare against it, `@media` rules
  against the window.
- Lists that can pass about 50 rows use `virtual_rows` or `virtual_items`. Views run on every state
  change: no sorting, filtering, formatting of whole lists or allocation per track outside the
  visible rows. Keep derived lists in your state and rebuild them when their input changes.
- The playhead, spectrum and lyric motion move through `Live` values, never by rebuilding the view.
  `ui.player.clock` has the position. Nothing runs while playback is paused or the part is hidden.
- Motion: `cadence_widgets::motion` has the curves. Give a transition no duration when `!ui.moves()`.
  Reduced motion keeps fades and drops travel. A press animates by itself; a change from a `poll`
  hook, a backend event or a `ui.run` answer lands at once unless it calls `tx.animated()`, scroll
  glides included. Screenshots do not show the difference, so test that it takes several frames.
- A colour bound with `live_fill` also needs a plain `.fill` below it. A window that was covered gives
  its motion state back and draws the plain one until the bound value changes.
- Every control has a role, the label React gives it, and a stable key. Every scroller has a key.

See your work on the real app, without a window or sound:

```sh
cargo build -p cadence-native --no-default-features --features mock
CADENCE_MOCK=demo target/debug/cadence-native --scene songs --snap songs.png --size 1280x800 --scale 1 --at 5 --realtime
CADENCE_MOCK=demo target/debug/cadence-native --scene songs --tree songs.json --size 1280x800
```

`app/src/scenes.rs` names the scenes. Check the same screen at small and large window sizes. `CADENCE_MOCK` also takes `1`, `worst` (long and missing text), `empty`, `offline`, `one`
and `many`; `CADENCE_MOCK_TRACKS=20000` makes a big library and
`CADENCE_MOCK_PLAYLISTS=200` many Apple Music playlists. `CADENCE_MOCK_ARTIST_PAGE=<file>` shows a
saved `CatalogPage` in the `apple-artist` and `apple-artist-wide` scenes.

## Code style

Plain, idiomatic Rust 2024. No `unwrap`/`expect` outside tests and provable invariants (name the
invariant). Comments state constraints the code cannot show, never what the next line does or how
the code changed. No TODOs, stubs or dead code. Error messages shown to the listener keep the Electron
app's wording.
