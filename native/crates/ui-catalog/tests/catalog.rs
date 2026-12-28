//! Headless tests of streaming search and catalog pages against the deterministic mock backend.

use std::time::{Duration, Instant};

use cadence_mock::{MockBackend, MockOptions};
use cadence_protocol::ProviderId;
use cadence_ui::{LibraryTab, Location, Storage, Ui};
use rune::runtime::ElementInfo;
use rune::{AppSpec, Cx, El, Env, Key, KeyEvent, Mods, Runtime, col, el};

const FRAME: f64 = 1.0 / 60.0;
const SIZE: (f32, f32) = (1280.0, 800.0);

fn stage(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let page = match ui.nav.location() {
        Location::Home | Location::Browse | Location::Radio => cadence_ui_catalog::shelves(ui, cx),
        Location::Search { .. } => cadence_ui_catalog::search_page(ui, cx),
        Location::Library { .. } => cadence_ui_catalog::library(ui, cx),
        Location::Detail(_) => cadence_ui_catalog::detail(ui, cx),
        Location::Artist(_) => cadence_ui_catalog::artist(ui, cx),
        _ => el(),
    };
    col().w_full().h_full().child(cadence_ui_catalog::search(ui, cx)).child(page)
}

fn apple_options() -> MockOptions {
    MockOptions { signed_in: true, platform: ProviderId::Apple, ..MockOptions::default() }
}

