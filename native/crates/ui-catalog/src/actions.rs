//! Listener actions shared by the search UI and the streaming catalog pages.

use std::collections::BTreeMap;
use std::sync::Arc;

use cadence_protocol::{CatalogContainer, CatalogEntry, CatalogRequest, ContainerKind, OriginKind, QueueOrigin, RouteId, TrackRef};
use cadence_ui::cache::{DETAIL_FIRST_PAGE, DETAIL_NEXT_PAGE};
use cadence_ui::services::{InLibrary, in_library};
use cadence_ui::{CacheHit, CacheKey, CacheKind, CatalogCache, FetchPriority, Location, Ui};
use rune::Tx;

use crate::state::RECENTS_KEPT;

pub const RECENTS_KEY: &str = "cadence.search-recents.v1";

fn origin(name: Option<String>) -> QueueOrigin {
    QueueOrigin { kind: OriginKind::Provider, id: None, name }
}

/// Remembers one search result and persists the route's recent list, oldest duplicate removed.
pub fn remember_recent(ui: &mut Ui, entry: &CatalogEntry) {
    let key = crate::state::entry_key(entry);
    {
        let st = ui.feature_mut::<crate::Catalog>();
        st.recents.retain(|had| crate::state::entry_key(had) != key);
        st.recents.insert(0, entry.clone());
        st.recents.truncate(RECENTS_KEPT);
    }
    let recents = ui.feature::<crate::Catalog>().recents.clone();
    ui.storage().save(ui.backend().as_ref(), RECENTS_KEY, &recents);
}

pub fn songs_of(entries: &[CatalogEntry]) -> Vec<Arc<TrackRef>> {
    entries
        .iter()
        .filter_map(|entry| match entry {
            CatalogEntry::Song { track } => Some(track.clone()),
            _ => None,
        })
        .collect()
}

/// Opens a catalog entry. Songs and stations play; albums, playlists and artists open.
pub fn open_entry(ui: &mut Ui, tx: &mut Tx, entry: CatalogEntry, siblings: Vec<CatalogEntry>) {
    remember_recent(ui, &entry);
    match entry {
        CatalogEntry::Song { track } => {
            let mut queued = vec![track.clone()];
            queued.extend(songs_of(&siblings).into_iter().filter(|song| song.id != track.id));
            ui.play_tracks(&queued, 0, Some(origin(Some("Search".into()))));
        }
        CatalogEntry::Station { station } => {
            ui.play_tracks(&[Arc::new(station.to_track())], 0, Some(origin(None)));
        }
        CatalogEntry::Album { album } => ui.navigate(Location::Detail(album), tx),
        CatalogEntry::Playlist { playlist } => ui.navigate(Location::Detail(playlist), tx),
        CatalogEntry::Artist { artist } => ui.navigate(Location::Artist(artist), tx),
    }
}

/// Plays a result where it stands: an album or playlist from its first song, an artist's top songs.
pub fn play_entry(ui: &mut Ui, entry: CatalogEntry) {
    remember_recent(ui, &entry);
    match entry {
        CatalogEntry::Song { track } => ui.play_tracks(&[track], 0, Some(origin(Some("Search".into())))),
        CatalogEntry::Station { station } => ui.play_tracks(&[Arc::new(station.to_track())], 0, Some(origin(None))),
        CatalogEntry::Artist { artist } => {
            let name = artist.name.clone();
            let route = artist.route;
            let task = ui.backend().catalog(route, CatalogRequest::Artist { id: artist.id.to_string() });
            ui.run(task, move |ui, tx, result| match result {
                Ok(page) => {
                    let entries = page
                        .sections
                        .iter()
                        .find(|section| section.id == "artist-top-songs")
                        .map(|section| section.entries.clone())
                        .unwrap_or_else(|| page.sections.iter().flat_map(|section| section.entries.clone()).collect());
                    let tracks = songs_of(&entries);
                    play_loaded(ui, tx, route, tracks, origin(Some(name)));
                }
                Err(error) => ui.toast(tx, route, clean_error(&error, "Could not load songs"), true),
            });
        }
        CatalogEntry::Album { album } => play_container_entry(ui, album),
        CatalogEntry::Playlist { playlist } => play_container_entry(ui, playlist),
    }
}

