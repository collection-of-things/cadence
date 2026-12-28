//! What the listener keeps in the app itself: pinned albums, favourite songs and the albums
//! played lately.

use std::sync::Arc;

use cadence_protocol::{LibraryAlbum, TrackRef};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

const RECENT_MAX: usize = 20;

/// Identifies an album by what a track knows about it.
pub fn album_key(title: &str, artist: &str) -> String {
    format!("{title}\0{artist}")
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Collection {
    #[serde(deserialize_with = "readable")]
    pub pins: Vec<Arc<LibraryAlbum>>,
    /// Newest first.
    #[serde(deserialize_with = "readable")]
    pub favorites: Vec<Arc<TrackRef>>,
    /// Album keys, newest first.
    #[serde(deserialize_with = "readable")]
    pub recent: Vec<String>,
}

/// The entries that can be read. One that cannot must not cost the listener the rest.
fn readable<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    let Value::Array(entries) = Value::deserialize(d)? else { return Ok(Vec::new()) };
    Ok(entries.into_iter().filter_map(|entry| serde_json::from_value(entry).ok()).collect())
}

impl Collection {
    pub fn is_pinned(&self, album_id: &str) -> bool {
        self.pins.iter().any(|p| p.id == album_id)
    }
    pub fn is_favorite(&self, track_id: &str) -> bool {
        self.favorites.iter().any(|t| t.id == track_id)
    }

    pub(crate) fn toggle_pin(&mut self, album: &Arc<LibraryAlbum>) {
        if self.is_pinned(&album.id) {
            self.pins.retain(|p| p.id != album.id);
        } else {
            self.pins.push(album.clone());
        }
    }

    pub(crate) fn toggle_favorite(&mut self, track: &Arc<TrackRef>) {
        if self.is_favorite(&track.id) {
            self.favorites.retain(|t| t.id != track.id);
        } else {
            self.favorites.insert(0, track.clone());
        }
    }

    /// Returns whether the list changed.
    pub(crate) fn record_played(&mut self, track: &TrackRef) -> bool {
        let (Some(album), Some(artist)) = (&track.album, track.artists.first()) else { return false };
        if album.is_empty() || artist.name.is_empty() {
            return false;
        }
        let key = album_key(album, &artist.name);
        if self.recent.first() == Some(&key) {
            return false;
        }
        self.recent.retain(|k| *k != key);
        self.recent.insert(0, key);
        self.recent.truncate(RECENT_MAX);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_unreadable_favourite_costs_only_itself() {
        let good = r#"{"id":"local:1","route":"local","provider":"local","title":"Jóga","artists":[{"name":"Björk"}],"durationMs":1000,
            "source":{"kind":"file","path":"/a.flac"},"availability":"available"}"#;
        let stored = format!(r#"{{"pins":"?","favorites":[{{"id":7}},{good}],"recent":["a\u0000b",3]}}"#);
        let collection: Collection = serde_json::from_str(&stored).unwrap();
        assert!(collection.pins.is_empty());
        assert_eq!(collection.favorites.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["local:1"]);
        assert_eq!(collection.recent, ["a\0b"]);
    }
}
