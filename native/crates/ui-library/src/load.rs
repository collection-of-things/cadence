//! The poll hook behind every library page: reads the library for the open location, debounces
//! the search fields, derives the album track list, publishes page tints and restores scroll.
//! Runs a handful of comparisons per frame; all the real work is in backend tasks.

use std::rc::Rc;
use std::sync::Arc;

use cadence_protocol::{LibraryAlbum, LibraryQuery, OriginKind, QueueOrigin, RouteId, Task, TrackRef};
use cadence_ui::{LibraryTab, Location, Ui};
use rune::{KeyEvent, Tx};

use crate::collate;
use crate::state::{Library, TrackSort};

/// Replace the queue with a local album and start it, as `playAlbum` does in React.
pub fn play_album(ui: &Ui, album: &Arc<LibraryAlbum>) {
    let album = album.clone();
    let query = LibraryQuery { album: Some(album.title.clone()), artist: Some(album.artist.clone()), ..LibraryQuery::default() };
    ui.run(ui.backend().library_tracks(query), move |ui, _, result| {
        if let Ok(tracks) = result {
            let origin = QueueOrigin { kind: OriginKind::Album, id: Some(album.id.clone()), name: Some(album.title.clone()) };
            ui.play_tracks(&tracks, 0, Some(origin));
        }
    });
}

/// Ask for `task` unless the read already holds or is loading exactly this key. Stale answers
/// (a key nobody wants any more) are dropped in the callback.
fn ensure_list<T: Send + 'static>(
    ui: &mut Ui,
    pick: fn(&mut Library) -> &mut crate::state::Read<Rc<Vec<T>>>,
    key: String,
    task: Task<Vec<T>>,
) {
    {
        let st = pick(ui.feature_mut::<Library>());
        if st.key.as_deref() == Some(key.as_str()) || st.loading.as_deref() == Some(key.as_str()) {
            return;
        }
        st.loading = Some(key.clone());
    }
    ui.run(task, move |ui, _, result| {
        let st = pick(ui.feature_mut::<Library>());
        if st.loading.as_deref() != Some(key.as_str()) {
            return;
        }
        st.loading = None;
        // A failed read is the empty list, as `useLibraryRead`'s `empty` is.
        let (items, failed) = match result {
            Ok(items) => (items, false),
            Err(_) => (Vec::new(), true),
        };
        st.value = Some(Rc::new(items));
        st.failed = failed;
        st.key = Some(key);
    });
}

fn query_text(text: &str) -> LibraryQuery {
    LibraryQuery { text: (!text.is_empty()).then(|| text.to_owned()), ..LibraryQuery::default() }
}

/// Scroller element keys of a location, for scroll restoration.
pub fn scroller_keys(location: &Location) -> Vec<String> {
    match location {
        Location::Home => vec!["home-scroll".into()],
        Location::Library { tab, .. } => vec![match tab {
            LibraryTab::Songs | LibraryTab::Playlists => "lib-songs-scroll".into(),
            LibraryTab::Albums => "lib-albums-scroll".into(),
            LibraryTab::Artists => "lib-artists-scroll".into(),
        }],
        Location::Album(album) => vec![format!("album-scroll:{}", album.id)],
        Location::LocalArtist(name) => vec![format!("artist-scroll:{name}")],
        Location::Favorites => vec!["fav-scroll".into()],
        Location::Sources => vec!["src-scroll".into()],
        _ => Vec::new(),
    }
}

/// After a location change: snapshot the scroll positions the page's scrollers had, so the poll
/// can put them back once the content is tall enough.
pub fn navigated(ui: &mut Ui, _: &mut Tx) {
    let location = ui.nav.location().clone();
    light_page(ui, &location);
    let keys = scroller_keys(&location);
    let st = ui.feature_mut::<Library>();
    st.pending_restore.clear();
    let mem = st.scroll.borrow();
    for key in keys {
        if let Some(pos) = mem.positions.get(&key)
            && pos[1] > 1.0
        {
            st.pending_restore.push((key, pos[1], 120));
        }
    }
}

