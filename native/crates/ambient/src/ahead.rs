//! Learn the start of local files without waiting for the output tap. One worker owns all I/O.
//! Superseding the queue cancels even a decode in progress. No audio leaves the worker.

use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Weak,
    atomic::{AtomicU64, Ordering},
    mpsc,
};
use std::time::Instant;

use cadence_audio::{
    decode::{DecodeRequest, Decoder, PcmKind},
    fft::FftAnalyzer,
    symphonia_decoder::SymphoniaDecoder,
};
use cadence_protocol::{PlaybackStatus, QueueState, TrackRef, TrackSource};
use cadence_ui::Ui;

use crate::{
    AmbientState,
    beat::{BeatFinder, Grid},
    memory::Memory,
    online::Online,
};

pub(super) fn key(track: &TrackRef, duration: f64) -> Option<Arc<str>> {
    // A radio station has no fixed timeline. A short preview has a different origin.
    if track.id.contains(":station:") || duration <= 0.0 {
        return None;
    }
    Some(format!("{}:{:.0}:{}", track.id, track.duration_ms, preview(track, duration)).into())
}

/// Whether only a part of the song plays.
pub(super) fn preview(track: &TrackRef, duration: f64) -> bool {
    duration < 95_000.0 && duration + 3000.0 < track.duration_ms
}

enum Work {
    Read(u64, Arc<str>, PathBuf, bool),
    Save(Memory),
}

enum Reply {
    Loaded(Memory),
    Identified(u64, Arc<str>),
    Heard(Arc<str>, Grid, bool),
}

pub(crate) struct Ahead {
    send: mpsc::Sender<Work>,
    replies: mpsc::Receiver<Reply>,
    generation: Arc<AtomicU64>,
    queue: Weak<QueueState>,
    current: Option<Arc<str>>,
    saved: Instant,
    pub(super) file_key: Option<Arc<str>>,
    pub(super) online: Online,
}

impl Ahead {
    pub(super) fn save(&mut self, memory: &Memory, now: bool) {
        if now || self.saved.elapsed().as_secs() >= 20 {
            self.saved = Instant::now();
            let _ = self.send.send(Work::Save(memory.clone()));
        }
    }
}

/// Desktop only. Mock windows never read files or write a cache.
pub fn prepare_beats(ui: &mut Ui, profile: &Path) {
    let online = Online::start(profile.join("sideglow-tempo-v1.json"));
    let path = profile.join("sideglow-beats-v1.json");
    let (send, work) = mpsc::channel();
    let (report, replies) = mpsc::channel();
    let generation = Arc::new(AtomicU64::new(0));
    let latest = generation.clone();
    let worker = std::thread::Builder::new().name("beat-ahead".into()).spawn(move || {
        let mut known = load(&path).unwrap_or_default();
        let _ = report.send(Reply::Loaded(known.clone()));
        for job in work {
            match job {
                Work::Save(memory) => {
                    known = memory.clone();
                    let tmp = path.with_extension("tmp");
                    if let Ok(bytes) = serde_json::to_vec(&memory)
                        && bytes.len() <= MAX_BYTES
                        && std::fs::write(&tmp, bytes).is_ok()
                    {
                        let _ = std::fs::rename(tmp, &path);
                    }
                }
                Work::Read(number, song, file, current) => {
                    let stale = || latest.load(Ordering::Relaxed) != number;
                    if stale() {
                        continue;
                    }
                    let Some(song) = file_key(&file, &song) else { continue };
                    if current {
                        let _ = report.send(Reply::Identified(number, song.clone()));
                    }
                    if known.beats(&song, 0.0).is_none()
                        && let Some((grid, double)) = analyse(file, stale)
                        && !stale()
                    {
                        let _ = report.send(Reply::Heard(song, grid, double));
                    }
                }
            }
        }
    });
    if worker.is_ok() {
        ui.feature_mut::<AmbientState>().pulse.ahead =
            Some(Ahead { send, replies, generation, queue: Weak::new(), current: None, file_key: None, saved: Instant::now(), online });
    }
}

const MAX_BYTES: usize = 2 * 1024 * 1024;

fn load(path: &Path) -> Option<Memory> {
    if path.metadata().ok()?.len() > MAX_BYTES as u64 {
        return None;
    }
    let memory: Memory = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    memory.valid().then_some(memory)
}