fn runtime_with(backend: std::sync::Arc<dyn cadence_protocol::Backend>, cache: &tempfile::TempDir) -> Runtime<Ui> {
    let mut ui = Ui::new(backend, Storage::in_memory());
    cadence_widgets::art::install(&mut ui, cache.path());
    cadence_ui_catalog::install(&mut ui);
    let spec = AppSpec {
        setup: Some(Ui::setup),
        poll: Some(Ui::poll),
        on_key: Some(Ui::on_key),
        ..AppSpec::without_init("Cadence catalog test", SIZE, stage)
    };
    let mut rt = spec.with_state(ui).headless_runtime(SIZE, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(FRAME);
    rt
}

fn window(cache: &tempfile::TempDir) -> Runtime<Ui> {
    runtime_with(MockBackend::new(apple_options()), cache)
}

fn until(rt: &mut Runtime<Ui>, what: &str, done: impl Fn(&Ui) -> bool) {
    let start = Instant::now();
    while !done(&rt.state) {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "never happened: {what}; platform={:?} caps={:?} location={:?} lib={:?}/{:?}/{}",
            rt.state.player.platform,
            rt.state.player.capabilities.iter().map(|c| (c.route, c.state)).collect::<Vec<_>>(),
            rt.state.nav.location(),
            rt.state.feature::<cadence_ui_catalog::Catalog>().provider_library.key,
            rt.state.feature::<cadence_ui_catalog::Catalog>().provider_library.loading,
            rt.state.feature::<cadence_ui_catalog::Catalog>().provider_library.entries.len()
        );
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

fn key_mods(rt: &mut Runtime<Ui>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(FRAME);
}

fn key(rt: &mut Runtime<Ui>, key: Key) {
    key_mods(rt, key, Mods::default());
}

fn type_text(rt: &mut Runtime<Ui>, text: &str) {
    for c in text.chars() {
        key(rt, Key::Text(c.to_string()));
    }
}

fn a11y(rt: &Runtime<Ui>) -> String {
    rt.accessibility_json().to_string()
}

fn search_state(ui: &Ui) -> &cadence_ui_catalog::Catalog {
    ui.feature::<cadence_ui_catalog::Catalog>()
}

#[test]
fn home_loads_provider_shelves() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(&cache);
    until(&mut rt, "home catalog load", |ui| search_state(ui).home.value.is_some());
    frames(&mut rt, 3);
    let tree = a11y(&rt);
    assert!(tree.contains("Listen Now"), "missing Apple home title in {tree}");
    assert!(tree.contains("Recently Played"), "missing first shelf in {tree}");
    assert!(tree.contains("Your Top Songs"), "missing song section in {tree}");
}

#[test]
fn search_debounces_network_and_then_caches_the_trimmed_query() {
    let cache = tempfile::tempdir().unwrap();
    let backend = MockBackend::with_catalog_delay_ms(apple_options(), Some(60));
    let mut rt = runtime_with(backend, &cache);
    click_key(&mut rt, "catalog-search-input");
    type_text(&mut rt, "night");
    assert!(
        search_state(&rt.state).instant.values().all(|instant| instant.inflight.is_empty() && instant.cache.is_empty()),
        "network went out before the debounce"
    );

    until(&mut rt, "search answer", |ui| search_state(ui).instant.values().any(|instant| instant.cache.contains_key("night")));
    assert!(search_state(&rt.state).instant.values().all(|instant| instant.inflight.is_empty()));
    let tree = a11y(&rt);
    assert!(tree.contains("See all results"), "panel footer action missing in {tree}");
}

#[test]
fn late_answers_are_cached_without_replacing_the_newest_query() {
    let cache = tempfile::tempdir().unwrap();
    let backend = MockBackend::with_catalog_delay_ms(apple_options(), Some(160));
    let mut rt = runtime_with(backend, &cache);
    click_key(&mut rt, "catalog-search-input");
    type_text(&mut rt, "a");
    // Let the first debounce fire, then change the query while its answer is still out.
    std::thread::sleep(Duration::from_millis(70));
    rt.frame(0.05);
    type_text(&mut rt, "b");
    until(&mut rt, "both answers settle", |ui| {
        search_state(ui).instant.values().any(|instant| instant.cache.contains_key("a") && instant.cache.contains_key("ab"))
    });
    let st = search_state(&rt.state);
    assert_eq!(st.search_edit.text, "ab");
    assert!(st.instant.values().any(|instant| instant.cache.contains_key("a")), "the late answer was not cached");
    assert!(st.instant.values().any(|instant| instant.cache.contains_key("ab")), "the current answer is missing");
}

#[test]
fn search_errors_are_kept_per_query_and_shown_as_retriable() {
    let cache = tempfile::tempdir().unwrap();
    let backend = MockBackend::from_query_value(Some("offline"));
    let mut rt = runtime_with(backend, &cache);
    rt.update(|ui, _| {
        ui.set_platform(cadence_protocol::PlatformId::Apple);
        for caps in &mut ui.player.capabilities {
            if caps.route == cadence_protocol::RouteId::AppleMusickit {
                caps.state = cadence_protocol::RouteState::Ready;
            }
        }
    });
    frames(&mut rt, 2);
    click_key(&mut rt, "catalog-search-input");
    type_text(&mut rt, "night");
    until(&mut rt, "offline search failure", |ui| search_state(ui).instant.values().any(|instant| instant.errors.contains_key("night")));
    frames(&mut rt, 2);
    assert!(search_state(&rt.state).instant.values().all(|instant| instant.inflight.is_empty()));
    let tree = a11y(&rt);
    assert!(
        tree.contains("Couldn't search Apple Music") && tree.contains("network connection was lost"),
        "missing what went wrong in {tree}"
    );
    assert!(tree.contains("Try again"), "missing retry action in {tree}");
    let error = search_state(&rt.state).instant.values().find_map(|instant| instant.errors.get("night")).cloned().unwrap_or_default();
    assert!(error.contains("network connection was lost"), "unexpected error {error}");
    rt.update(|ui, _| cadence_ui_catalog::retry_failed(ui));
    assert!(search_state(&rt.state).instant.values().any(|instant| instant.inflight.contains("night")), "the search was not sent again");
}

#[test]
fn escape_first_dismisses_the_panel_and_only_then_clears() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(&cache);
    click_key(&mut rt, "catalog-search-input");
    type_text(&mut rt, "night");
    key(&mut rt, Key::Escape);
    assert_eq!(search_state(&rt.state).search_edit.text, "night", "first Escape cleared the text");
    assert!(search_state(&rt.state).dismissed, "first Escape did not dismiss the panel");
    click_key(&mut rt, "catalog-search-input");
    assert!(!search_state(&rt.state).dismissed, "a click in the field did not bring the panel back");
    key(&mut rt, Key::Escape);
    assert!(search_state(&rt.state).dismissed);
    key(&mut rt, Key::Escape);
    assert_eq!(search_state(&rt.state).search_edit.text, "", "second Escape did not clear the text");
}

