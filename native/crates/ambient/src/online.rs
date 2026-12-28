//! Looks up how fast the songs that are on and up next go, before they play.
//!
//! Apple Music's songs are asked for at Apple, through the same page that browses its catalogue, which also
//! knows where their beats lie. All others, and what Apple has not worked out, at ReccoBeats: free, without a
//! key, and only a tempo. It is told a title and an artist or an ISRC, nothing else. Whatever goes wrong here only
//! means that the song is listened to, as without it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cadence_protocol::{CatalogRequest, PlaybackStatus, ProviderId, QueueState, RepeatMode, SongBeats, TrackRef, TrackSource};
use cadence_ui::Ui;
use cadence_ui::prefs::{Prefs, PulseTempo};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::AmbientState;
use crate::guide::Known;

const RECCOBEATS: &str = "https://api.reccobeats.com/v1";
/// Checks put a server of their own here.
const SERVER_VAR: &str = "CADENCE_TEMPO_API";
const PATIENCE: Duration = Duration::from_secs(6);
/// After an answer that failed nobody is asked for this long.
const REST: Duration = Duration::from_secs(60);
/// How many songs after this one are looked up.
const NEXT: usize = 2;
const SONGS: usize = 600;
const MAX_BYTES: u64 = 4 * 1024 * 1024;
/// What is found is asked for again after half a year, and what is not after two weeks.
const FOUND_S: u64 = 180 * 86_400;
const MISSING_S: u64 = 14 * 86_400;
/// When Apple could not be asked, the other answer only stands in for this long.
const STANDS_IN_S: u64 = 86_400;
/// The same recording is this long to within so much.
const LENGTH_MS: f64 = 2000.0;
/// Two entries of one song agree to this much, and this share of them has to.
const AGREE: f64 = 0.03;
const MOST: f64 = 0.6;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Answer {
    /// `None` when nobody knows the song, or it has no beat to speak of.
    known: Option<Arc<Known>>,
    at_s: u64,
}

type Answers = HashMap<Arc<str>, Answer>;

/// What ReccoBeats is asked about.
#[derive(Clone, Debug)]
struct Song {
    key: Arc<str>,
    title: String,
    artists: Vec<String>,
    duration_ms: f64,
    isrc: Option<String>,
    stands_in: bool,
}

enum Work {
    Ask(Song),
    Save(Answers),
}

enum Reply {
    Loaded(Answers),
    Answered(Arc<str>, Option<Known>, bool),
    Failed(Arc<str>, Duration),
}

pub(crate) struct Online {
    work: mpsc::Sender<Work>,
    replies: mpsc::Receiver<Reply>,
    /// Nothing is asked before what is on disk is known.
    loaded: bool,
    answers: Answers,
    asking: HashSet<Arc<str>>,
    rests_until: Option<Instant>,
    queue: Weak<QueueState>,
    current: Option<Arc<str>>,
    length_ms: f64,
}

fn now_s() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// `length_ms` stands in for songs that come without one, as those of YouTube Music's shelves do.
fn key(track: &TrackRef, length_ms: f64) -> Option<Arc<str>> {
    // A radio station has no tempo of its own.
    let length_ms = if track.duration_ms > 0.0 { track.duration_ms } else { length_ms };
    (!track.id.contains(":station:") && length_ms > 0.0 && !track.title.is_empty()).then(|| format!("{}:{length_ms:.0}", track.id).into())
}