/// Wire of `install`: the per-frame hook. Only comparisons and small copies here.
pub fn poll(ui: &mut Ui, _now: f64, tx: &mut Tx) -> bool {
    let scan = ui.player.scan_revision;
    let location = ui.nav.location().clone();

    // React's album page owns its filter and sort in local state; a fresh page starts clean.
    let page = match &location {
        Location::Album(album) => Some(album.id.clone()),
        _ => None,
    };
    {
        let st = ui.feature_mut::<Library>();
        if st.album_page != page {
            st.album_page = page;
            st.album_filter_open = false;
            st.album_filter.replace_text("");
            st.album_sort = TrackSort::default();
        }
    }

    // A top-bar submission replaces the library field; typing in either search field debounces.
    let mut arm_library = false;
    let mut arm_source = false;
    {
        let st = ui.feature_mut::<Library>();
        if let Location::Library { query: Some(q), nonce, .. } = &location
            && *nonce != st.lib_nonce_seen
        {
            st.lib_nonce_seen = *nonce;
            st.lib_search.replace_text(q.clone());
        }
        if st.lib_search.text != st.lib_text_seen {
            st.lib_text_seen = st.lib_search.text.clone();
            arm_library = true;
        }
        if st.src_search.text != st.src_text_seen {
            st.src_text_seen = st.src_search.text.clone();
            arm_source = true;
        }
    }
    if arm_library {
        let typed_on = location.clone();
        ui.after(tx, ("lib-search", 0), 0.25, move |ui, tx| {
            apply_library_query(ui, tx, &typed_on);
            true
        });
    }
    if arm_source {
        ui.after(tx, ("src-search", 0), 0.35, |ui, _| {
            run_source_search(ui);
            true
        });
    }

    ensure_location_reads(ui, &location, scan);
    derive_home(ui);
    derive_artists(ui);
    rebuild_album_shown(ui);
    light_page(ui, &location);
    restore_scroll(ui, tx);
    false
}

/// `typed_on` is the page the search was typed on. A listener who has gone to another page since
/// stays there. React's timer judges the tab it was typed on too, but still jumps from a page left
/// meanwhile when that tab was not Songs.
fn apply_library_query(ui: &mut Ui, tx: &mut Tx, typed_on: &Location) {
    let (query, jump) = {
        let st = ui.feature_mut::<Library>();
        let query = st.lib_search.text.trim().to_owned();
        if query == st.lib_query {
            return;
        }
        st.lib_query = query.clone();
        let jump = if query.is_empty() {
            st.lib_jumped = false;
            false
        } else if !st.lib_jumped {
            st.lib_jumped = true;
            true
        } else {
            false
        };
        (query, jump)
    };
    let _ = query;
    if jump && ui.nav.location() == typed_on {
        match ui.nav.location() {
            Location::Library { tab, .. } if *tab != LibraryTab::Songs => {
                ui.navigate(Location::library(LibraryTab::Songs), tx);
            }
            _ => {}
        }
    }
}

fn ensure_location_reads(ui: &mut Ui, location: &Location, scan: u32) {
    let local_platform = ui.player.platform == cadence_protocol::ProviderId::Local;
    match location {
        Location::Home if local_platform => {
            let refresh = ui.feature::<Library>().refresh;
            let key = format!("{scan}|r{refresh}");
            let task = ui.backend().library_albums(LibraryQuery::default());
            ensure_list(ui, |st| &mut st.home_albums, key, task);
        }
        Location::Library { tab, .. } if local_platform => ensure_library_tab(ui, *tab, scan),
        Location::Album(album) => {
            let key = format!("{scan}|album-tracks|{}", album.id);
            let query = LibraryQuery { album: Some(album.title.clone()), artist: Some(album.artist.clone()), ..LibraryQuery::default() };
            let task = ui.backend().library_tracks(query);
            ensure_list(ui, |st| &mut st.album_tracks, key, task);
        }
        Location::LocalArtist(name) => {
            let key = format!("{scan}|artist-albums|{name}");
            let query = LibraryQuery { artist: Some(name.clone()), ..LibraryQuery::default() };
            let task = ui.backend().library_albums(query);
            ensure_list(ui, |st| &mut st.artist_albums, key, task);
            let key = format!("{scan}|artist-tracks|{name}");
            let query = LibraryQuery { artist: Some(name.clone()), ..LibraryQuery::default() };
            let task = ui.backend().library_tracks(query);
            ensure_list(ui, |st| &mut st.artist_tracks, key, task);
        }
        _ => {}
    }
}

