//! YouTube Music's side of the mock: the Apple catalogue's music under YouTube's shelves, words
//! and gaps. What YouTube leaves out stays out, such as the length of a song on a shelf.

use std::sync::Arc;

use cadence_protocol::{
    CatalogContainer, CatalogEntry, CatalogPage, CatalogRequest, CatalogSection, ContainerKind, ProviderId, RouteId, TrackRef, TrackSource,
};

const ROUTE: RouteId = RouteId::YoutubeMusic;
const PROVIDER: ProviderId = ProviderId::Youtube;
/// As the real one hands out a playlist.
const STRETCH: usize = 100;

fn song(track: &TrackRef) -> Arc<TrackRef> {
    let mut track = track.clone();
    let id = match &track.source {
        TrackSource::Provider { provider_item_id, .. } => provider_item_id.clone(),
        TrackSource::File { path, .. } => path.clone(),
    };
    track.id = format!("youtube-music:{id}");
    track.route = ROUTE;
    track.provider = PROVIDER;
    track.source = TrackSource::Provider { provider_item_id: id, uri: None, catalog_id: None };
    Arc::new(track)
}

fn container(from: &CatalogContainer) -> Arc<CatalogContainer> {
    Arc::new(CatalogContainer { route: ROUTE, provider: PROVIDER, ..from.clone() })
}

fn entry(from: &CatalogEntry) -> Option<CatalogEntry> {
    Some(match from {
        CatalogEntry::Song { track } => CatalogEntry::Song { track: song(track) },
        CatalogEntry::Album { album } => CatalogEntry::Album { album: container(album) },
        CatalogEntry::Playlist { playlist } => CatalogEntry::Playlist { playlist: container(playlist) },
        CatalogEntry::Artist { artist } => {
            let mut artist = (**artist).clone();
            (artist.route, artist.provider) = (ROUTE, PROVIDER);
            CatalogEntry::Artist { artist: Arc::new(artist) }
        }
        CatalogEntry::Station { .. } => return None,
    })
}

fn section(id: &str, title: &str, entries: Vec<CatalogEntry>) -> CatalogSection {
    CatalogSection { id: id.into(), title: title.into(), subtitle: None, entries }
}

fn without_length(entries: Vec<CatalogEntry>) -> Vec<CatalogEntry> {
    let shorten = |entry| match entry {
        CatalogEntry::Song { track } => CatalogEntry::Song { track: Arc::new(TrackRef { duration_ms: 0.0, ..(*track).clone() }) },
        other => other,
    };
    entries.into_iter().map(shorten).collect()
}

fn playlists(tracks: &[Arc<TrackRef>]) -> Vec<CatalogEntry> {
    let names = [
        ("LM", "Liked Music", 230.0),
        ("PLmock-drive", "Late Night Drive", 48.0),
        ("PLmock-focus", "Deep focus for long train journeys, rainy mornings and everything after", 120.0),
        ("PLmock-kitchen", "Kitchen Disco", 36.0),
        ("PLmock-2016", "2016 on repeat", 100.0),
    ];
    let of = |(index, (id, title, count)): (usize, (&str, &str, f64))| CatalogEntry::Playlist {
        playlist: Arc::new(CatalogContainer {
            kind: ContainerKind::Playlist,
            id: id.into(),
            route: ROUTE,
            provider: PROVIDER,
            title: title.into(),
            subtitle: Some("You".into()),
            artwork: tracks.get(index * 7).and_then(|track| track.artwork.clone()),
            item_count: Some(count),
            year: None,
            release_date: None,
            is_library_item: true,
        }),
    };
    names.into_iter().enumerate().map(of).collect()
}

/// YouTube Music's answer, given Apple's to the same request and the songs both draw on.
pub fn page(request: &CatalogRequest, apple: CatalogPage, tracks: &[Arc<TrackRef>]) -> CatalogPage {
    let sections: Vec<CatalogSection> = apple
        .sections
        .iter()
        .map(|from| CatalogSection { entries: from.entries.iter().filter_map(entry).collect(), ..from.clone() })
        .filter(|section| !section.entries.is_empty())
        .collect();
    let albums = || sections.iter().flat_map(|section| section.entries.clone()).filter(|entry| matches!(entry, CatalogEntry::Album { .. }));
    let some = |from: usize, count: usize| -> Vec<CatalogEntry> {
        tracks.iter().cycle().skip(from).take(count.min(tracks.len())).map(|track| CatalogEntry::Song { track: song(track) }).collect()
    };
    match request {
        CatalogRequest::Home { .. } => CatalogPage {
            title: Some("Home".into()),
            sections: vec![
                section("shelf-0", "Quick picks", without_length(some(5, 8))),
                section("shelf-1", "Listen again", albums().skip(3).chain(albums().take(3)).take(10).collect()),
                section("shelf-2", "From your library", playlists(tracks)),
            ],
            ..CatalogPage::default()
        },
        CatalogRequest::Browse { .. } => CatalogPage {
            title: Some("Explore".into()),
            sections: vec![
                section("shelf-0", "New albums & singles", albums().skip(2).take(10).collect()),
                section("shelf-1", "Trending", some(12, 10)),
            ],
            ..CatalogPage::default()
        },
        CatalogRequest::Library { collection: cadence_protocol::CatalogCollection::Playlists, .. } => CatalogPage {
            title: Some("Playlists".into()),
            sections: vec![section("library-playlists", "Playlists", playlists(tracks))],
            ..CatalogPage::default()
        },
        CatalogRequest::Playlist { id, offset, .. } | CatalogRequest::LibraryDetail { id, offset, .. } if !id.starts_with("mock-album") => {
            let known = playlists(tracks);
            let found = known.iter().find_map(|entry| match entry {
                CatalogEntry::Playlist { playlist } if playlist.id == *id => Some(playlist),
                _ => None,
            });
            let count = found.and_then(|playlist| playlist.item_count).unwrap_or(40.0) as usize;
            let from = offset.unwrap_or(0) as usize;
            let songs = tracks.iter().cycle().skip(from + 3).take(count.saturating_sub(from).min(STRETCH));
            let entries: Vec<CatalogEntry> = songs.map(|track| CatalogEntry::Song { track: song(track) }).collect();
            let next = from + entries.len();
            CatalogPage {
                title: found.map(|playlist| playlist.title.clone()),
                subtitle: found.and_then(|playlist| playlist.subtitle.clone()),
                artwork: found.and_then(|playlist| playlist.artwork.clone()),
                sections: vec![section("tracks", "Songs", entries)],
                next_offset: (next < count).then_some(next as u32),
                ..CatalogPage::default()
            }
        }
        _ => {
            let mut artist = apple.artist.clone();
            if let Some(artist) = &mut artist {
                artist.audience = Some("4.2M monthly audience".into());
            }
            CatalogPage { sections, artist, ..apple }
        }
    }
}
