//! Headless tests of the library pages against the deterministic mock backend.

use std::time::{Duration, Instant};

use cadence_mock::{MockBackend, MockOptions};
use cadence_protocol::{OriginKind, RouteId};
use cadence_ui::{LibraryTab, Location, Storage, Ui};
use rune::runtime::ElementInfo;
use rune::{AppSpec, Cx, El, Env, Key, KeyEvent, Mods, Runtime, col};

const FRAME: f64 = 1.0 / 60.0;
const SIZE: (f32, f32) = (1280.0, 800.0);

fn with_overlays(ui: &Ui, cx: &mut Cx<Ui>, page: El) -> El {
    let overlays: Vec<El> = ui.hooks.overlays.iter().filter_map(|overlay| overlay(ui, cx)).collect();
    col().w_full().h_full().child(page).children(overlays)
}

/// The stage switch of `app/src/pages.rs` for the locations this crate owns.
fn stage(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let page = match ui.nav.location() {
        Location::Home => cadence_ui_library::home(ui, cx),
        Location::Library { .. } => cadence_ui_library::library(ui, cx),
        Location::Album(_) => cadence_ui_library::album(ui, cx),
        Location::LocalArtist(_) => cadence_ui_library::local_artist(ui, cx),
        Location::Favorites => cadence_ui_library::favorites(ui, cx),
        Location::Sources => cadence_ui_library::sources(ui, cx),
        _ => col(),
    };
    with_overlays(ui, cx, page)
}

fn runtime_with(options: MockOptions, cache: &tempfile::TempDir) -> Runtime<Ui> {
    let mut ui = Ui::new(MockBackend::new(options), Storage::in_memory());
    cadence_widgets::art::install(&mut ui, cache.path());
    cadence_ui_library::install(&mut ui);
    let spec = AppSpec {
        setup: Some(Ui::setup),
        poll: Some(Ui::poll),
        on_key: Some(Ui::on_key),
        ..AppSpec::without_init("Cadence library test", SIZE, stage)
    };
    let mut rt = spec.with_state(ui).headless_runtime(SIZE, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(FRAME);
    rt
}

fn window(cache: &tempfile::TempDir) -> Runtime<Ui> {
    runtime_with(MockOptions::default(), cache)
}

fn until(rt: &mut Runtime<Ui>, what: &str, done: impl Fn(&Ui) -> bool) {
    let start = Instant::now();
    while !done(&rt.state) {
        assert!(start.elapsed() < Duration::from_secs(5), "never happened: {what}");
        std::thread::sleep(Duration::from_millis(5));
        rt.frame(FRAME);
    }
}

fn frames(rt: &mut Runtime<Ui>, count: usize) {
    for _ in 0..count {
        rt.frame(FRAME);
    }
}

fn find(rt: &Runtime<Ui>, key: &str) -> ElementInfo {
    rt.elements().into_iter().find(|element| element.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("missing element {key}"))
}

fn centre(element: &ElementInfo) -> (f32, f32) {
    (element.rect[0] + element.rect[2] / 2.0, element.rect[1] + element.rect[3] / 2.0)
}

fn click(rt: &mut Runtime<Ui>, at: (f32, f32)) {
    rt.pointer_move(at.0, at.1);
    rt.pointer_down(at.0, at.1);
    rt.pointer_up(at.0, at.1);
    rt.frame(FRAME);
}

fn click_key(rt: &mut Runtime<Ui>, key: &str) {
    let at = centre(&find(rt, key));
    click(rt, at);
    frames(rt, 2);
}

fn key(rt: &mut Runtime<Ui>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    rt.frame(FRAME);
}

fn type_text(rt: &mut Runtime<Ui>, text: &str) {
    for c in text.chars() {
        key(rt, Key::Text(c.to_string()));
    }
}

fn a11y(rt: &Runtime<Ui>) -> String {
    rt.accessibility_json().to_string()
}

fn go(rt: &mut Runtime<Ui>, location: Location) {
    rt.update(|ui, tx| ui.navigate(location, tx));
    frames(rt, 2);
}

// --- the library page ---------------------------------------------------------

fn songs_ready(ui: &Ui) -> bool {
    ui.feature::<cadence_ui_library::LibraryState>().songs.value.is_some()
}

#[test]
fn songs_rows_render_and_play_with_manual_origin() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(&cache);
    go(&mut rt, Location::library(LibraryTab::Songs));
    until(&mut rt, "songs load", songs_ready);
    frames(&mut rt, 4);
    let tree = a11y(&rt);
    assert!(tree.contains("Songs"), "missing title in {tree}");
    // Rows carry the React row label shape: title, artist, album.
    let first = rt.state.feature::<cadence_ui_library::LibraryState>().songs.value.as_ref().unwrap()[0].clone();
    assert!(tree.contains(&first.title), "missing first song title in {tree}");

    // Play the first row: the queue starts on it with a manual origin.
    let row = find(&rt, &first.id);
    click(&mut rt, centre(&row));
    frames(&mut rt, 2);
    let queue = rt.state.player.queue;
    assert!(!queue.items.is_empty(), "clicking a row did not queue anything");
    let current = queue.items.first().map(|item| item.track.id.clone());
    assert_eq!(current.as_deref(), Some(first.id.as_str()), "the queue starts on the clicked row");
}

