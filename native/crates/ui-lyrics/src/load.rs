//! Lyrics for the playing track: looked up when a view first shows them, and the file and timing
//! tools local files get.

use std::sync::Arc;
use std::time::Duration;

use cadence_lyrics::timing::{Line, from_timed, parse_lyrics};
use cadence_protocol::{CadenceError, LyricsRequest, LyricsResult, LyricsSource, RouteId, TrackRef, TrackSource};
use cadence_ui::Ui;
use rune::{FileDialogOptions, Tx};

use crate::{LYRICS_WAKE, Lyrics};

/// One sync nudge, and how far nudges can go either way.
pub const NUDGE_MS: f64 = 250.0;
pub const MAX_OFFSET_MS: f64 = 30_000.0;

/// What there is to show for one track.
#[derive(Default)]
pub struct TrackLyrics {
    /// The track these belong to; `None` before the first look.
    pub track_id: Option<String>,
    /// Counts every change to what is drawn, so a layout knows it is stale.
    pub revision: u64,
    /// LRC when synced, otherwise plain.
    pub text: Arc<str>,
    /// Empty for plain text.
    pub lines: Vec<Line>,
    /// Every line carries word timing.
    pub word_timed: bool,
    /// The listener's sync nudge, added to every line's time.
    pub offset_ms: f64,
    /// Still looking, and nothing to show yet.
    pub loading: bool,
    /// Where looked-up lyrics came from; `None` for a file's own.
    pub source: Option<LyricsSource>,
    pub instrumental: bool,
    /// A local file: lyrics can be attached and their timing nudged.
    pub is_file: bool,
}

impl TrackLyrics {
    fn show(&mut self, text: Arc<str>, lines: Vec<Line>) {
        self.word_timed = !lines.is_empty() && lines.iter().all(|line| line.words.is_some());
        self.lines = lines;
        self.text = text;
        self.loading = false;
        self.revision += 1;
    }

    /// The lyrics a track carries itself.
    fn show_own(&mut self, track: &TrackRef) {
        let text = track.lyrics.as_deref().unwrap_or_default();
        self.offset_ms = track.lyrics_offset_ms.unwrap_or(0.0);
        self.source = None;
        self.instrumental = false;
        self.show(text.into(), parse_lyrics(text));
    }

    fn show_found(&mut self, found: Option<LyricsResult>) {
        let Some(found) = found else { return self.show("".into(), Vec::new()) };
        let lines = match &found.lines {
            Some(timed) if !timed.is_empty() => from_timed(timed, Some(found.source), Some(&found.text)),
            _ => parse_lyrics(&found.text),
        };
        self.source = Some(found.source);
        self.instrumental = found.instrumental;
        self.show(found.text.into(), lines);
    }

    /// The file's own lyrics, or ones attached to it, rather than looked-up ones.
    fn has_own(&self) -> bool {
        !self.text.is_empty() && self.source.is_none()
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }
}

/// What the lookup needs, capped to what it accepts.
fn request_for(track: &TrackRef) -> LyricsRequest {
    let cap = |s: &str| s.chars().take(500).collect::<String>();
    LyricsRequest {
        route: track.route,
        catalog_id: match &track.source {
            // Library items carry their catalogue twin for lookups keyed by catalogue id.
            TrackSource::Provider { provider_item_id, catalog_id, .. } => {
                Some(catalog_id.clone().unwrap_or_else(|| provider_item_id.clone()))
            }
            TrackSource::File { .. } => None,
        },
        title: cap(&track.title),
        artists: track.artists.iter().map(|a| cap(&a.name)).filter(|name| !name.is_empty()).take(20).collect(),
        album: track.album.as_deref().filter(|album| !album.is_empty()).map(cap),
        duration_ms: track.duration_ms.max(0.0),
    }
}

fn lyrics(ui: &mut Ui) -> &mut TrackLyrics {
    &mut ui.feature_mut::<Lyrics>().track
}

fn wake(tx: &mut Tx) {
    tx.wake_after_key(LYRICS_WAKE, Duration::ZERO);
}