pub(crate) fn container_origin(container: &CatalogContainer) -> QueueOrigin {
    QueueOrigin {
        kind: match container.kind {
            ContainerKind::Album => OriginKind::Album,
            ContainerKind::Playlist => OriginKind::Playlist,
        },
        id: Some(container.id.clone()),
        name: Some(container.title.clone()),
    }
}

pub(crate) fn play_container_entry(ui: &mut Ui, container: Arc<CatalogContainer>) {
    let route = container.route;
    let bucket = CatalogCache::account_bucket(ui, route);
    let scope = CacheKey::detail_scope(&container);
    let cache_key = CacheKey::new(route, bucket.clone(), scope.clone());
    let kind = match container.kind {
        ContainerKind::Album => CacheKind::Album,
        ContainerKind::Playlist => CacheKind::Playlist,
    };
    // If already in memory (e.g. visited or prefetched on hover), start immediately!
    if let CacheHit::Fresh(page) | CacheHit::Stale(page) = CatalogCache::lookup(ui, &cache_key) {
        let entries = page.sections.iter().flat_map(|section| section.entries.clone()).collect::<Vec<_>>();
        let tracks = songs_of(&entries);
        if !tracks.is_empty() {
            let started = ui.queue_started();
            ui.play_tracks(&tracks, 0, Some(container_origin(&container)));
            if ui.queue_started() != started {
                queue_rest(ui, container.clone(), page.next_offset, container_origin(&container), false);
            }
            return;
        }
    }
    let request = CacheKey::container_request(&container, None, Some(DETAIL_FIRST_PAGE));
    CatalogCache::fetch(
        ui,
        route,
        bucket,
        scope,
        request,
        FetchPriority::Foreground,
        Some((cache_key, kind, true)),
        move |ui, tx, result| match result {
            Ok(page) => {
                let entries = page.sections.iter().flat_map(|section| section.entries.clone()).collect::<Vec<_>>();
                let tracks = songs_of(&entries);
                let started = ui.queue_started();
                play_loaded(ui, tx, route, tracks, container_origin(&container));
                if ui.queue_started() != started {
                    queue_rest(ui, container.clone(), page.next_offset, container_origin(&container), false);
                }
            }
            Err(error) => ui.toast(tx, route, clean_error(error, "Could not load songs"), true),
        },
    );
}

/// Songs a queue takes from one list.
const QUEUE_LONGEST: u32 = 5000;

/// Add what a list still holds from `offset` on to the queue just started from it, a page at a
/// time, for as long as that queue is on. Joins any in-flight page fetch started by the UI.
pub(crate) fn queue_rest(ui: &mut Ui, container: Arc<CatalogContainer>, offset: Option<u32>, origin: QueueOrigin, shuffled: bool) {
    let queue = ui.queue_started();
    queue_more(ui, queue, container, offset, origin, shuffled);
}

fn queue_more(ui: &mut Ui, queue: u64, container: Arc<CatalogContainer>, offset: Option<u32>, origin: QueueOrigin, shuffled: bool) {
    let Some(offset) = offset.filter(|offset| *offset < QUEUE_LONGEST) else { return };
    let route = container.route;
    let bucket = CatalogCache::account_bucket(ui, route);
    let scope = CacheKey::detail_scope(&container);
    // Reuse already-streamed tracks from the cache if the page finished loading meanwhile.
    let cache_key = CacheKey::new(route, bucket.clone(), scope.clone());
    if let CacheHit::Fresh(page) | CacheHit::Stale(page) = CatalogCache::lookup(ui, &cache_key) {
        let all_songs: Vec<Arc<TrackRef>> = page.sections.iter().flat_map(|s| songs_of(&s.entries)).collect();
        if all_songs.len() > offset as usize {
            let chunk = all_songs[offset as usize..].to_vec();
            let next = page.next_offset.filter(|n| *n as usize >= all_songs.len());
            ui.extend_queue(&chunk, &origin, shuffled);
            queue_more(ui, queue, container, next, origin, shuffled);
            return;
        }
    }
    let req_key = format!("{scope}:offset:{offset}");
    let request = CacheKey::container_request(&container, Some(offset), Some(DETAIL_NEXT_PAGE));
    CatalogCache::fetch(ui, route, bucket, req_key, request, FetchPriority::Background, None, move |ui, tx, result| {
        if ui.queue_started() != queue {
            return;
        }
        match result {
            Ok(page) => {
                let tracks = page.sections.iter().flat_map(|section| songs_of(&section.entries)).collect::<Vec<_>>();
                if tracks.is_empty() {
                    return;
                }
                ui.extend_queue(&tracks, &origin, shuffled);
                queue_more(ui, queue, container, page.next_offset.filter(|next| *next > offset), origin, shuffled);
            }
            Err(_) => ui.toast(tx, route, format!("Only the first {offset} songs of {} are in the queue", container.title), false),
        }
    });
}