pub(super) fn poll(ui: &mut Ui, enabled: bool) {
    crate::online::poll(ui, enabled);
    let queue = ui.player.queue.clone();
    let snapshot = &ui.player.snapshot;
    let playing =
        enabled && !ui.player.phone_owns_playback() && matches!(snapshot.status, PlaybackStatus::Playing | PlaybackStatus::Loading);
    let current = snapshot.current.clone().filter(|_| playing);
    let pulse = &mut ui.feature_mut::<AmbientState>().pulse;
    let Some(ahead) = &mut pulse.ahead else { return };
    while let Ok(reply) = ahead.replies.try_recv() {
        match reply {
            Reply::Loaded(memory) => pulse.memory = memory,
            Reply::Identified(number, key) => {
                if number == ahead.generation.load(Ordering::Relaxed) {
                    ahead.file_key = Some(key);
                }
            }
            Reply::Heard(song, grid, double) => {
                if pulse.memory.beats(&song, 0.0).is_none() {
                    pulse.memory.keep(&song, grid, double);
                    ahead.save(&pulse.memory, true);
                }
            }
        }
    }
    let id = current.as_ref().map(|item| item.queue_id.clone());
    if ahead.current == id && ahead.queue.ptr_eq(&Arc::downgrade(&queue)) {
        return;
    }
    ahead.current = id;
    ahead.file_key = None;
    ahead.queue = Arc::downgrade(&queue);
    let number = ahead.generation.fetch_add(1, Ordering::Relaxed) + 1;
    let Some(current) = current else { return };
    let next = queue.next_index().and_then(|i| queue.items.get(i)).filter(|item| item.track.id != current.track.id);
    for item in std::iter::once(&current).chain(next) {
        let track = &item.track;
        if let TrackSource::File { path, .. } = &track.source
            && let Some(song) = key(track, track.duration_ms)
        {
            let _ = ahead.send.send(Work::Read(number, song, path.into(), item.queue_id == current.queue_id));
        }
    }
}

// A library id identifies a path, even when a new edit replaces the song there.
// Stat only on the worker. Never fall back to the old path-only cache on error.
fn file_key(path: &Path, song: &str) -> Option<Arc<str>> {
    let meta = path.metadata().ok()?;
    let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(format!("{song}:{}:{}", meta.len(), modified.as_nanos()).into())
}

fn analyse(path: PathBuf, stale: impl Fn() -> bool) -> Option<(Grid, bool)> {
    if !path.is_file() {
        return None;
    }
    let mut audio = SymphoniaDecoder.open(&DecodeRequest { path, seek_ms: 0, kind: PcmKind::F32, channels: Some(1), info: None }).ok()?;
    let rate = audio.info.sample_rate_hz;
    if !(8000..=384000).contains(&rate) {
        return None;
    }
    let mut fft = FftAnalyzer::new(rate);
    let mut samples = vec![0.0; rate as usize / 60];
    let mut frames = 0;
    let mut finder = BeatFinder::default();
    let mut first: Option<Grid> = None;
    // For a long intro, look beyond the first phrase. Bound the work even for
    // multi-hour mixes. The ordinary case ends after just a few seconds.
    let mut anchors = Vec::new();
    while frames < rate as usize * 60 && !stale() {
        let n = audio.read_f32(&mut samples).ok()?;
        if n == 0 {
            break;
        }
        frames += n;
        fft.feed_latest(&samples[..n]);
        let Some(frame) = fft.peek() else { continue };
        let at = frames as f64 * 1000.0 / f64::from(rate);
        finder.hear(at, &frame.bands);
        if let Some(grid) = finder.sure() {
            let start = first.get_or_insert(grid);
            if (grid.period_ms / start.period_ms - 1.0).abs() > 0.025 || grid.off(start.at_ms).abs() > 45.0 {
                *start = grid;
            } else if grid.at_ms - start.at_ms > 1500.0 && start.at_ms <= 6000.0 {
                return Some((grid.near(0.0), finder.double.unwrap_or(false)));
            }

            // A late lock needs several independent anchors. Refine the period
            // over the entire span and reject a drifting or changing clock.
            if anchors.last().is_none_or(|last: &Grid| grid.at_ms - last.at_ms > 1000.0) {
                anchors.push(grid);
                let first = anchors[0];
                let span = grid.at_ms - first.at_ms;
                if anchors.len() >= 5 && span >= (first.at_ms * 0.5).max(6000.0) {
                    let beats = (span / grid.period_ms).round();
                    let click = Grid { at_ms: first.at_ms, period_ms: span / beats };
                    if beats > 0.0
                        && anchors.iter().all(|g| (g.period_ms / click.period_ms - 1.0).abs() < 0.02 && click.off(g.at_ms).abs() < 25.0)
                    {
                        return Some((click.near(0.0), finder.double.unwrap_or(false)));
                    }
                }
            }
        }
    }
    None
}
