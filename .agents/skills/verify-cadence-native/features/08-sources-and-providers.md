# Sources & providers

Sources and providers cover the `Sources` page (adapter status cards for Apple Music, Spotify, YouTube Music, capability chips, collapsible `Details` disclosure, inline streaming catalog search with route pills `Play` / `Play next`, Sign in / Sign out triggers), TopBar instant Spotlight-style search & recents dropdown, `SearchPage`, and Apple platform catalog views (`Listen Now`, `Browse`, `Radio`, `Apple Library`, `Detail`, `Artist`).

## Sub-features

- `sources-route-cards` displays all streaming routes with status dot/sentence, quality line, capability chips (`Play`, `Seek`, `Prefetch`, `Catalog`, etc.), unconfirmed capabilities note, and expandable `Details` diagnostics `[status: match]`. Evidence: cards/capabilities/Details match 20261216-1720 parity 27-sources; card order differs because Electron appends capability events in arrival order; Spotify Connect native state is an intentional native implementation difference; Apple card shows initial session-not-loaded detail until the platform activates.
- `sources-streaming-search` searches streaming catalogs inline when signed into a provider, switching route pills and triggering `Play` / `Play next`, or surfaces empty/sign-in guidance `[status: partial]`. Evidence: Sources route pills (`YouTube Music`, `Apple Music`, `Spotify Connect`, `Spotify Web Player`) and `src-search-input` verified in live window; debounced search and error/sign-in paths covered by `ui-library/tests/library.rs::sources_signed_in_search_shows_results` and `sources_lists_routes_and_search_error_offers_sign_in`. Remaining gap: Spotify and YouTube Music results need a signed-in session of theirs, which must never be copied; Apple Music search itself was verified live in both the Spotlight panel and the full results page.
- `topbar-instant-search` opens TopBar search panel on focus/`Cmd+K`, displays `Recent` searches + local matches (and streaming Top Result/Albums/Songs when Apple Music signed in), supports `Clear search` and keyboard `ArrowUp`/`ArrowDown`/`Enter`/`Cmd+Enter`/`Escape` `[status: match]`. Evidence: live authenticated Apple Music instant search for `"Daft Punk"` returned `See all results for “Daft Punk”` (`search-row-all`); Escape and local submit verified.
- `search-page-results` submits search (`Enter` or `See all results`) to the full `SearchPage` route `[status: match]`. Evidence: clicked `See all results for “Daft Punk”` in live authenticated native window; SearchPage rendered 10 songs and 10 albums.
- `apple-platform-views` switches to `Apple Music` platform (`Listen Now`, `Browse`, `Radio`, `Songs`, `Albums`, `Artists`, signed-out `Sign in to Apple Music` CTA & amber dot on its mark) `[status: match]`. Evidence: live authenticated `Listen Now` (183 cards), `Browse` (40 cards), `Radio` (20 cards), `Apple Library` (4 tabs + `Load more`), plus signed-out gates verified.
- `apple-library-tabs-and-pagination` switches `Songs`/`Albums`/`Artists`/`Playlists` tabs in `Apple Library`, shows song counts, supports `Load more` (`nextOffset`), and handles loading/empty/error/signed-out states `[status: match]`. Evidence: fixed infinite retry loop on error (`ui-catalog/tests/catalog.rs::catalog_detail_and_library_errors_do_not_retry_in_an_infinite_loop`) and empty-state flash on tab click; verified live authenticated `Songs` (50 rows), `Albums` (50 cards), `Artists` (50 cards), and `Playlists` (50 → 52 cards via `Load more`, button hides when `next_offset` is `None`).
- `apple-artist-page` displays the catalog artist page: a header with the artist's photograph, `Play`/`Pause` (`catalog-artist-play`), Shuffle and station; `Latest Release` beside `Top Songs` (`Show all`); `Discography` with `Albums` / `Singles & EPs` / `Live` / `Compilations` chips; `Artist Playlists`, `Similar Artists`, `Appears On` and the biography (`Read more`). What was opened on it is still open after Back `[status: differs by design]`, see `native/AGENTS.md`. Evidence: `flow playlists` checks `catalog-artist-page` and `catalog-artist-choices` drive it against Apple's public catalogue, signed out; pixels from the `apple-artist` and `apple-artist-wide` scenes.
- `apple-radio-stations` lists radio station cards on `Radio` (`Listen to <name>`) and starts station playback on click `[status: match]`. Evidence: verified 20 station cards on live `Radio` page; clicking `Listen to Apple Music 1` (`station:ra.978194965-open`) queued `apple-musickit:station:ra.978194965`.
- `provider-spotify-connect` exposes Spotify Connect (`spotify-librespot`) native in-process route capabilities, credentials/sign-in state, and PCM graph handoff `[status: partial]`. Evidence: route pill (`pill-spotify-librespot`), `Details`, and `Sign in` button verified in live `Sources` page; authenticated Spotify playback blocked: needs the user's Spotify login, and Spotify sessions are never copied.
- `provider-spotify-web` reports Spotify Web Player (`spotify-web`) honestly as `unavailable` when DRM/EVS is not configured `[status: partial]`. Evidence: route pill (`pill-spotify-web`) and `Details` verified in live `Sources` page; unauthenticated search error covered by `ui-library/tests/library.rs`.
- `provider-youtube-music` is a service of its own: see [Feature 12](./12-youtube-music.md). Its card here signs in and out.
- `catalog-streaming-and-cache` streams long Apple Music and YouTube Music playlists from an immediate card-header preview + first 25 songs, loads Home/Browse/Radio sections in parallel, keeps a bounded 64 MB disk cache (16 MB catalog + 48 MB artwork, private `0700`/`0600` files, no tokens) with quiet SWR refresh and instant warm reopen, isolates accounts on sign-out/switch, and supports Play, uniform cross-page Shuffle, and Add to queue on partly loaded lists `[status: intentional difference]`. Evidence: `flow cache` (10/10 headless and `--window`) and `cadence-native-verify speed` (5-run release A/B + 3-run live signed-out A/B).