#[test]
fn command_k_focuses_and_selects_the_search_field() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(&cache);
    rt.update(|ui, _| ui.feature_mut::<cadence_ui_catalog::Catalog>().search_edit.replace_text("night"));
    // What a real Cmd/Ctrl+K is: the primary modifier maps a letter to `Key::Command`.
    let mods = if cfg!(target_os = "macos") {
        Mods { cmd: true, logo: true, ..Mods::default() }
    } else {
        Mods { cmd: true, ctrl: true, ..Mods::default() }
    };
    key_mods(&mut rt, Key::Command('k'), mods);
    frames(&mut rt, 2);
    let edit = &search_state(&rt.state).search_edit;
    assert!(edit.focused, "Cmd/Ctrl+K did not focus search");
    assert_eq!((edit.anchor, edit.focus), (0, "night".len()), "the existing query is not selected");
}

#[test]
fn local_files_search_submits_to_the_songs_library() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = runtime_with(MockBackend::new(MockOptions::default()), &cache);
    click_key(&mut rt, "catalog-search-input");
    type_text(&mut rt, "midnight");
    key(&mut rt, Key::Enter);
    frames(&mut rt, 2);
    assert!(
        matches!(rt.state.nav.location(), Location::Library { tab: LibraryTab::Songs, query: Some(q), .. } if q == "midnight"),
        "local search did not submit to Songs: {:?}",
        rt.state.nav.location()
    );
    assert!(search_state(&rt.state).local_edit.text.is_empty(), "local search was not cleared after submit");
}

#[test]
fn shift_enter_opens_all_results_for_the_typed_query() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(&cache);
    click_key(&mut rt, "catalog-search-input");
    type_text(&mut rt, "night");
    key_mods(&mut rt, Key::Enter, Mods { shift: true, ..Mods::default() });
    frames(&mut rt, 2);
    assert!(
        matches!(rt.state.nav.location(), Location::Search { query: Some(q), .. } if q == "night"),
        "Shift+Enter did not open all results: {:?}",
        rt.state.nav.location()
    );
}

#[test]
fn arrow_down_starts_from_the_already_selected_first_row() {
    let cache = tempfile::tempdir().unwrap();
    let backend = MockBackend::with_catalog_delay_ms(apple_options(), Some(40));
    let mut rt = runtime_with(backend, &cache);
    click_key(&mut rt, "catalog-search-input");
    type_text(&mut rt, "night");
    until(&mut rt, "search answer", |ui| search_state(ui).instant.values().any(|instant| instant.cache.contains_key("night")));
    frames(&mut rt, 2);
    let rows = {
        let st = search_state(&rt.state);
        let route = cadence_protocol::RouteId::AppleMusickit;
        let results = cadence_ui_catalog::search::results_for(&rt.state, Some(route), &st.search_edit.text);
        cadence_ui_catalog::search::panel_rows(&results, &st.recents, Some(route))
    };
    assert!(rows.len() > 1, "the panel did not have enough rows");
    key(&mut rt, Key::Down);
    assert_eq!(
        search_state(&rt.state).active_key.as_deref(),
        Some(rows[1].key().as_str()),
        "Down did not move from the first row to the second"
    );
}

#[test]
fn empty_recents_move_left_and_right() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(&cache);
    until(&mut rt, "home catalog load", |ui| search_state(ui).home.value.is_some());
    let recents = search_state(&rt.state)
        .home
        .value
        .as_ref()
        .unwrap()
        .sections
        .iter()
        .flat_map(|section| section.entries.iter().cloned())
        .take(3)
        .collect::<Vec<_>>();
    assert!(recents.len() >= 2);
    rt.update(|ui, _| ui.feature_mut::<cadence_ui_catalog::Catalog>().recents = recents);
    click_key(&mut rt, "catalog-search-input");
    frames(&mut rt, 1);
    let rows = {
        let st = search_state(&rt.state);
        let results = cadence_ui_catalog::search::results_for(&rt.state, Some(cadence_protocol::RouteId::AppleMusickit), "");
        cadence_ui_catalog::search::panel_rows(&results, &st.recents, Some(cadence_protocol::RouteId::AppleMusickit))
    };
    key(&mut rt, Key::Right);
    assert_eq!(search_state(&rt.state).active_key.as_deref(), Some(rows[1].key().as_str()));
    key(&mut rt, Key::Left);
    assert_eq!(search_state(&rt.state).active_key.as_deref(), Some(rows[0].key().as_str()));
}

