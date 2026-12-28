use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::{ArtistRef, ArtworkRef, Availability, LyricLine, ProviderId, RouteId, TrackRef, TrackSource};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CatalogEntryKind {
    Song,
    Album,
    Playlist,
    Artist,
    Station,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CatalogCollection {
    Songs,
    Albums,
    Artists,
    Playlists,
}

/// One request against a route's catalog. Every answer is a [`CatalogPage`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum CatalogRequest {
    Search {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        types: Option<Vec<CatalogEntryKind>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<u32>,
    },
    /// Personalised home; falls back to browse when signed out.
    Home {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<u32>,
    },
    Browse {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<u32>,
    },
    Radio,
    Album {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
    },
    /// Long ones continue at the page's `next_offset`.
    Playlist {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
    },
    Artist {
        id: String,
    },
    Library {
        collection: CatalogCollection,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
    },
    /// A user-library album or playlist (takes the library id).
    LibraryDetail {
        collection: CatalogCollection,
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
    },
    Lyrics {
        song_id: String,
    },
    /// The album and artists a song belongs to, for "Go to …".
    SongLinks {
        song_id: String,
    },
    /// Where a song's beats lie, as its service has worked out. Only Apple Music has that.
    Beats {
        song_id: String,
    },
    /// Keys: `songs`, `albums`, `playlists`, `music-videos`.
    AddToLibrary {
        ids: BTreeMap<String, Vec<String>>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContainerKind {
    Album,
    Playlist,
}

/// An album or playlist inside a section.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogContainer {
    pub kind: ContainerKind,
    pub id: String,
    pub route: RouteId,
    pub provider: ProviderId,
    pub title: String,
    /// Artist for albums, curator for playlists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork: Option<ArtworkRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_count: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<f64>,
    /// ISO date, as exact as the provider knows it: `2013`, `2013-05` or `2013-05-17`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_date: Option<String>,
    /// The id addresses the user's library, not the catalog.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_library_item: bool,
}

/// Serialises its own `"kind":"artist"`, as the TypeScript record carries one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename = "artist")]
pub struct CatalogArtist {
    pub id: String,
    pub route: RouteId,
    pub provider: ProviderId,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork: Option<ArtworkRef>,
    /// Leading genre: tells apart artists who share a name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
}

/// Serialises its own `"kind":"station"`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename = "station")]
pub struct CatalogStation {
    pub id: String,
    pub route: RouteId,
    pub provider: ProviderId,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork: Option<ArtworkRef>,
}

impl CatalogStation {
    /// A playable pseudo-track: the adapter decodes the `am:station:` URI on play.
    pub fn to_track(&self) -> TrackRef {
        TrackRef {
            id: format!("{}:station:{}", self.route, self.id),
            route: self.route,
            provider: self.provider,
            title: self.name.clone(),
            artists: vec![ArtistRef { name: "Radio".into(), provider_id: None }],
            album: None,
            duration_ms: 0.0,
            track_number: None,
            disc_number: None,
            year: None,
            genre: None,
            artwork: self.artwork.clone(),
            source: TrackSource::Provider {
                provider_item_id: self.id.clone(),
                uri: Some(format!("am:station:{}", self.id)),
                catalog_id: None,
            },
            replay_gain_db: None,
            lyrics: None,
            lyrics_offset_ms: None,
            availability: Availability::Available,
            availability_detail: self.subtitle.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum CatalogEntry {
    Song { track: Arc<TrackRef> },
    Album { album: Arc<CatalogContainer> },
    Playlist { playlist: Arc<CatalogContainer> },
    Artist { artist: Arc<CatalogArtist> },
    Station { station: Arc<CatalogStation> },
}

/// The search section with the provider's own relevance order. Its entries repeat ones in the
/// per-type sections, so a consumer that lists every section skips it.
pub const SEARCH_TOP_SECTION_ID: &str = "search-top";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CatalogSection {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    pub entries: Vec<CatalogEntry>,
}

/// What an artist page says about the artist, next to its sections.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistDetails {
    /// A photograph wider than it is high, to run across the top of the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wide_artwork: Option<ArtworkRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    /// Where they are from, as in "Paris, France".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// ISO date a person was born or a group formed; often only the year.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub born_or_formed: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_group: bool,
    /// How many people listen to them, as the provider says it: "75.7M monthly audience".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audience: Option<String>,
    /// Plain text; paragraphs are separated by newlines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bio: Option<String>,
    /// The endless station of this artist and similar ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub station: Option<CatalogStation>,
}

/// How a song goes, as its service has worked out. Everything but `isrc` is missing when it has not.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongBeats {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isrc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm: Option<f64>,
    /// The places of the beats, and of those that start a bar.
    #[serde(default)]
    pub beats_ms: Vec<f64>,
    #[serde(default)]
    pub bars_ms: Vec<f64>,
    /// From 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub energy: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub danceability: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogPage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork: Option<ArtworkRef>,
    /// Only on artist pages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<ArtistDetails>,
    pub sections: Vec<CatalogSection>,
    /// More content is available from the same request at this offset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_offset: Option<u32>,
    /// Total number of items in the list, when known before every page arrives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lyrics: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lyrics_lines: Option<Vec<LyricLine>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beats: Option<SongBeats>,
    /// Entries were cut at an internal cap: the list is partial.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}