## How to get to it (user POV)

- Click `Sources` in the sidebar (under `Music` in Local mode, or `Library` in Apple mode).
- Inside `Sources`, click a route's `Details` toggle, `Sign in` / `Sign out`, streaming route pill, or type in `Search streaming catalog`.
- Focus the TopBar search box (`Search your music` / `Search Apple Music`) or press `Cmd+K`.
- Click `Apple Music` in the service switcher (`⌘1`) to browse `Listen Now`, `Browse`, `Radio` and the library.

## Driving it with cadence-native-verify

Preconditions:

- Real windows launched with `--music test/fixtures/library` (offline/unauthenticated checks work here; authenticated Apple Music tests live in Feature 11).

- **Inspect Sources page & capabilities.** Click `Sources` (`click --role button --label "Sources"`), wait for `Services` heading, run `snap --out .../sources.png` and `tree`. Confirm route cards render with capability chips, status indicators, and `Details` buttons match Electron's layout and text.
- **Expand route Details disclosure.** Click `Details` (`click --role button --label "Details" --nth 0`), confirm diagnostics expand and label updates to `Hide details`; click again to collapse.
- **Exercise TopBar instant Spotlight search (Local).** Focus TopBar search (`key --name "k" --cmd`), capture empty/recent state (`search-empty.png`), type a fixture track or artist query (`type --value "<token>"`), capture `search-results.png`. Press `ArrowDown` -> `Enter` to open/play result, or `Escape` twice (first closes dropdown keeping query, second clears/blurs or check exact Electron `TopBar.tsx` behavior).
- **Test `Clear search`.** Type a query, click `Clear search` (`click --role button --label "Clear search"`), confirm input empties cleanly.
- **Inspect signed-out Apple platform state.** Open the switcher (`click --key side-switcher`) and choose `click --key switch-apple`, inspect the amber dot on its mark, sidebar `Sign in to Apple Music` footer button, `Listen Now` / `Browse` / `Radio` / library signed-out gates. Capture `apple-signedout.png`.

## Gotchas

- Keep repository tests offline: do **not** sign in or send live requests to external providers in unauthenticated parity runs (use offline/unauthenticated UI checks here, and isolated Apple session copy strictly in Feature 11).
- Check `Escape` behavior inside TopBar Spotlight search against `apps/ui/src/components/TopBar.tsx`: Escape dismisses the dropdown while keeping the search text, and arrow/Enter reopens it when dismissed.
- Check whether Native `Sources` inline streaming search + Apple catalog search bar behaves identically when signed out vs signed in.


## Round 2: Sources route order

- A fresh Electron launch (20261217-0030/0035) renders `Local files, YouTube Music, Apple Music, Spotify Connect, Spotify Web Player`, identical to native (`route-local, route-youtube-music, route-apple-musickit, route-spotify-librespot, route-spotify-web`). The different order in an earlier session came from Electron's `capabilities` store moving a route to the end on each capability update after Apple activation; native keeps the registration order. Verified in native `20261217-0245-final-native` (About/Sources screenshots).