#[test]
fn enter_takes_the_active_recent_when_the_field_is_empty() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(&cache);
    until(&mut rt, "home catalog load", |ui| search_state(ui).home.value.is_some());
    let recents = search_state(&rt.state)
        .home
        .value
        .as_ref()
        .unwrap()
        .sections
        .iter()
        .flat_map(|section| section.entries.iter().cloned())
        .take(3)
        .collect::<Vec<_>>();
    rt.update(|ui, _| ui.feature_mut::<cadence_ui_catalog::Catalog>().recents = recents);
    click_key(&mut rt, "catalog-search-input");
    frames(&mut rt, 1);
    let before = rt.state.nav.location().clone();
    key(&mut rt, Key::Enter);
    frames(&mut rt, 2);
    assert!(search_state(&rt.state).dismissed, "Enter took the active recent and closed the panel");
    assert!(rt.state.player.snapshot.current.is_some() || rt.state.nav.location() != &before, "Enter opened the active recent");
}

#[test]
fn search_location_adopts_its_query_once_per_nonce_and_focuses_the_field() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(&cache);
    rt.update(|ui, tx| ui.navigate(Location::Search { query: Some("adopted".into()), nonce: 7 }, tx));
    frames(&mut rt, 3);
    assert_eq!(search_state(&rt.state).search_edit.text, "adopted");
    assert!(search_state(&rt.state).search_edit.focused, "the results page did not focus the field");
    rt.update(|ui, tx| ui.navigate(Location::Search { query: Some("next".into()), nonce: 0 }, tx));
    frames(&mut rt, 2);
    assert_eq!(search_state(&rt.state).search_edit.text, "next", "a new search submission was not adopted");
    rt.update(|ui, _| ui.feature_mut::<cadence_ui_catalog::Catalog>().search_edit.replace_text("typed"));
    rt.update(|ui, tx| ui.go_back(tx));
    frames(&mut rt, 2);
    assert_eq!(search_state(&rt.state).search_edit.text, "adopted", "going back did not restore that submission's query");
}

#[test]
fn streaming_library_pages_append_fifty_songs_at_a_time() {
    let cache = tempfile::tempdir().unwrap();
    let options = MockOptions { signed_in: true, platform: ProviderId::Apple, tracks: Some(700), ..MockOptions::default() };
    let mut rt = runtime_with(MockBackend::new(options), &cache);
    rt.update(|ui, tx| {
        for caps in &mut ui.player.capabilities {
            if caps.route == cadence_protocol::RouteId::AppleMusickit {
                caps.state = cadence_protocol::RouteState::Ready;
            }
        }
        ui.navigate(Location::library(LibraryTab::Songs), tx);
    });
    until(&mut rt, "first streaming library page", |ui| !search_state(ui).provider_library.entries.is_empty());
    let first = search_state(&rt.state).provider_library.entries.len();
    assert_eq!(first, 50, "first page size was {first}");
    assert!(search_state(&rt.state).provider_library.next_offset.is_some());
    frames(&mut rt, 2);
    rt.set_wheel_glide(false);
    let scroller = find(&rt, "catalog-library-scroll");
    for _ in 0..5 {
        rt.wheel(scroller.rect[0] + 200.0, scroller.rect[1] + 200.0, -1_000.0);
        rt.frame(FRAME);
    }
    click_key(&mut rt, "catalog-library-more");
    until(&mut rt, "second streaming library page", |ui| search_state(ui).provider_library.entries.len() > 50);
    assert!(search_state(&rt.state).provider_library.entries.len() > first);
}