fn ensure_library_tab(ui: &mut Ui, tab: LibraryTab, scan: u32) {
    let query = ui.feature::<Library>().lib_query.clone();
    ensure_counts(ui, scan);
    match tab {
        LibraryTab::Songs | LibraryTab::Playlists => {
            let key = format!("{scan}|songs|{query}");
            let task = ui.backend().library_tracks(query_text(&query));
            ensure_list(ui, |st| &mut st.songs, key, task);
        }
        LibraryTab::Albums => {
            let key = format!("{scan}|albums|{query}");
            let task = ui.backend().library_albums(query_text(&query));
            ensure_list(ui, |st| &mut st.lib_albums, key, task);
        }
        LibraryTab::Artists => {
            let key = format!("{scan}|artists");
            let task = ui.backend().library_artists(LibraryQuery::default());
            ensure_list(ui, |st| &mut st.artists, key, task);
            let key = format!("{scan}|cover-albums");
            let task = ui.backend().library_albums(LibraryQuery::default());
            ensure_list(ui, |st| &mut st.cover_albums, key, task);
        }
    }
}

fn ensure_counts(ui: &mut Ui, scan: u32) {
    let key = format!("{scan}|counts");
    {
        let st = ui.feature_mut::<Library>();
        if st.counts.key.as_deref() == Some(key.as_str()) || st.counts.loading.as_deref() == Some(key.as_str()) {
            return;
        }
        st.counts.loading = Some(key.clone());
    }
    let task = ui.backend().library_counts();
    ui.run(task, move |ui, _, result| {
        let st = ui.feature_mut::<Library>();
        if st.counts.loading.as_deref() != Some(key.as_str()) {
            return;
        }
        st.counts.loading = None;
        // Counts have no empty stand-in: a failed read stays unset.
        if let Ok(counts) = result {
            st.counts.value = Some(counts);
            st.counts.key = Some(key);
        }
    });
}

/// Sorted and filtered album tracks. The key carries every input, so the list rebuilds exactly
/// when one changes and views only ever read the answer.
fn rebuild_album_shown(ui: &mut Ui) {
    let st = ui.feature_mut::<Library>();
    let tracks_key = st.album_tracks.key.clone().unwrap_or_default();
    let has_tracks = st.album_tracks.value.is_some();
    let filter = if st.album_filter_open { st.album_filter.text.trim().to_owned() } else { String::new() };
    let key = format!("{tracks_key}|{has_tracks}|{filter}|{:?}", st.album_sort);
    if st.album_shown_key == key {
        return;
    }
    st.album_shown_key = key;
    let mut shown: Vec<Arc<TrackRef>> = st.album_tracks.value.as_deref().cloned().unwrap_or_default();
    if !filter.is_empty() {
        shown.retain(|t| collate::contains_caseless(&t.title, &filter));
    }
    match st.album_sort {
        TrackSort::Track => {}
        TrackSort::Title => shown.sort_by(|a, b| collate::locale_compare(&a.title, &b.title)),
        TrackSort::Duration => shown.sort_by(|a, b| a.duration_ms.total_cmp(&b.duration_ms)),
    }
    st.album_shown = Rc::new(shown);
}

/// Favourite Songs has no cover: its light is a rose of its own.
const ROSE: [cadence_ui::color::Rgb; 3] = [[186, 24, 74], [255, 110, 128], [255, 236, 234]];