/// Make the playing track's lyrics the ones held, looking them up if they are not. Returns
/// whether that changed what is shown.
pub fn follow_track(ui: &mut Ui) -> bool {
    let track = ui.player.track().cloned();
    let held = lyrics(ui);
    let Some(track) = track else {
        if held.track_id.is_none() {
            return false;
        }
        *held = TrackLyrics { revision: held.revision + 1, ..TrackLyrics::default() };
        return true;
    };
    if held.track_id.as_deref() == Some(&*track.id) {
        return false;
    }
    let is_file = matches!(track.source, TrackSource::File { .. });
    *held = TrackLyrics { track_id: Some(track.id.to_string()), revision: held.revision, is_file, ..TrackLyrics::default() };
    held.show_own(&track);
    let own = !held.is_empty();
    held.loading = !own;
    if is_file {
        // The queue's copy predates lyrics added or nudged after it was queued.
        ui.run(ui.backend().library_track(track.id.to_string()), move |ui, tx, fresh| {
            if !is_current(ui, &track) {
                return;
            }
            match fresh {
                Ok(Some(fresh)) if fresh.lyrics.as_deref().is_some_and(|text| !text.is_empty()) => {
                    if !own || fresh.lyrics != track.lyrics || fresh.lyrics_offset_ms != track.lyrics_offset_ms {
                        lyrics(ui).show_own(&fresh);
                    }
                }
                Ok(fresh) => {
                    lyrics(ui).offset_ms = fresh.and_then(|t| t.lyrics_offset_ms).unwrap_or(0.0);
                    find(ui, &track);
                }
                Err(_) => find(ui, &track),
            }
            wake(tx);
        });
    } else if !own {
        find(ui, &track);
    }
    true
}

/// Whether `track` is still the one shown: an answer for another is dropped.
fn is_current(ui: &mut Ui, track: &TrackRef) -> bool {
    lyrics(ui).track_id.as_deref() == Some(&*track.id)
}

fn find(ui: &mut Ui, track: &Arc<TrackRef>) {
    let track = track.clone();
    ui.run(ui.backend().find_lyrics(request_for(&track)), move |ui, tx, found| {
        // A file attached while the lookup ran wins over what it found.
        if is_current(ui, &track) && !lyrics(ui).has_own() {
            lyrics(ui).show_found(found.ok().flatten());
            wake(tx);
        }
    });
}

fn report(ui: &mut Ui, tx: &mut Tx, error: &CadenceError) {
    let message = if error.message.trim().is_empty() { "Lyrics could not be saved".to_owned() } else { error.message.clone() };
    ui.toast(tx, RouteId::Local, message, false);
}

/// Ask for a lyrics file and attach it to the playing local track.
pub fn import_file(ui: &mut Ui, tx: &mut Tx) {
    let Some(track) = ui.player.track().cloned() else { return };
    let options = FileDialogOptions {
        title: "Choose a lyrics file".into(),
        filters: vec![("Lyrics".into(), vec!["lrc".into(), "txt".into()])],
        ..FileDialogOptions::default()
    };
    tx.open_file(options, move |ui: &mut Ui, answer, tx| match answer {
        Ok(Some(file)) => ui.run(ui.backend().library_import_lyrics(track.id.to_string(), file), move |ui, tx, result| match result {
            Ok(fresh) if is_current(ui, &track) => {
                lyrics(ui).show_own(&fresh);
                wake(tx);
            }
            Ok(_) => {}
            Err(e) => report(ui, tx, &e),
        }),
        Ok(None) => {}
        Err(e) => ui.toast(tx, RouteId::Local, e.to_string(), false),
    });
}

/// Show every line `offset_ms` later. At once, so repeated nudges build on each other.
pub fn set_offset(ui: &mut Ui, tx: &mut Tx, offset_ms: f64) {
    let held = lyrics(ui);
    let Some(id) = held.track_id.clone() else { return };
    held.offset_ms = offset_ms.clamp(-MAX_OFFSET_MS, MAX_OFFSET_MS);
    let offset_ms = held.offset_ms;
    wake(tx);
    ui.run(ui.backend().library_set_lyrics_offset(id, offset_ms), |ui, tx, result| {
        if let Err(e) = result {
            report(ui, tx, &e);
        }
    });
}