#[test]
fn detail_loads_tracks_and_filter_narrows_them() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(&cache);
    until(&mut rt, "home catalog load", |ui| search_state(ui).home.value.is_some());
    let album = search_state(&rt.state)
        .home
        .value
        .as_ref()
        .unwrap()
        .sections
        .iter()
        .flat_map(|section| section.entries.iter())
        .find_map(|entry| match entry {
            cadence_protocol::CatalogEntry::Album { album } => Some(album.clone()),
            _ => None,
        })
        .expect("mock home has an album");
    rt.update(|ui, tx| ui.navigate(Location::Detail(album), tx));
    until(&mut rt, "detail catalog load", |ui| search_state(ui).detail.value.is_some());
    frames(&mut rt, 3);
    assert!(!search_state(&rt.state).detail_shown.is_empty(), "detail did not derive its track list");
    let total = search_state(&rt.state).detail_shown.len();
    click_key(&mut rt, "catalog-detail-filter-open");
    type_text(&mut rt, "zzz-no-match");
    frames(&mut rt, 2);
    assert_eq!(search_state(&rt.state).detail_shown.len(), 0);
    assert!(total > 0);
    key(&mut rt, Key::Escape);
    frames(&mut rt, 2);
    assert_eq!(search_state(&rt.state).detail_shown.len(), total);
}

struct PlaylistTestBackend {
    inner: std::sync::Arc<MockBackend>,
    detail_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    library_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    fail_detail: bool,
    fail_library: bool,
}

impl PlaylistTestBackend {
    fn new(options: MockOptions, fail_detail: bool, fail_library: bool) -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            inner: MockBackend::new(options),
            detail_calls: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            library_calls: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            fail_detail,
            fail_library,
        })
    }
}

fn mock_track(id: &str, title: &str) -> std::sync::Arc<cadence_protocol::TrackRef> {
    std::sync::Arc::new(cadence_protocol::TrackRef {
        id: format!("apple-musickit:{id}"),
        route: cadence_protocol::RouteId::AppleMusickit,
        provider: cadence_protocol::ProviderId::Apple,
        title: title.into(),
        artists: vec![cadence_protocol::ArtistRef { name: "Test Artist".into(), provider_id: None }],
        album: Some("Test Album".into()),
        duration_ms: 180_000.0,
        track_number: None,
        disc_number: None,
        year: None,
        genre: None,
        artwork: None,
        source: cadence_protocol::TrackSource::Provider {
            provider_item_id: id.into(),
            uri: Some(format!("am:library-song:{id}")),
            catalog_id: None,
        },
        replay_gain_db: None,
        lyrics: None,
        lyrics_offset_ms: None,
        availability: cadence_protocol::Availability::Available,
        availability_detail: None,
    })
}

fn playlist_container(id: &str, title: &str, is_library_item: bool) -> std::sync::Arc<cadence_protocol::CatalogContainer> {
    std::sync::Arc::new(cadence_protocol::CatalogContainer {
        kind: cadence_protocol::ContainerKind::Playlist,
        id: id.into(),
        route: cadence_protocol::RouteId::AppleMusickit,
        provider: cadence_protocol::ProviderId::Apple,
        title: title.into(),
        subtitle: Some("Curator".into()),
        artwork: None,
        item_count: None,
        year: None,
        release_date: None,
        is_library_item,
    })
}