/// Light the open page with its cover.
fn light_page(ui: &mut Ui, location: &Location) {
    match location {
        Location::Album(album) => {
            let cover = album.artwork.as_ref().map(|art| art.url.as_str());
            cadence_widgets::art::light_page(ui, &format!("album:{}", album.id), cover, None);
        }
        Location::LocalArtist(name) => {
            let st = ui.feature::<Library>();
            // A read in progress still holds the previous artist's albums.
            let key = format!("{}|artist-albums|{name}", ui.player.scan_revision);
            let albums = &st.artist_albums;
            let cover = albums
                .value
                .as_deref()
                .filter(|_| albums.key.as_ref() == Some(&key))
                .and_then(|albums| albums.iter().find_map(|album| album.artwork.as_ref()))
                .map(|art| art.url.clone())
                .or_else(|| st.artist_covers.get(name).cloned());
            if cover.is_none() && albums.key.as_ref() != Some(&key) {
                ui.await_page_light();
                return;
            }
            cadence_widgets::art::light_page(ui, &format!("artist:{name}"), cover.as_deref(), None);
        }
        Location::Favorites if !ui.page_tint.active => ui.set_page_light(Some(ROSE.map(cadence_ui::color::color))),
        _ => {}
    }
}

/// Put back scroll positions captured when the page was left. Waits until the content is tall
/// enough to reach the position, then fires once; gives up after the frames budget.
fn restore_scroll(ui: &mut Ui, tx: &mut Tx) {
    let pending = std::mem::take(&mut ui.feature_mut::<Library>().pending_restore);
    if pending.is_empty() {
        return;
    }
    let mut keep = Vec::new();
    let mut fire = Vec::new();
    {
        let mem = ui.feature::<Library>().scroll.borrow();
        for (key, y, frames) in pending {
            let frames = frames.saturating_sub(1);
            let tall_enough = mem.max.get(&key).is_some_and(|max| *max >= y - 1.0);
            if tall_enough || frames == 0 {
                fire.push((key, y));
            } else {
                keep.push((key, y, frames));
            }
        }
    }
    ui.feature_mut::<Library>().pending_restore = keep;
    for (key, y) in fire {
        tx.scroll_to_instant(key, 0.0, y);
    }
}

// --- Sources search ---------------------------------------------------------

/// The streaming route the search bar targets: the picked one when it exists, else the first
/// searchable route, defaulting to YouTube Music like the React initial state.
pub fn active_source_route(ui: &Ui) -> RouteId {
    let searchable: Vec<RouteId> = ui.player.capabilities.iter().map(|c| c.route).filter(|r| *r != RouteId::Local).collect();
    let picked = ui.feature::<Library>().src_route;
    if let Some(route) = picked
        && searchable.contains(&route)
    {
        return route;
    }
    if picked.is_none() && searchable.contains(&RouteId::YoutubeMusic) {
        return RouteId::YoutubeMusic;
    }
    searchable.first().copied().unwrap_or(RouteId::YoutubeMusic)
}

fn run_source_search(ui: &mut Ui) {
    let route = active_source_route(ui);
    let query = ui.feature::<Library>().src_search.text.trim().to_owned();
    let key = format!("{}|{query}", route.as_str());
    let seq = {
        let st = ui.feature_mut::<Library>();
        if st.src.key == key && (st.src.results.is_some() || st.src.error.is_some()) {
            return;
        }
        st.src.seq += 1;
        st.src.seq
    };
    if query.is_empty() {
        let st = ui.feature_mut::<Library>();
        st.src.key = key;
        st.src.results = None;
        st.src.error = None;
        st.src.loading = false;
        return;
    }
    {
        let st = ui.feature_mut::<Library>();
        st.src.key = key.clone();
        st.src.results = None;
        st.src.error = None;
        st.src.loading = true;
    }
    let task = ui.backend().search_provider(route, query);
    ui.run(task, move |ui, _, result| {
        let st = ui.feature_mut::<Library>();
        if st.src.seq != seq || st.src.key != key {
            return;
        }
        st.src.loading = false;
        match result {
            Ok(tracks) => st.src.results = Some(Rc::new(tracks)),
            Err(e) => st.src.error = Some(e.message),
        }
    });
}

