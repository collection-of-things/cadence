//! Remembers where the beats of the songs that were heard fall, so that a song that is paused, moved or
//! played again pulses right from its first moment.

use std::collections::HashMap;
use std::sync::Arc;

use crate::beat::Grid;

/// How many songs are remembered.
const SONGS: usize = 300;
/// A place in the song is remembered this often.
const APART_MS: f64 = 2500.0;
/// The beats of a song that was played by hand are only known this near to where they were heard.
const REACH_MS: f64 = 5000.0;
/// A song was made to a click when all its places lie on one grid this closely, over at least this much of
/// it. That grid holds further on, for this many times as much.
const CLOSE_MS: f64 = 22.0;
const ENOUGH_MS: f64 = 14_000.0;
const FURTHER: f64 = 3.0;

/// Beats in one song, by their place in it.
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
struct Song {
    places: Vec<Grid>,
    used: u64,
    double: bool,
}

impl Song {
    /// The one grid that places lie on, through the first and the last of them, when there is one.
    fn click(places: &[Grid]) -> Option<Grid> {
        let (first, last) = (places.first()?, places.last()?);
        let far_ms = last.at_ms - first.at_ms;
        let beats = (far_ms / places[places.len() / 2].period_ms).round();
        let grid = Grid { at_ms: first.at_ms, period_ms: far_ms / beats };
        (beats > 0.0 && places.iter().all(|place| grid.off(place.at_ms).abs() < CLOSE_MS)).then_some(grid)
    }

    fn at(&self, at_ms: f64) -> Option<Grid> {
        let near = self.places.iter().min_by(|a, b| (a.at_ms - at_ms).abs().total_cmp(&(b.at_ms - at_ms).abs()))?;
        if (near.at_ms - at_ms).abs() < REACH_MS {
            // Over some places the tempo is known better than in any one of them.
            let from = self.places.partition_point(|place| place.at_ms < near.at_ms - REACH_MS);
            let to = self.places.partition_point(|place| place.at_ms <= near.at_ms + REACH_MS);
            let period_ms = Self::click(&self.places[from..to]).map_or(near.period_ms, |grid| grid.period_ms);
            return Some(Grid { period_ms, ..*near });
        }
        let (from_ms, to_ms) = (self.places.first()?.at_ms, self.places.last()?.at_ms);
        let reach = if to_ms - from_ms < ENOUGH_MS { 0.0 } else { FURTHER * (to_ms - from_ms) };
        Self::click(&self.places).filter(|_| (from_ms - reach..to_ms + reach).contains(&at_ms))
    }
}

#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Memory {
    songs: HashMap<Arc<str>, Arc<Song>>,
    uses: u64,
}

impl Memory {
    /// Remember a beat and how far the ones around it are apart, by its place in the song.
    pub(crate) fn keep(&mut self, song: &Arc<str>, beat: Grid, double: bool) {
        self.uses += 1;
        if !self.songs.contains_key(song) && self.songs.len() >= SONGS {
            let oldest = self.songs.iter().min_by_key(|(_, song)| song.used).map(|(id, _)| id.clone());
            oldest.and_then(|id| self.songs.remove(&id));
        }
        let kept = Arc::make_mut(self.songs.entry(song.clone()).or_default());
        kept.double = double;
        kept.used = self.uses;
        if let Some(place) = kept.places.iter_mut().find(|place| (place.at_ms - beat.at_ms).abs() < APART_MS) {
            // The later one knows better.
            *place = beat.near(place.at_ms);
            return;
        }
        let index = kept.places.partition_point(|place| place.at_ms < beat.at_ms);
        if kept.places.len() < 96 {
            kept.places.insert(index, beat);
        }
    }

    pub(crate) fn double(&self, song: &Arc<str>) -> Option<bool> {
        Some(self.songs.get(song)?.double)
    }

    pub(crate) fn valid(&self) -> bool {
        self.uses < u64::MAX / 2
            && self.songs.len() <= SONGS
            && self.songs.values().all(|song| {
                song.places.len() <= 96
                    && song.places.iter().all(|g| (250.0..=4000.0).contains(&g.period_ms) && g.at_ms.abs() < 1e10)
                    && song.places.windows(2).all(|pair| pair[0].at_ms < pair[1].at_ms)
            })
    }

    /// The song turned out to go otherwise.
    pub(crate) fn forget(&mut self, song: &Arc<str>) {
        self.songs.remove(song);
    }

    /// The beats around a place in a song.
    pub(crate) fn beats(&self, song: &Arc<str>, at_ms: f64) -> Option<Grid> {
        self.songs.get(song)?.at(at_ms)
    }

    /// How far its beats are apart, wherever it is.
    pub(crate) fn period_ms(&self, song: &Arc<str>) -> Option<f64> {
        let places = &self.songs.get(song)?.places;
        places.get(places.len() / 2).map(|place| place.period_ms)
    }
}