impl cadence_protocol::Backend for PlaylistTestBackend {
    fn spawn(&self, task: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'static>>) {
        self.inner.spawn(task)
    }
    fn subscribe(&self, sink: cadence_protocol::EventSink) {
        self.inner.subscribe(sink)
    }
    fn set_spectrum_enabled(&self, enabled: bool) {
        self.inner.set_spectrum_enabled(enabled)
    }
    fn send_command(&self, command: cadence_protocol::PlaybackCommand) -> cadence_protocol::Task<()> {
        self.inner.send_command(command)
    }
    fn snapshot(&self) -> cadence_protocol::PlaybackSnapshot {
        self.inner.snapshot()
    }
    fn queue(&self) -> std::sync::Arc<cadence_protocol::QueueState> {
        self.inner.queue()
    }
    fn capabilities(&self) -> Vec<cadence_protocol::RouteCapabilities> {
        self.inner.capabilities()
    }
    fn library_tracks(
        &self,
        query: cadence_protocol::LibraryQuery,
    ) -> cadence_protocol::Task<Vec<std::sync::Arc<cadence_protocol::TrackRef>>> {
        self.inner.library_tracks(query)
    }
    fn library_albums(
        &self,
        query: cadence_protocol::LibraryQuery,
    ) -> cadence_protocol::Task<Vec<std::sync::Arc<cadence_protocol::LibraryAlbum>>> {
        self.inner.library_albums(query)
    }
    fn library_artists(&self, query: cadence_protocol::LibraryQuery) -> cadence_protocol::Task<Vec<cadence_protocol::LibraryArtist>> {
        self.inner.library_artists(query)
    }
    fn library_track(&self, id: String) -> cadence_protocol::Task<Option<std::sync::Arc<cadence_protocol::TrackRef>>> {
        self.inner.library_track(id)
    }
    fn library_counts(&self) -> cadence_protocol::Task<cadence_protocol::LibraryCounts> {
        self.inner.library_counts()
    }
    fn library_roots(&self) -> Vec<std::path::PathBuf> {
        self.inner.library_roots()
    }
    fn library_add_roots(&self, paths: Vec<std::path::PathBuf>) -> cadence_protocol::Task<()> {
        self.inner.library_add_roots(paths)
    }
    fn library_rescan(&self) -> cadence_protocol::Task<()> {
        self.inner.library_rescan()
    }
    fn library_remove_roots(&self, paths: Vec<std::path::PathBuf>) -> cadence_protocol::Task<()> {
        self.inner.library_remove_roots(paths)
    }
    fn library_import_lyrics(
        &self,
        track_id: String,
        file: std::path::PathBuf,
    ) -> cadence_protocol::Task<std::sync::Arc<cadence_protocol::TrackRef>> {
        self.inner.library_import_lyrics(track_id, file)
    }
    fn library_set_lyrics_offset(
        &self,
        track_id: String,
        offset_ms: f64,
    ) -> cadence_protocol::Task<std::sync::Arc<cadence_protocol::TrackRef>> {
        self.inner.library_set_lyrics_offset(track_id, offset_ms)
    }
    fn set_eq(&self, bands: Vec<cadence_protocol::EqBand>) -> cadence_protocol::Task<()> {
        self.inner.set_eq(bands)
    }
    fn list_devices(&self) -> cadence_protocol::Task<Vec<cadence_protocol::AudioDevice>> {
        self.inner.list_devices()
    }
    fn set_device(&self, name: Option<String>) -> cadence_protocol::Task<()> {
        self.inner.set_device(name)
    }
    fn sign_in(&self, route: cadence_protocol::RouteId) -> cadence_protocol::Task<()> {
        self.inner.sign_in(route)
    }
    fn sign_out(&self, route: cadence_protocol::RouteId) -> cadence_protocol::Task<()> {
        self.inner.sign_out(route)
    }
    fn platform(&self) -> cadence_protocol::PlatformId {
        self.inner.platform()
    }
    fn set_platform(&self, platform: cadence_protocol::PlatformId) -> cadence_protocol::Task<()> {
        self.inner.set_platform(platform)
    }
    fn search_provider(
        &self,
        route: cadence_protocol::RouteId,
        text: String,
    ) -> cadence_protocol::Task<Vec<std::sync::Arc<cadence_protocol::TrackRef>>> {
        self.inner.search_provider(route, text)
    }
    fn find_lyrics(&self, request: cadence_protocol::LyricsRequest) -> cadence_protocol::Task<Option<cadence_protocol::LyricsResult>> {
        self.inner.find_lyrics(request)
    }
    fn remote_status(&self) -> cadence_protocol::RemoteStatus {
        self.inner.remote_status()
    }
    fn remote_set_enabled(&self, enabled: bool) -> cadence_protocol::Task<cadence_protocol::RemoteStatus> {
        self.inner.remote_set_enabled(enabled)
    }
    fn remote_start_pairing(&self) -> cadence_protocol::Task<cadence_protocol::RemoteStatus> {
        self.inner.remote_start_pairing()
    }
    fn remote_cancel_pairing(&self) -> cadence_protocol::Task<cadence_protocol::RemoteStatus> {
        self.inner.remote_cancel_pairing()
    }
    fn remote_revoke(&self, device_id: String) -> cadence_protocol::Task<cadence_protocol::RemoteStatus> {
        self.inner.remote_revoke(device_id)
    }
    fn remote_handoff(&self, device_id: String) -> cadence_protocol::Task<cadence_protocol::RemoteStatus> {
        self.inner.remote_handoff(device_id)
    }
    fn remote_reclaim(&self) -> cadence_protocol::Task<cadence_protocol::RemoteStatus> {
        self.inner.remote_reclaim()
    }
    fn shutdown(&self) {
        self.inner.shutdown()
    }
    fn catalog(
        &self,
        route: cadence_protocol::RouteId,
        request: cadence_protocol::CatalogRequest,
    ) -> cadence_protocol::Task<cadence_protocol::CatalogPage> {
        match &request {
            cadence_protocol::CatalogRequest::LibraryDetail { id, .. } | cadence_protocol::CatalogRequest::Playlist { id, .. } => {
                self.detail_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if self.fail_detail {
                    return Box::pin(async { Err(cadence_protocol::CadenceError::new("Apple Music API: 500 playlist failed")) });
                }
                let page = match id.as_str() {
                    "pl.a" => cadence_protocol::CatalogPage {
                        title: Some("Playlist Alpha".into()),
                        sections: vec![cadence_protocol::CatalogSection {
                            id: "tracks".into(),
                            title: "Tracks".into(),
                            subtitle: None,
                            entries: vec![
                                cadence_protocol::CatalogEntry::Song { track: mock_track("a1", "Alpha One") },
                                cadence_protocol::CatalogEntry::Song { track: mock_track("a2", "Alpha Two") },
                            ],
                        }],
                        ..Default::default()
                    },
                    "pl.b" => cadence_protocol::CatalogPage {
                        title: Some("Playlist Beta".into()),
                        sections: vec![cadence_protocol::CatalogSection {
                            id: "tracks".into(),
                            title: "Tracks".into(),
                            subtitle: None,
                            entries: vec![
                                cadence_protocol::CatalogEntry::Song { track: mock_track("b1", "Beta Solo") },
                                cadence_protocol::CatalogEntry::Song { track: mock_track("b1", "Beta Solo") },
                                cadence_protocol::CatalogEntry::Song { track: mock_track("b2", "Beta Finale") },
                            ],
                        }],
                        ..Default::default()
                    },
                    "pl.empty" => cadence_protocol::CatalogPage {
                        title: Some("Empty Playlist".into()),
                        sections: vec![cadence_protocol::CatalogSection {
                            id: "tracks".into(),
                            title: "Tracks".into(),
                            subtitle: None,
                            entries: Vec::new(),
                        }],
                        ..Default::default()
                    },
                    _ => return self.inner.catalog(route, request),
                };
                Box::pin(async move { Ok(page) })
            }
            cadence_protocol::CatalogRequest::Library { .. } => {
                self.library_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if self.fail_library {
                    return Box::pin(async { Err(cadence_protocol::CadenceError::new("Apple Music API: 503 library unavailable")) });
                }
                self.inner.catalog(route, request)
            }
            _ => self.inner.catalog(route, request),
        }
    }
}