// --- derived lists ---------------------------------------------------------------

use cadence_ui::collection::album_key;

/// The home shelves that depend on the albums read and the collection's recent album keys.
fn derive_home(ui: &mut Ui) {
    // React records the playing track on mount, not only on change, so the restored track's
    // album always heads the recents; the nativeUi records it only when the track changes.
    let mut recent = ui.collection.recent.clone();
    if let Some(track) = ui.player.track()
        && let (Some(album), Some(artist)) = (&track.album, track.artists.first())
        && !album.is_empty()
        && !artist.name.is_empty()
    {
        let key = album_key(album, &artist.name);
        if recent.first() != Some(&key) {
            recent.retain(|k| *k != key);
            recent.insert(0, key);
        }
    }
    let st = ui.feature_mut::<Library>();
    let albums_key = st.home_albums.key.clone().unwrap_or_default();
    let key = format!("{albums_key}|{}", recent.join("\u{1}"));
    if st.home_derived_key == key {
        return;
    }
    st.home_derived_key = key;
    let albums = st.home_albums.value.clone().unwrap_or_else(|| Rc::new(Vec::new()));
    let played: Vec<Arc<LibraryAlbum>> =
        recent.iter().filter_map(|key| albums.iter().find(|a| album_key(&a.title, &a.artist) == *key).cloned()).collect();
    // "More like" seeds from the latest played album and matches shared genres.
    let seed = played.first().cloned().or_else(|| albums.first().cloned());
    let similar: Vec<Arc<LibraryAlbum>> = match &seed {
        Some(seed) => {
            let genres = seed.genre.clone().unwrap_or_default();
            albums
                .iter()
                .filter(|a| a.id != seed.id && a.genre.as_ref().is_some_and(|g| g.iter().any(|g| genres.contains(g))))
                .cloned()
                .collect()
        }
        None => Vec::new(),
    };
    st.home_played = Rc::new(played);
    st.home_seed = seed;
    st.home_similar = Rc::new(similar);
}

/// Artists filtered by the library query (the backend is not asked for them) and the cover of
/// each artist's first album with art.
fn derive_artists(ui: &mut Ui) {
    let st = ui.feature_mut::<Library>();
    let artists_key = st.artists.key.clone().unwrap_or_default();
    let covers_key = st.cover_albums.key.clone().unwrap_or_default();
    let query = st.lib_query.clone();
    let key = format!("{artists_key}|{covers_key}|{query}");
    if st.artists_derived_key == key {
        return;
    }
    st.artists_derived_key = key;
    let artists = st.artists.value.clone().unwrap_or_else(|| Rc::new(Vec::new()));
    let shown: Vec<cadence_protocol::LibraryArtist> = if query.is_empty() {
        artists.as_ref().clone()
    } else {
        artists.iter().filter(|a| collate::contains_caseless(&a.name, &query)).cloned().collect()
    };
    let mut covers = std::collections::HashMap::new();
    if let Some(albums) = &st.cover_albums.value {
        for album in albums.iter() {
            if let Some(art) = &album.artwork {
                covers.entry(album.artist.clone()).or_insert_with(|| art.url.clone());
            }
        }
    }
    st.artists_shown = Rc::new(shown);
    st.artist_covers = Rc::new(covers);
}

/// Plain Up/Down scroll the focused list's viewport, as the browser scrolls the nearest
/// scrollable ancestor of a focused row.
pub fn arrow_key(ui: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    let path = tx.focused_path().map(str::to_owned);
    let mem = ui.feature::<Library>().scroll.borrow();
    cadence_widgets::stage::arrow_scroll(&mem, path.as_deref(), event, tx)
}
