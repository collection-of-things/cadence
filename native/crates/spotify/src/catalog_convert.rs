use std::sync::Arc;

use cadence_protocol::{
    ArtistRef, Availability, CatalogArtist, CatalogContainer, CatalogEntry, CatalogPage, CatalogSection, ContainerKind, ProviderId,
    RouteId, TrackRef, TrackSource,
};

use crate::backend::{AlbumMeta, ArtistMeta, NamedId, PlaylistMeta, PlaylistSummary, TrackMeta};

pub(crate) const ROUTE: RouteId = RouteId::SpotifyLibrespot;
pub(crate) const PROVIDER: ProviderId = ProviderId::Spotify;
pub(crate) const TRACK_HYDRATION_LIMIT: usize = 100;

pub(crate) fn spotify_id(id_or_uri: &str) -> String {
    let value = id_or_uri.trim();
    if let Some(rest) = value.strip_prefix("spotify:") { rest.rsplit(':').next().unwrap_or(rest).to_string() } else { value.to_string() }
}

fn artist_refs(artists: &[NamedId]) -> Vec<ArtistRef> {
    artists
        .iter()
        .map(|artist| ArtistRef { name: artist.name.clone(), provider_id: (!artist.id.is_empty()).then(|| artist.id.clone()) })
        .collect()
}

fn artist_line(artists: &[NamedId]) -> Option<String> {
    let line = artists.iter().map(|artist| artist.name.as_str()).filter(|name| !name.is_empty()).collect::<Vec<_>>().join(", ");
    (!line.is_empty()).then_some(line)
}

pub(crate) fn track_ref(meta: &TrackMeta) -> Arc<TrackRef> {
    let id = if meta.id.is_empty() { spotify_id(&meta.uri) } else { meta.id.clone() };
    let uri = if meta.uri.is_empty() { format!("spotify:track:{id}") } else { meta.uri.clone() };
    Arc::new(TrackRef {
        id: format!("{}:{id}", ROUTE.as_str()),
        route: ROUTE,
        provider: PROVIDER,
        title: meta.title.clone(),
        artists: artist_refs(&meta.artists),
        album: meta.album.as_ref().map(|album| album.name.clone()),
        duration_ms: meta.duration_ms,
        track_number: meta.track_number,
        disc_number: meta.disc_number,
        year: meta.year,
        genre: None,
        artwork: meta.artwork.clone(),
        source: TrackSource::Provider { provider_item_id: id.clone(), uri: Some(uri), catalog_id: Some(id) },
        replay_gain_db: None,
        lyrics: None,
        lyrics_offset_ms: None,
        availability: match meta.available {
            Some(true) => Availability::Available,
            Some(false) => Availability::Unavailable,
            None => Availability::Unknown,
        },
        availability_detail: meta.availability_detail.clone(),
    })
}

pub(crate) fn album_container(meta: &AlbumMeta) -> Arc<CatalogContainer> {
    let id = if meta.id.is_empty() { spotify_id(&meta.uri) } else { meta.id.clone() };
    Arc::new(CatalogContainer {
        kind: ContainerKind::Album,
        id,
        route: ROUTE,
        provider: PROVIDER,
        title: meta.title.clone(),
        subtitle: artist_line(&meta.artists),
        artwork: meta.artwork.clone(),
        item_count: meta.item_count,
        year: meta.year,
        release_date: None,
        is_library_item: false,
    })
}

pub(crate) fn playlist_container(meta: &PlaylistMeta) -> Arc<CatalogContainer> {
    let id = if meta.id.is_empty() { spotify_id(&meta.uri) } else { meta.id.clone() };
    Arc::new(CatalogContainer {
        kind: ContainerKind::Playlist,
        id,
        route: ROUTE,
        provider: PROVIDER,
        title: meta.title.clone(),
        subtitle: meta.owner.clone(),
        artwork: meta.artwork.clone(),
        item_count: meta.item_count,
        year: None,
        release_date: None,
        is_library_item: false,
    })
}

pub(crate) fn library_playlist_container(meta: &PlaylistSummary) -> Arc<CatalogContainer> {
    let id = if meta.id.is_empty() { spotify_id(&meta.uri) } else { meta.id.clone() };
    Arc::new(CatalogContainer {
        kind: ContainerKind::Playlist,
        id,
        route: ROUTE,
        provider: PROVIDER,
        title: meta.title.clone(),
        subtitle: meta.owner.clone(),
        artwork: meta.artwork.clone(),
        item_count: meta.item_count,
        year: None,
        release_date: None,
        is_library_item: true,
    })
}

pub(crate) fn catalog_artist(meta: &ArtistMeta) -> Arc<CatalogArtist> {
    let id = if meta.id.is_empty() { spotify_id(&meta.uri) } else { meta.id.clone() };
    Arc::new(CatalogArtist { id, route: ROUTE, provider: PROVIDER, name: meta.name.clone(), artwork: meta.artwork.clone(), genre: None })
}

pub(crate) fn song_section(id: &str, title: &str, tracks: Vec<Arc<TrackRef>>) -> Option<CatalogSection> {
    (!tracks.is_empty()).then(|| CatalogSection {
        id: id.into(),
        title: title.into(),
        subtitle: None,
        entries: tracks.into_iter().map(|track| CatalogEntry::Song { track }).collect(),
    })
}

pub(crate) fn album_section(id: &str, title: &str, albums: Vec<Arc<CatalogContainer>>) -> Option<CatalogSection> {
    (!albums.is_empty()).then(|| CatalogSection {
        id: id.into(),
        title: title.into(),
        subtitle: None,
        entries: albums.into_iter().map(|album| CatalogEntry::Album { album }).collect(),
    })
}

pub(crate) fn playlist_section(id: &str, title: &str, playlists: Vec<Arc<CatalogContainer>>) -> Option<CatalogSection> {
    (!playlists.is_empty()).then(|| CatalogSection {
        id: id.into(),
        title: title.into(),
        subtitle: None,
        entries: playlists.into_iter().map(|playlist| CatalogEntry::Playlist { playlist }).collect(),
    })
}

pub(crate) fn artist_section(id: &str, title: &str, artists: Vec<Arc<CatalogArtist>>) -> Option<CatalogSection> {
    (!artists.is_empty()).then(|| CatalogSection {
        id: id.into(),
        title: title.into(),
        subtitle: None,
        entries: artists.into_iter().map(|artist| CatalogEntry::Artist { artist }).collect(),
    })
}

pub(crate) fn unavailable_page(what: &str) -> cadence_protocol::CadenceError {
    cadence_protocol::CadenceError::fatal(format!("{what} is not available for route \"{}\"", ROUTE.as_str()))
}

pub(crate) fn empty_page(title: Option<String>) -> CatalogPage {
    CatalogPage { title, ..CatalogPage::default() }
}