#[test]
fn switching_playlists_always_replaces_tracks_even_under_pointer_reuse_and_duplicates() {
    let cache = tempfile::tempdir().unwrap();
    let backend = PlaylistTestBackend::new(apple_options(), false, false);
    let mut rt = runtime_with(backend, &cache);
    rt.update(|ui, _| {
        for caps in &mut ui.player.capabilities {
            if caps.route == cadence_protocol::RouteId::AppleMusickit {
                caps.state = cadence_protocol::RouteState::Ready;
            }
        }
    });

    let pl_a = playlist_container("pl.a", "Playlist Alpha", true);
    let pl_b = playlist_container("pl.b", "Playlist Beta", true);
    let pl_empty = playlist_container("pl.empty", "Empty Playlist", true);

    // Repeat A -> B -> A several times to trigger allocator reuse of Rc<CatalogPage>.
    for round in 0..6 {
        rt.update(|ui, tx| ui.navigate(Location::Detail(pl_a.clone()), tx));
        until(&mut rt, "playlist A load", |ui| {
            search_state(ui).detail.value.as_ref().and_then(|p| p.title.as_deref()) == Some("Playlist Alpha")
        });
        frames(&mut rt, 2);
        let titles_a: Vec<String> = search_state(&rt.state).detail_shown.iter().map(|t| t.title.clone()).collect();
        assert_eq!(titles_a, vec!["Alpha One", "Alpha Two"], "round {round}: stale tracks on Playlist Alpha");

        rt.update(|ui, tx| ui.navigate(Location::Detail(pl_b.clone()), tx));
        until(&mut rt, "playlist B load", |ui| {
            search_state(ui).detail.value.as_ref().and_then(|p| p.title.as_deref()) == Some("Playlist Beta")
        });
        frames(&mut rt, 2);
        let titles_b: Vec<String> = search_state(&rt.state).detail_shown.iter().map(|t| t.title.clone()).collect();
        assert_eq!(titles_b, vec!["Beta Solo", "Beta Solo", "Beta Finale"], "round {round}: stale tracks on Playlist Beta");
        let tree = a11y(&rt);
        assert!(tree.contains("Beta Solo"), "missing Beta Solo in {tree}");
        assert!(tree.contains("Beta Finale"), "missing Beta Finale in {tree}");
        assert!(rt.elements().iter().all(|e| !e.path.contains("#dup")), "duplicate track rows collided on sibling keys");
    }

    // Empty playlist must clear derived tracks and render its empty state cleanly.
    rt.update(|ui, tx| ui.navigate(Location::Detail(pl_empty), tx));
    until(&mut rt, "empty playlist load", |ui| {
        search_state(ui).detail.value.as_ref().and_then(|p| p.title.as_deref()) == Some("Empty Playlist")
    });
    frames(&mut rt, 2);
    assert!(search_state(&rt.state).detail_shown.is_empty(), "empty playlist kept previous tracks");
    assert!(a11y(&rt).contains("No songs on this playlist."));
}

