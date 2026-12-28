use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::{ProviderId, RouteId};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistRef {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ArtworkRef {
    /// `cadence-art://artwork/<percent-encoded absolute path>`, a `file://` or https URL, or a data URI.
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum TrackSource {
    File {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        format: Option<String>,
    },
    Provider {
        provider_item_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        uri: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        catalog_id: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Availability {
    Available,
    Unavailable,
    #[default]
    Unknown,
}

/// One track. Shared as `Arc<TrackRef>` everywhere, so lists and queues clone pointers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackRef {
    /// Globally unique: `${route}:${providerItemId-or-path-hash}`.
    pub id: String,
    pub route: RouteId,
    pub provider: ProviderId,
    pub title: String,
    pub artists: Vec<ArtistRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    pub duration_ms: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_number: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc_number: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork: Option<ArtworkRef>,
    pub source: TrackSource,
    /// ReplayGain track gain in dB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_gain_db: Option<f64>,
    /// Raw lyrics: LRC (synced) or plain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lyrics: Option<String>,
    /// Local tracks: the listener's sync nudge, added to every lyric line's time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lyrics_offset_ms: Option<f64>,
    pub availability: Availability,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub availability_detail: Option<String>,
}

impl TrackRef {
    /// "Artist, Artist" as rows and the player bar show it.
    pub fn artist_line(&self) -> String {
        let mut line = String::new();
        for artist in &self.artists {
            if !line.is_empty() {
                line.push_str(", ");
            }
            line.push_str(&artist.name);
        }
        line
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OriginKind {
    Album,
    Playlist,
    Manual,
    Provider,
}

/// Where a queue entry came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueOrigin {
    pub kind: OriginKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// A queue entry. `queue_id` is unique per occurrence, so a track can appear twice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    pub queue_id: Arc<str>,
    pub track: Arc<TrackRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<QueueOrigin>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueueOwner {
    #[default]
    Coordinator,
    Provider,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueState {
    pub owner: QueueOwner,
    pub items: Vec<QueueItem>,
    /// Index of the loaded item, -1 if none.
    pub current_index: i64,
    /// Shuffle keeps a separate order; `items` stays in base order.
    pub shuffle: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shuffle_order: Option<Vec<usize>>,
    pub repeat: RepeatMode,
}

impl Default for QueueState {
    fn default() -> Self {
        Self {
            owner: QueueOwner::Coordinator,
            items: Vec::new(),
            current_index: -1,
            shuffle: false,
            shuffle_order: None,
            repeat: RepeatMode::Off,
        }
    }
}

impl QueueState {
    pub fn current(&self) -> Option<&QueueItem> {
        usize::try_from(self.current_index).ok().and_then(|i| self.items.get(i))
    }

    fn live_shuffle(&self) -> Option<&[usize]> {
        self.shuffle.then_some(self.shuffle_order.as_deref()).flatten().filter(|o| o.len() == self.items.len())
    }

    /// The item that plays next, honouring shuffle order and repeat.
    pub fn next_index(&self) -> Option<usize> {
        if self.items.is_empty() {
            return None;
        }
        if self.repeat == RepeatMode::One {
            return usize::try_from(self.current_index).ok();
        }
        let wrap = self.repeat == RepeatMode::All;
        if let Some(order) = self.live_shuffle() {
            let at = order.iter().position(|&i| i as i64 == self.current_index);
            let next = at.map_or(0, |p| p + 1);
            return order.get(next).copied().or_else(|| wrap.then(|| order[0]));
        }
        let next = usize::try_from(self.current_index + 1).ok()?;
        if next < self.items.len() { Some(next) } else { wrap.then_some(0) }
    }

    /// Indices into `items`, in the order they will actually play.
    pub fn display_order(&self) -> Vec<usize> {
        self.live_shuffle().map_or_else(|| (0..self.items.len()).collect(), <[usize]>::to_vec)
    }
}
