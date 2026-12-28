# Album, artist & favourites

Album, artist, and favourites cover opening local album and artist detail pages, playing or shuffling from headers, pinning albums to the sidebar, filtering/sorting album track lists, using TrackRow context menus (`Play next`, `Add to queue`, `Favourite`, `Go to Album`, `Go to Artist`, `Add to Library`), managing `Favourite Songs`, and toggling `LibraryButton` on streaming tracks.

## Sub-features

- `album-detail-play-shuffle-queue` opens a local album, plays from header or row, shuffles album tracks, and appends the album via `Add album to queue` `[status: match]`. Evidence: 20261216-1720 parity 14-album, 16-queue-appended, 17-shuffle-album; button rects equal.
- `album-pin-sidebar` pins/unpins the album (`Pin album to sidebar` / `Unpin album`) and adds/removes it in sidebar `Pins` immediately and across restart `[status: match]`. Evidence: 20261216-1720 parity 15-pinned; Unpin label/pressed state equal; persisted 20261216-2200-restore-native.
- `album-filter-sort` reveals/uses `Filter songs` and `Sort: ...` on the album track list (`TrackListToolbar`) `[status: match]`. Evidence: fixed Escape/blur not closing the filter and filter/sort leaking across album visits (tests album_sort_cycles_and_filter_narrows, album_filter_and_sort_reset_when_the_page_is_reopened); re-verified 20261216-2320-recheck-native.
- `track-row-context-menu` opens `More actions for <title>` menu (or right-click) with `Play next`, `Add to queue`, `Favourite` / `Remove from favourites`, and on catalog rows `Add to Library` / `Go to Album` / `Go to Artist` `[status: match]`. Evidence: fixed extra star icon in the menu (removed); Play next/favourite/Escape verified 20261216-1720 parity 18-track-menu and 20261216-2320-recheck-native 02-track-menu.
- `local-artist-page` opens an artist page from `Artists` (or track artist link): a header with the first album's cover, `Play`/`Pause` (`artist-play`), `Shuffle <name>`, then the albums shelf and `Songs`. Scrolled past the buttons, the top bar shows the name with its own `Play`/`Pause` (`hero-bar-play`) `[status: differs by design]`, see `native/AGENTS.md`. Evidence: `flow library` checks `library-local-artist-page` and `library-local-artist-header`.
- `favorites-page-and-badge` updates Favourite Songs from the row star, menu and player. A favourite stays marked on the left. Hover and keyboard focus show the empty star [status: differs by design]. Evidence: `flow playlists` checks `row-favourite-toggle` and `favorites-add-play-unfavourite`.
- `credit-links` opens the artist or album named in a mixed song list, album header, card or player while keeping playback unchanged [status: differs by design]. Evidence: `CADENCE_FAKE_CATALOG=1` with `flow playlists library player-bar`, including the second artist on a song with two credits.
- `library-button-streaming` shows save/saved state on streaming tracks in PlayerBar or catalog lists (authenticated/mock streaming track required) `[status: partial]`. Evidence: local tracks correctly omit LibraryButton; a signed-in library playlist (`BALLIN`) shows `In your library` in both apps and catalog album `2093` shows `Add to Library`. The click itself (a live account mutation) is deliberately not exercised so the user's library stays untouched.
- `catalog-playlist-detail` loads and displays catalog and library playlist detail pages (artwork, curator, one line of facts with the kind, the count or `First N songs`, and the total time, Play/Shuffle/Add to queue/Add to Library, track list, filter/sort, reopening/switching playlists, loading/empty/error states) `[status: match]`. Evidence: fixed stale `Rc::as_ptr` `detail_shown` cache, infinite error retry loop, duplicate track key collisions (virtualized `detail-row-{row}-{id}`), Local-platform detail loading, and empty library playlist 404 (`ui-catalog/tests/catalog.rs`, `apps/desktop/test/apple-catalog.test.ts`); re-verified across 7 real Apple library playlists (`BALLIN` 118 songs, `BB/ANG3L`, `BRAT`, `E•MO•TION`, `CARTI` 58 songs, `Chelsea Wolfe`, `Favourite Songs` `p.ddUzp9qmoW`) plus unauthenticated Browse playlists (`Essential Christmas`, `Holiday Hits`) side by side with Electron and in scripted `cadence-native-verify flow playlists`. Second pass (signed-in session copy, native vs Electron): the sidebar lists the same 50 library playlists in the same order in both apps, also when native starts already on Apple Music; `BALLIN` shows 118 songs and `7:21:38` in both; Apple Library → Playlists shows 50 cards and, after scrolling to `Load more` and pressing it, 52 in both apps (the account has 52). Playing `CARTI` from its detail page played muted (`allMuted`, `anyAudible`). Opening an album from the Spotlight panel, from the full results page and via Back all rendered tracks.
- `catalog-album-detail` loads and displays catalog and library album detail pages with the sleeve and its record, facts, actions, track list, filter/sort, and loading/empty/error states `[status: match]`. Evidence: verified live signed-in catalog album (`Area 51`, 10 tracks, `Add to Library` button, track context menus) plus `ui-catalog` unit/integration tests.
- `catalog-track-links` opens album or artist from a catalog TrackRow's `Go to Album` / `Go to Artist` menu items (`SongLinks`) `[status: match]`. Evidence: verified catalog TrackRow context menu (`Play next`, `Add to queue`, `Add to Favourite Songs`, `Go to Album`, `Go to Artist`) and clicked `Go to Artist` from `p.ddUzp9qmoW` navigating to `Argy` artist page (`hasPlayTop: true`, 10 songs, 10 cards).