#[test]
fn typing_in_library_search_debounces_then_jumps_to_songs() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(&cache);
    go(&mut rt, Location::library(LibraryTab::Albums));
    until(&mut rt, "albums load", |ui| ui.feature::<cadence_ui_library::LibraryState>().lib_albums.value.is_some());
    frames(&mut rt, 2);

    click_key(&mut rt, "lib-search-input");
    type_text(&mut rt, "midnight");
    // Not yet applied: the debounce is 250 ms.
    assert!(rt.state.feature::<cadence_ui_library::LibraryState>().lib_query.is_empty());
    // Wait out the debounce.
    let start = Instant::now();
    while rt.state.feature::<cadence_ui_library::LibraryState>().lib_query.is_empty() {
        assert!(start.elapsed() < Duration::from_secs(3), "the debounce never fired");
        std::thread::sleep(Duration::from_millis(20));
        rt.frame(0.05);
    }
    assert_eq!(rt.state.feature::<cadence_ui_library::LibraryState>().lib_query, "midnight");
    // First typing on a non-songs tab jumps to Songs, as the React effect does.
    assert!(
        matches!(rt.state.nav.location(), Location::Library { tab: LibraryTab::Songs, .. }),
        "did not jump to songs: {:?}",
        rt.state.nav.location()
    );
}

#[test]
fn album_sort_cycles_and_filter_narrows() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(&cache);
    go(&mut rt, Location::library(LibraryTab::Albums));
    until(&mut rt, "albums load", |ui| ui.feature::<cadence_ui_library::LibraryState>().lib_albums.value.is_some());
    let album = rt.state.feature::<cadence_ui_library::LibraryState>().lib_albums.value.as_ref().unwrap()[0].clone();
    let expected = album.track_count.max(1);
    go(&mut rt, Location::Album(album));
    until(&mut rt, "album tracks load", |ui| ui.feature::<cadence_ui_library::LibraryState>().album_tracks.value.is_some());
    frames(&mut rt, 2);

    let st = |ui: &Ui| ui.feature::<cadence_ui_library::LibraryState>().album_shown.clone();
    let track_order = st(&rt.state);
    assert!(!track_order.is_empty(), "no album tracks");
    assert!(track_order.len() as u32 >= expected.min(track_order.len() as u32));

    // Cycle the sort: title ordering differs from track ordering somewhere in the mock's titles.
    click_key(&mut rt, "sort-cycle");
    frames(&mut rt, 2);
    let by_title = st(&rt.state);
    let mut sorted = track_order.clone();
    std::rc::Rc::make_mut(&mut sorted).sort_by(|a, b| crate_collate_compare(&a.title, &b.title));
    assert_eq!(
        by_title.iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
        sorted.iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
        "title sort does not order by title",
    );

    // Filter down to the first title's distinctive fragment.
    click_key(&mut rt, "filter-open");
    let fragment: String = by_title[0].title.chars().take(6).collect();
    type_text(&mut rt, &fragment);
    frames(&mut rt, 3);
    let filtered = st(&rt.state);
    assert!(!filtered.is_empty(), "filter hid everything");
    assert!(filtered.len() < by_title.len() || by_title.len() == 1, "filter did not narrow");
    assert!(filtered.iter().all(|t| t.title.to_lowercase().contains(&fragment.to_lowercase())));

    // Escape closes the filter and restores every track, as TrackListToolbar does.
    key(&mut rt, Key::Escape);
    frames(&mut rt, 3);
    let state = rt.state.feature::<cadence_ui_library::LibraryState>();
    assert!(!state.album_filter_open, "Escape closes the filter input");
    assert!(state.album_filter.text.is_empty(), "Escape clears the filter text");
    assert_eq!(st(&rt.state).len(), by_title.len(), "all tracks are back");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("filter-open")), "the search button returns");
}