/// Append the remaining pages of a partly loaded list to the end of the queue ("Add to queue").
pub(crate) fn append_rest(ui: &mut Ui, container: Arc<CatalogContainer>, offset: Option<u32>) {
    let queue = ui.queue_started();
    append_more(ui, queue, container, offset);
}

fn append_more(ui: &mut Ui, queue: u64, container: Arc<CatalogContainer>, offset: Option<u32>) {
    let Some(offset) = offset.filter(|offset| *offset < QUEUE_LONGEST) else { return };
    let route = container.route;
    let bucket = CatalogCache::account_bucket(ui, route);
    let scope = CacheKey::detail_scope(&container);
    let cache_key = CacheKey::new(route, bucket.clone(), scope.clone());
    if let CacheHit::Fresh(page) | CacheHit::Stale(page) = CatalogCache::lookup(ui, &cache_key) {
        let all_songs: Vec<Arc<TrackRef>> = page.sections.iter().flat_map(|s| songs_of(&s.entries)).collect();
        if all_songs.len() > offset as usize {
            let chunk = all_songs[offset as usize..].to_vec();
            let next = page.next_offset.filter(|n| *n as usize >= all_songs.len());
            ui.append(&chunk);
            append_more(ui, queue, container, next);
            return;
        }
    }
    let req_key = format!("{scope}:offset:{offset}");
    let request = CacheKey::container_request(&container, Some(offset), Some(DETAIL_NEXT_PAGE));
    CatalogCache::fetch(ui, route, bucket, req_key, request, FetchPriority::Background, None, move |ui, tx, result| {
        if ui.queue_started() != queue {
            return;
        }
        match result {
            Ok(page) => {
                let tracks = page.sections.iter().flat_map(|section| songs_of(&section.entries)).collect::<Vec<_>>();
                if tracks.is_empty() {
                    return;
                }
                ui.append(&tracks);
                append_more(ui, queue, container, page.next_offset.filter(|next| *next > offset));
            }
            Err(_) => ui.toast(tx, route, format!("Only the first {offset} songs of {} were added", container.title), false),
        }
    });
}

fn play_loaded(ui: &mut Ui, tx: &mut Tx, route: RouteId, tracks: Vec<Arc<TrackRef>>, origin: QueueOrigin) {
    if tracks.is_empty() {
        ui.toast(tx, route, "No songs available to play", false);
    } else {
        ui.play_tracks(&tracks, 0, Some(origin));
    }
}