#[test]
fn catalog_detail_and_library_errors_do_not_retry_in_an_infinite_loop() {
    let cache = tempfile::tempdir().unwrap();
    let backend = PlaylistTestBackend::new(apple_options(), true, true);
    let detail_calls = backend.detail_calls.clone();
    let library_calls = backend.library_calls.clone();
    let mut rt = runtime_with(backend, &cache);
    rt.update(|ui, _| {
        for caps in &mut ui.player.capabilities {
            if caps.route == cadence_protocol::RouteId::AppleMusickit {
                caps.state = cadence_protocol::RouteState::Ready;
            }
        }
    });

    let pl_a = playlist_container("pl.a", "Playlist Alpha", true);
    rt.update(|ui, tx| ui.navigate(Location::Detail(pl_a), tx));
    until(&mut rt, "detail error", |ui| search_state(ui).detail.error.is_some());
    frames(&mut rt, 10);
    assert_eq!(detail_calls.load(std::sync::atomic::Ordering::SeqCst), 1, "detail error triggered repeated catalog requests");
    assert!(search_state(&rt.state).detail.error.is_some(), "detail error was cleared by a retry loop");
    assert!(a11y(&rt).contains("500 playlist failed"), "detail error message missing from UI");

    rt.update(|ui, tx| ui.navigate(Location::library(LibraryTab::Albums), tx));
    until(&mut rt, "library error", |ui| search_state(ui).provider_library.error.is_some());
    frames(&mut rt, 10);
    assert_eq!(library_calls.load(std::sync::atomic::Ordering::SeqCst), 1, "provider library error triggered repeated catalog requests");
    assert!(search_state(&rt.state).provider_library.error.is_some(), "library error was cleared by a retry loop");
    assert!(a11y(&rt).contains("503 library unavailable"), "library error message missing from UI");
}
