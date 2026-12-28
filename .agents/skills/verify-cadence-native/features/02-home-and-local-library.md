# Home & local library

Home and local library let the user discover local albums on `Home` (recently played, shelf grids/posters, refresh button, quick play) and browse/search/filter/sort their scanned collection across `Songs`, `Albums`, and `Artists` tabs, including empty-library folder onboarding and large virtualized lists.

## Sub-features

- `first-listen` opens on an empty profile. Skip or Escape enters empty Home. Find music and Settings › Appearance replay it. Check with `flow welcome` and the negative control on the original app. [status: intentional difference]
- `home-shelves-and-play` shows a daily album, another pick, Play, a library shelf and listening history. Check `spin-play`, `spin-next` and `spin-cover`. The mock GPU test `first_listen_and_cover_flights` checks a reversal in flight and handoff from Songs to the bar. [status: intentional difference]
- `library-tabs` switches between `Albums`, `Artists`, and `Songs` with accurate counts and persists active tab `[status: match]`. Evidence: 20261216-1720-parity-native/electron 11-Albums/Artists/Songs; no active-tab persistence in either.
- `library-empty-state` offers `Add folders` onboarding when no roots are configured `[status: match]`. Evidence: 20261216-1850-empty-native/electron empty-home/empty-albums.
- `library-roots-scan` scans seeded folders on startup and reflects live scan progress + updated track/album/artist counts `[status: match]`. Evidence: 20261216-1720 parity 13-folders-open; 500-track scan 20261216-1900 large runs (counts 0 albums · 500 songs).
- `library-search-filter-sort` filters library songs/albums/artists via `Search library` and cycles song sort modes `[status: match]`. Evidence: 20261216-1720 parity 12-search-filter (filter + Results header); no sort control on the Library page in either app. Typing on Albums or Artists shows Songs after the 250 ms debounce; a page picked before it lands stays `[status: intentional difference]` (Electron still jumps when the search was typed on another tab). Flow: `library-inline-search`.
- `library-virtual-scroll` smoothly scrolls `test/fixtures/generated` (480+ songs / many albums) with virtualized rows and zero visual gaps or UI stalls `[status: match]`. Evidence: fixed untagged rows showing a blank artist instead of Unknown Artist (test an_untagged_track_row_says_unknown_artist); re-verified 20261216-2330-recheck-large (27 rows built of 500; Electron 23 rows, 20261216-1900 large runs).

## How to get to it (user POV)

- Click `Home` in the sidebar under `Music`.
- Click `Songs`, `Albums`, or `Artists` in the sidebar under `Library` (or the tab strip on the `Library` page).
- On the `Library` / `Songs` page, type in `Search library`, click `Sort: ...`, or click `Add folders` / `Refresh`.
- Scroll the main stage vertically (`wheel`) or step horizontal Home shelves (`Scroll <shelf> back` / `Scroll <shelf> forward`).

## Driving it with cadence-native-verify

Preconditions:

- Display unlocked; for empty state run an isolated launch **without** `--music`; for seeded/virtual tests launch **with** `--music test/fixtures/library` or `--music test/fixtures/generated`.

- **Verify empty first-run library.** Launch without `--music`, press Escape, open `Albums`, run `find --text "Add folders"` and `snap --out .../empty-library.png`. Empty state prompts cleanly to add folders without errors.
- **Verify seeded Home shelves & quick play.** Launch with `--music test/fixtures/library`, run `wait --idle`, capture `home.png`, click `Refresh` (`click --role button --label "Refresh"`), then hover/click a card's `Play <album>` button (`click --role button --label "Play "` with `--nth 0` or album card play). Snapshot shows active playing track in PlayerBar.
- **Browse Library Albums, Artists, Songs tabs.** Run `click --role button --label "Albums"`, capture `lib-albums.png`; `click --role button --label "Artists"`, capture `lib-artists.png`; `click --role button --label "Songs"`, capture `lib-songs.png`. Verify track/album/artist counts and artwork thumbnails match Electron.
- **Filter and sort local library.** Focus `Search library` (`type --label "Search library" --value "<fixture token>"`), verify filtered list shrinks accurately, clear query, and click the sort control (`--label "Sort:"` or song toolbar) to confirm sort order updates.
- **Scroll large generated library.** Relaunch with `--music test/fixtures/generated`, navigate to `Songs` and `Albums`, send repeated `wheel --dy -600` events, capture mid-scroll and bottom `snap`s and `tree`, confirming virtualized rows render cleanly without stalling or overlap.

## Gotchas

- `cadence-native-verify launch --music <dir>` writes `library.roots` into the isolated `settings.json` before launch so the app scans without needing a native NSOpenPanel modal click.
- Album cards not gliding when the window width changes columns is a known **intentional difference**.
- On first Home visit with no play history, shelf sections differ slightly from post-playback Home (recently played appears after starting a track). Compare matching states between native and Electron.