fn clean_error(error: &cadence_protocol::CadenceError, fallback: &str) -> String {
    if error.message.trim().is_empty() { fallback.into() } else { error.message.clone() }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryTarget {
    Saved,
    Addable { route: RouteId, collection: &'static str, id: String },
    None,
}

/// A track from the user's library is saved; a catalog song can be added; others can't.
pub fn target_for_track(track: &TrackRef) -> LibraryTarget {
    match in_library(track) {
        InLibrary::Saved => LibraryTarget::Saved,
        InLibrary::Addable(id) => LibraryTarget::Addable { route: track.route, collection: "songs", id },
        InLibrary::Never => LibraryTarget::None,
    }
}

pub fn target_for_container(container: &CatalogContainer) -> LibraryTarget {
    if container.is_library_item {
        return LibraryTarget::Saved;
    }
    LibraryTarget::Addable {
        route: container.route,
        collection: match container.kind {
            cadence_protocol::ContainerKind::Album => "albums",
            cadence_protocol::ContainerKind::Playlist => "playlists",
        },
        id: container.id.clone(),
    }
}

pub fn library_target_key(route: RouteId, collection: &str, id: &str) -> String {
    format!("{route}:{collection}:{id}")
}

/// Saves one target to the streaming library and remembers the button in this session.
pub fn add_to_library(ui: &mut Ui, target: LibraryTarget) {
    let LibraryTarget::Addable { route, collection, id } = target else { return };
    let key = library_target_key(route, collection, &id);
    {
        let st = ui.feature_mut::<crate::Catalog>();
        if st.saved_session.contains(&key) || !st.saving_session.insert(key.clone()) {
            return;
        }
    }
    let mut ids = BTreeMap::new();
    ids.insert(collection.to_owned(), vec![id]);
    let task = ui.backend().catalog(route, CatalogRequest::AddToLibrary { ids });
    ui.run(task, move |ui, tx, result| {
        ui.feature_mut::<crate::Catalog>().saving_session.remove(&key);
        match result {
            Ok(_) => {
                ui.feature_mut::<crate::Catalog>().saved_session.insert(key);
                // Mark library and home stale so the newly added item survives refresh.
                ui.cache.mark_dirty(|k| k.route == route && (k.scope == "home" || k.scope.starts_with("library:")));
            }
            Err(error) => ui.toast(tx, route, error.message, true),
        }
    });
}

/// The catalog id "Go to Album/Artist" looks up, when the track has one.
pub use cadence_widgets::credits::song_id as catalog_song_id;

/// Looks up a song's album or artist and opens that page.
pub fn open_song_link(ui: &mut Ui, _tx: &mut Tx, route: RouteId, song_id: String, artist: bool) {
    let task = ui.backend().catalog(route, CatalogRequest::SongLinks { song_id });
    ui.run(task, move |ui, tx, result| match result {
        Ok(page) => {
            for entry in page.sections.iter().flat_map(|section| section.entries.iter()) {
                match (artist, entry) {
                    (false, CatalogEntry::Album { album }) => {
                        ui.navigate(Location::Detail(album.clone()), tx);
                        return;
                    }
                    (true, CatalogEntry::Artist { artist }) => {
                        ui.navigate(Location::Artist(artist.clone()), tx);
                        return;
                    }
                    _ => {}
                }
            }
            ui.toast(tx, route, format!("Couldn't find this song's {}", if artist { "artist" } else { "album" }), false);
        }
        Err(error) => ui.toast(tx, route, error.message, true),
    });
}

/// The route search currently uses: the active streaming platform.
pub fn search_route(ui: &Ui) -> Option<RouteId> {
    cadence_ui::routes::route_for_platform(ui.player.platform)
}

#[cfg(test)]
mod tests {
    use cadence_mock::{MockBackend, MockOptions};
    use cadence_ui::{Storage, Ui};

    use super::{RECENTS_KEY, remember_recent};
    use crate::fixtures;
    use crate::state::RECENTS_KEPT;

    #[test]
    fn recents_keep_twenty_four_newest_and_use_the_electron_storage_key() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui = Ui::new(MockBackend::new(MockOptions::default()), Storage::in_dir(dir.path()));
        ui.install(crate::Catalog::default());
        for index in 0..30 {
            remember_recent(&mut ui, &fixtures::song(&format!("Song {index}"), "Artist", "Album"));
        }
        let recents = ui.feature::<crate::Catalog>().recents.clone();
        assert_eq!(recents.len(), RECENTS_KEPT);
        assert!(crate::state::entry_key(&recents[0]).contains("Song 29"));
        assert!(crate::state::entry_key(&recents[23]).contains("Song 6"));
        ui.storage().flush();

        let raw = std::fs::read_to_string(dir.path().join("cadence-ui.json")).expect("the UI storage file was not written");
        let json: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert!(json.get(RECENTS_KEY).is_some_and(|value| value.to_string().contains("Song 29")), "missing Electron recents key in {raw}");
    }

    #[test]
    fn recents_replace_an_older_pick_of_the_same_entry() {
        let mut ui = Ui::new(MockBackend::new(MockOptions::default()), Storage::in_memory());
        ui.install(crate::Catalog::default());
        let entry = fixtures::album("Blue", "Joni Mitchell");
        remember_recent(&mut ui, &fixtures::song("One", "Artist", "Album"));
        remember_recent(&mut ui, &entry);
        remember_recent(&mut ui, &fixtures::song("Two", "Artist", "Album"));
        remember_recent(&mut ui, &entry);
        let recents = &ui.feature::<crate::Catalog>().recents;
        assert_eq!(recents.len(), 3);
        assert_eq!(crate::state::entry_key(&recents[0]), crate::state::entry_key(&entry));
        assert_eq!(recents.iter().filter(|had| crate::state::entry_key(had) == crate::state::entry_key(&entry)).count(), 1);
    }
}