/// The id of a song in Apple's catalogue.
fn apple_song(track: &TrackRef) -> Option<String> {
    let TrackSource::Provider { provider_item_id, catalog_id, .. } = &track.source else { return None };
    let id = catalog_id.as_ref().unwrap_or(provider_item_id);
    (track.route.provider() == ProviderId::Apple && !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then(|| id.clone())
}

impl Online {
    pub(crate) fn start(path: PathBuf) -> Self {
        let (work, jobs) = mpsc::channel();
        let (report, replies) = mpsc::channel();
        let _ = std::thread::Builder::new().name("tempo-online".into()).spawn(move || {
            let _ = report.send(Reply::Loaded(load(&path).unwrap_or_default()));
            let mut server = None;
            for job in jobs {
                match job {
                    Work::Save(answers) => save(&path, &answers),
                    Work::Ask(song) => {
                        let reply = match server.get_or_insert_with(Server::new) {
                            Some(server) => server.ask(&song),
                            None => Err(REST),
                        };
                        let _ = report.send(match reply {
                            Ok(known) => Reply::Answered(song.key, known, song.stands_in),
                            Err(rest) => Reply::Failed(song.key, rest),
                        });
                    }
                }
            }
        });
        let (loaded, asking) = (false, HashSet::new());
        Self {
            work,
            replies,
            loaded,
            answers: HashMap::new(),
            asking,
            rests_until: None,
            queue: Weak::new(),
            current: None,
            length_ms: 0.0,
        }
    }

    /// What is known of a song, if the listener wants it looked up.
    pub(crate) fn known(&self, track: &TrackRef, length_ms: f64, prefs: &Prefs) -> Option<Arc<Known>> {
        (prefs.pulse_tempo == PulseTempo::Online).then_some(())?;
        self.answers.get(&key(track, length_ms)?)?.known.clone()
    }

    fn wants(&self, key: &Arc<str>) -> bool {
        let fresh = |answer: &Answer| now_s().saturating_sub(answer.at_s) < if answer.known.is_some() { FOUND_S } else { MISSING_S };
        !self.asking.contains(key) && !self.answers.get(key).is_some_and(fresh)
    }

    fn answered(&mut self, key: Arc<str>, known: Option<Known>, stands_in: bool) {
        self.asking.remove(&key);
        if !self.answers.contains_key(&key) && self.answers.len() >= SONGS {
            let oldest = self.answers.iter().min_by_key(|(_, answer)| answer.at_s).map(|(key, _)| key.clone());
            oldest.and_then(|key| self.answers.remove(&key));
        }
        let lasts_s = if known.is_some() { FOUND_S } else { MISSING_S };
        let at_s = now_s() - if stands_in { lasts_s - STANDS_IN_S } else { 0 };
        self.answers.insert(key, Answer { known: known.map(Arc::new), at_s });
        let _ = self.work.send(Work::Save(self.answers.clone()));
    }

    fn ask(&mut self, song: Song) {
        if self.rests_until.is_some_and(|until| Instant::now() < until) {
            self.asking.remove(&song.key);
            return;
        }
        let _ = self.work.send(Work::Ask(song));
    }
}

/// Take in what was answered, and ask for what plays and comes next when that has changed.
pub(super) fn poll(ui: &mut Ui, enabled: bool) {
    let snapshot = &ui.player.snapshot;
    let playing = matches!(snapshot.status, PlaybackStatus::Playing | PlaybackStatus::Loading);
    let wanted = enabled && playing && !ui.player.phone_owns_playback() && ui.prefs.pulse_tempo == PulseTempo::Online;
    let current = snapshot.current.clone().filter(|_| wanted);
    // Before it plays, this may still be the length of something else.
    let lengthless = current.as_ref().is_some_and(|item| item.track.duration_ms <= 0.0) && snapshot.status == PlaybackStatus::Playing;
    let length_ms = if lengthless { snapshot.duration_ms } else { 0.0 };
    let queue = ui.player.queue.clone();
    let Some(ahead) = &mut ui.feature_mut::<AmbientState>().pulse.ahead else { return };
    let online = &mut ahead.online;
    while let Ok(reply) = online.replies.try_recv() {
        match reply {
            Reply::Loaded(answers) => (online.answers, online.loaded) = (answers, true),
            Reply::Answered(key, known, stands_in) => online.answered(key, known, stands_in),
            Reply::Failed(key, rest) => {
                online.asking.remove(&key);
                online.rests_until = Some(Instant::now() + rest);
            }
        }
    }
    let id = current.as_ref().map(|item| item.queue_id.clone());
    if !online.loaded || online.current == id && online.length_ms == length_ms && online.queue.ptr_eq(&Arc::downgrade(&queue)) {
        return;
    }
    (online.current, online.queue, online.length_ms) = (id, Arc::downgrade(&queue), length_ms);
    let Some(current) = current else { return };
    let mut wanted = Vec::new();
    let songs = std::iter::once((current.track.clone(), length_ms)).chain(upcoming(&queue).into_iter().map(|track| (track, 0.0)));
    for (track, length_ms) in songs {
        let Some(key) = key(&track, length_ms).filter(|key| online.wants(key)) else { continue };
        online.asking.insert(key.clone());
        let artists = track.artists.iter().map(|artist| artist.name.clone()).collect();
        let song =
            Song { key, title: track.title.clone(), artists, duration_ms: track.duration_ms.max(length_ms), isrc: None, stands_in: false };
        match apple_song(&track) {
            Some(id) => wanted.push((track.route, id, song)),
            None => online.ask(song),
        }
    }
    for (route, song_id, mut song) in wanted {
        let task = ui.backend().catalog(route, CatalogRequest::Beats { song_id });
        ui.run(task, move |ui, _, result| {
            let Some(ahead) = &mut ui.feature_mut::<AmbientState>().pulse.ahead else { return };
            song.stands_in = result.is_err();
            let said = result.ok().and_then(|page| page.beats).unwrap_or_default();
            if let Some(bpm) = said.bpm {
                ahead.online.answered(song.key, from_apple(bpm, &said), false);
            } else {
                song.isrc = said.isrc;
                ahead.online.ask(song);
            }
        });
    }
}

fn from_apple(bpm: f64, said: &SongBeats) -> Option<Known> {
    let sorted = |places: &[f64]| places.windows(2).all(|pair| pair[0] < pair[1]);
    let (beats, bars) =
        if sorted(&said.beats_ms) && sorted(&said.bars_ms) { (&said.beats_ms[..], &said.bars_ms[..]) } else { (&[][..], &[][..]) };
    Known::new(bpm, beats, bars, said.energy, said.danceability).filter(Known::valid)
}

fn upcoming(queue: &QueueState) -> Vec<Arc<TrackRef>> {
    if queue.repeat == RepeatMode::One {
        return Vec::new();
    }
    let order = queue.display_order();
    let at = order.iter().position(|index| *index as i64 == queue.current_index).map_or(0, |at| at + 1);
    let again = if queue.repeat == RepeatMode::All { order.len() } else { 0 };
    let next = order[at.min(order.len())..].iter().chain(&order[..again]).take(NEXT);
    next.filter_map(|index| queue.items.get(*index)).map(|item| item.track.clone()).collect()
}

fn load(path: &Path) -> Option<Answers> {
    if path.metadata().ok()?.len() > MAX_BYTES {
        return None;
    }
    let answers: Answers = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let fine = answers.len() <= SONGS && answers.values().all(|answer| answer.known.as_ref().is_none_or(|known| known.valid()));
    fine.then_some(answers)
}

fn save(path: &Path, answers: &Answers) {
    let tmp = path.with_extension("tmp");
    if let Ok(bytes) = serde_json::to_vec(answers)
        && bytes.len() as u64 <= MAX_BYTES
        && std::fs::write(&tmp, bytes).is_ok()
    {
        let _ = std::fs::rename(tmp, path);
    }
}

#[derive(Deserialize)]
struct Page<T> {
    content: Vec<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Found {
    id: String,
    track_title: String,
    #[serde(default)]
    artists: Vec<Artist>,
    #[serde(default)]
    duration_ms: f64,
}

#[derive(Deserialize)]
struct Artist {
    name: String,
}

#[derive(Deserialize)]
struct Features {
    tempo: f64,
    energy: f64,
    danceability: f64,
}

struct Server {
    client: reqwest::blocking::Client,
    url: String,
}

impl Server {
    fn new() -> Option<Self> {
        let client = reqwest::blocking::Client::builder().user_agent("Cadence/0.1").timeout(PATIENCE).build().ok()?;
        Some(Self { client, url: std::env::var(SERVER_VAR).unwrap_or_else(|_| RECCOBEATS.into()) })
    }

    /// `Err` is how long to leave it alone.
    fn get<T: serde::de::DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<Vec<T>, Duration> {
        let mut url = reqwest::Url::parse(&format!("{}/{path}", self.url)).map_err(|_| REST)?;
        url.query_pairs_mut().extend_pairs(query);
        let reply = self.client.get(url).send().map_err(|_| REST)?;
        if reply.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(Vec::new());
        }
        if !reply.status().is_success() {
            let after = reply.headers().get("retry-after").and_then(|after| after.to_str().ok()?.parse().ok());
            return Err(after.map_or(REST, |seconds: u64| Duration::from_secs(seconds.clamp(5, 3600))));
        }
        let page: Page<T> = serde_json::from_slice(&reply.bytes().map_err(|_| REST)?).map_err(|_| REST)?;
        Ok(page.content)
    }

    fn ask(&self, song: &Song) -> Result<Option<Known>, Duration> {
        if let Some(isrc) = &song.isrc {
            let known = known_from(&self.get("audio-features", &[("ids", isrc)])?);
            if known.is_some() {
                return Ok(known);
            }
        }
        let title = short(&song.title);
        let artist = song.artists.first().map(|name| credits(name).swap_remove(0)).unwrap_or_default();
        if title.is_empty() || artist.is_empty() {
            return Ok(None);
        }
        let mut found: Vec<Found> = self.get("track/search", &[("searchText", title), ("artist", &artist), ("size", "25")])?;
        found.retain(|found| same(song, found));
        // Some songs it only finds without the artist.
        if found.is_empty() {
            found = self.get("track/search", &[("searchText", title), ("size", "50")])?;
            found.retain(|found| same(song, found));
        }
        if found.is_empty() {
            return Ok(None);
        }
        let ids: Vec<&str> = found.iter().take(10).map(|found| found.id.as_str()).collect();
        Ok(known_from(&self.get("audio-features", &[("ids", &ids.join(","))])?))
    }
}

/// What most entries of a song agree on.
fn known_from(features: &[Features]) -> Option<Known> {
    let agrees = |a: &Features, b: &Features| [0.5, 1.0, 2.0].iter().any(|times| (a.tempo * times / b.tempo - 1.0).abs() < AGREE);
    let agreeing = |one: &Features| features.iter().filter(|other| agrees(one, other)).count();
    let best = features.iter().rev().max_by_key(|one| agreeing(one))?;
    if (agreeing(best) as f64) < MOST * features.len() as f64 {
        return None;
    }
    Known::new(best.tempo, &[], &[], Some(best.energy), Some(best.danceability)).filter(Known::valid)
}

/// The words of a name without case, accents and punctuation.
fn plain(name: &str) -> String {
    let lower = name.to_lowercase().replace(['\'', '’'], "");
    let letters: String =
        lower.nfkd().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    letters.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A title up to what is said about it in brackets or after a dash.
fn short(title: &str) -> &str {
    let end = [" (", " [", " - "].iter().filter_map(|mark| title.find(mark)).filter(|at| *at > 0).min();
    title[..end.unwrap_or(title.len())].trim()
}

/// What a title is told apart by. Guests, and words for the recording that everyone knows, say nothing. Any
/// other word does: a live take or a remix goes at another speed.
fn telling(title: &str) -> String {
    const GUESTS: [&str; 3] = ["feat", "ft", "with"];
    const USUAL: [&str; 9] =
        ["remaster", "explicit", "clean", "deluxe", "album version", "original version", "single version", "original mix", "bonus track"];
    let idle = |part: &str| {
        let part = plain(part);
        let first = part.split(' ').next().unwrap_or_default();
        GUESTS.contains(&first)
            || USUAL.iter().any(|usual| part.contains(usual)) && !["live", "remix", "acoustic"].iter().any(|word| part.contains(word))
    };
    let mut kept = short(title).to_owned();
    if let Some(at) = kept.to_lowercase().find(" feat. ").filter(|at| kept.is_char_boundary(*at)) {
        kept.truncate(at);
    }
    let rest = title[short(title).len()..].replace(" - ", " (");
    for part in rest.split(['(', '[']).map(|part| part.trim_end_matches([')', ']', ' '])).filter(|part| !part.is_empty() && !idle(part)) {
        kept.push(' ');
        kept.push_str(part);
    }
    plain(&kept)
}

/// Everyone a credit names, and first the credit's lead.
fn credits(name: &str) -> Vec<String> {
    let mut names: Vec<String> = vec![name.to_owned()];
    for mark in [", ", " & ", " x ", " X ", " and ", " feat. ", " ft. ", " with "] {
        names = names.iter().flat_map(|name| name.split(mark)).map(|name| name.trim().to_owned()).collect();
    }
    names.push(name.to_owned());
    names
}

fn same(song: &Song, found: &Found) -> bool {
    let wanted: Vec<String> =
        song.artists.iter().flat_map(|name| credits(name)).map(|name| plain(&name)).filter(|name| !name.is_empty()).collect();
    (found.duration_ms - song.duration_ms).abs() <= LENGTH_MS
        && telling(&found.track_title) == telling(&song.title)
        && found.artists.iter().any(|artist| wanted.contains(&plain(&artist.name)))
}