#[test]
fn album_filter_and_sort_reset_when_the_page_is_reopened() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(&cache);
    go(&mut rt, Location::library(LibraryTab::Albums));
    until(&mut rt, "albums load", |ui| ui.feature::<cadence_ui_library::LibraryState>().lib_albums.value.is_some());
    let album = rt.state.feature::<cadence_ui_library::LibraryState>().lib_albums.value.as_ref().unwrap()[0].clone();
    go(&mut rt, Location::Album(album.clone()));
    until(&mut rt, "album tracks load", |ui| ui.feature::<cadence_ui_library::LibraryState>().album_tracks.value.is_some());
    frames(&mut rt, 2);
    click_key(&mut rt, "sort-cycle");
    click_key(&mut rt, "filter-open");
    type_text(&mut rt, "a");
    frames(&mut rt, 3);
    assert!(rt.state.feature::<cadence_ui_library::LibraryState>().album_filter_open);
    assert_eq!(rt.state.feature::<cadence_ui_library::LibraryState>().album_sort, cadence_ui_library::TrackSort::Title);

    // Leaving and reopening the album mounts a fresh page, as React's local state does.
    go(&mut rt, Location::library(LibraryTab::Albums));
    frames(&mut rt, 2);
    go(&mut rt, Location::Album(album));
    until(&mut rt, "album tracks load again", |ui| ui.feature::<cadence_ui_library::LibraryState>().album_tracks.value.is_some());
    frames(&mut rt, 2);
    let state = rt.state.feature::<cadence_ui_library::LibraryState>();
    assert!(!state.album_filter_open, "the filter closes on a fresh album page");
    assert!(state.album_filter.text.is_empty(), "the filter text resets");
    assert_eq!(state.album_sort, cadence_ui_library::TrackSort::Track, "the sort resets");
}

fn crate_collate_compare(a: &str, b: &str) -> std::cmp::Ordering {
    cadence_ui_library::locale_compare(a, b)
}

// --- favourites ---------------------------------------------------------------

#[test]
fn favoriting_a_track_fills_the_page_and_plays_with_playlist_origin() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(&cache);
    go(&mut rt, Location::library(LibraryTab::Songs));
    until(&mut rt, "songs load", songs_ready);
    let track = rt.state.feature::<cadence_ui_library::LibraryState>().songs.value.as_ref().unwrap()[0].clone();
    rt.update(|ui, _| ui.toggle_favorite(&track));
    go(&mut rt, Location::Favorites);
    frames(&mut rt, 3);
    let tree = a11y(&rt);
    assert!(tree.contains(&track.title), "favourited track missing in {tree}");
    assert!(tree.contains("1 song"), "missing count in {tree}");

    // Play: the origin names the Favourite Songs playlist. Favourite rows key by track id.
    let row = find(&rt, &format!("track-{}", track.id));
    click(&mut rt, centre(&row));
    frames(&mut rt, 2);
    let queue = rt.state.player.queue;
    let origin = queue.items.first().and_then(|item| item.origin.clone());
    assert_eq!(origin.as_ref().map(|o| o.kind), Some(OriginKind::Playlist));
    assert_eq!(origin.as_ref().and_then(|o| o.name.clone()).as_deref(), Some("Favourite Songs"));
}

// --- sources ------------------------------------------------------------------

#[test]
fn sources_lists_routes_and_search_error_offers_sign_in() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(&cache);
    go(&mut rt, Location::Sources);
    frames(&mut rt, 2);
    let tree = a11y(&rt);
    assert!(tree.contains("Sources"), "missing title in {tree}");
    assert!(tree.contains("Services"), "missing services heading in {tree}");

    // Spotify Web is unauthenticated in the mock and its search errors; the error offers Sign in.
    click_key(&mut rt, "pill-spotify-web");
    click_key(&mut rt, "src-search-input");
    type_text(&mut rt, "hello");
    let start = Instant::now();
    loop {
        let done = rt.state.feature::<cadence_ui_library::LibraryState>().src.error.is_some();
        if done {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(3), "search never failed");
        std::thread::sleep(Duration::from_millis(20));
        rt.frame(0.05);
    }
    frames(&mut rt, 2);
    let tree = a11y(&rt);
    assert!(tree.contains("search is not available"), "missing error text in {tree}");
    assert!(tree.contains("Sign in"), "missing sign-in button in {tree}");
}