## How to get to it (user POV)

- Click an album card on `Home`, `Albums`, or `LocalArtistView`.
- Inside an album page: click `Play`, `Shuffle album`, `Add album to queue`, `Pin album to sidebar`, `Filter songs`, `Sort: ...`, or double-click / click a track's play button.
- Click `More actions for <title>` on any `TrackRow` (or right-click the row).
- Click an artist card in `Artists` to open `LocalArtistView`.
- Click `Favourite Songs` in sidebar `Playlists`.

## Driving it with cadence-native-verify

Preconditions:

- Real windows launched for both native and Electron with `--music test/fixtures/library`.

- **Open and exercise Album view.** Click `Albums`, click the first album (`click --label "Open "` with `--nth 0` or specific album title), run `snap --out .../album.png`. Click `Pin album to sidebar`, verify album appears under sidebar `Pins` (`find --within Sidebar` or `tree`), click `Unpin album` to restore.
- **Filter & sort album tracks.** Click `Filter songs`, type a partial track title, confirm filtered row count drops; clear filter, click `Sort: ...` to cycle sort mode and confirm row order updates.
- **Shuffle & append album to queue.** Click `Add album to queue`, open Queue (`click --role button --label "Queue"`), confirm tracks are appended; click `Shuffle album`, confirm shuffle active and playback starts.
- **Drive TrackRow menu.** Open `More actions for <track>` on a row, run `snap --out .../track-menu.png` (check menu positioning, Escape dismissal, and items), choose `Play next`, verify queue position 2 updates to that track, then reopen menu and toggle favourite, checking `Favourite Songs` sidebar count increments.
- **Verify LocalArtistView & Favourite Songs.** Open `Artists`, select an artist, capture `artist.png`, click `Shuffle <artist>`, then open `Favourite Songs`, capture `favorites.png`, click `Shuffle favourites` and verify playback starts from favourites.

## Gotchas

- `TrackMenu` opens upward (`menu-up`) if triggered near the bottom edge of the viewport; verify both top and bottom-of-viewport rows so portal/overlay clamping matches Electron.
- `LibraryButton` (`Add to Library`) only renders on saveable streaming routes (`apple-musickit`) when signed in; test local absence here and signed-in behavior in Feature 11.
- Pressing `Space` while inside `Filter songs` must type a space character rather than toggling play/pause (`ownsSpace`).