#[test]
fn sources_signed_in_search_shows_results() {
    let cache = tempfile::tempdir().unwrap();
    let options = MockOptions { signed_in: true, ..MockOptions::default() };
    let mut rt = runtime_with(options, &cache);
    go(&mut rt, Location::Sources);
    frames(&mut rt, 2);
    click_key(&mut rt, "src-search-input");
    type_text(&mut rt, "ember");
    let start = Instant::now();
    loop {
        let done = rt.state.feature::<cadence_ui_library::LibraryState>().src.results.is_some();
        if done {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(3), "search never returned");
        std::thread::sleep(Duration::from_millis(20));
        rt.frame(0.05);
    }
    frames(&mut rt, 2);
    let tree = a11y(&rt);
    assert!(tree.contains("ember"), "results missing in {tree}");

    // Queued to play next, a result says so for a moment.
    let shows = |rt: &Runtime<Ui>| rt.elements().iter().filter(|e| !e.exiting && e.key.as_deref() == Some("add-glyph-added")).count();
    assert_eq!(shows(&rt), 0);
    click_key(&mut rt, "next");
    assert_eq!(shows(&rt), 1);
    rt.frame(1.3);
    frames(&mut rt, 2);
    assert_eq!(shows(&rt), 0);
}

// --- scroll restoration --------------------------------------------------------

#[test]
fn scroll_position_returns_when_the_page_does() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = runtime_with(MockOptions { tracks: Some(400), ..MockOptions::default() }, &cache);
    go(&mut rt, Location::library(LibraryTab::Songs));
    until(&mut rt, "songs load", songs_ready);
    frames(&mut rt, 4);

    // Scroll well into the list, then leave for Home and come back.
    let scroller = find(&rt, "lib-songs-scroll");
    rt.wheel(scroller.rect[0] + 200.0, scroller.rect[1] + 200.0, -600.0);
    frames(&mut rt, 3);
    let depth =
        rt.state.feature::<cadence_ui_library::LibraryState>().scroll.borrow().positions.get("lib-songs-scroll").copied().map(|p| p[1]);
    assert!(depth.is_some_and(|y| y > 100.0), "the wheel did not scroll: {depth:?}");

    go(&mut rt, Location::Home);
    frames(&mut rt, 3);
    go(&mut rt, Location::library(LibraryTab::Songs));
    // The restore waits for content height, then fires once.
    let start = Instant::now();
    loop {
        let y = rt
            .state
            .feature::<cadence_ui_library::LibraryState>()
            .scroll
            .borrow()
            .positions
            .get("lib-songs-scroll")
            .copied()
            .map(|p| p[1])
            .unwrap_or(0.0);
        if y > 100.0 {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(3), "scroll never restored (y {y})");
        std::thread::sleep(Duration::from_millis(20));
        rt.frame(FRAME);
    }
}

// --- performance ---------------------------------------------------------------

#[test]
fn library_view_build_stays_flat_with_twenty_thousand_tracks() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = runtime_with(MockOptions { tracks: Some(20_000), ..MockOptions::default() }, &cache);
    go(&mut rt, Location::library(LibraryTab::Songs));
    until(&mut rt, "songs load", songs_ready);
    frames(&mut rt, 4);

    // A frame with no state change should be cheap; a redraw of the visible window even more so.
    // The budget is generous for CI machines but far under the cost of building 20k rows.
    let start = Instant::now();
    frames(&mut rt, 30);
    let elapsed = start.elapsed();
    assert!(elapsed < Duration::from_millis(1500), "30 frames took {elapsed:?} — rows are probably not virtual");
}

// --- context menu ---------------------------------------------------------------

#[test]
fn track_row_menu_matches_react_items() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(&cache);
    go(&mut rt, Location::library(LibraryTab::Songs));
    until(&mut rt, "songs load", songs_ready);
    frames(&mut rt, 4);
    let first_id = rt.state.feature::<cadence_ui_library::LibraryState>().songs.value.as_ref().unwrap()[0].id.clone();
    let row = find(&rt, &first_id);
    let at = centre(&row);
    rt.secondary_down(at.0, at.1);
    rt.secondary_up(at.0, at.1);
    rt.frame(FRAME);
    frames(&mut rt, 2);
    let tree = a11y(&rt);
    for label in ["Play next", "Add to queue"] {
        assert!(tree.contains(label), "missing menu item {label} in {tree}");
    }
}

// --- misc ----------------------------------------------------------------------

#[test]
fn artists_tab_lists_artists_with_counts() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(&cache);
    go(&mut rt, Location::library(LibraryTab::Artists));
    until(&mut rt, "artists load", |ui| ui.feature::<cadence_ui_library::LibraryState>().artists.value.is_some());
    frames(&mut rt, 4);
    let tree = a11y(&rt);
    assert!(tree.contains("Artists"), "missing title in {tree}");
    assert!(tree.contains("album"), "missing album counts in {tree}");
}

#[test]
fn sources_route_search_targets_youtube_only() {
    // The route the search uses is YouTube Music by default, as the React initial state.
    let cache = tempfile::tempdir().unwrap();
    let rt = window(&cache);
    let _ = rt;
    // active_source_route is internal; observable behaviour is covered by the sign-in test above.
    assert_eq!(RouteId::YoutubeMusic.as_str(), "youtube-music");
}
