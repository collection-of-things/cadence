//! The playback engine: one PCM graph from decode to output.
//!
//! graph:  decode -> DSP (EQ + ReplayGain, skipped on bypass) -> resample
//!         -> bounded ring buffer -> output callback pull -> FFT tap -> device
//!
//! The output callback only pops samples, applies volume, and taps the
//! FFT/dump rings. Decode/DSP/resample/alloc all happen on producer threads.
//! Device callbacks never take the core lock: a feeder thread pulls into a
//! lock-free staging ring that the callback drains (paused_flag silences
//! without draining; clear_epoch drops staged PCM on seek/clear/load).
//! Control threads never hold `core` across device opens (rebuild_stream
//! drops/opens sinks outside the lock), so the callback's worst-case wait is
//! one brief critical section — bounded, documented, non-allocating.

use crate::decode::{AudioInfo, BitDepth, DecodeRequest, Decoder, PcmKind};
use crate::dsp::Dsp;
use crate::events::{EngineEvent, EventSink};
use crate::fft::FftAnalyzer;
use crate::resample::{plan as resample_plan, ResamplePlan, StreamingResampler};
use crate::ringbuf::{self, Consumer, Producer};
use crate::sink::{DeviceCaps, Negotiated, Sink};
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq, Eq, Copy)]
pub enum PlayState {
    Idle,
    Loading,
    Playing,
    Paused,
    Stopped,
    Error,
}

impl PlayState {
    pub fn as_str(self) -> &'static str {
        match self {
            PlayState::Idle => "idle",
            PlayState::Loading => "loading",
            PlayState::Playing => "playing",
            PlayState::Paused => "paused",
            PlayState::Stopped => "stopped",
            PlayState::Error => "error",
        }
    }
}

#[derive(Debug, Clone)]
pub enum SourceSpec {
    File {
        path: PathBuf,
    },
    /// PCM pushed by the coordinator via audio.feed after audio.load.
    PcmStream {
        sample_rate_hz: u32,
        channels: u32,
        bit_depth: BitDepth,
    },
}

#[derive(Debug, Clone)]
pub struct LoadParams {
    pub queue_id: String,
    pub generation_id: u64,
    pub source: SourceSpec,
    pub start_paused: bool,
    pub position_ms: u64,
    pub replay_gain_db: Option<f64>,
}

// ---------------------------------------------------------------------------
// Output core: shared with the sink callback. Hot path = pull_*().
// ---------------------------------------------------------------------------

/// Typed ring-buffer reader for one track's decoded+processed samples.
enum PipeReader {
    F32(Consumer<f32>),
    S32(Consumer<i32>),
}

impl PipeReader {
    fn is_drained(&self) -> bool {
        match self {
            PipeReader::F32(c) => c.is_drained(),
            PipeReader::S32(c) => c.is_drained(),
        }
    }
    fn coming_in(&self) -> Option<usize> {
        match self {
            PipeReader::F32(c) => c.coming_in(),
            PipeReader::S32(c) => c.coming_in(),
        }
    }
    fn abort(&self) {
        match self {
            PipeReader::F32(c) => c.abort(),
            PipeReader::S32(c) => c.abort(),
        }
    }
    fn wake_producer(&self) {
        match self {
            PipeReader::F32(c) => c.wake_producer(),
            PipeReader::S32(c) => c.wake_producer(),
        }
    }
}

static NEXT_TRACK_INSTANCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Reader + track metadata carried through the render chain.
struct TrackReader {
    /// Unique per spawned pipeline — lets the monitor tell a stale queued
    /// event (pre-seek/pre-load) apart from one belonging to the live track.
    instance: u64,
    queue_id: String,
    duration_ms: u64,
    /// source-time offset this pipeline decodes from (for position math)
    seek_offset_ms: u64,
    pipe: PipeReader,
    /// this reader's own fidelity-bypass flag — promotion must adopt it
    /// (the successor may be non-bypass on the same stream format)
    bypass: bool,
    /// the negotiated format this reader renders — installs verify the
    /// stream still matches so a concurrent rebuild can't pin an
    /// old-format reader onto a new stream
    neg: Negotiated,
    /// set by producer once it has buffered data or finished
    ready: Arc<AtomicBool>,
    decode_error: Arc<OnceLock<String>>,
}

#[derive(Debug)]
struct TrackEnd {
    queue_id: String,
    instance: u64,
    decode_error: Arc<OnceLock<String>>,
}

/// Events the output thread cannot emit itself; drained by the monitor.
#[derive(Debug)]
enum CoreEvent {
    /// Active track drained; prefetched track took over on the same stream.
    Boundary {
        ended_queue_id: String,
        ended_instance: u64,
        started_queue_id: String,
        started_instance: u64,
        started_duration_ms: u64,
        /// the promoted reader's own fidelity-bypass flag
        started_bypass: bool,
        gapless: bool,
    },
    /// Active track drained with nothing behind it.
    Ended(TrackEnd),
}

/// Bound on queued CoreEvents. Track-boundary events are rare and the
/// monitor drains them every 20ms; 64 is unreachable in practice. The
/// VecDeque is created with this capacity, so pushes below the cap never
/// allocate on the callback thread.
const MAX_CORE_EVENTS: usize = 64;

/// Bound on retired track readers awaiting reclamation. Track ends are
/// seconds apart and the monitor drains this every 20ms; 8 is
/// unreachable in practice. The VecDeque is created with this capacity,
/// so pushes below the cap never allocate on the callback thread.
const MAX_RETIRED_READERS: usize = 8;
/// How long playback has to be out of samples before it counts as buffering. A new track's first
/// samples take some 25 ms, and reporting that gap made the play button flip back for a moment.
const BUFFERING_AFTER: std::time::Duration = std::time::Duration::from_millis(150);

/// Rendered-sample dump: the callback taps f32 into a ring (drop-on-full);
/// a writer thread does the file I/O so the callback never touches the
/// filesystem. Under --null-fast the writer can fall behind and samples are
/// dropped — the dump stays lossless at real-time pacing, which is what the
/// probe and tests use.
struct Dump {
    tap: Producer<f32>,
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Dump {
    /// Signal the writer thread and join it (flushes the BufWriter).
    fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for Dump {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Everything the output callback touches. One Mutex, held briefly.
pub struct OutputCore {
    pub negotiated: Negotiated,
    pub paused: bool,
    pub volume: f32,
    active: Option<TrackReader>,
    next: Option<TrackReader>,
    /// output frames emitted for `active` since it became current
    frames_played: u64,
    /// Source-time origin of the frames above, retained while the tail drains.
    position_offset_ms: u64,
    events: VecDeque<CoreEvent>,
    /// Ended readers parked for the monitor to drop. A TrackReader owns
    /// its ring buffer (~buffer_secs of samples) — freeing that inside
    /// the audio callback is an RT violation, so advance_track moves
    /// ownership here instead and the monitor reclaims it off-thread.
    retired: VecDeque<TrackReader>,
    /// The last render ran out of samples before its buffer was full.
    stalled: bool,
    /// bumped on every pull-side track boundary (promotion or end) —
    /// command paths use it to detect a boundary landing mid-respawn,
    /// including ones whose event is still in flight to the monitor
    boundary_seq: u64,
    /// the last track ended with nothing behind it — set by advance_track,
    /// cleared when a new track is installed. Distinguishes "active is
    /// None because playback ended" from "active is None because a
    /// rebuild cleared it". pub(crate) so the feeder can stop topping
    /// the staging ring with post-EOF silence.
    pub(crate) ended_pending: bool,
    /// a stream rebuild is between clear_all and the negotiated commit —
    /// readers spawned or installed in this window would attach to a
    /// format that is about to change.
    rebuilding: bool,
    fft_tap: Producer<f32>,
    /// Shared spectrum gate. When false the render path performs no FFT
    /// copy at all; the monitor likewise skips analysis and emission.
    spectrum_enabled: Arc<AtomicBool>,
    /// optional f32le dump tap of everything rendered (null-sink diagnostics)
    dump: Option<Dump>,
    /// reusable f32 scratch for pull_s16 (preallocated, grows once)
    scratch16: Vec<f32>,
    /// Bumped on control changes that invalidate already-pulled PCM
    /// (seek/clear/load). Device callbacks poll it and flush their
    /// staging rings so stale samples can't play past the control point.
    /// Pause does NOT bump: the ring keeps the pre-pause tail so resume
    /// continues seamlessly — callbacks zero-fill via paused_flag instead.
    pub clear_epoch: Arc<std::sync::atomic::AtomicU64>,
    /// Atomic mirror of `paused` for device callbacks, which can't lock
    /// the core. Paused callbacks output silence WITHOUT draining the
    /// staging ring — the pre-pause tail plays on resume.
    pub paused_flag: Arc<AtomicBool>,
    /// Sink threads with nothing to render, waiting for `wake_render`.
    parked: Vec<std::thread::Thread>,
}

impl OutputCore {
    /// Invalidate staged PCM: every staging ring fed from this core
    /// drops its queued samples on the next callback.
    pub fn flush_output(&self) {
        self.clear_epoch
            .fetch_add(1, std::sync::atomic::Ordering::Release);
        for thread in &self.parked {
            thread.unpark();
        }
    }
}

impl OutputCore {
    /// True while pulling would only produce silence that nothing waits for.
    pub(crate) fn render_idle(&self) -> bool {
        // Paused wins over a rebuild: a feeder must never stage silence
        // ahead of the audio a resume is about to play.
        self.paused
            || (!self.rebuilding
                && !self.ended_pending
                && self.active.is_none()
                && self.next.is_none())
    }

    /// Samples the live track has ready, while more of it is to come. `None` when the next pull needs no care.
    pub(crate) fn coming_in(&self) -> Option<usize> {
        let track = self.active.as_ref().filter(|_| !self.rebuilding)?;
        track.pipe.coming_in()
    }

    /// Register the calling sink thread before it parks. Done under the
    /// `core` lock, so a later `wake_render` cannot be missed.
    pub(crate) fn park_render_thread(&mut self) {
        let current = std::thread::current();
        self.parked.retain(|t| t.id() != current.id());
        self.parked.push(current);
    }

    fn wake_render(&mut self) {
        for thread in self.parked.drain(..) {
            thread.unpark();
        }
        if let Some(track) = self.active.as_ref() {
            track.pipe.wake_producer();
        }
    }

    #[inline]
    fn write_fft_tap(&self, samples: &[f32]) {
        if self.spectrum_enabled.load(Ordering::Acquire) {
            let _ = self.fft_tap.write(samples);
        }
    }

    /// Fill `out` with f32 output samples. Hot path: pops ring, applies
    /// volume, taps FFT + dump rings (drop-on-full). No allocation and no
    /// blocking I/O — safe to call on the device callback thread. Zero-fills
    /// on underrun/pause.
    pub fn pull_f32(&mut self, out: &mut [f32]) {
        if self.paused || self.rebuilding {
            out.fill(0.0);
            return;
        }
        let ch = self.negotiated.channels.max(1) as u64;
        let mut filled = 0;
        while filled < out.len() {
            let Some(track) = self.active.as_ref() else {
                out[filled..].fill(0.0);
                break;
            };
            let n = match &track.pipe {
                PipeReader::F32(c) => c.read_aligned(&mut out[filled..], ch as usize),
                PipeReader::S32(c) => {
                    // Defensive: s32 pipe into f32 sink shouldn't happen
                    // (pipelines are built for the negotiated format).
                    let mut tmp = [0i32; 2048];
                    let want = (out.len() - filled).min(tmp.len());
                    let got = c.read_aligned(&mut tmp[..want], ch as usize);
                    for i in 0..got {
                        out[filled + i] = tmp[i] as f32 / 2147483648.0f32;
                    }
                    got
                }
            };
            filled += n;
            self.frames_played += (n / ch as usize) as u64;
            if n == 0 {
                if track.pipe.is_drained() {
                    match self.advance_track() {
                        true => continue, // gapless: keep filling
                        false => {
                            out[filled..].fill(0.0);
                            break;
                        }
                    }
                }
                self.stalled = true;
                out[filled..].fill(0.0);
                break;
            } else {
                self.stalled = false;
            }
        }
        // FFT taps the source level BEFORE volume — muting or turning the
        // volume down must not starve the visualizer.
        self.write_fft_tap(out);
        let vol = self.volume;
        if (vol - 1.0).abs() > f32::EPSILON {
            for s in out.iter_mut() {
                *s *= vol;
            }
        }
        if let Some(d) = &self.dump {
            let _ = d.tap.write(out);
        }
    }

    /// Fill S32 output, retaining processing headroom until final gain and clipping.
    pub fn pull_s32(&mut self, out: &mut [i32]) {
        if self.paused || self.rebuilding {
            out.fill(0);
            return;
        }
        let ch = self.negotiated.channels.max(1) as u64;
        let volume = self.volume as f64;
        let mut tap = [0f32; 2048];
        let mut filled = 0;
        while filled < out.len() {
            let Some(track) = self.active.as_ref() else {
                out[filled..].fill(0);
                break;
            };
            let n = match &track.pipe {
                PipeReader::S32(c) => {
                    let got = c.read_aligned(&mut out[filled..], ch as usize);
                    for chunk in out[filled..filled + got].chunks_mut(tap.len()) {
                        for (i, sample) in chunk.iter().enumerate() {
                            tap[i] = *sample as f32 / 2147483648.0f32;
                        }
                        self.write_fft_tap(&tap[..chunk.len()]);
                        if (self.volume - 1.0).abs() > f32::EPSILON {
                            for sample in chunk {
                                *sample = (*sample as f64 * volume)
                                    .round()
                                    .clamp(i32::MIN as f64, i32::MAX as f64)
                                    as i32;
                            }
                        }
                    }
                    got
                }
                PipeReader::F32(c) => {
                    let mut tmp = [0f32; 2048];
                    let want = (out.len() - filled).min(tmp.len());
                    let got = c.read_aligned(&mut tmp[..want], ch as usize);
                    self.write_fft_tap(&tmp[..got]);
                    for i in 0..got {
                        // DSP and resampling may exceed unity. Attenuate
                        // before the only integer conversion, so representable
                        // output peaks are not clipped prematurely.
                        out[filled + i] = (tmp[i] as f64 * volume * 2147483648.0)
                            .round()
                            .clamp(i32::MIN as f64, i32::MAX as f64)
                            as i32;
                    }
                    got
                }
            };
            filled += n;
            self.frames_played += (n / ch as usize) as u64;
            if n == 0 {
                if track.pipe.is_drained() {
                    match self.advance_track() {
                        true => continue,
                        false => {
                            out[filled..].fill(0);
                            break;
                        }
                    }
                }
                self.stalled = true;
                out[filled..].fill(0);
                break;
            } else {
                self.stalled = false;
            }
        }
        // Keep the FFT's source-level sample clock through an underrun/end.
        tap.fill(0.0);
        let mut remaining = out.len() - filled;
        while remaining > 0 {
            let n = remaining.min(tap.len());
            self.write_fft_tap(&tap[..n]);
            remaining -= n;
        }
        if let Some(d) = &self.dump {
            let mut i = 0;
            while i < out.len() {
                let n = (out.len() - i).min(tap.len());
                for j in 0..n {
                    tap[j] = out[i + j] as f32 / 2147483648.0f32;
                }
                let _ = d.tap.write(&tap[..n]);
                i += n;
            }
        }
    }

    /// Fill `out` with i16 samples for devices whose only supported formats
    /// are s16. Renders through pull_f32 (volume, FFT + dump taps all apply),
    /// then converts with round + clip. The scratch buffer is preallocated
    /// so the real-time path does not allocate after warmup.
    pub fn pull_s16(&mut self, out: &mut [i16]) {
        let mut tmp = std::mem::take(&mut self.scratch16);
        // Grow-only: after warmup the capacity covers every callback size,
        // so the RT path never allocates.
        if tmp.len() < out.len() {
            tmp.resize(out.len(), 0.0);
        }
        self.pull_f32(&mut tmp[..out.len()]);
        for (i, s) in tmp[..out.len()].iter().enumerate() {
            // ffmpeg's s16<->f32 convention scales by 2^15: s16-representable
            // values round-trip exactly. (32768.0, not i16::MAX.)
            out[i] = (*s * 32768.0)
                .round()
                .clamp(i16::MIN as f32, i16::MAX as f32) as i16;
        }
        self.scratch16 = tmp;
    }

    /// Promote a successor on the same stream after clean EOF. A failed
    /// decoder drains its buffered audio and then reports the failure.
    fn advance_track(&mut self) -> bool {
        self.boundary_seq += 1;
        let mut ended = self.active.take().unwrap();
        // Move the queue id into the event without cloning (no RT alloc)
        // and park the reader for the monitor to reclaim.
        let ended_queue_id = std::mem::take(&mut ended.queue_id);
        let ended_instance = ended.instance;
        let decode_error = Arc::clone(&ended.decode_error);
        self.retire(ended);
        let can_promote = decode_error.get().is_none()
            && self
                .next
                .as_ref()
                .is_some_and(|next| next.decode_error.get().is_none());
        if can_promote {
            let next = self.next.take().unwrap();
            let gapless = next.ready.load(Ordering::Acquire) && !next.pipe.is_drained();
            self.push_event(CoreEvent::Boundary {
                ended_queue_id,
                ended_instance,
                started_queue_id: next.queue_id.clone(),
                started_instance: next.instance,
                started_duration_ms: next.duration_ms,
                started_bypass: next.bypass,
                gapless,
            });
            self.frames_played = 0;
            self.position_offset_ms = next.seek_offset_ms;
            self.active = Some(next);
            true
        } else {
            self.ended_pending = true;
            self.push_event(CoreEvent::Ended(TrackEnd {
                queue_id: ended_queue_id,
                instance: ended_instance,
                decode_error,
            }));
            false
        }
    }

    /// Park an ended reader for reclamation by the monitor thread. Bounded;
    /// the drop-on-full fallback frees one ring inline — the same cost the
    /// engine always paid, now only reachable if the monitor stalls.
    fn retire(&mut self, track: TrackReader) {
        if self.retired.len() >= MAX_RETIRED_READERS {
            self.retired.pop_front();
        }
        self.retired.push_back(track);
    }

    /// Queue an event for the monitor. Bounded: drops rather than growing
    /// past MAX_CORE_EVENTS (the VecDeque was preallocated, so in-bounds
    /// pushes never allocate on the callback thread).
    fn push_event(&mut self, ev: CoreEvent) {
        if self.events.len() < MAX_CORE_EVENTS {
            self.events.push_back(ev);
        }
    }

    /// Swap in a new render track (load / seek rebuild / reopen).
    /// Staged PCM from the previous reader is stale — flush it.
    /// (Gapless promotions in `advance_track` assign `self.active`
    /// directly and deliberately skip this: the pull sequence is
    /// already seamless.)
    fn set_active(&mut self, track: TrackReader) {
        self.flush_output();
        if let Some(old) = self.active.take() {
            old.pipe.abort();
        }
        self.frames_played = 0;
        self.position_offset_ms = track.seek_offset_ms;
        self.stalled = false;
        self.ended_pending = false;
        self.active = Some(track);
    }

    /// Install (or replace) the prefetched successor.
    fn set_next(&mut self, track: TrackReader) {
        if let Some(old) = self.next.take() {
            old.pipe.abort();
        }
        self.next = Some(track);
    }

    fn clear_all(&mut self) {
        if let Some(t) = self.active.take() {
            t.pipe.abort();
        }
        if let Some(t) = self.next.take() {
            t.pipe.abort();
        }
        self.frames_played = 0;
        self.position_offset_ms = 0;
        self.stalled = false;
        self.flush_output();
    }

    fn position_ms(&self) -> u64 {
        self.position_offset_ms + self.frames_played * 1000 / self.negotiated.rate.max(1) as u64
    }
}

// ---------------------------------------------------------------------------
// Feed (audio.load kind=pcm-stream, audio.feed pushes bytes)
// ---------------------------------------------------------------------------

/// Shared byte queue for a pushed PCM stream. base64-decoded bytes land in
/// `buf`; `closed` marks end-of-stream.
///
/// Bounded: `push` blocks while the buffer is full and fails after
/// `PUSH_TIMEOUT`, so audio.feed applies real backpressure to the JSON-RPC
/// caller instead of growing memory without bound (e.g. a paused stream).
/// The wait is interruptible by `close`/`abort`.
pub struct Feed {
    buf: Mutex<VecDeque<u8>>,
    cv: Condvar,
    closed: AtomicBool,
}

impl Feed {
    /// ~4 MiB ≈ 23s of 44.1kHz/16-bit stereo PCM.
    const CAP: usize = 4 * 1024 * 1024;
    /// How long a push may wait for drain before erroring.
    const PUSH_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(500);

    /// Append bytes atomically, blocking while the buffer is at CAP. On
    /// timeout the appended prefix is rolled back — a partially-accepted
    /// chunk would misalign every later byte in the stream.
    fn push(&self, bytes: &[u8]) -> Result<()> {
        self.push_within(bytes, false)
    }
    /// `patient` waits for room however long it takes; only close or abort
    /// ends the wait.
    fn push_within(&self, bytes: &[u8], patient: bool) -> Result<()> {
        let mut buf = self.buf.lock().unwrap();
        let mut deadline = std::time::Instant::now() + Self::PUSH_TIMEOUT;
        let mut off = 0;
        while off < bytes.len() {
            if self.closed.load(Ordering::Acquire) {
                buf.drain(..off);
                bail!("feed closed");
            }
            let space = Self::CAP.saturating_sub(buf.len());
            if space > 0 {
                let n = space.min(bytes.len() - off);
                buf.extend(bytes[off..off + n].iter().copied());
                off += n;
                self.cv.notify_all();
                continue;
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                if patient {
                    deadline = now + Self::PUSH_TIMEOUT;
                    continue;
                }
                buf.drain(..off);
                bail!(
                    "feed full: no drain within {}ms",
                    Self::PUSH_TIMEOUT.as_millis()
                );
            }
            let (g, t) = self.cv.wait_timeout(buf, deadline - now).unwrap();
            buf = g;
            if t.timed_out() && !patient {
                buf.drain(..off);
                bail!(
                    "feed full: no drain within {}ms",
                    Self::PUSH_TIMEOUT.as_millis()
                );
            }
        }
        Ok(())
    }
    fn close(&self) {
        self.closed.store(true, Ordering::Release);
        self.cv.notify_all();
    }
    /// Discard buffered bytes and close immediately.
    fn abort(&self) {
        self.buf.lock().unwrap().clear();
        self.close();
    }
    /// Blocking read of up to `n` bytes; returns <n only at close.
    fn read(&self, out: &mut [u8]) -> usize {
        let mut buf = self.buf.lock().unwrap();
        loop {
            if !buf.is_empty() {
                let n = out.len().min(buf.len());
                for (i, b) in buf.drain(..n).enumerate() {
                    out[i] = b;
                }
                // space opened up: wake any push waiting on a full buffer
                self.cv.notify_all();
                return n;
            }
            if self.closed.load(Ordering::Acquire) {
                return 0;
            }
            let (g, _t) = self
                .cv
                .wait_timeout(buf, std::time::Duration::from_millis(50))
                .unwrap();
            buf = g;
        }
    }
}

// ---------------------------------------------------------------------------
// Engine
// ---------------------------------------------------------------------------

pub struct EngineConfig {
    /// true when running against the virtual null device
    pub null_sink: bool,
    /// null device rate (ignored for cpal)
    pub null_rate: u32,
    /// null device sample format
    pub null_kind: PcmKind,
    /// null sink without real-time pacing (integration tests)
    pub null_fast: bool,
    /// null sink that stages its sound like a real device
    pub null_staged: bool,
    /// dump rendered f32le to this path in null-sink mode
    pub null_dump: Option<PathBuf>,
    /// ring buffer capacity in seconds of output audio
    pub buffer_secs: f32,
    /// Lazy-output mode, for embedders that start with a placeholder sink.
    /// The stream is closed after this long stopped (never while paused: the
    /// staging ring holds pre-pause PCM a close would destroy) and the next
    /// load reopens it; `set_device` with no live stream only records the
    /// target, so choosing a device never opens hardware. `None` is the
    /// stdio service's behaviour: the stream, once open, stays open.
    pub idle_close_after: Option<std::time::Duration>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            null_sink: false,
            null_rate: 48000,
            null_kind: PcmKind::F32,
            null_fast: false,
            null_staged: false,
            null_dump: None,
            buffer_secs: 1.5,
            idle_close_after: None,
        }
    }
}

struct EngineState {
    generation: u64,
    /// Every generation up to this one was stopped. A load of one that is still opening its file, or
    /// has not begun, must not start playing.
    stopped_through: Option<u64>,
    queue_id: Option<String>,
    /// Instance id of the live track — stale queued events carry the old
    /// instance and get dropped instead of clobbering fresh state.
    current_instance: u64,
    source: Option<SourceSpec>,
    state: PlayState,
    duration_ms: u64,
    fidelity: bool,
    eq_bands: Vec<(f64, f64)>,
    /// ReplayGain user toggle — tag gains are only applied when enabled.
    /// Off by default: mpv-style transparent loudness.
    replay_gain: bool,
    replay_gain_db: Option<f64>,
    /// A native-format stream that failed to open once on this device —
    /// plans skip it until the backoff expires (a transient failure
    /// shouldn't downgrade the format for the whole session). Also
    /// cleared on set_device and on a successful open at the same format.
    native_failed: Option<(Negotiated, std::time::Instant)>,
    /// honesty flag for the current render track
    fidelity_bypass: bool,
    feeds: HashMap<String, Arc<Feed>>,
    prefetch: Option<PrefetchState>,
    reported_prefetch_ready: bool,
}

const LOAD_OVERTAKEN: &str = "stopped, or overtaken by another track, before it finished loading";

impl EngineState {
    fn is_stopped(&self, generation: u64) -> bool {
        self.stopped_through
            .is_some_and(|stopped| generation <= stopped)
    }

    /// Whether a load of `generation` lost its claim while it opened its file.
    fn has_moved_past(&self, generation: u64) -> bool {
        self.generation != generation || self.is_stopped(generation)
    }
}

struct PrefetchState {
    queue_id: String,
    source: SourceSpec,
    replay_gain_db: Option<f64>,
    ready: Arc<AtomicBool>,
    /// the generation that armed it — a slot from an older generation
    /// must never reopen against a newer track's end
    generation: u64,
}

/// Producer thread bookkeeping (join handle kept so abort can detach cleanly).
type ProducerHandle = std::thread::JoinHandle<()>;

/// Negotiated stream params + source meta for a track, without spawning.
struct TrackPlan {
    src_rate: u32,
    src_channels: u32,
    src_depth: BitDepth,
    duration_ms: u64,
    neg: Negotiated,
    rplan: ResamplePlan,
    bypass: bool,
    /// True when `neg` came from the device's native acceptance of the
    /// source format (not the device default). Lets the spawn path fall
    /// back to the default negotiation if that stream won't open.
    native: bool,
    /// Probe result for file sources — threaded into DecodeRequest so the
    /// producer's ffmpeg spawn doesn't re-run ffprobe.
    info: Option<AudioInfo>,
}

pub struct Engine {
    emit: Arc<dyn Fn(Value) + Send + Sync>,
    typed_sinks: Mutex<Vec<EventSink>>,
    json_events_enabled: AtomicBool,
    decoder: Arc<dyn Decoder>,
    cfg: EngineConfig,
    core: Arc<Mutex<OutputCore>>,
    state: Mutex<EngineState>,
    sink: Mutex<Option<Box<dyn Sink>>>,
    /// Serializes stream rebuilds (set_device / fidelity / format mismatch)
    /// so two of them can never interleave a sink swap.
    stream_mu: Mutex<()>,
    /// Monotonic install generation — bumps on every sink install so the
    /// monitor's dead-report latch keys on identity, not a heap address
    /// the allocator can hand out again.
    sink_gen: std::sync::atomic::AtomicU64,
    caps: Mutex<Arc<dyn DeviceCaps>>,
    monitor_stop: Arc<AtomicBool>,
    monitor_epoch: std::sync::atomic::AtomicU64,
    monitor_wait: Mutex<()>,
    monitor_cv: Condvar,
    monitor_handle: Mutex<Option<std::thread::JoinHandle<()>>>,
    spectrum_enabled: Arc<AtomicBool>,
    spectrum_dense: AtomicBool,
    producer: Mutex<Option<ProducerHandle>>,
    prefetch_producer: Mutex<Option<ProducerHandle>>,
    fft_cons: Consumer<f32>,
}

impl Engine {
    pub fn new(
        cfg: EngineConfig,
        emit: Arc<dyn Fn(Value) + Send + Sync>,
        sink: Box<dyn Sink>,
        caps: Arc<dyn DeviceCaps>,
        fft_cons: Consumer<f32>,
        core: Arc<Mutex<OutputCore>>,
    ) -> Arc<Self> {
        let spectrum_enabled = Arc::clone(&core.lock().unwrap().spectrum_enabled);
        let e = Engine {
            emit,
            typed_sinks: Mutex::new(Vec::new()),
            json_events_enabled: AtomicBool::new(true),
            #[cfg(feature = "symphonia-decoder")]
            decoder: Arc::new(crate::symphonia_decoder::SymphoniaDecoder),
            #[cfg(not(feature = "symphonia-decoder"))]
            decoder: Arc::new(crate::decode::FfmpegDecoder),
            cfg,
            core,
            state: Mutex::new(EngineState {
                generation: 0,
                stopped_through: None,
                queue_id: None,
                current_instance: 0,
                source: None,
                state: PlayState::Idle,
                duration_ms: 0,
                fidelity: false,
                eq_bands: Vec::new(),
                replay_gain: false,
                replay_gain_db: None,
                native_failed: None,
                fidelity_bypass: false,
                feeds: HashMap::new(),
                prefetch: None,
                reported_prefetch_ready: false,
            }),
            sink: Mutex::new(Some(sink)),
            stream_mu: Mutex::new(()),
            sink_gen: std::sync::atomic::AtomicU64::new(1),
            caps: Mutex::new(caps),
            monitor_stop: Arc::new(AtomicBool::new(false)),
            monitor_epoch: std::sync::atomic::AtomicU64::new(0),
            monitor_wait: Mutex::new(()),
            monitor_cv: Condvar::new(),
            monitor_handle: Mutex::new(None),
            spectrum_enabled,
            spectrum_dense: AtomicBool::new(false),
            producer: Mutex::new(None),
            prefetch_producer: Mutex::new(None),
            fft_cons,
        };
        Arc::new(e)
    }

    /// Construct core + fft channel; caller passes both into Engine::new and
    /// sinks. Keeps tap capacity ~0.5s of output.
    pub fn make_core(
        negotiated: Negotiated,
        dump: Option<PathBuf>,
    ) -> (Arc<Mutex<OutputCore>>, Producer<f32>, Consumer<f32>) {
        let (tap_p, tap_c) = ringbuf::channel::<f32>(
            (negotiated.rate as usize * negotiated.channels as usize).max(4096) / 2,
        );
        let dump = dump.and_then(|p| Self::spawn_dump_writer(&p, &negotiated));
        (
            Arc::new(Mutex::new(OutputCore {
                negotiated,
                paused: true,
                volume: 1.0,
                active: None,
                next: None,
                frames_played: 0,
                position_offset_ms: 0,
                events: VecDeque::with_capacity(MAX_CORE_EVENTS),
                retired: VecDeque::with_capacity(MAX_RETIRED_READERS),
                stalled: false,
                boundary_seq: 0,
                ended_pending: false,
                rebuilding: false,
                fft_tap: tap_p.clone(),
                spectrum_enabled: Arc::new(AtomicBool::new(true)),
                dump,
                scratch16: Vec::new(),
                clear_epoch: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                paused_flag: Arc::new(AtomicBool::new(true)),
                parked: Vec::new(),
            })),
            tap_p,
            tap_c,
        )
    }

    /// Enable or disable spectrum analysis. Off means no render-thread
    /// copy into the FFT tap, no FFT work, and no event.fft emission.
    pub fn set_spectrum_enabled(&self, enabled: bool) {
        self.spectrum_enabled.store(enabled, Ordering::Release);
    }

    /// Send a frame every 20 to 25 ms from overlapping windows, instead of one for each window.
    /// Following a beat needs to know when a drum was struck more closely than showing levels does.
    pub fn set_spectrum_dense(&self, dense: bool) {
        self.spectrum_dense.store(dense, Ordering::Release);
    }

    /// Spawn the dump writer thread: drains the dump tap ring into a
    /// BufWriter. Runs until `stop` is set AND the ring is empty; flushes on
    /// exit (also via BufWriter's Drop).
    fn spawn_dump_writer(path: &PathBuf, neg: &Negotiated) -> Option<Dump> {
        let file = match std::fs::File::create(path) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("null dump {}: {e}", path.display());
                return None;
            }
        };
        // ~2s of output; large enough that a real-time-paced render never
        // drops samples into the dump.
        let cap = (neg.rate as usize * neg.channels.max(1) as usize * 2).max(65536);
        let (tap, cons) = ringbuf::channel::<f32>(cap);
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = Arc::clone(&stop);
        let join = std::thread::Builder::new()
            .name("pcm-dump".into())
            .spawn(move || {
                use std::io::Write;
                let mut w = std::io::BufWriter::new(file);
                let mut buf = vec![0f32; 8192];
                loop {
                    let n = cons.read(&mut buf);
                    if n > 0 {
                        for s in &buf[..n] {
                            let _ = w.write_all(&s.to_le_bytes());
                        }
                    } else {
                        if stop2.load(Ordering::Acquire) {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(2));
                    }
                }
                let _ = w.flush();
            })
            .expect("spawn pcm-dump");
        Some(Dump {
            tap,
            stop,
            join: Some(join),
        })
    }

    /// Every command that can give a parked thread work ends here.
    fn wake_monitor(&self) {
        self.core.lock().unwrap().wake_render();
        // Held across the bump and notify so neither can fall between the
        // monitor's epoch check and its wait.
        let _guard = self.monitor_wait.lock().unwrap();
        self.monitor_epoch.fetch_add(1, Ordering::Release);
        self.monitor_cv.notify_one();
    }

    /// Spawn the monitor thread: position events ~10Hz, FFT ~20Hz, core events.
    pub fn start_monitor(self: &Arc<Self>) {
        let mut guard = self.monitor_handle.lock().unwrap();
        if guard.is_some() {
            return;
        }
        let engine = Arc::clone(self);
        if let Ok(join) = std::thread::Builder::new()
            .name("cadence-monitor".into())
            .spawn(move || engine.monitor_loop())
        {
            *guard = Some(join);
        }
    }

    /// Receive typed events in-process. The JSON-RPC sink remains active
    /// unless `set_json_events_enabled(false)` is selected by an embedder.
    pub fn subscribe_typed(&self, sink: EventSink) {
        self.typed_sinks.lock().unwrap().push(sink);
    }

    /// Native embedding sets this false: position ticks and FFT frames then
    /// never pass through serde_json construction or serialization.
    pub fn set_json_events_enabled(&self, enabled: bool) {
        self.json_events_enabled.store(enabled, Ordering::Release);
    }

    fn emit_event(&self, event: EngineEvent) {
        let sinks = self.typed_sinks.lock().unwrap().clone();
        for sink in sinks {
            sink(event.clone());
        }
        if self.json_events_enabled.load(Ordering::Acquire) {
            (self.emit)(event.to_json());
        }
    }

    fn emit_state(&self, detail: Option<&str>) {
        let (generation_id, state) = {
            let s = self.state.lock().unwrap();
            (s.generation, s.state.as_str())
        };
        self.emit_event(EngineEvent::State {
            generation_id,
            state,
            detail: detail.map(str::to_owned),
        });
    }

    fn emit_output(&self) {
        let (neg, bypass) = {
            let c = self.core.lock().unwrap();
            let s = self.state.lock().unwrap();
            (c.negotiated.clone(), s.fidelity_bypass)
        };
        let bit_depth = match neg.kind {
            PcmKind::F32 => crate::decode::BitDepth::Float,
            PcmKind::S32 => crate::decode::BitDepth::Int(32),
            PcmKind::S16 => crate::decode::BitDepth::Int(16),
        };
        self.emit_event(EngineEvent::Output {
            device_name: neg.device_name,
            sample_rate_hz: neg.rate,
            channels: neg.channels,
            bit_depth,
            exclusive: false,
            fidelity_bypass: bypass,
        });
    }

    fn emit_error(&self, queue_id: Option<&str>, message: &str, retriable: bool) {
        let generation_id = self.state.lock().unwrap().generation;
        self.emit_event(EngineEvent::Error {
            generation_id,
            queue_id: queue_id.map(str::to_owned),
            message: message.to_owned(),
            retriable,
            terminal: false,
        });
    }

    // ------------------------- pipeline construction ----------------------

    /// Negotiate stream params for a source; returns (negotiated, bypass).
    ///
    /// When `prefer_native` and the device can run the source's native
    /// rate/channels in a depth-preserving format, open the stream at those
    /// parameters — no in-graph resample and no bit-depth loss. This is the
    /// DEFAULT path too (mpv-style): rendering is transparent unless the
    /// device can't take the source format. `bypass` is still only reported
    /// for strict fidelity mode.
    fn negotiate(
        &self,
        src_rate: u32,
        src_channels: u32,
        src_depth: BitDepth,
        src_layout: Option<&str>,
        prefer_native: bool,
    ) -> (Negotiated, bool) {
        let caps = self.caps.lock().unwrap().clone();
        let fidelity = self.state.lock().unwrap().fidelity;
        if fidelity {
            if let Some(kind) = caps.accepts(src_rate, src_channels, src_depth) {
                return (
                    Negotiated {
                        rate: src_rate,
                        // accepts() validated exactly this channel count —
                        // open it, not a clamped guess at a different one.
                        channels: src_channels,
                        kind,
                        device_name: caps.name(),
                        // Native path: the stream carries the source's
                        // channel order — resolved positions, not the
                        // name, so Negotiated equality compares what
                        // the stream actually does.
                        positions: crate::sink::resolve_positions(src_layout, src_channels),
                    },
                    true,
                );
            }
        } else if prefer_native {
            // Default path: run the stream at the source's native
            // rate/channels when the device can carry them — no in-graph
            // resample, no double resample at the OS mixer. DSP still
            // applies (this is not strict fidelity bypass). Idle integer
            // processing can use the S32 producer without losing source bits.
            if let Some(kind) = caps.accepts(src_rate, src_channels, src_depth) {
                if src_depth.preserved_by(kind) {
                    let neg = Negotiated {
                        rate: src_rate,
                        channels: src_channels,
                        kind,
                        device_name: caps.name(),
                        positions: crate::sink::resolve_positions(src_layout, src_channels),
                    };
                    // Skip a format this device recently failed to open.
                    const NATIVE_RETRY_BACKOFF: std::time::Duration =
                        std::time::Duration::from_secs(60);
                    let failed = self
                        .state
                        .lock()
                        .unwrap()
                        .native_failed
                        .as_ref()
                        .is_some_and(|(f, t)| *f == neg && t.elapsed() < NATIVE_RETRY_BACKOFF);
                    if !failed {
                        return (neg, false);
                    }
                }
            }
        }
        (
            Negotiated {
                rate: caps.default_rate(),
                channels: caps.default_channels(),
                kind: caps.default_kind(),
                device_name: caps.name(),
                // Resolved like any other negotiation — a device-default
                // stereo stream IS FL/FR, and comparing None here would
                // force a spurious rebuild against a native-labeled one.
                positions: crate::sink::resolve_positions(None, caps.default_channels()),
            },
            false,
        )
    }

    fn plan_track(&self, src: &SourceSpec) -> Result<TrackPlan> {
        self.plan_track_opts(src, true)
    }

    fn plan_prefetch(&self, src: &SourceSpec) -> Result<TrackPlan> {
        let mut plan = self.plan_track(src)?;
        let stream = self.core.lock().unwrap().negotiated.clone();
        let fidelity = self.state.lock().unwrap().fidelity;
        let source_layout = plan
            .info
            .as_ref()
            .and_then(|info| info.channel_layout.as_deref());
        // Ordinary playback can resample onto the open stream. Preserve
        // channel mapping and sample precision, and keep explicit fidelity
        // mode's native-format contract.
        if !fidelity
            && plan.neg != stream
            && plan.src_channels == stream.channels
            && crate::sink::resolve_positions(source_layout, plan.src_channels) == stream.positions
            && plan.src_depth.preserved_by(stream.kind)
        {
            plan.rplan = resample_plan(plan.src_rate, stream.rate, false, false).0;
            plan.neg = stream;
            plan.native = false;
        }
        Ok(plan)
    }

    fn plan_track_opts(&self, src: &SourceSpec, prefer_native: bool) -> Result<TrackPlan> {
        let (src_rate, src_channels, src_depth, duration_ms, info) = match src {
            SourceSpec::File { path } => {
                let info = self.decoder.probe(path)?;
                (
                    info.sample_rate_hz,
                    info.channels,
                    info.bit_depth,
                    info.duration_ms,
                    Some(info),
                )
            }
            SourceSpec::PcmStream {
                sample_rate_hz,
                channels,
                bit_depth,
            } => (*sample_rate_hz, *channels, *bit_depth, 0, None),
        };

        let src_layout = info.as_ref().and_then(|i| i.channel_layout.clone());
        let (neg, mut bypass) = self.negotiate(
            src_rate,
            src_channels,
            src_depth,
            src_layout.as_deref(),
            prefer_native,
        );
        // Track whether the negotiation landed on the device's native
        // acceptance of the source format vs. its default — the spawn path
        // falls back to the default when a native stream won't open.
        let native = {
            let caps = self.caps.lock().unwrap().clone();
            let fidelity = self.state.lock().unwrap().fidelity;
            let default_neg = Negotiated {
                rate: caps.default_rate(),
                channels: caps.default_channels(),
                kind: caps.default_kind(),
                device_name: caps.name(),
                positions: crate::sink::resolve_positions(None, caps.default_channels()),
            };
            // Only the non-fidelity preference falls back to the device
            // default — strict fidelity stays honest about what it took.
            prefer_native && !fidelity && neg != default_neg
        };
        if !src_depth.preserved_by(neg.kind) {
            // negotiated format can't carry source bit-exactly -> not bypass
            bypass = false;
        }
        let (rplan, plan_bypass) = resample_plan(
            src_rate,
            neg.rate,
            self.state.lock().unwrap().fidelity,
            bypass,
        );
        let bypass = bypass && plan_bypass;
        Ok(TrackPlan {
            src_rate,
            src_channels,
            src_depth,
            duration_ms,
            neg,
            rplan,
            bypass,
            native,
            info,
        })
    }

    /// Spawn a producer thread for `src`.
    /// When `rebuild_ok` is false and the track negotiates a different stream
    /// format than the live one, this fails with an "incompatible" error
    /// instead of rebuilding (used for prefetched successors: a format
    /// change there means the boundary can't be seamless).
    /// Returns (reader, handle, duration_ms, fidelity_bypass, audio_info).
    fn spawn_pipeline(
        &self,
        queue_id: &str,
        src: SourceSpec,
        seek_ms: u64,
        rg_db: Option<f64>,
        rebuild_ok: bool,
        expected: Option<(u64, u64)>,
    ) -> Result<(TrackReader, ProducerHandle, u64, bool, Option<AudioInfo>)> {
        let plan = self.plan_track(&src)?;
        self.spawn_with_native_fallback(queue_id, src, seek_ms, rg_db, rebuild_ok, plan, expected)
    }

    /// Try a planned spawn. On a failed NATIVE stream open (sink left
    /// absent) the negotiated format is cached in `native_failed` so later
    /// plans skip it; with `rebuild_ok` the spawn retries once at the
    /// device default. Other errors propagate unchanged.
    fn spawn_with_native_fallback(
        &self,
        queue_id: &str,
        src: SourceSpec,
        seek_ms: u64,
        rg_db: Option<f64>,
        rebuild_ok: bool,
        plan: TrackPlan,
        expected: Option<(u64, u64)>,
    ) -> Result<(TrackReader, ProducerHandle, u64, bool, Option<AudioInfo>)> {
        let native = plan.native;
        let attempted = plan.neg.clone();
        let res = self.spawn_pipeline_planned(
            queue_id,
            src.clone(),
            seek_ms,
            rg_db,
            rebuild_ok,
            plan,
            expected,
        );
        match res {
            // Only act when the stream itself failed to open (sink is
            // absent) — pipeline-construction errors propagate honestly.
            Err(e) if native && self.sink.lock().unwrap().is_none() => {
                // A device may advertise the source format yet fail to open
                // a stream at it — remember the failure so later spawns
                // (seeks, respawns, boundary reopens) go straight to the
                // device default instead of a doomed open every time. A
                // later successful open at the same format clears this.
                self.state.lock().unwrap().native_failed =
                    Some((attempted, std::time::Instant::now()));
                if !rebuild_ok {
                    return Err(e);
                }
                eprintln!("native stream negotiation failed ({e:#}); retrying at device default");
                let plan = self.plan_track_opts(&src, false)?;
                self.spawn_pipeline_planned(
                    queue_id, src, seek_ms, rg_db, rebuild_ok, plan, expected,
                )
            }
            other => other,
        }
    }

    /// spawn_pipeline over a caller-computed plan — lets prefetch() reuse
    /// the plan (and its ffprobe result) from the compatibility check.
    fn spawn_pipeline_planned(
        &self,
        queue_id: &str,
        src: SourceSpec,
        seek_ms: u64,
        rg_db: Option<f64>,
        rebuild_ok: bool,
        plan: TrackPlan,
        expected: Option<(u64, u64)>,
    ) -> Result<(TrackReader, ProducerHandle, u64, bool, Option<AudioInfo>)> {
        let duration_ms = plan.duration_ms;
        let mut neg = plan.neg;
        let mut rplan = plan.rplan;
        let mut bypass = plan.bypass;
        let info = plan.info;
        // ReplayGain is opt-in: tagged gains only reach DSP when the user
        // enabled them. Off by default = mpv-style transparent loudness.
        let rg_db = if self.state.lock().unwrap().replay_gain {
            rg_db
        } else {
            None
        };

        {
            // A missing/dead sink (open failed earlier) must retry the open —
            // otherwise load reports success while rendering nothing.
            let sink_unhealthy = self
                .sink
                .lock()
                .unwrap()
                .as_ref()
                .map(|s| s.is_dead())
                .unwrap_or(true);
            let core = self.core.lock().unwrap();
            let format_differs = core.negotiated != neg;
            if format_differs || sink_unhealthy {
                let (cur_rate, cur_kind) = (core.negotiated.rate, core.negotiated.kind);
                drop(core);
                if !rebuild_ok && sink_unhealthy {
                    bail!("cannot prefetch while the output stream is unavailable");
                }
                if !rebuild_ok && format_differs {
                    bail!(
                        "incompatible format for seamless transition: \
                         track wants {}Hz/{:?}, stream is {}Hz/{:?}",
                        neg.rate,
                        neg.kind,
                        cur_rate,
                        cur_kind
                    );
                }
                let committed = self.rebuild_stream(&neg, expected, None)?;
                // The open just proved this format works — drop any
                // remembered native-open failure for it (transient
                // contention shouldn't downgrade the format forever).
                let mut st = self.state.lock().unwrap();
                if st.native_failed.as_ref().is_some_and(|(f, _)| *f == neg) {
                    st.native_failed = None;
                }
                drop(st);
                if committed != neg {
                    // A CPAL fallback opened its own format — the reader
                    // must be replanned for the REAL stream rate/kind or
                    // the source plays at the wrong speed/pitch (and a
                    // stale bypass could claim transparency it can't
                    // deliver). Bypass requires the source's EXACT
                    // format: a rate- or channel-changing fallback is
                    // never transparent.
                    let fmt_match = committed.rate == plan.src_rate
                        && committed.channels == plan.src_channels
                        && plan.src_depth.preserved_by(committed.kind);
                    if !fmt_match {
                        bypass = false;
                    }
                    let (rp, pb) = resample_plan(
                        plan.src_rate,
                        committed.rate,
                        self.state.lock().unwrap().fidelity,
                        bypass,
                    );
                    rplan = rp;
                    bypass = bypass && pb;
                    neg = committed;
                }
            }
        }

        // Another rebuild may have committed a different format while we
        // planned — this reader is only valid for the adopted neg.
        {
            let core = self.core.lock().unwrap();
            if core.rebuilding || core.negotiated != neg {
                bail!("stream format changed during spawn — retry");
            }
        }

        let capacity = (neg.rate as f32 * self.cfg.buffer_secs) as usize * neg.channels as usize;

        let ready = Arc::new(AtomicBool::new(false));
        let decode_error = Arc::new(OnceLock::new());
        // Fidelity bypass means NO DSP on ANY negotiated kind — only the
        // s32 bypass runs a DSP-free producer, so the f32 bypass path must
        // be starved of EQ/RG inputs to stay bit-transparent.
        let eq = if bypass {
            Vec::new()
        } else {
            self.state.lock().unwrap().eq_bands.clone()
        };
        let rg_db = if bypass { None } else { rg_db };
        let decoder = Arc::clone(&self.decoder);
        let src2 = src.clone();
        let neg2 = neg.clone();
        let qid = queue_id.to_string();

        // Preserve integer source bits when no processing is needed, even
        // outside strict fidelity mode. A format label alone is insufficient:
        // an active resampler, EQ or ReplayGain still requires the DSP graph.
        let integer_passthrough = matches!(plan.src_depth, BitDepth::Int(_))
            && plan.src_rate == neg.rate
            && plan.src_channels == neg.channels
            && rplan == ResamplePlan::Passthrough
            && Dsp::new(&eq, rg_db, neg.rate, neg.channels as usize).is_passthrough();
        let use_s32 = neg.kind == PcmKind::S32 && (bypass || integer_passthrough);
        let (reader, join) = match (use_s32, neg.kind) {
            (false, _) => {
                let (prod, cons) = ringbuf::channel::<f32>(capacity);
                let feed = self.ensure_feed(&src2, queue_id);
                let r = ready.clone();
                let error = Arc::clone(&decode_error);
                let prod_ret = prod.clone();
                let info_c = info.clone();
                let join = std::thread::Builder::new()
                    .name(format!("decode:{qid}"))
                    .spawn(move || {
                        let res = run_producer_f32(
                            &*decoder, src2, seek_ms, &neg2, rplan, eq, rg_db, feed, prod, r,
                            info_c,
                        );
                        if let Err(e) = res {
                            let _ = error.set(format!("decode failed: {e:#}"));
                        }
                        // A dead producer must still close the ring — else
                        // the consumer buffers forever and the boundary
                        // reports a false gapless promotion.
                        prod_ret.finish();
                    })?;
                (
                    TrackReader {
                        instance: NEXT_TRACK_INSTANCE.fetch_add(1, Ordering::Relaxed),
                        queue_id: qid.clone(),
                        duration_ms,
                        seek_offset_ms: seek_ms,
                        pipe: PipeReader::F32(cons),
                        bypass,
                        neg: neg.clone(),
                        ready,
                        decode_error,
                    },
                    join,
                )
            }
            (true, _) => {
                let (prod, cons) = ringbuf::channel::<i32>(capacity);
                let feed = self.ensure_feed(&src2, queue_id);
                let r = ready.clone();
                let error = Arc::clone(&decode_error);
                let prod_ret = prod.clone();
                let info_c = info.clone();
                let join = std::thread::Builder::new()
                    .name(format!("decode:{qid}"))
                    .spawn(move || {
                        let res = run_producer_s32(
                            &*decoder, src2, seek_ms, &neg2, feed, prod, r, info_c,
                        );
                        if let Err(e) = res {
                            let _ = error.set(format!("decode failed: {e:#}"));
                        }
                        prod_ret.finish();
                    })?;
                (
                    TrackReader {
                        instance: NEXT_TRACK_INSTANCE.fetch_add(1, Ordering::Relaxed),
                        queue_id: qid.clone(),
                        duration_ms,
                        seek_offset_ms: seek_ms,
                        pipe: PipeReader::S32(cons),
                        bypass,
                        neg: neg.clone(),
                        ready,
                        decode_error,
                    },
                    join,
                )
            }
        };
        Ok((reader, join, duration_ms, bypass, info))
    }

    fn ensure_feed(&self, src: &SourceSpec, queue_id: &str) -> Option<Arc<Feed>> {
        if !matches!(src, SourceSpec::PcmStream { .. }) {
            return None;
        }
        let mut st = self.state.lock().unwrap();
        let feed = st
            .feeds
            .entry(queue_id.to_string())
            .or_insert_with(|| {
                Arc::new(Feed {
                    buf: Mutex::new(VecDeque::new()),
                    cv: Condvar::new(),
                    closed: AtomicBool::new(false),
                })
            })
            .clone();
        Some(feed)
    }

    /// Swap the output stream for a new negotiated format. Serialized via
    /// `stream_mu`. The old sink is taken out and stopped/dropped WITHOUT
    /// holding `core` — dropping a CpalSink joins its audio thread, which
    /// blocks on `core`, so joining it while holding the core mutex
    /// deadlocks. The new stream is likewise opened without holding `core`
    /// so the RT callback never finds the mutex held across a device open.
    /// Pipelines are NOT preserved across a rate/format change — callers
    /// respawn them (see respawn_pipelines).
    fn rebuild_stream(
        &self,
        neg: &Negotiated,
        expected: Option<(u64, u64)>,
        caps_override: Option<Arc<dyn DeviceCaps>>,
    ) -> Result<Negotiated> {
        let _serial = self.stream_mu.lock().unwrap();
        // Another rebuild may have landed while we waited on the lock — only
        // skip when the format matches AND a healthy sink exists.
        let healthy = self
            .sink
            .lock()
            .unwrap()
            .as_ref()
            .map(|s| !s.is_dead())
            .unwrap_or(false);
        if self.core.lock().unwrap().negotiated == *neg && healthy {
            // Same-format reuse: a completed end-of-track drain leaves
            // the stream deactivated — reactivate or it stays silent.
            if let Some(s) = self.sink.lock().unwrap().as_ref() {
                s.resume();
            }
            return Ok(neg.clone());
        }
        if self.monitor_stop.load(Ordering::Acquire) {
            bail!("engine is shutting down");
        }
        {
            let mut core = self.core.lock().unwrap();
            // Callers that captured (boundary_seq, generation) must not
            // destroy a reader promoted or loaded AFTER the capture. The
            // check runs BEFORE any destructive step: after clear_all no
            // pull-side boundary is possible (nothing left to advance),
            // and the sink is still live, so bailing loses nothing.
            if let Some((seq, gen)) = expected {
                let st = self.state.lock().unwrap();
                if core.boundary_seq != seq || core.ended_pending || st.generation != gen {
                    bail!("track boundary landed mid-spawn — stale pipeline");
                }
            }
            // From here until the negotiated commit, installs based on the
            // OLD format are forbidden — the flag makes them bail instead
            // of attaching a reader to a stream about to change.
            core.rebuilding = true;
            core.clear_all();
        }
        let old = self.sink.lock().unwrap().take();
        // Re-verify ownership before the irreversible stop — a load or
        // boundary landing during our spawn makes this rebuild stale.
        // The put-back keeps the old stream alive for the new owner.
        if let Some((seq, gen)) = expected {
            let stale = {
                let core = self.core.lock().unwrap();
                let st = self.state.lock().unwrap();
                core.boundary_seq != seq || core.ended_pending || st.generation != gen
            };
            if stale {
                if let Some(s) = old.as_ref() {
                    // The put-back stream may have been drained —
                    // reactivate so the new owner isn't silent.
                    s.resume();
                }
                *self.sink.lock().unwrap() = old;
                self.core.lock().unwrap().rebuilding = false;
                bail!("ownership changed mid-rebuild — stale pipeline");
            }
        }
        if let Some(mut old) = old {
            old.stop();
        }
        let caps = caps_override.unwrap_or_else(|| Arc::clone(&self.caps.lock().unwrap()));
        // Open BEFORE committing negotiated: on failure the core keeps the
        // old negotiation so the next load still attempts a rebuild instead
        // of rendering into a dead sink.
        let opened = match crate::sink::open_sink(&self.cfg, caps.clone(), neg, &self.core) {
            Ok(s) => s,
            Err(e) => {
                self.core.lock().unwrap().rebuilding = false;
                return Err(e);
            }
        };
        let committed = opened.negotiated;
        {
            let mut core = self.core.lock().unwrap();
            // Commit the format the stream ACTUALLY opened — a CPAL
            // fallback re-negotiates against its own capabilities and
            // may land on a different rate/channels than requested.
            core.negotiated = committed.clone();
            core.rebuilding = false;
        }
        // Commit the caps that actually serve this stream — the CPAL
        // fallback's caps, or the requested/override caps. Doing it
        // HERE keeps set_device_inner from overwriting a fallback with
        // the PipeWire caps that just failed.
        *self.caps.lock().unwrap() = opened.caps.unwrap_or(caps);
        {
            let mut g = self.sink.lock().unwrap();
            *g = Some(opened.sink);
            // Bump under the same guard — the monitor reads (sink, gen)
            // atomically under it, so a rebuild can never tear the pair.
            self.sink_gen.fetch_add(1, Ordering::Relaxed);
        }
        Ok(committed)
    }

    /// Rebuild caps for a device change and re-negotiate the stream, then
    /// respawn the current track at its position and the prefetch from 0.
    pub fn set_device(&self, name: Option<&str>) -> Result<Value> {
        self.set_device_inner(name, None)
    }

    fn set_device_inner(&self, name: Option<&str>, owner_gen: Option<u64>) -> Result<Value> {
        // Don't probe or commit anything while a boundary is un-adopted —
        // the guarded rebuild would bail anyway and leave mixed state.
        // Snapshot the entry tokens: a load or a gapless promotion
        // racing the position read would otherwise apply the old
        // track's position to its successor. Generation covers loads;
        // boundary_seq + current_instance cover promotions (a promotion
        // does NOT bump generation).
        // Read position before staged — a publish landing between the
        // two reads inflates staged → over-subtract → repeat ≤1 chunk,
        // the safe direction. Locks never nest (see audible_position_ms).
        let (gen0, bseq0, inst0, pos_pre, rate_pre) = {
            let core = self.core.lock().unwrap();
            let st = self.state.lock().unwrap();
            (
                st.generation,
                core.boundary_seq,
                st.current_instance,
                core.position_ms(),
                core.negotiated.rate.max(1) as u64,
            )
        };
        let (staged, delay) = self
            .sink
            .lock()
            .unwrap()
            .as_ref()
            .map(|sk| (sk.staged_frames(), sk.device_delay_frames()))
            .unwrap_or((0, 0));
        let (pos, expected) = {
            let core = self.core.lock().unwrap();
            let st = self.state.lock().unwrap();
            // The caller's ownership token (or the entry snapshot for
            // owner_gen=None): a newer load or promotion supersedes
            // the request entirely.
            if st.generation != owner_gen.unwrap_or(gen0)
                || core.boundary_seq != bseq0
                || st.current_instance != inst0
            {
                bail!("device change superseded by a newer load");
            }
            if core.ended_pending
                || core
                    .active
                    .as_ref()
                    .is_some_and(|r| Some(r.instance) != Some(st.current_instance))
            {
                bail!("track boundary in flight — retry device change");
            }
            (
                pos_pre.saturating_sub((staged + delay) * 1000 / rate_pre),
                Some((core.boundary_seq, st.generation)),
            )
        };
        let new_caps: Arc<dyn DeviceCaps> = if self.cfg.null_sink {
            crate::sink::initial_caps(&self.cfg)?
        } else {
            crate::sink::device_caps(name)?
        };
        // Default negotiated for the new device; next spawn refines it.
        let neg = Negotiated {
            rate: new_caps.default_rate(),
            channels: new_caps.default_channels(),
            kind: new_caps.default_kind(),
            device_name: new_caps.name(),
            positions: crate::sink::resolve_positions(None, new_caps.default_channels()),
        };
        // Device selection while nothing has ever played (or after the
        // stopped-idle close) must not itself open hardware. Commit the
        // target caps/default format; the next load still sees the missing
        // or placeholder sink and performs the real open then.
        let idle_without_stream = {
            let core = self.core.lock().unwrap();
            let st = self.state.lock().unwrap();
            let no_pipeline = core.active.is_none()
                && core.next.is_none()
                && st.prefetch.is_none()
                && st.queue_id.is_none();
            let no_live_sink = self
                .sink
                .lock()
                .unwrap()
                .as_ref()
                .map(|s| s.is_dead() || s.is_placeholder())
                .unwrap_or(true);
            self.cfg.idle_close_after.is_some() && no_pipeline && no_live_sink
        };
        if idle_without_stream {
            *self.caps.lock().unwrap() = new_caps;
            self.core.lock().unwrap().negotiated = neg;
            self.state.lock().unwrap().native_failed = None;
            self.emit_output();
            return Ok(json!({ "ok": true }));
        }
        // Rebuild under the new caps BEFORE committing them — a rejected
        // rebuild leaves the old device caps and stream intact.
        if let Err(e) = self.rebuild_stream(&neg, expected, Some(new_caps.clone())) {
            // Guard rejections leave the sink alive; only an actual open
            // failure leaves playback with no output — mark it honestly.
            if self.sink.lock().unwrap().is_none() {
                self.set_state(PlayState::Error);
                self.emit_state(Some(&format!("{e:#}")));
            }
            return Err(e);
        }
        // Caps were committed by rebuild_stream (PW on success, CPAL
        // on fallback) — overwriting here would clobber a fallback.
        // New device: the cached native-open failure belongs to the old one.
        self.state.lock().unwrap().native_failed = None;
        self.respawn_pipelines(pos);
        self.emit_output();
        Ok(json!({ "ok": true }))
    }

    pub fn list_device_descs(&self) -> Vec<crate::sink::DeviceDesc> {
        let caps = self.caps.lock().unwrap().clone();
        caps.list()
    }

    pub fn list_devices(&self) -> Value {
        json!({ "devices": self.list_device_descs() })
    }

    /// Wait out an un-adopted pull-side boundary so callers reading
    /// `state` metadata (bypass flag, prefetch slot, current track) see
    /// the settled truth rather than the ended track's leftovers.
    fn settle_boundary(&self) {
        for _ in 0..4 {
            let torn = {
                let core = self.core.lock().unwrap();
                let st = self.state.lock().unwrap();
                core.ended_pending
                    || core
                        .active
                        .as_ref()
                        .is_some_and(|r| Some(r.instance) != Some(st.current_instance))
            };
            if !torn {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    }

    /// After a stream rebuild: restart the current track at `position_ms`
    /// and the prefetched successor from 0 (same device stream params
    /// permitting).
    fn respawn_pipelines(&self, position_ms: u64) {
        self.respawn_pipelines_inner(position_ms, true);
        self.wake_monitor();
    }

    /// `follow_prefetch` tails into respawn_prefetch for the armed slot;
    /// promoted-successor redirects pass false so the convergence can't
    /// recurse unboundedly (fatal on the monitor thread, which can't
    /// adopt a boundary while it's inside this function).
    /// Pull position minus whatever the sink still holds staged — the
    /// audible position. Respawn paths must resume from here or a rebuild
    /// skips the staged tail (read BEFORE any flush: the staged value
    /// disappears with the ring).
    pub fn audible_position_ms(&self) -> u64 {
        // Position first, then staged — a publish landing between the
        // two reads makes staged *larger* than the snapshot warranted:
        // over-subtract → the respawn REPEATS up to one chunk. The
        // other order skips it — repeats are the safe failure direction.
        // Neither lock is held across the other (shutdown holds `sink`
        // while joining the feeder — a core→sink edge deadlocks).
        let (pull, rate) = {
            let core = self.core.lock().unwrap();
            (core.position_ms(), core.negotiated.rate.max(1) as u64)
        };
        let (staged, delay) = self
            .sink
            .lock()
            .unwrap()
            .as_ref()
            .map(|s| (s.staged_frames(), s.device_delay_frames()))
            .unwrap_or((0, 0));
        pull.saturating_sub((staged + delay) * 1000 / rate)
    }

    fn respawn_pipelines_inner(&self, position_ms: u64, follow_prefetch: bool) {
        // Bounded loop: a gapless promotion can land while we spawn — a
        // stale install would overwrite the newly-active successor. A
        // snapshot is only trustworthy when core and state agree on the
        // current instance (a pending adoption shows them disagreeing);
        // the install itself runs inside the `core` lock so the callback
        // cannot promote between the check and set_active.
        for attempt in 0..8 {
            // Lock order: core first, then state (same as emit_position).
            let (live_inst, seq, ended_pending) = {
                let core = self.core.lock().unwrap();
                (
                    core.active.as_ref().map(|r| r.instance),
                    core.boundary_seq,
                    core.ended_pending,
                )
            };
            let (cur, gen, cur_inst) = {
                let st = self.state.lock().unwrap();
                (
                    st.queue_id.clone().zip(st.source.clone()),
                    st.generation,
                    st.current_instance,
                )
            };
            let Some((qid, src)) = cur else { break };
            // A pull-side boundary is waiting for the monitor to adopt it:
            // either active and state disagree (promotion mid-flight), or
            // playback already ended but state hasn't caught up. Wait for
            // the adoption tick (~20ms) rather than act on a torn snapshot.
            if (live_inst.is_some() && live_inst != Some(cur_inst)) || ended_pending {
                if attempt == 7 {
                    eprintln!("respawn: boundary adoption never settled");
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
                continue;
            }
            // A live pcm-stream can't be respawned mid-flow — the byte source
            // belongs to the original load. Report and mark the dead stream
            // Error rather than leave a silent "playing".
            if matches!(src, SourceSpec::PcmStream { .. }) {
                self.emit_error(Some(&qid), "live stream cannot rebuild at position", true);
                // Paused streams are dead too — a later play() would set
                // Playing with no reader and stay silent. Only mark Error
                // when the rebuild actually destroyed the reader — a plain
                // set_eq respawn leaves the stream's reader alive.
                let was_live = {
                    let core = self.core.lock().unwrap();
                    let mut st = self.state.lock().unwrap();
                    let ours = st.generation == gen
                        && core.active.is_none()
                        && (st.state == PlayState::Playing || st.state == PlayState::Paused);
                    if ours {
                        st.state = PlayState::Error;
                    }
                    ours
                };
                if was_live {
                    self.emit_state(Some("live stream ended by device change"));
                }
                break;
            }
            // Position is read FRESH per attempt: after a stale retry the
            // track may be a different one — respawning it at the entry
            // parameter's offset would skip or mis-place it.
            let (pos, rg) = {
                let pos = if attempt == 0 {
                    position_ms
                } else {
                    self.audible_position_ms()
                };
                let st = self.state.lock().unwrap();
                (pos, st.replay_gain_db)
            };
            match self.spawn_pipeline(&qid, src.clone(), pos, rg, true, Some((seq, gen))) {
                Err(e)
                    if attempt < 7 && {
                        // A boundary or in-flight rebuild failing the spawn
                        // is transient — retry like the stale-install path.
                        let core = self.core.lock().unwrap();
                        core.rebuilding || core.boundary_seq != seq
                    } =>
                {
                    eprintln!("respawn: transient spawn failure: {e:#}");
                    std::thread::sleep(std::time::Duration::from_millis(25));
                    continue;
                }
                Ok((reader, handle, dur, bypass, _info)) => {
                    let inst = reader.instance;
                    // Check + install inside one `core` critical section —
                    // the callback cannot advance a track while we hold it.
                    let mut core = self.core.lock().unwrap();
                    let mut st = self.state.lock().unwrap();
                    let stale = st.generation != gen
                        || st.queue_id.as_deref() != Some(qid.as_str())
                        || st.current_instance != cur_inst
                        // a boundary (promotion or end) landed mid-spawn
                        || core.boundary_seq != seq
                        || core.ended_pending
                        // a stream rebuild is mid-flight or already
                        // committed a different format — attaching now
                        // would pin this reader to the outgoing format
                        || core.rebuilding
                        || core.negotiated != reader.neg;
                    if stale {
                        drop(st);
                        drop(core);
                        reader.pipe.abort();
                        drop(handle);
                        // the boundary's adoption lands within a monitor
                        // tick — retry against the settled state
                        std::thread::sleep(std::time::Duration::from_millis(25));
                        continue;
                    }
                    core.set_active(reader);
                    st.current_instance = inst;
                    st.duration_ms = dur;
                    st.fidelity_bypass = bypass;
                    drop(st);
                    drop(core);
                    *self.producer.lock().unwrap() = Some(handle);
                }
                Err(e) => {
                    self.emit_error(Some(&qid), &format!("{e:#}"), true);
                    // When a rebuild already cleared the pipeline and this
                    // file track can't respawn, nothing is playing — mark
                    // it rather than stay silently Playing. Ownership and
                    // the Error write must be one section: a newer load
                    // must not be marked failed by a stale respawn.
                    let dead = {
                        let core = self.core.lock().unwrap();
                        let mut st = self.state.lock().unwrap();
                        let ours = st.generation == gen
                            && st.queue_id.as_deref() == Some(qid.as_str())
                            && st.current_instance == cur_inst;
                        let dead =
                            ours && core.active.is_none() && matches!(src, SourceSpec::File { .. });
                        if dead {
                            st.state = PlayState::Error;
                        }
                        dead
                    };
                    if dead {
                        self.emit_state(Some(&format!("{e:#}")));
                    }
                }
            }
            break;
        }
        let prefetch = {
            let st = self.state.lock().unwrap();
            st.prefetch
                .as_ref()
                .map(|p| (p.queue_id.clone(), p.source.clone(), p.replay_gain_db))
        };
        if follow_prefetch {
            if let Some((qid, src, rg)) = prefetch {
                self.respawn_prefetch(qid, src, rg);
            }
        }
    }

    /// Re-arm the prefetched successor after a rebuild/toggle. The old
    /// `next` reader is ALWAYS retired first — it was built under the
    /// pre-respawn DSP state and must never be promoted as-is. A
    /// format-mismatched successor stays armed for the boundary reopen;
    /// only a probe failure refuses to claim readiness.
    fn respawn_prefetch(&self, qid: String, src: SourceSpec, rg: Option<f64>) {
        // Promotion check + retire + capture in ONE section — a promotion
        // can't slip between them and leave the live track stale.
        let step = {
            let mut core = self.core.lock().unwrap();
            let st = self.state.lock().unwrap();
            if core.active.as_ref().is_some_and(|r| r.queue_id == qid) {
                Some(None)
            } else if st.prefetch.as_ref().map(|p| p.queue_id.as_str()) != Some(qid.as_str()) {
                None
            } else {
                if let Some(old) = core.next.take() {
                    old.pipe.abort();
                }
                Some(Some((core.boundary_seq, st.generation)))
            }
        };
        let Some(step) = step else { return };
        let Some((seq, gen)) = step else {
            // Already promoted pull-side — respawn it as the ACTIVE track
            // rather than dropping the install below. No prefetch tail —
            // that would recurse back here unboundedly.
            let pos = self.audible_position_ms();
            self.respawn_pipelines_inner(pos, false);
            return;
        };
        *self.prefetch_producer.lock().unwrap() = None;
        // Re-arm only when the prefetch slot still describes THIS
        // successor — a promotion (or a newer prefetch) may have claimed
        // it while we planned.
        let arm = |ready: bool, qid: &str, src: &SourceSpec, rg| {
            let mut st = self.state.lock().unwrap();
            if st.prefetch.as_ref().map(|p| p.queue_id.as_str()) == Some(qid) {
                st.prefetch = Some(PrefetchState {
                    queue_id: qid.to_string(),
                    source: src.clone(),
                    replay_gain_db: rg,
                    ready: Arc::new(AtomicBool::new(ready)),
                    generation: gen,
                });
                st.reported_prefetch_ready = false;
            }
        };
        match self.plan_prefetch(&src) {
            Ok(plan) if plan.neg == self.core.lock().unwrap().negotiated => {
                match self.spawn_with_native_fallback(
                    &qid,
                    src.clone(),
                    0,
                    rg,
                    false,
                    plan,
                    Some((seq, gen)),
                ) {
                    Ok((reader, handle, _dur, _bypass, _info)) => {
                        let ready = reader.ready.clone();
                        // Check + install in ONE critical section — a
                        // boundary between them would either consume the
                        // armed slot or install this track as its own
                        // successor.
                        let mut core = self.core.lock().unwrap();
                        let mut st = self.state.lock().unwrap();
                        let stale = core.boundary_seq != seq
                            || core.ended_pending
                            || core.rebuilding
                            || core.negotiated != reader.neg
                            || st.prefetch.as_ref().map(|p| p.queue_id.as_str())
                                != Some(qid.as_str())
                            || core.active.as_ref().is_some_and(|r| r.queue_id == qid);
                        if stale {
                            let promoted = core.active.as_ref().is_some_and(|r| r.queue_id == qid);
                            drop(st);
                            drop(core);
                            reader.pipe.abort();
                            drop(handle);
                            if promoted {
                                // The successor is already live — respawn
                                // it as the active track so the new DSP
                                // settings actually apply. No prefetch
                                // tail — bounded, non-recursive.
                                let pos = self.audible_position_ms();
                                self.respawn_pipelines_inner(pos, false);
                            }
                            return;
                        }
                        core.set_next(reader);
                        st.prefetch = Some(PrefetchState {
                            queue_id: qid,
                            source: src,
                            replay_gain_db: rg,
                            ready,
                            generation: gen,
                        });
                        st.reported_prefetch_ready = false;
                        drop(st);
                        drop(core);
                        *self.prefetch_producer.lock().unwrap() = Some(handle);
                    }
                    // The plan validated but nothing verified renderable —
                    // stay armed for the boundary reopen without claiming
                    // readiness.
                    Err(e) => {
                        self.emit_error(Some(&qid), &format!("{e:#}"), true);
                        arm(false, &qid, &src, rg);
                    }
                }
            }
            // Different stream format — armed for the boundary reopen,
            // honestly "ready" in the control sense (validated).
            Ok(_) => arm(true, &qid, &src, rg),
            // Can't even probe the file — stay armed for the boundary
            // reopen, but do NOT claim readiness it can't back.
            Err(_) => arm(false, &qid, &src, rg),
        }
    }

    // ------------------------------ commands -------------------------------

    pub fn ping(&self) -> Value {
        json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") })
    }

    pub fn load(&self, p: LoadParams) -> Result<Value> {
        {
            // core first, then state — the monitor holds that order.
            let mut core = self.core.lock().unwrap();
            let mut st = self.state.lock().unwrap();
            if p.generation_id < st.generation || st.is_stopped(p.generation_id) {
                bail!("{LOAD_OVERTAKEN}");
            }
            st.state = PlayState::Loading;
            st.generation = p.generation_id;
            st.queue_id = Some(p.queue_id.clone());
            st.source = Some(p.source.clone());
            st.replay_gain_db = p.replay_gain_db;
            // The old reader's events must drop as stale — a same-track
            // reload would otherwise let its own Ended pass the monitor's
            // instance check and consume this load's queue_id.
            st.current_instance = 0;
            // A new generation obsoletes any un-adopted end — its event
            // will be dropped as stale, so the flag would otherwise wedge.
            core.ended_pending = false;
            // A slot armed under a previous generation is retired here
            // even when a promotion is pending — its adoption will drop
            // as stale and the slot must not survive into this load.
            if st
                .prefetch
                .as_ref()
                .is_some_and(|pf| pf.generation != st.generation)
            {
                st.prefetch = None;
                st.reported_prefetch_ready = false;
            }
            // Unblock any producer still waiting on a previous feed.
            for (_, f) in st.feeds.drain() {
                f.close();
            }
        }
        self.emit_state(None);

        // stop any prefetch tied to the old generation
        self.abort_prefetch();

        let (reader, handle, duration_ms, bypass, info) = match self.spawn_pipeline(
            &p.queue_id,
            p.source.clone(),
            p.position_ms,
            p.replay_gain_db,
            true,
            None,
        ) {
            Ok(v) => v,
            Err(e) => {
                // The state belongs to whatever took this load's place.
                if self.state.lock().unwrap().has_moved_past(p.generation_id) {
                    return Err(e);
                }
                self.set_state(PlayState::Error);
                self.emit_state(Some(&format!("{e:#}")));
                self.emit_error(Some(&p.queue_id), &format!("{e:#}"), false);
                return Err(e);
            }
        };

        let load_instance = reader.instance;
        // Reader and state install in ONE critical section — a fast-ending
        // track can't slip a boundary between them and be discarded, and a
        // rebuild mid-spawn can't pin an old-format reader to the stream.
        let (old_producer, emit_state) = {
            let mut core = self.core.lock().unwrap();
            let mut st = self.state.lock().unwrap();
            if st.has_moved_past(p.generation_id) {
                reader.pipe.abort();
                if matches!(p.source, SourceSpec::PcmStream { .. })
                    && st.queue_id.as_deref() != Some(p.queue_id.as_str())
                {
                    if let Some(feed) = st.feeds.remove(&p.queue_id) {
                        feed.close();
                    }
                }
                drop(st);
                drop(core);
                drop(handle);
                bail!("{LOAD_OVERTAKEN}");
            }
            if core.rebuilding || core.negotiated != reader.neg {
                reader.pipe.abort();
                st.state = PlayState::Error;
                drop(st);
                drop(core);
                drop(handle);
                self.emit_state(Some("stream rebuild in flight"));
                bail!("stream rebuild in flight — retry load");
            }
            core.set_active(reader);
            core.paused = p.start_paused;
            core.paused_flag.store(p.start_paused, Ordering::Release);
            st.current_instance = load_instance;
            st.duration_ms = duration_ms;
            st.fidelity_bypass = bypass;
            st.state = if p.start_paused {
                PlayState::Paused
            } else {
                PlayState::Playing
            };
            let old = self.producer.lock().unwrap().replace(handle);
            (old, st.state.as_str())
        };
        drop(old_producer);
        self.emit_event(EngineEvent::State {
            generation_id: p.generation_id,
            state: emit_state,
            detail: None,
        });
        self.emit_output();
        self.emit_event(EngineEvent::TrackStarted {
            generation_id: p.generation_id,
            queue_id: p.queue_id.clone(),
            duration_ms,
            gapless: false,
        });

        // The plan already probed the file — report it back without a
        // second ffprobe run.
        let mut result = json!({ "ok": true, "durationMs": duration_ms });
        if let Some(i) = info {
            result["sampleRateHz"] = json!(i.sample_rate_hz);
            result["channels"] = json!(i.channels);
            result["codec"] = json!(i.codec);
            result["bitDepth"] = serde_json::to_value(i.bit_depth)?;
        }
        self.wake_monitor();
        Ok(result)
    }

    /// Prefetch a successor under the current lease generation — a stale
    /// generation is rejected like every other generation-gated command, so
    /// a skip can never install the wrong track.
    /// Drop an installed prefetch — queue edits must cancel the successor
    /// the engine would otherwise promote at the boundary.
    pub fn clear_prefetch(&self, generation: u64) -> Result<Value> {
        self.check_gen(generation)?;
        self.abort_prefetch();
        self.wake_monitor();
        Ok(json!({ "ok": true }))
    }

    pub fn prefetch(
        &self,
        queue_id: &str,
        path: &str,
        generation: u64,
        rg_db: Option<f64>,
    ) -> Result<Value> {
        self.check_gen(generation)?;
        // A promotion the monitor hasn't adopted yet still needs the armed
        // slot's metadata — refuse rather than overwrite it. The caller
        // re-prefetches after the boundary settles.
        let seq = {
            let core = self.core.lock().unwrap();
            let st = self.state.lock().unwrap();
            if core.ended_pending
                || core
                    .active
                    .as_ref()
                    .is_some_and(|r| Some(r.instance) != Some(st.current_instance))
            {
                bail!("track boundary in flight — retry prefetch");
            }
            core.boundary_seq
        };
        // Replace any armed prefetch BEFORE planning: an incompatible new
        // successor must never inherit a stale `next` reader — the
        // boundary would promote the old track while the state names the
        // new one.
        self.abort_prefetch();
        let src = SourceSpec::File {
            path: PathBuf::from(path),
        };
        // If the successor negotiates a different stream format (strict
        // fidelity + a native format the stream can't take), it cannot
        // render seamlessly — keep it as a reopen-on-boundary prefetch and
        // report gapless:false honestly when the time comes.
        // One plan (one ffprobe) serves both the compatibility check and
        // the spawn below.
        let plan = self.plan_prefetch(&src)?;
        let compatible = self.core.lock().unwrap().negotiated == plan.neg;
        if compatible {
            // Via the fallback so a failed native open is cached here too
            // (no retry — the boundary reopen handles an open failure).
            let spawned = self.spawn_with_native_fallback(
                queue_id,
                src.clone(),
                0,
                rg_db,
                false,
                plan,
                Some((seq, generation)),
            );
            let (reader, handle, _dur, _bypass, _info) = match spawned {
                Ok(v) => v,
                Err(e) => {
                    // Nothing verified renderable — arm for the boundary
                    // reopen without claiming readiness, same as
                    // respawn_prefetch, then report the failure.
                    let core = self.core.lock().unwrap();
                    let mut st = self.state.lock().unwrap();
                    if core.boundary_seq == seq
                        && !core.ended_pending
                        && !st.has_moved_past(generation)
                    {
                        st.prefetch = Some(PrefetchState {
                            queue_id: queue_id.to_string(),
                            source: src.clone(),
                            replay_gain_db: rg_db,
                            ready: Arc::new(AtomicBool::new(false)),
                            generation,
                        });
                        st.reported_prefetch_ready = false;
                    }
                    return Err(e);
                }
            };
            let ready = reader.ready.clone();
            // Check + install in one critical section — a boundary landing
            // mid-spawn must not leave this track installed as its own
            // successor or resurrect consumed prefetch state.
            let old_prefetch = {
                let mut core = self.core.lock().unwrap();
                let mut st = self.state.lock().unwrap();
                let stale = core.boundary_seq != seq
                    || core.ended_pending
                    || core.rebuilding
                    || core.negotiated != reader.neg
                    || st.has_moved_past(generation)
                    || core.active.as_ref().is_some_and(|r| r.queue_id == queue_id);
                if stale {
                    // The boundary's adoption/reopen path owns the successor
                    // now — a fresh prefetch can re-arm the next one.
                    reader.pipe.abort();
                    drop(st);
                    drop(core);
                    drop(handle);
                    return Err(anyhow::anyhow!(
                        "track boundary landed during prefetch — retry"
                    ));
                }
                core.set_next(reader);
                st.prefetch = Some(PrefetchState {
                    queue_id: queue_id.to_string(),
                    source: src,
                    replay_gain_db: rg_db,
                    ready,
                    generation,
                });
                st.reported_prefetch_ready = false;
                self.prefetch_producer.lock().unwrap().replace(handle)
            };
            drop(old_prefetch);
        } else {
            // A boundary landing while we planned would consume the armed
            // slot and never reopen this successor — the caller retries.
            let core = self.core.lock().unwrap();
            let mut st = self.state.lock().unwrap();
            if core.boundary_seq != seq || core.ended_pending || st.has_moved_past(generation) {
                bail!("track boundary landed during prefetch — retry");
            }
            st.prefetch = Some(PrefetchState {
                queue_id: queue_id.to_string(),
                source: src,
                replay_gain_db: rg_db,
                // "ready" in the control sense: validated and reproducible
                ready: Arc::new(AtomicBool::new(true)),
                generation,
            });
            st.reported_prefetch_ready = false;
        }
        // A prefetch armed while paused still owes its ready event.
        self.wake_monitor();
        Ok(json!({ "ok": true }))
    }

    pub fn play(&self, generation: u64) -> Result<Value> {
        // Flag and state together — a boundary reopen installing in the
        // gap would otherwise see stale state and override the flag.
        {
            let mut core = self.core.lock().unwrap();
            let mut st = self.state.lock().unwrap();
            if st.has_moved_past(generation) {
                bail!("stale generation {generation} (current {})", st.generation);
            }
            core.paused = false;
            core.paused_flag.store(false, Ordering::Release);
            st.state = PlayState::Playing;
        }
        self.emit_event(EngineEvent::State {
            generation_id: generation,
            state: "playing",
            detail: None,
        });
        self.wake_monitor();
        Ok(json!({ "ok": true }))
    }

    pub fn pause(&self, generation: u64) -> Result<Value> {
        {
            let mut core = self.core.lock().unwrap();
            let mut st = self.state.lock().unwrap();
            if st.has_moved_past(generation) {
                bail!("stale generation {generation} (current {})", st.generation);
            }
            core.paused = true;
            core.paused_flag.store(true, Ordering::Release);
            st.state = PlayState::Paused;
        }
        self.emit_event(EngineEvent::State {
            generation_id: generation,
            state: "paused",
            detail: None,
        });
        self.wake_monitor();
        Ok(json!({ "ok": true }))
    }

    pub fn stop(&self, generation: u64) -> Result<Value> {
        self.silence(generation, true)
    }

    /// Stop `generation` and everything before it, even when its file is still opening or its load
    /// has not begun. Does nothing once a newer track is loading.
    pub fn cancel(&self, generation: u64) -> Result<Value> {
        self.silence(generation, false)
    }

    fn silence(&self, generation: u64, require_exact_gen: bool) -> Result<Value> {
        let (emit_gen, old_producer, old_prefetch) = {
            let mut core = self.core.lock().unwrap();
            let mut st = self.state.lock().unwrap();
            if require_exact_gen {
                if generation != st.generation {
                    bail!("stale generation {generation} (current {})", st.generation);
                }
            } else if st.generation > generation {
                return Ok(json!({ "ok": true }));
            }
            core.clear_all();
            core.paused = true;
            core.paused_flag.store(true, Ordering::Release);
            // The stopped event supersedes the un-adopted end.
            core.ended_pending = false;
            st.stopped_through = st.stopped_through.max(Some(generation));
            st.queue_id = None;
            st.source = None;
            st.duration_ms = 0;
            st.state = PlayState::Stopped;
            st.prefetch = None;
            st.reported_prefetch_ready = false;
            for (_, f) in st.feeds.drain() {
                f.close();
            }
            let old_prod = self.producer.lock().unwrap().take();
            let old_pf = self.prefetch_producer.lock().unwrap().take();
            (st.generation, old_prod, old_pf)
        };
        drop(old_producer);
        drop(old_prefetch);
        self.emit_event(EngineEvent::State {
            generation_id: emit_gen,
            state: "stopped",
            detail: None,
        });
        self.wake_monitor();
        Ok(json!({ "ok": true }))
    }

    /// The song this engine has loaded, until its end is settled.
    pub fn current_queue_id(&self) -> Option<String> {
        self.state.lock().unwrap().queue_id.clone()
    }

    pub fn seek(&self, generation: u64, position_ms: u64) -> Result<Value> {
        self.check_gen(generation)?;
        // core first, then state — same order as emit_position.
        let (queue_id, src, rg, cur_inst, seq) = {
            let core = self.core.lock().unwrap();
            let st = self.state.lock().unwrap();
            // Torn snapshot: a boundary the monitor hasn't adopted yet —
            // the track this seek targets is already gone.
            let torn = core.ended_pending
                || core
                    .active
                    .as_ref()
                    .is_some_and(|r| Some(r.instance) != Some(st.current_instance));
            if torn {
                bail!("track boundary in flight — retry seek");
            }
            match (&st.queue_id, &st.source) {
                (Some(q), Some(s)) => {
                    // A live pcm-stream can't seek — its byte source is
                    // the original feed; respawning would drop buffered
                    // bytes and report a lying position.
                    if matches!(s, SourceSpec::PcmStream { .. }) {
                        bail!("cannot seek a live pcm stream");
                    }
                    (
                        q.clone(),
                        s.clone(),
                        st.replay_gain_db,
                        st.current_instance,
                        core.boundary_seq,
                    )
                }
                _ => bail!("nothing loaded"),
            }
        };
        let (reader, handle, duration_ms, bypass, _info) = self.spawn_pipeline(
            &queue_id,
            src,
            position_ms,
            rg,
            true,
            Some((seq, generation)),
        )?;
        let seek_instance = reader.instance;
        // Install atomically: a boundary landing mid-spawn made this seek
        // moot — the successor owns the stream now.
        let old_producer = {
            let mut core = self.core.lock().unwrap();
            let mut st = self.state.lock().unwrap();
            let stale = core.boundary_seq != seq
                || core.ended_pending
                || core.rebuilding
                || core.negotiated != reader.neg
                || st.has_moved_past(generation)
                || st.current_instance != cur_inst;
            if stale {
                reader.pipe.abort();
                drop(st);
                drop(core);
                drop(handle);
                bail!("track boundary landed during seek — retry");
            }
            // set_active flushes staged PCM (epoch bump) — no extra
            // flush needed here.
            core.set_active(reader);
            st.current_instance = seek_instance;
            st.duration_ms = duration_ms;
            st.fidelity_bypass = bypass;
            self.producer.lock().unwrap().replace(handle)
        };
        drop(old_producer);
        if self.state.lock().unwrap().state == PlayState::Playing {
            self.emit_position();
        }
        self.wake_monitor();
        Ok(json!({ "ok": true, "positionMs": position_ms }))
    }

    pub fn set_volume(&self, volume: f64) -> Result<Value> {
        let v = volume.clamp(0.0, 1.5) as f32;
        self.core.lock().unwrap().volume = v;
        Ok(json!({ "ok": true }))
    }

    pub fn set_fidelity_mode(&self, enabled: bool) -> Result<Value> {
        // Every start sends the setting again. Unchanged, it must not reopen
        // the song that is on its way out.
        let was = std::mem::replace(&mut self.state.lock().unwrap().fidelity, enabled);
        if was == enabled {
            return Ok(json!({ "ok": true }));
        }
        // Same settle as set_eq — a mid-flight boundary leaves stale
        // current/prefetch metadata in state.
        self.settle_boundary();
        // Rebuild current + prefetch pipelines under the new rules.
        let pos = self.audible_position_ms();
        self.respawn_pipelines(pos);
        self.emit_output();
        Ok(json!({ "ok": true }))
    }

    pub fn set_eq(&self, bands: &[(f64, f64)]) -> Result<Value> {
        self.state.lock().unwrap().eq_bands = bands.to_vec();
        // A boundary mid-flight would let the bypass/prefetch decisions
        // read the ended track's metadata — wait for adoption first.
        self.settle_boundary();
        // Pipelines read EQ at construction, so restart the current pipeline
        // at its position to apply changes immediately. Skipped on bypass.
        let (bypass, seq, torn) = {
            let core = self.core.lock().unwrap();
            let st = self.state.lock().unwrap();
            (
                st.fidelity_bypass,
                core.boundary_seq,
                core.ended_pending
                    || core
                        .active
                        .as_ref()
                        .is_some_and(|r| Some(r.instance) != Some(st.current_instance)),
            )
        };
        // A promotion landing between settle and snapshot leaves state
        // describing the ended track — converge through the respawn path
        // which waits for adoption and re-reads settled state.
        if torn || !bypass {
            let pos = self.audible_position_ms();
            self.respawn_pipelines(pos);
        } else {
            // Bypass starves the current track's DSP anyway — but an armed
            // prefetch may be non-bypass on the same stream and would keep
            // the old EQ through promotion.
            let pf = {
                let st = self.state.lock().unwrap();
                st.prefetch
                    .as_ref()
                    .map(|p| (p.queue_id.clone(), p.source.clone(), p.replay_gain_db))
            };
            if let Some((qid, src, rg)) = pf {
                self.respawn_prefetch(qid, src, rg);
            }
            // A boundary landing between the snapshot and the respawn may
            // have promoted a non-bypass successor — converge it here.
            if self.core.lock().unwrap().boundary_seq != seq {
                let pos = self.audible_position_ms();
                self.respawn_pipelines(pos);
            }
        }
        Ok(json!({ "ok": true }))
    }

    /// ReplayGain toggle: per-track tag gains are applied only when enabled
    /// (off by default). A change mid-track respawns the affected
    /// pipelines at position, like set_eq. The current track is skipped on
    /// fidelity bypass (no DSP runs) and live pcm-streams (can't respawn);
    /// an armed prefetch is still refreshed — a compatible non-bypass
    /// successor would otherwise keep the old gain through promotion.
    pub fn set_replay_gain(&self, enabled: bool) -> Result<Value> {
        self.settle_boundary();
        let (changed, live_stream, bypass, cur_tagged, pf_tagged, torn) = {
            let core = self.core.lock().unwrap();
            let mut st = self.state.lock().unwrap();
            let was = st.replay_gain;
            st.replay_gain = enabled;
            (
                was != enabled,
                matches!(st.source, Some(SourceSpec::PcmStream { .. })),
                st.fidelity_bypass,
                st.replay_gain_db.is_some(),
                st.prefetch
                    .as_ref()
                    .filter(|p| p.replay_gain_db.is_some())
                    .map(|p| (p.queue_id.clone(), p.source.clone(), p.replay_gain_db)),
                core.ended_pending
                    || core
                        .active
                        .as_ref()
                        .is_some_and(|r| Some(r.instance) != Some(st.current_instance)),
            )
        };
        if !changed {
            return Ok(json!({ "ok": true }));
        }
        if torn || (cur_tagged && !bypass && !live_stream) {
            // respawn_pipelines handles the prefetched successor too.
            let pos = self.audible_position_ms();
            self.respawn_pipelines(pos);
        } else if let Some((qid, src, rg)) = pf_tagged {
            self.respawn_prefetch(qid, src, rg);
            // A boundary may have promoted the tagged successor while we
            // respawned it — converge any track that crossed the boundary.
            // One lock scope — a `||` operand would hold the first core
            // guard alive into the second lock() and self-deadlock.
            let converged = {
                let core = self.core.lock().unwrap();
                core.ended_pending || {
                    let st = self.state.lock().unwrap();
                    core.active
                        .as_ref()
                        .is_some_and(|r| Some(r.instance) != Some(st.current_instance))
                }
            };
            if converged {
                let pos = self.audible_position_ms();
                self.respawn_pipelines(pos);
            }
        }
        Ok(json!({ "ok": true }))
    }

    pub fn device_delay_ms(&self) -> u64 {
        let rate = self.core.lock().unwrap().negotiated.rate.max(1) as u64;
        let sink = self.sink.lock().unwrap();
        sink.as_ref()
            .map_or(0, |sink| sink.device_delay_frames() * 1000 / rate)
    }

    /// In-process form of [`Engine::feed`] for a writer on its own thread:
    /// blocks while the stream is full, a pause included, until there is room
    /// or the stream is closed.
    pub fn feed_blocking(&self, queue_id: &str, data: &[u8]) -> Result<()> {
        let f = self.open_feed(queue_id)?;
        if f.closed.load(Ordering::Acquire) {
            bail!("audio.feed: feed for queueId {queue_id} is already closed");
        }
        f.push_within(data, true)
    }

    fn open_feed(&self, queue_id: &str) -> Result<Arc<Feed>> {
        let feed = {
            let st = self.state.lock().unwrap();
            st.feeds.get(queue_id).cloned()
        };
        let Some(f) = feed else {
            // Say which feeds ARE open — a wrong queueId is otherwise
            // indistinguishable from "no pcm-stream loaded at all".
            let known = {
                let st = self.state.lock().unwrap();
                st.feeds.keys().cloned().collect::<Vec<_>>().join(", ")
            };
            if known.is_empty() {
                bail!("audio.feed: no pcm-stream feed is open (queueId {queue_id})");
            }
            bail!("audio.feed: unknown queueId {queue_id} (open feeds: {known})");
        };
        Ok(f)
    }

    pub fn feed(&self, queue_id: &str, data: &[u8], is_final: bool, abort: bool) -> Result<Value> {
        let f = self.open_feed(queue_id)?;
        if abort {
            f.abort();
            return Ok(json!({ "ok": true }));
        }
        if f.closed.load(Ordering::Acquire) {
            bail!("audio.feed: feed for queueId {queue_id} is already closed");
        }
        // May block up to Feed::PUSH_TIMEOUT when the stream is full — that
        // delay + a possible error IS the backpressure signal to the RPC
        // caller.
        f.push(data)?;
        if is_final {
            f.close();
        }
        Ok(json!({ "ok": true }))
    }

    fn check_gen(&self, generation: u64) -> Result<()> {
        let st = self.state.lock().unwrap();
        if st.has_moved_past(generation) {
            bail!("stale generation {generation} (current {})", st.generation);
        }
        Ok(())
    }

    fn set_state(&self, s: PlayState) {
        self.state.lock().unwrap().state = s;
    }

    fn abort_prefetch(&self) {
        {
            let mut core = self.core.lock().unwrap();
            if let Some(old) = core.next.take() {
                old.pipe.abort();
            }
        }
        if let Some(h) = self.prefetch_producer.lock().unwrap().take() {
            drop(h);
        }
        // Clear the control slot except while a promotion is un-adopted —
        // the monitor still needs its source/ReplayGain to adopt. For a
        // pending END clearing is correct: the monitor takes the slot for
        // the boundary reopen, and cancel means "no reopen". A slot from
        // another generation is retired either way — its adoption drops
        // as stale and it must not reopen later.
        let core = self.core.lock().unwrap();
        let mut st = self.state.lock().unwrap();
        let keep = core
            .active
            .as_ref()
            .is_some_and(|r| Some(r.instance) != Some(st.current_instance))
            && st
                .prefetch
                .as_ref()
                .is_some_and(|pf| pf.generation == st.generation);
        if !keep {
            st.prefetch = None;
            st.reported_prefetch_ready = false;
        }
    }

    fn emit_position(&self) {
        // Report the AUDIBLE position, not the pull position — the
        // staging ring can hold ~170ms of audio the listener hasn't
        // heard yet (mpv does the same with audio-pts). Read position
        // before staged: a publish between inflates staged →
        // over-subtract → repeat, the safe direction. Locks never nest.
        let (pull, rate, dur, gen) = {
            let core = self.core.lock().unwrap();
            let st = self.state.lock().unwrap();
            (
                core.position_ms(),
                core.negotiated.rate.max(1) as u64,
                st.duration_ms,
                st.generation,
            )
        };
        let (staged, delay) = self
            .sink
            .lock()
            .unwrap()
            .as_ref()
            .map(|s| (s.staged_frames(), s.device_delay_frames()))
            .unwrap_or((0, 0));
        let pos = pull.saturating_sub((staged + delay) * 1000 / rate);
        self.emit_event(EngineEvent::Position {
            generation_id: gen,
            position_ms: pos,
            duration_ms: dur,
            at_ms: now_ms(),
        });
    }

    /// Handle a non-gapless track end AFTER the staging ring has
    /// drained — see the parked-end logic in monitor_loop. The staged
    /// tail must play out before we emit trackEnded or respawn, or the
    /// last ~186ms of audio is cut (mpv drains via ao_drain).
    fn handle_track_end(&self, end: TrackEnd) {
        let TrackEnd {
            queue_id,
            instance,
            decode_error,
        } = end;
        // Take the armed successor in the SAME critical section as the
        // adoption — a write in between would be stolen by the boundary.
        let (gen, pf) = {
            // core first, then state.
            let mut core = self.core.lock().unwrap();
            let mut st = self.state.lock().unwrap();
            // Ignore an end for a track no longer current
            // (a concurrent load already replaced it).
            if st.queue_id.as_deref() != Some(queue_id.as_str()) || st.current_instance != instance
            {
                return;
            }
            // The monitor owns this end now — pending-end
            // is resolved, not "in flight" for respawns.
            core.ended_pending = false;
            if let Some(next) = core.next.take() {
                next.pipe.abort();
            }
            st.current_instance = 0;
            st.queue_id = None;
            if decode_error.get().is_some() {
                st.state = PlayState::Error;
            }
            // A slot armed under another generation must
            // not reopen against THIS track's end.
            let pf = match st.prefetch.take() {
                Some(pf) if pf.generation == st.generation => Some(pf),
                _ => None,
            };
            (st.generation, pf)
        };
        if let Some(message) = decode_error.get() {
            self.emit_event(EngineEvent::Error {
                generation_id: gen,
                queue_id: Some(queue_id.clone()),
                message: message.clone(),
                retriable: true,
                terminal: true,
            });
            self.emit_event(EngineEvent::State {
                generation_id: gen,
                state: "error",
                detail: None,
            });
            return;
        }
        let report_end = |continues| {
            self.emit_event(EngineEvent::TrackEnded {
                generation_id: gen,
                queue_id: queue_id.clone(),
                gapless: false,
                continues,
            });
        };
        // A prefetched successor that couldn't share the
        // stream (format reopen required) starts here —
        // honestly NOT gapless.
        if let Some(pf) = pf {
            // A rebuild in flight makes the spawn/install
            // transiently stale — retry on the settled
            // format rather than lose the only successor.
            for attempt in 0..3u8 {
                // A load landing during this spawn must not
                // be destroyed by the reopen's rebuild —
                // guard it.
                let seq = self.core.lock().unwrap().boundary_seq;
                match self.spawn_pipeline(
                    &pf.queue_id,
                    pf.source.clone(),
                    0,
                    pf.replay_gain_db,
                    true,
                    Some((seq, gen)),
                ) {
                    Ok((reader, handle, dur, bypass, _info)) => {
                        // A concurrent audio.load may have landed
                        // while we decoded — check + install in
                        // ONE critical section so it can't be
                        // clobbered mid-gap.
                        let reopen_instance = reader.instance;
                        let mut core = self.core.lock().unwrap();
                        let mut st = self.state.lock().unwrap();
                        let transient = core.rebuilding || core.negotiated != reader.neg;
                        let stale = st.generation != gen
                            || st.queue_id.is_some()
                            // a stop() mid-reopen must not be
                            // overridden back to Playing —
                            // but a pause keeps the reader,
                            // installed paused below
                            || (st.state != PlayState::Playing
                                && st.state != PlayState::Paused)
                            || transient;
                        if stale {
                            drop(st);
                            drop(core);
                            reader.pipe.abort();
                            let _ = handle;
                            if transient && attempt < 2 {
                                std::thread::sleep(std::time::Duration::from_millis(25));
                                continue;
                            }
                            eprintln!("monitor: dropped stale reopen for {}", pf.queue_id);
                            break;
                        }
                        let paused = st.state == PlayState::Paused;
                        core.set_active(reader);
                        core.paused = paused;
                        core.paused_flag.store(paused, Ordering::Release);
                        st.current_instance = reopen_instance;
                        st.queue_id = Some(pf.queue_id.clone());
                        st.source = Some(pf.source.clone());
                        st.replay_gain_db = pf.replay_gain_db;
                        st.duration_ms = dur;
                        st.fidelity_bypass = bypass;
                        st.state = if paused {
                            PlayState::Paused
                        } else {
                            PlayState::Playing
                        };
                        drop(st);
                        drop(core);
                        *self.producer.lock().unwrap() = Some(handle);
                        report_end(true);
                        self.emit_event(EngineEvent::TrackStarted {
                            generation_id: gen,
                            queue_id: pf.queue_id.clone(),
                            duration_ms: dur,
                            gapless: false,
                        });
                        self.emit_state(None);
                        self.emit_output();
                        return;
                    }
                    Err(e) => {
                        // A concurrent rebuild or boundary
                        // can fail the spawn transiently —
                        // retry like the install path does.
                        let transient = {
                            let core = self.core.lock().unwrap();
                            core.rebuilding || core.boundary_seq != seq
                        };
                        if transient && attempt < 2 {
                            std::thread::sleep(std::time::Duration::from_millis(25));
                            continue;
                        }
                        // A concurrent load may own the slot
                        // now — only report against ours.
                        let ours = {
                            let st = self.state.lock().unwrap();
                            st.generation == gen && st.queue_id.is_none()
                        };
                        if ours {
                            self.emit_error(Some(&pf.queue_id), &format!("{e:#}"), true);
                        }
                        break;
                    }
                }
            }
        }
        // Check + stop atomically — a newer load must not
        // be overwritten with Stopped in the gap, and a device error
        // recorded mid-park must not be clobbered either.
        let stopped = {
            let mut st = self.state.lock().unwrap();
            let ours =
                st.generation == gen && st.queue_id.is_none() && st.state != PlayState::Error;
            if ours {
                st.state = PlayState::Stopped;
            }
            ours
        };
        if stopped {
            self.emit_event(EngineEvent::State {
                generation_id: gen,
                state: "stopped",
                detail: None,
            });
            report_end(false);
        }
    }

    // ------------------------------ monitor ---------------------------------

    fn monitor_loop(&self) {
        let (mut nch, mut rate) = {
            let c = self.core.lock().unwrap();
            (c.negotiated.channels.max(1) as usize, c.negotiated.rate)
        };
        let mut fft = FftAnalyzer::new(rate);
        let mut last_fft_emit = std::time::Instant::now() - std::time::Duration::from_millis(100);
        let mut last_pos_emit = std::time::Instant::now();
        let mut mono_buf = Vec::with_capacity(8192);
        let mut tap_buf = vec![0f32; 8192];
        let mut stalled_since: Option<std::time::Instant> = None;
        let mut buffering = false;
        let mut deferred_device_error: Option<(String, u64)> = None;
        // The dead flag is sticky — latch it so a terminally dead sink
        // reports once per sink instance, not a probing/event storm
        // every tick.
        let mut sink_dead_reported: Option<usize> = None;
        let mut last_playing = false;
        // Non-gapless Ended events parked while the staged tail plays
        // out — queued because a fast user load can END a successor
        // before the predecessor's drain finishes; each entry carries
        // its own rate-scaled deadline.
        // (queue_id, instance, parked_at, deadline_ms, drain token —
        //  Some((baseline, sink_gen)) once a drain was requested;
        //  completion = a drained event newer than baseline on the
        //  same sink generation)
        let mut pending_ends: std::collections::VecDeque<(
            TrackEnd,
            std::time::Instant,
            u64,
            Option<(u64, u64, std::time::Instant)>,
            Option<(std::time::Instant, u64)>,
        )> = std::collections::VecDeque::new();
        let mut idle_close_at: Option<std::time::Instant> = None;
        const DEVICE_LOSS_POLL: std::time::Duration = std::time::Duration::from_secs(1);
        // Commands counted as of the last housekeeping pass. Parking is only
        // safe while none has arrived since that pass began.
        let mut seen_epoch = 0;

        while !self.monitor_stop.load(Ordering::Relaxed) {
            // Park when there is no playback or other asynchronous work.
            let (state_active, prefetch_waiting) = {
                let st = self.state.lock().unwrap();
                (
                    matches!(st.state, PlayState::Loading | PlayState::Playing),
                    st.prefetch.is_some() && !st.reported_prefetch_ready,
                )
            };
            let active_work = last_playing
                || state_active
                || prefetch_waiting
                || !pending_ends.is_empty()
                || deferred_device_error.is_some();
            if active_work {
                std::thread::sleep(std::time::Duration::from_millis(20));
            } else {
                // A real device can vanish while nothing plays, and only
                // this thread notices. The null device cannot.
                let watch_device = !self.cfg.null_sink
                    && self
                        .sink
                        .lock()
                        .unwrap()
                        .as_ref()
                        .is_some_and(|s| !s.is_placeholder());
                let guard = self.monitor_wait.lock().unwrap();
                if seen_epoch == self.monitor_epoch.load(Ordering::Acquire)
                    && !self.monitor_stop.load(Ordering::Acquire)
                {
                    if let Some(deadline) = idle_close_at {
                        let now = std::time::Instant::now();
                        if deadline > now {
                            let _ = self.monitor_cv.wait_timeout(guard, deadline - now).unwrap();
                        }
                    } else if watch_device {
                        let _ = self
                            .monitor_cv
                            .wait_timeout(guard, DEVICE_LOSS_POLL)
                            .unwrap();
                    } else {
                        drop(self.monitor_cv.wait(guard).unwrap());
                    }
                }
                if self.monitor_stop.load(Ordering::Relaxed) {
                    break;
                }
            }
            seen_epoch = self.monitor_epoch.load(Ordering::Acquire);

            // negotiated format may change on device/fidelity rebuild
            {
                let core = self.core.lock().unwrap();
                if core.negotiated.rate != rate || core.negotiated.channels as usize != nch {
                    rate = core.negotiated.rate;
                    nch = core.negotiated.channels.max(1) as usize;
                    fft = FftAnalyzer::new(rate);
                    tap_buf = vec![0f32; 8192.max(nch * 4096)];
                }
            }

            // drain core events + reclaim retired readers: their ring
            // buffers (~buffer_secs of samples) are freed here, never on
            // the audio callback thread.
            let (events, retired) = {
                let mut core = self.core.lock().unwrap();
                (
                    core.events.drain(..).collect::<Vec<CoreEvent>>(),
                    core.retired.drain(..).collect::<Vec<TrackReader>>(),
                )
            };
            drop(retired);
            for ev in events {
                match ev {
                    CoreEvent::Boundary {
                        ended_queue_id,
                        ended_instance,
                        started_queue_id,
                        started_instance,
                        started_duration_ms,
                        started_bypass,
                        gapless,
                    } => {
                        // A concurrent load may have landed while this event
                        // sat in the drain window — only adopt the promotion
                        // if the ended track is still our current one.
                        // Validate + commit bookkeeping + consume the prefetch
                        // slot in ONE critical section — a concurrent load in
                        // the emit gap must not see half-adopted state.
                        let gen = {
                            let mut st = self.state.lock().unwrap();
                            if st.queue_id.as_deref() != Some(ended_queue_id.as_str())
                                || st.current_instance != ended_instance
                            {
                                eprintln!("monitor: dropped stale boundary {ended_queue_id}->{started_queue_id}");
                                continue;
                            }
                            st.current_instance = started_instance;
                            st.queue_id = Some(started_queue_id.clone());
                            st.duration_ms = started_duration_ms;
                            // The successor's own bypass flag — it may
                            // differ from the ended track's on the same
                            // stream format (e.g. Int(32) on F32).
                            st.fidelity_bypass = started_bypass;
                            // promoted prefetch slot consumed — its source and
                            // ReplayGain become the CURRENT track's. A slot
                            // from another generation is dropped, not adopted.
                            if let Some(pf) = st.prefetch.take() {
                                if pf.queue_id == started_queue_id && pf.generation == st.generation
                                {
                                    st.source = Some(pf.source);
                                    st.replay_gain_db = pf.replay_gain_db;
                                }
                            }
                            st.reported_prefetch_ready = false;
                            st.generation
                        };
                        self.emit_event(EngineEvent::TrackEnded {
                            generation_id: gen,
                            queue_id: ended_queue_id.clone(),
                            gapless,
                            continues: true,
                        });
                        self.emit_event(EngineEvent::TrackStarted {
                            generation_id: gen,
                            queue_id: started_queue_id.clone(),
                            duration_ms: started_duration_ms,
                            gapless,
                        });
                        // The promoted track's bypass flag may differ from
                        // the ended track's on the same stream — report it.
                        self.emit_output();
                    }
                    CoreEvent::Ended(end) => {
                        // Park the end until the staging ring drains —
                        // the last chunk of the track is still audible
                        // in the ring. Handling it now would clear the
                        // tail unplayed (mpv drains via ao_drain;
                        // GStreamer waits on EOS). The deadline scales
                        // with the staged tail at park time so long
                        // low-rate rings get their full drain; a paused
                        // track keeps its tail until resume.
                        let (staged, rate, downstream) = {
                            let (staged, downstream) = self
                                .sink
                                .lock()
                                .unwrap()
                                .as_ref()
                                .map(|s| (s.staged_frames(), s.device_delay_frames()))
                                .unwrap_or((0, 0));
                            let rate = self.core.lock().unwrap().negotiated.rate.max(1) as u64;
                            (staged, rate, downstream)
                        };
                        // staged time + measured downstream delay +
                        // slack: a high-latency graph's tail isn't
                        // cut just because it exceeds 500ms.
                        let deadline_ms = (staged + downstream) * 1000 / rate + 500;
                        pending_ends.push_back((
                            end,
                            std::time::Instant::now(),
                            deadline_ms,
                            None,
                            None,
                        ));
                    }
                }
            }
            // Parked non-gapless ends: the head waits for its staged
            // tail to drain (bounded by its own deadline); while paused
            // the deadline doesn't tick — the tail belongs to the user.
            // staged==0 alone only means the callback COPIED the tail
            // into a PipeWire buffer — the graph can still hold a
            // quantum. Issue a drain and wait for the `drained` event
            // (mpv's pw_stream_flush model); the deadline bounds a
            // stalled graph.
            while let Some((end, since, deadline_ms, issued, ring0)) = pending_ends.pop_front() {
                let qid = &end.queue_id;
                let inst = end.instance;
                // Ownership first: a parked end superseded by a load
                // must never flush the NEW track's stream.
                let owned = {
                    let st = self.state.lock().unwrap();
                    st.queue_id.as_deref() == Some(qid.as_str()) && st.current_instance == inst
                };
                if !owned {
                    let Some((_base, gen, _)) = issued else {
                        // Never touched the sink — drop outright.
                        self.handle_track_end(end);
                        continue;
                    };
                    // Its drain IS in flight on the reused stream:
                    // `drained` latches `draining` upstream, which
                    // stops the process callback for good — cancel the
                    // drain with resume() NOW rather than waiting for
                    // it. The queued tail still plays out into the new
                    // track (cancel only clears the drain flags, not
                    // the buffers), and the stream never goes silent.
                    // Generation check inside the sink lock.
                    {
                        let g = self.sink.lock().unwrap();
                        if self.sink_gen.load(Ordering::Acquire) == gen {
                            if let Some(s) = g.as_ref() {
                                s.resume();
                            }
                        }
                    }
                    self.handle_track_end(end); // stale → bails
                    continue;
                }
                enum Gate {
                    Playing,
                    Drained,
                    DrainIssued,
                    DrainUnsupported,
                    Paused,
                }
                // Check + drain-request under ONE sink lock, with the
                // ownership re-validation AND the flush itself inside
                // the state guard — the state mutation that would
                // change ownership serializes against it, so no load
                // can slip between observing ownership and flushing.
                // A stale `drained` flag can't satisfy an end that
                // never issued a flush (request_drain clears it).
                let paused = self.state.lock().unwrap().state == PlayState::Paused;
                let mut drain_base = issued;
                let gate = {
                    let g = self.sink.lock().unwrap();
                    match g.as_ref() {
                        _ if paused => Gate::Paused,
                        None => Gate::Drained,
                        Some(s) if s.staged_frames() > 0 => Gate::Playing,
                        Some(s) if issued.is_none() => {
                            // Hold `state` THROUGH the flush: a load's
                            // queue_id/instance mutation AND a pause
                            // can't interleave between our checks and
                            // the drain (a paused drain would play the
                            // queued tail audibly — Paused here retries
                            // next tick).
                            let issued_b = {
                                let st = self.state.lock().unwrap();
                                let owned = st.queue_id.as_deref() == Some(qid.as_str())
                                    && st.current_instance == inst
                                    && st.state != PlayState::Paused;
                                if owned {
                                    s.request_drain().map(|b| {
                                        (
                                            b,
                                            self.sink_gen.load(Ordering::Acquire),
                                            std::time::Instant::now(),
                                        )
                                    })
                                } else {
                                    None
                                }
                            };
                            match issued_b {
                                Some(b) => {
                                    drain_base = Some(b);
                                    Gate::DrainIssued
                                }
                                None => {
                                    // Lost ownership OR paused OR the
                                    // backend can't drain — sort out
                                    // which (paused retries next tick).
                                    let (owned2, paused2) = {
                                        let st = self.state.lock().unwrap();
                                        (
                                            st.queue_id.as_deref() == Some(qid.as_str())
                                                && st.current_instance == inst,
                                            st.state == PlayState::Paused,
                                        )
                                    };
                                    if paused2 {
                                        Gate::Paused
                                    } else if owned2 {
                                        Gate::DrainUnsupported
                                    } else {
                                        Gate::Playing
                                    }
                                }
                            }
                        }
                        Some(s)
                            if issued
                                .map(|(b, g, _)| {
                                    g == self.sink_gen.load(Ordering::Acquire) && s.drained_since(b)
                                })
                                .unwrap_or(false) =>
                        {
                            Gate::Drained
                        }
                        Some(_) => Gate::Playing,
                    }
                };
                match gate {
                    Gate::Paused => {
                        // Deadline doesn't tick while paused.
                        pending_ends.push_front((
                            end,
                            std::time::Instant::now(),
                            deadline_ms,
                            issued,
                            ring0,
                        ));
                        break;
                    }
                    Gate::DrainIssued => {
                        pending_ends.push_front((end, since, deadline_ms, drain_base, ring0));
                        break;
                    }
                    Gate::DrainUnsupported => {
                        // The backend can't report downstream drain —
                        // but staged==0 only means the ring emptied, not
                        // that the graph played the tail. Wait out the
                        // reported device-side delay (bounded by the
                        // entry deadline) before handling, like mpv's
                        // ao_drain fallback timing.
                        let wait_ms = self
                            .sink
                            .lock()
                            .unwrap()
                            .as_ref()
                            .map(|s| s.drain_fallback_ms())
                            .unwrap_or(0)
                            // Honor the CURRENT measurement (the
                            // park-time sample may be stale); bound
                            // only by a sane absolute cap — the entry
                            // deadline was already enlarged by the
                            // same delay class at park time.
                            .min(10_000)
                            .max(50);
                        // Reaching this arm proves staged==0 — stamp
                        // (ring0, wait_ms) the FIRST time and snapshot
                        // the measured delay there: the wait runs
                        // from ring-empty, NOT park time, and the
                        // measurement mustn't shrink mid-wait (a
                        // falling backlog reading would let the wait
                        // finish while audio remains downstream).
                        let (r0, wait0) =
                            ring0.unwrap_or_else(|| (std::time::Instant::now(), wait_ms));
                        if r0.elapsed() > std::time::Duration::from_millis(wait0) {
                            self.handle_track_end(end);
                        } else {
                            pending_ends.push_front((
                                end,
                                since,
                                deadline_ms,
                                issued,
                                Some((r0, wait0)),
                            ));
                            break;
                        }
                    }
                    Gate::Drained => {
                        // Reactivate BEFORE the end handler — `drained`
                        // latches `draining` upstream, which stops the
                        // process callback for good.
                        if let Some(s) = self.sink.lock().unwrap().as_ref() {
                            s.resume();
                        }
                        self.handle_track_end(end);
                    }
                    Gate::Playing => {
                        if since.elapsed() > std::time::Duration::from_millis(deadline_ms) {
                            // Issued-but-unfinished drain on a stalled
                            // graph: resume() cancels it (set_active
                            // clears draining+drained, un-latching the
                            // stopped callback); queued buffers keep
                            // playing. A cancelled drain can't complete
                            // later — no watcher needed.
                            if issued.is_some() {
                                if let Some(s) = self.sink.lock().unwrap().as_ref() {
                                    s.resume();
                                }
                            }
                            self.handle_track_end(end);
                        } else {
                            // A completion CAN be coalesced away: our
                            // drain can finish on the data loop while a
                            // predecessor's notification is still
                            // undispatched. Once OUR marker ran,
                            // pending_drain==0 — a re-issued drain's
                            // completion cannot be suppressed.
                            // Ownership, generation AND pause are
                            // re-validated under `state` through the
                            // retry; rate-limited to one per 100ms
                            // (each retry resets upstream drain state).
                            if let Some((b, gen, last_issue)) = issued {
                                if last_issue.elapsed() > std::time::Duration::from_millis(100) {
                                    // The state guard is held THROUGH
                                    // the retry — same discipline as
                                    // the initial request: a load or
                                    // pause can't land between the
                                    // checks and the flush.
                                    let g = self.sink.lock().unwrap();
                                    if let Some(s) = g.as_ref() {
                                        let ok = {
                                            let st = self.state.lock().unwrap();
                                            let own = st.queue_id.as_deref() == Some(qid.as_str())
                                                && st.current_instance == inst
                                                && st.state != PlayState::Paused;
                                            let r = own
                                                && self.sink_gen.load(Ordering::Acquire) == gen
                                                && s.drain_marker_ran(b);
                                            if r {
                                                s.retry_drain(b)
                                                    .map(|b2| (b2, gen, std::time::Instant::now()))
                                            } else {
                                                None
                                            }
                                        };
                                        match ok {
                                            Some((u64::MAX, _, _)) => {
                                                // retry_drain's
                                                // recheck under tl
                                                // found the original
                                                // completion — resume
                                                // under the sink lock,
                                                // then drop `g` BEFORE
                                                // handle_track_end
                                                // (it can re-lock
                                                // sink via
                                                // rebuild_stream).
                                                if let Some(s2) = g.as_ref() {
                                                    s2.resume();
                                                }
                                                drop(g);
                                                self.handle_track_end(end);
                                                continue;
                                            }
                                            Some(new_base) => {
                                                drain_base = Some(new_base);
                                            }
                                            None => {}
                                        }
                                    }
                                }
                            }
                            pending_ends.push_front((end, since, deadline_ms, drain_base, ring0));
                            break;
                        }
                    }
                }
            }
            // A stall -> buffering once it lasts, then state=playing when it ends, so the UI never
            // sticks on buffering. The gap before a new track's first samples is not buffering.
            {
                let (playing, qid, gen) = {
                    let core = self.core.lock().unwrap();
                    let st = self.state.lock().unwrap();
                    let playing = st.state == PlayState::Playing;
                    stalled_since = (core.stalled && playing)
                        .then(|| stalled_since.unwrap_or_else(std::time::Instant::now));
                    (playing, st.queue_id.clone(), st.generation)
                };
                let lasts = stalled_since.is_some_and(|since| since.elapsed() >= BUFFERING_AFTER);
                if lasts != buffering {
                    buffering = lasts;
                    if let (true, Some(queue_id)) = (lasts, qid) {
                        self.emit_event(EngineEvent::Buffering {
                            generation_id: gen,
                            queue_id,
                        });
                    } else if !lasts && playing {
                        self.emit_event(EngineEvent::State {
                            generation_id: gen,
                            state: "playing",
                            detail: None,
                        });
                    }
                }
            }

            // prefetch readiness — mark reported inside the same section
            // so a replacement slot armed during the emit isn't
            // suppressed; its own arm resets reported_prefetch_ready.
            {
                let mut st = self.state.lock().unwrap();
                if !st.reported_prefetch_ready {
                    if let Some(pf) = &st.prefetch {
                        if pf.ready.load(Ordering::Acquire) {
                            let gen = st.generation;
                            let qid = pf.queue_id.clone();
                            st.reported_prefetch_ready = true;
                            drop(st);
                            self.emit_event(EngineEvent::PrefetchReady {
                                generation_id: gen,
                                queue_id: qid,
                            });
                        }
                    }
                }
            }

            // FFT tap -> event.fft ~20Hz while playing. Always drain the
            // tap, but only analyse when a frame will actually be emitted.
            let (playing, gen) = {
                let st = self.state.lock().unwrap();
                (st.state == PlayState::Playing, st.generation)
            };
            last_playing = playing;
            if playing {
                // Boundaries the pull side crosses by itself (gapless
                // promotion) must still unpark the new track's producer.
                self.core.lock().unwrap().wake_render();
            }
            let spectrum = self.spectrum_enabled.load(Ordering::Acquire);
            let n = self.fft_cons.read(&mut tap_buf);
            if playing && spectrum && n > 0 {
                mono_buf.clear();
                for f in 0..(n / nch) {
                    let mut acc = 0f32;
                    for ch in 0..nch {
                        acc += tap_buf[f * nch + ch];
                    }
                    mono_buf.push(acc / nch as f32);
                }
                fft.feed_latest(&mono_buf);
                let dense = self.spectrum_dense.load(Ordering::Acquire);
                let gap = std::time::Duration::from_millis(if dense { 15 } else { 45 });
                if last_fft_emit.elapsed() >= gap {
                    if let Some(frame) = if dense { fft.peek() } else { fft.frame() } {
                        last_fft_emit = std::time::Instant::now();
                        // FFT samples are tapped as audio enters the staging ring,
                        // ahead of both staged frames and hardware output latency.
                        // Stamp `at_ms` with the wall-clock time those samples will
                        // actually reach the speakers so lyric visuals & vocal sync
                        // align with audible sound even on high-latency Bluetooth.
                        let rate = self.core.lock().unwrap().negotiated.rate.max(1) as u64;
                        let (staged, delay) = self
                            .sink
                            .lock()
                            .unwrap()
                            .as_ref()
                            .map(|s| (s.staged_frames(), s.device_delay_frames()))
                            .unwrap_or((0, 0));
                        let lead_ms = ((staged + delay) * 1000 / rate).min(1500);
                        self.emit_event(EngineEvent::Fft {
                            generation_id: gen,
                            bands: std::sync::Arc::from(frame.bands),
                            peak: frame.peak,
                            at_ms: now_ms().saturating_add(lead_ms),
                        });
                    }
                }
            }

            // device loss -> honest error + stop. The error is bound to
            // the generation that owned the device when it died — a newer
            // load supersedes it entirely, and an un-adopted boundary
            // defers handling to the next tick.
            let device_error = deferred_device_error.take().or_else(|| {
                let gen = self.state.lock().unwrap().generation;
                // The caps' error cell covers reported failures; the
                // sink's dead flag covers silent ones (never-scheduled
                // streams, dead callbacks) — both need a poll each tick.
                // Poll is_dead FIRST: the watchdog writes the shared
                // error cell on its first trip, and the caps read below
                // picks that real message up in the SAME tick — one
                // event with the true cause instead of a generic trip
                // followed by a duplicate.
                // Keyed by sink generation (not the Box address — the
                // allocator can reuse it after a rebuild) — one report
                // per installed sink. Placeholders don't report at all.
                let (sink_dead, sink_key) = {
                    let g = self.sink.lock().unwrap();
                    match g.as_ref() {
                        Some(s) => {
                            let key = self.sink_gen.load(Ordering::Relaxed) as usize;
                            (s.is_dead() && !s.is_placeholder(), key)
                        }
                        None => (false, 0),
                    }
                };
                let caps_err = self.caps.lock().unwrap().device_error();
                let sink_dead = if sink_dead && sink_dead_reported != Some(sink_key) {
                    true
                } else {
                    false
                };
                // Prefer the caps' real message over the generic dead
                // one — and when it fires, consume the dead report too
                // so the same failure isn't replayed next tick.
                if caps_err.is_some() {
                    sink_dead_reported = Some(sink_key);
                    caps_err.map(|msg| (msg, gen))
                } else {
                    sink_dead.then(|| {
                        sink_dead_reported = Some(sink_key);
                        ("output stream died".to_string(), gen)
                    })
                }
            });
            if let Some((msg, err_gen)) = device_error {
                let verdict = {
                    let core = self.core.lock().unwrap();
                    let st = self.state.lock().unwrap();
                    if st.generation != err_gen {
                        // Superseded by a newer load — its own error
                        // paths handle whatever the device does next.
                        2
                    } else if core.ended_pending
                        || core
                            .active
                            .as_ref()
                            .is_some_and(|r| Some(r.instance) != Some(st.current_instance))
                    {
                        1
                    } else {
                        0
                    }
                };
                if verdict == 1 {
                    // A guarded rebuild would bail during adoption — defer
                    // to the next tick after the drain settles it.
                    deferred_device_error = Some((msg, err_gen));
                } else if verdict == 0 {
                    // Try the default output once — an unplugged headphone
                    // shouldn't end the session when speakers are available.
                    let was_default = {
                        let caps = self.caps.lock().unwrap();
                        caps.list()
                            .iter()
                            .any(|d| d.is_default && d.name == caps.name())
                    };
                    if !self.cfg.null_sink && !was_default {
                        match self.set_device_inner(None, Some(err_gen)) {
                            Ok(_) => {
                                self.emit_error(
                                    None,
                                    &format!("output device lost ({msg}); fell back to default"),
                                    true,
                                );
                                continue;
                            }
                            Err(e) => {
                                // A boundary landing mid-switch bails the
                                // guarded rebuild — defer instead of
                                // destroying the promoted reader below.
                                let pending = {
                                    let core = self.core.lock().unwrap();
                                    let st = self.state.lock().unwrap();
                                    st.generation == err_gen
                                        && (core.ended_pending
                                            || core.active.as_ref().is_some_and(|r| {
                                                Some(r.instance) != Some(st.current_instance)
                                            }))
                                };
                                if pending {
                                    deferred_device_error = Some((msg, err_gen));
                                    continue;
                                }
                                // Superseded while switching — drop it.
                                if self.state.lock().unwrap().generation != err_gen {
                                    continue;
                                }
                                eprintln!("device fallback failed: {e:#}");
                            }
                        }
                    }
                    // Check + destroy atomically — a boundary or load
                    // landing between them must not be torn down.
                    let handled = {
                        let mut core = self.core.lock().unwrap();
                        let mut st = self.state.lock().unwrap();
                        if st.generation != err_gen {
                            false // superseded — drop silently
                        } else if core.ended_pending
                            || core
                                .active
                                .as_ref()
                                .is_some_and(|r| Some(r.instance) != Some(st.current_instance))
                        {
                            deferred_device_error = Some((msg.clone(), err_gen));
                            false
                        } else {
                            core.clear_all();
                            core.paused = true;
                            core.paused_flag.store(true, Ordering::Release);
                            st.state = PlayState::Error;
                            true
                        }
                    };
                    if !handled {
                        continue;
                    }
                    self.emit_error(None, &format!("output device lost: {msg}"), false);
                    self.emit_state(Some("device lost"));
                }
                // verdict == 2: superseded — drop the error entirely
            }

            // A stopped graph owns no staged audio, so closing the device
            // is sample-safe. Paused graphs deliberately stay open: their
            // feeder/staging ring holds pre-pause PCM that a close would
            // destroy, and rebuilding it would not be bit-transparent.
            let closeable = self.cfg.idle_close_after.is_some() && {
                let core = self.core.lock().unwrap();
                let st = self.state.lock().unwrap();
                let has_sink = self.sink.lock().unwrap().is_some();
                has_sink
                    && matches!(st.state, PlayState::Stopped | PlayState::Idle)
                    && core.active.is_none()
                    && core.next.is_none()
                    && st.prefetch.is_none()
            };
            if closeable {
                let after = self.cfg.idle_close_after.unwrap_or_default();
                let deadline =
                    idle_close_at.get_or_insert_with(|| std::time::Instant::now() + after);
                if std::time::Instant::now() >= *deadline {
                    if let Ok(_serial) = self.stream_mu.try_lock() {
                        let taken = {
                            let core = self.core.lock().unwrap();
                            let st = self.state.lock().unwrap();
                            let still_closeable =
                                matches!(st.state, PlayState::Stopped | PlayState::Idle)
                                    && core.active.is_none()
                                    && core.next.is_none()
                                    && st.prefetch.is_none();
                            if still_closeable {
                                self.sink.lock().unwrap().take()
                            } else {
                                None
                            }
                        };
                        if let Some(mut sink) = taken {
                            self.sink_gen.fetch_add(1, Ordering::Relaxed);
                            sink.stop();
                        }
                        idle_close_at = None;
                    }
                }
            } else {
                idle_close_at = None;
            }

            // position ~10Hz while playing
            if playing && last_pos_emit.elapsed() >= std::time::Duration::from_millis(100) {
                last_pos_emit = std::time::Instant::now();
                self.emit_position();
            }
        }
    }

    pub fn shutdown(&self) {
        {
            let _guard = self.monitor_wait.lock().unwrap_or_else(|p| p.into_inner());
            self.monitor_stop.store(true, Ordering::Release);
            self.monitor_cv.notify_one();
        }
        let monitor = self.monitor_handle.lock().unwrap().take();
        if let Some(join) = monitor {
            if join.thread().id() != std::thread::current().id() {
                let _ = join.join();
            }
        }
        // Serialize with any in-flight rebuild so a new sink can't be
        // installed after this point.
        for (_, feed) in self.state.lock().unwrap().feeds.drain() {
            feed.close();
        }
        let _serial = self.stream_mu.lock().unwrap();
        // Stop the sink first so no more samples land on the dump tap.
        // `take` under a temporary guard — holding `sink` through stop()
        // would hold it across the feeder join, which needs `core`.
        let taken = self.sink.lock().unwrap().take();
        if let Some(mut s) = taken {
            s.stop();
        }
        let mut core = self.core.lock().unwrap();
        core.clear_all();
        if let Some(d) = core.dump.as_mut() {
            d.stop(); // joins the writer thread; its BufWriter flushes on exit
        }
    }
}

// ---------------------------------------------------------------------------
// producer threads
// ---------------------------------------------------------------------------

/// File -> read f32 -> DSP -> resample -> ring.
fn run_producer_f32(
    decoder: &dyn Decoder,
    src: SourceSpec,
    seek_ms: u64,
    neg: &Negotiated,
    rplan: ResamplePlan,
    eq_bands: Vec<(f64, f64)>,
    rg_db: Option<f64>,
    feed: Option<Arc<Feed>>,
    prod: Producer<f32>,
    ready: Arc<AtomicBool>,
    info: Option<AudioInfo>,
) -> Result<()> {
    let mut resampler = match rplan {
        ResamplePlan::Passthrough => None,
        ResamplePlan::Resample { from, to } => {
            Some(StreamingResampler::new(from, to, neg.channels as usize)?)
        }
    };

    // Processing rate: source rate (DSP runs pre-resample).
    let src_rate = match rplan {
        ResamplePlan::Resample { from, .. } => from,
        ResamplePlan::Passthrough => neg.rate,
    };
    let mut dsp = Dsp::new(&eq_bands, rg_db, src_rate, neg.channels as usize);

    // whole frames only — the buffer must be a multiple of the channel
    // count or every full read truncates a partial frame and the leftover
    // samples desync the channel order
    let ch = neg.channels.max(1) as usize;
    let mut inbuf = vec![0f32; (8192 / ch) * ch];
    let mut out: Vec<f32> = Vec::with_capacity(16384);
    let mut first = true;

    macro_rules! pump {
        ($frames:expr) => {{
            let frames = &mut $frames;
            dsp.apply(frames);
            out.clear();
            match resampler.as_mut() {
                Some(rs) => {
                    rs.push(frames, &mut out)?;
                }
                None => out.extend_from_slice(frames),
            }
            if !out.is_empty() && !prod.write_all(&out) {
                return Ok(()); // aborted
            }
            if first && !out.is_empty() {
                ready.store(true, Ordering::Release);
                first = false;
            }
        }};
    }

    match (&src, feed) {
        (SourceSpec::File { path }, _) => {
            let mut stream = decoder.open(&DecodeRequest {
                path: path.clone(),
                seek_ms,
                kind: PcmKind::F32,
                channels: Some(neg.channels),
                info,
            })?;
            loop {
                let n = stream.read_f32(&mut inbuf)?;
                if n == 0 {
                    break;
                }
                let n = n - (n % ch);
                pump!(&mut inbuf[..n]);
            }
        }
        (
            SourceSpec::PcmStream {
                bit_depth,
                channels: src_ch,
                ..
            },
            Some(feed),
        ) => {
            let mut raw = vec![0u8; 8192 * 4];
            let mut carry: Vec<u8> = Vec::new();
            loop {
                let n = feed.read(&mut raw);
                if n == 0 {
                    break;
                }
                carry.extend_from_slice(&raw[..n]);
                let mut frames = bytes_to_f32(&carry, *bit_depth, *src_ch as usize);
                let whole = frames.len() - (frames.len() % (*src_ch as usize).max(1));
                frames.truncate(whole);
                let consumed = pcm_bytes_len(whole, *bit_depth);
                carry.drain(..consumed.min(carry.len()));
                let mut remapped = remap_channels(&frames, *src_ch as usize, ch);
                if !remapped.is_empty() {
                    pump!(&mut remapped);
                }
            }
            // trailing bytes that don't make a whole sample are dropped.
        }
        (SourceSpec::PcmStream { .. }, None) => {
            return Err(anyhow!("pcm-stream source without feed channel"));
        }
    }

    out.clear();
    if let Some(rs) = resampler.as_mut() {
        rs.finish(&mut out)?;
    }
    if !out.is_empty() {
        prod.write_all(&out);
    }
    ready.store(true, Ordering::Release);
    prod.finish();
    Ok(())
}

/// Decode to S32 and feed the ring when the processing plan requires no DSP.
/// Supports files (ffmpeg s32le) and Int(32) pcm-stream feeds (bytes are
/// already s32le — passed through bit-exact).
fn run_producer_s32(
    decoder: &dyn Decoder,
    src: SourceSpec,
    seek_ms: u64,
    neg: &Negotiated,
    feed: Option<Arc<Feed>>,
    prod: Producer<i32>,
    ready: Arc<AtomicBool>,
    info: Option<AudioInfo>,
) -> Result<()> {
    let ch = neg.channels as usize;
    let mut first = true;
    macro_rules! emit {
        ($buf:expr) => {{
            let b: &[i32] = $buf;
            if !b.is_empty() && !prod.write_all(b) {
                return Ok(());
            }
            if first && !b.is_empty() {
                ready.store(true, Ordering::Release);
                first = false;
            }
        }};
    }
    match (&src, feed) {
        (SourceSpec::File { path }, _) => {
            let mut stream = decoder.open(&DecodeRequest {
                path: path.clone(),
                seek_ms,
                kind: PcmKind::S32,
                channels: Some(ch as u32),
                info,
            })?;
            // same reason as the f32 path — buffer sized to whole frames
            let mut inbuf =
                vec![0i32; (8192 / neg.channels.max(1) as usize) * neg.channels.max(1) as usize];
            loop {
                let n = stream.read_s32(&mut inbuf)?;
                if n == 0 {
                    break;
                }
                let n = n - (n % ch);
                emit!(&inbuf[..n]);
            }
        }
        (
            SourceSpec::PcmStream {
                bit_depth,
                channels: src_ch,
                ..
            },
            Some(feed),
        ) => {
            let mut raw = vec![0u8; 8192 * 4];
            let mut carry: Vec<u8> = Vec::new();
            loop {
                let n = feed.read(&mut raw);
                if n == 0 {
                    break;
                }
                carry.extend_from_slice(&raw[..n]);
                let frames = bytes_to_i32(&carry, *bit_depth, *src_ch as usize);
                let whole = frames.len() - (frames.len() % (*src_ch as usize).max(1));
                let consumed = pcm_bytes_len(whole, *bit_depth);
                carry.drain(..consumed.min(carry.len()));
                let remapped = remap_channels(&frames[..whole], *src_ch as usize, ch);
                emit!(&remapped);
            }
        }
        (SourceSpec::PcmStream { .. }, None) => {
            return Err(anyhow!("pcm-stream source without feed channel"));
        }
    }
    // Clean empty EOF is ready in the same control sense as the float
    // producer. Errors and aborted writes return above without marking it.
    ready.store(true, Ordering::Release);
    prod.finish();
    Ok(())
}

/// Convert little-endian PCM bytes to f32 samples for the declared depth.
fn bytes_to_f32(bytes: &[u8], depth: BitDepth, _src_ch: usize) -> Vec<f32> {
    match depth {
        BitDepth::Float | BitDepth::Int(32) => bytes
            .chunks_exact(4)
            .map(|c| {
                if matches!(depth, BitDepth::Float) {
                    f32::from_le_bytes([c[0], c[1], c[2], c[3]])
                } else {
                    i32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f32 / 2147483648.0f32
                }
            })
            .collect(),
        BitDepth::Int(24) => bytes
            .chunks_exact(3)
            .map(|c| {
                let v = (c[0] as i32) | ((c[1] as i32) << 8) | ((c[2] as i32) << 16);
                let v = if v & 0x800000 != 0 { v | !0xFFFFFF } else { v };
                v as f32 / 8388608.0
            })
            .collect(),
        _ => bytes // 16-bit and anything narrower
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
            .collect(),
    }
}

/// Convert little-endian PCM bytes to s32 samples for the fidelity path.
fn bytes_to_i32(bytes: &[u8], depth: BitDepth, _src_ch: usize) -> Vec<i32> {
    match depth {
        BitDepth::Float => bytes
            .chunks_exact(4)
            .map(|c| {
                let v = f32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f64 * 2147483648.0;
                v.round().clamp(i32::MIN as f64, i32::MAX as f64) as i32
            })
            .collect(),
        BitDepth::Int(32) => bytes
            .chunks_exact(4)
            .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect(),
        BitDepth::Int(24) => bytes
            .chunks_exact(3)
            .map(|c| {
                let v = (c[0] as i32) | ((c[1] as i32) << 8) | ((c[2] as i32) << 16);
                (if v & 0x800000 != 0 { v | !0xFFFFFF } else { v }) << 8
            })
            .collect(),
        _ => bytes
            .chunks_exact(2)
            .map(|c| (i16::from_le_bytes([c[0], c[1]]) as i32) << 16)
            .collect(),
    }
}

/// Sample math for channel remixing.
trait RemixSample: Copy + Default {
    fn to_f64(self) -> f64;
    fn from_f64(v: f64) -> Self;
}
impl RemixSample for f32 {
    fn to_f64(self) -> f64 {
        self as f64
    }
    fn from_f64(v: f64) -> Self {
        v as f32
    }
}
impl RemixSample for i32 {
    // Power-of-two scale, same convention as pull_s32/pull_s16:
    // i32::MIN <-> exactly -1.0.
    fn to_f64(self) -> f64 {
        self as f64 / 2147483648.0
    }
    fn from_f64(v: f64) -> Self {
        (v * 2147483648.0)
            .round()
            .clamp(i32::MIN as f64, i32::MAX as f64) as i32
    }
}

/// Remap interleaved samples between channel counts.
/// same -> copy; 1->N duplicate; N->1 average; else truncate/zero-pad.
fn remap_channels<T: RemixSample>(input: &[T], src_ch: usize, dst_ch: usize) -> Vec<T> {
    if src_ch == dst_ch || src_ch == 0 {
        return input.to_vec();
    }
    let frames = input.len() / src_ch;
    let mut out = Vec::with_capacity(frames * dst_ch);
    for f in 0..frames {
        let frame = &input[f * src_ch..(f + 1) * src_ch];
        if dst_ch == 1 {
            let sum = frame.iter().fold(0f64, |a, s| a + s.to_f64());
            out.push(T::from_f64(sum / src_ch as f64));
        } else if src_ch == 1 {
            for _ in 0..dst_ch {
                out.push(frame[0]);
            }
        } else {
            for c in 0..dst_ch {
                out.push(*frame.get(c).unwrap_or(&T::default()));
            }
        }
    }
    out
}

/// Bytes consumed by `n` samples in the declared depth.
fn pcm_bytes_len(n_samples: usize, depth: BitDepth) -> usize {
    let bps = match depth {
        BitDepth::Float | BitDepth::Int(32) => 4,
        BitDepth::Int(24) => 3,
        _ => 2,
    };
    n_samples * bps
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::FfmpegDecoder;

    #[test]
    fn only_a_lazy_output_closes_after_a_stop() {
        for idle_close_after in [Some(std::time::Duration::from_millis(50)), None] {
            let cfg = EngineConfig {
                null_sink: true,
                idle_close_after,
                ..Default::default()
            };
            let caps = crate::sink::initial_caps(&cfg).unwrap();
            let neg = Negotiated {
                rate: 48_000,
                channels: 2,
                kind: PcmKind::F32,
                device_name: "null-sink".into(),
                positions: None,
            };
            let (core, _tap, fft) = Engine::make_core(neg, None);
            let engine = Engine::new(
                cfg,
                Arc::new(|_| {}),
                Box::new(crate::sink::DeadSink),
                caps,
                fft,
                core,
            );
            engine.start_monitor();
            engine
                .load(LoadParams {
                    queue_id: "q".into(),
                    generation_id: 1,
                    source: SourceSpec::PcmStream {
                        sample_rate_hz: 48_000,
                        channels: 2,
                        bit_depth: BitDepth::Int(16),
                    },
                    start_paused: false,
                    position_ms: 0,
                    replay_gain_db: None,
                })
                .unwrap();
            // Let the monitor reach its playing state, so the stop lands
            // while it is between passes.
            std::thread::sleep(std::time::Duration::from_millis(30));
            engine.stop(1).unwrap();
            // Long enough to prove a close, or that none is coming.
            let patience = std::time::Duration::from_millis(if idle_close_after.is_some() {
                5_000
            } else {
                500
            });
            let deadline = std::time::Instant::now() + patience;
            while engine.sink.lock().unwrap().is_some() && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let open = engine.sink.lock().unwrap().is_some();
            assert_eq!(open, idle_close_after.is_none(), "{idle_close_after:?}");
            engine.shutdown();
        }
    }

    /// "buffering" is always followed by "playing", and a gap too short to notice is neither.
    #[test]
    fn only_a_lasting_stall_is_reported() {
        struct ManualSink;
        impl Sink for ManualSink {
            fn stop(&mut self) {}
        }
        let caps = Arc::new(crate::sink::NullCaps {
            rate: 48_000,
            channels: 2,
            fast: false,
        });
        let neg = Negotiated {
            rate: 48_000,
            channels: 2,
            kind: PcmKind::F32,
            device_name: caps.name(),
            positions: crate::sink::resolve_positions(None, 2),
        };
        let (core, _tap, fft) = Engine::make_core(neg, None);
        let engine = Engine::new(
            EngineConfig::default(),
            Arc::new(|_| {}),
            Box::new(ManualSink),
            caps,
            fft,
            Arc::clone(&core),
        );
        engine
            .load(LoadParams {
                queue_id: "q".into(),
                generation_id: 1,
                source: SourceSpec::PcmStream {
                    sample_rate_hz: 48_000,
                    channels: 2,
                    bit_depth: BitDepth::Int(16),
                },
                start_paused: false,
                position_ms: 0,
                replay_gain_db: None,
            })
            .unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        engine.subscribe_typed({
            let seen = Arc::clone(&seen);
            Arc::new(move |event| match event {
                EngineEvent::Buffering { .. } => seen.lock().unwrap().push("buffering"),
                EngineEvent::State { state, .. } => seen.lock().unwrap().push(state),
                _ => {}
            })
        });
        let stall = |stalled| core.lock().unwrap().stalled = stalled;
        let after_a_few_ticks = || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            std::mem::take(&mut *seen.lock().unwrap())
        };
        engine.start_monitor();
        stall(true);
        std::thread::sleep(std::time::Duration::from_millis(50));
        stall(false);
        assert_eq!(after_a_few_ticks(), [] as [&str; 0]);
        stall(true);
        assert_eq!(after_a_few_ticks(), ["buffering"]);
        stall(false);
        assert_eq!(after_a_few_ticks(), ["playing"]);
        engine.shutdown();
    }

    #[test]
    fn empty_s32_producer_is_ready_only_after_clean_eof() {
        let neg = Negotiated {
            rate: 44_100,
            channels: 2,
            kind: PcmKind::S32,
            device_name: "test".into(),
            positions: None,
        };
        for valid in [true, false] {
            let (prod, cons) = ringbuf::channel::<i32>(64);
            let ready = Arc::new(AtomicBool::new(false));
            let feed = make_feed();
            feed.closed.store(true, Ordering::Release);
            let result = run_producer_s32(
                &FfmpegDecoder,
                SourceSpec::PcmStream {
                    sample_rate_hz: 44_100,
                    channels: 2,
                    bit_depth: BitDepth::Int(32),
                },
                0,
                &neg,
                valid.then_some(feed),
                prod,
                Arc::clone(&ready),
                None,
            );
            assert_eq!(result.is_ok(), valid);
            assert_eq!(ready.load(Ordering::Acquire), valid);
            if valid {
                assert!(cons.is_drained(), "empty EOF must close the ring");
                let (core, _, _) = Engine::make_core(neg.clone(), None);
                let mut c = core.lock().unwrap();
                let (active_prod, active_cons) = ringbuf::channel::<i32>(64);
                active_prod.write_all(&[123, -456]);
                active_prod.finish();
                c.active = Some(TrackReader {
                    instance: 1,
                    queue_id: "active".into(),
                    duration_ms: 1,
                    seek_offset_ms: 0,
                    pipe: PipeReader::S32(active_cons),
                    bypass: false,
                    neg: neg.clone(),
                    ready: Arc::new(AtomicBool::new(true)),
                    decode_error: Arc::new(OnceLock::new()),
                });
                c.next = Some(TrackReader {
                    instance: 2,
                    queue_id: "empty".into(),
                    duration_ms: 0,
                    seek_offset_ms: 0,
                    pipe: PipeReader::S32(cons),
                    bypass: false,
                    neg: neg.clone(),
                    ready,
                    decode_error: Arc::new(OnceLock::new()),
                });
                c.paused = false;
                let mut out = [0i32; 8];
                c.pull_s32(&mut out);
                assert_eq!(out, [123, -456, 0, 0, 0, 0, 0, 0]);
                assert!(c.active.is_none());
                assert!(
                    matches!(c.events.front(), Some(CoreEvent::Boundary { started_queue_id, .. }) if started_queue_id == "empty")
                );
                assert!(
                    matches!(c.events.back(), Some(CoreEvent::Ended(TrackEnd { queue_id, .. })) if queue_id == "empty")
                );
            }
        }
    }

    #[test]
    fn default_integer_playback_preserves_low_bits_and_honors_replay_gain() {
        struct ManualSink;
        impl Sink for ManualSink {
            fn stop(&mut self) {}
        }
        for replay_gain in [false, true] {
            let caps = Arc::new(crate::sink::NullCaps {
                rate: 44_100,
                channels: 2,
                fast: false,
            });
            let neg = Negotiated {
                rate: 44_100,
                channels: 2,
                kind: PcmKind::S32,
                device_name: caps.name(),
                positions: crate::sink::resolve_positions(None, 2),
            };
            let (core, _tap, fft) = Engine::make_core(neg, None);
            let engine = Engine::new(
                EngineConfig::default(),
                Arc::new(|_| {}),
                Box::new(ManualSink),
                caps,
                fft,
                Arc::clone(&core),
            );
            engine.set_replay_gain(replay_gain).unwrap();
            engine
                .load(LoadParams {
                    queue_id: "integer-precision".into(),
                    generation_id: 1,
                    source: SourceSpec::PcmStream {
                        sample_rate_hz: 44_100,
                        channels: 2,
                        bit_depth: BitDepth::Int(32),
                    },
                    start_paused: true,
                    position_ms: 0,
                    replay_gain_db: Some(20.0 * 0.5f64.log10()),
                })
                .unwrap();
            let values = [
                1_600_000_001i32,
                1_600_000_003,
                -1_600_000_001,
                -1_600_000_003,
            ];
            let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
            engine
                .feed("integer-precision", &bytes, true, false)
                .unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while !core
                .lock()
                .unwrap()
                .active
                .as_ref()
                .unwrap()
                .ready
                .load(Ordering::Acquire)
            {
                assert!(
                    std::time::Instant::now() < deadline,
                    "producer did not become ready"
                );
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let mut out = [0i32; 4];
            {
                let mut c = core.lock().unwrap();
                c.paused = false;
                c.pull_s32(&mut out);
            }
            assert!(!engine.state.lock().unwrap().fidelity_bypass);
            engine.shutdown();
            if replay_gain {
                assert_eq!(out, [800_000_000, 800_000_000, -800_000_000, -800_000_000]);
            } else {
                assert_eq!(out, values);
            }
        }
    }

    #[test]
    fn integer_source_with_active_eq_still_processes_the_signal() {
        struct ManualSink;
        impl Sink for ManualSink {
            fn stop(&mut self) {}
        }
        let caps = Arc::new(crate::sink::NullCaps {
            rate: 44_100,
            channels: 2,
            fast: false,
        });
        let neg = Negotiated {
            rate: 44_100,
            channels: 2,
            kind: PcmKind::S32,
            device_name: caps.name(),
            positions: crate::sink::resolve_positions(None, 2),
        };
        let (core, _, fft) = Engine::make_core(neg, None);
        let engine = Engine::new(
            EngineConfig::default(),
            Arc::new(|_| {}),
            Box::new(ManualSink),
            caps,
            fft,
            Arc::clone(&core),
        );
        engine.set_eq(&[(1_000.0, 12.0)]).unwrap();
        engine
            .load(LoadParams {
                queue_id: "eq".into(),
                generation_id: 1,
                source: SourceSpec::PcmStream {
                    sample_rate_hz: 44_100,
                    channels: 2,
                    bit_depth: BitDepth::Int(32),
                },
                start_paused: true,
                position_ms: 0,
                replay_gain_db: None,
            })
            .unwrap();
        let values: Vec<i32> = (0..4_410)
            .flat_map(|i| {
                let sample = (214_748_364.0
                    * (2.0 * std::f64::consts::PI * 1_000.0 * i as f64 / 44_100.0).sin())
                .round() as i32;
                [sample, 0]
            })
            .collect();
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        engine.feed("eq", &bytes, true, false).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            let c = core.lock().unwrap();
            let track = c.active.as_ref().unwrap();
            let available = match &track.pipe {
                PipeReader::F32(c) => c.available(),
                PipeReader::S32(c) => c.available(),
            };
            if available >= values.len() {
                break;
            }
            drop(c);
            assert!(
                std::time::Instant::now() < deadline,
                "EQ producer did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let mut out = vec![0i32; values.len()];
        {
            let mut c = core.lock().unwrap();
            c.paused = false;
            c.pull_s32(&mut out);
        }
        engine.shutdown();
        let energy = |data: &[i32]| {
            data[2_000..]
                .iter()
                .step_by(2)
                .map(|&v| (v as f64).powi(2))
                .sum::<f64>()
        };
        let gain_db = 10.0 * (energy(&out) / energy(&values)).log10();
        assert!(
            (gain_db - 12.0).abs() < 0.05,
            "active EQ was bypassed or changed: {gain_db} dB"
        );
        assert!(out.iter().skip(1).step_by(2).all(|&v| v == 0));
    }

    #[test]
    fn default_integer_file_decode_preserves_source_values() {
        struct ManualSink;
        impl Sink for ManualSink {
            fn stop(&mut self) {}
        }
        for bits in [24u16, 32] {
            let values: Vec<i32> = if bits == 24 {
                [1, -3, 8_388_607, -8_388_608, 7_654_321, -7_654_321]
                    .into_iter()
                    .map(|v| v << 8)
                    .collect()
            } else {
                vec![1_600_000_001, -1_600_000_003, i32::MAX, i32::MIN, 37, -39]
            };
            let payload: Vec<u8> = values
                .iter()
                .flat_map(|v| {
                    let bytes = v.to_le_bytes();
                    if bits == 24 {
                        bytes[1..].to_vec()
                    } else {
                        bytes.to_vec()
                    }
                })
                .collect();
            let align = 2 * (bits / 8);
            let mut wav = b"RIFF".to_vec();
            wav.extend_from_slice(&(36 + payload.len() as u32).to_le_bytes());
            wav.extend_from_slice(b"WAVEfmt ");
            wav.extend_from_slice(&16u32.to_le_bytes());
            wav.extend_from_slice(&1u16.to_le_bytes());
            wav.extend_from_slice(&2u16.to_le_bytes());
            wav.extend_from_slice(&44_100u32.to_le_bytes());
            wav.extend_from_slice(&(44_100u32 * align as u32).to_le_bytes());
            wav.extend_from_slice(&align.to_le_bytes());
            wav.extend_from_slice(&bits.to_le_bytes());
            wav.extend_from_slice(b"data");
            wav.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            wav.extend_from_slice(&payload);
            let path = std::env::temp_dir().join(format!(
                "cadence-integer-source-{}-{bits}.wav",
                std::process::id()
            ));
            std::fs::write(&path, wav).unwrap();
            let caps = Arc::new(crate::sink::NullCaps {
                rate: 44_100,
                channels: 2,
                fast: false,
            });
            let neg = Negotiated {
                rate: 44_100,
                channels: 2,
                kind: PcmKind::S32,
                device_name: caps.name(),
                positions: crate::sink::resolve_positions(None, 2),
            };
            let (core, _, fft) = Engine::make_core(neg, None);
            let engine = Engine::new(
                EngineConfig::default(),
                Arc::new(|_| {}),
                Box::new(ManualSink),
                caps,
                fft,
                Arc::clone(&core),
            );
            engine
                .load(LoadParams {
                    queue_id: "integer-file".into(),
                    generation_id: 1,
                    source: SourceSpec::File { path: path.clone() },
                    start_paused: true,
                    position_ms: 0,
                    replay_gain_db: None,
                })
                .unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
            while !core
                .lock()
                .unwrap()
                .active
                .as_ref()
                .unwrap()
                .ready
                .load(Ordering::Acquire)
            {
                assert!(
                    std::time::Instant::now() < deadline,
                    "file decoder did not become ready"
                );
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let mut out = vec![0i32; values.len()];
            {
                let mut c = core.lock().unwrap();
                c.paused = false;
                c.pull_s32(&mut out);
            }
            engine.shutdown();
            std::fs::remove_file(path).unwrap();
            assert_eq!(out, values, "{bits}-bit file changed at unity");
        }
    }

    #[test]
    fn s32_sink_crosses_integer_and_processed_boundaries_without_gaps() {
        for integer_first in [true, false] {
            let neg = Negotiated {
                rate: 44_100,
                channels: 2,
                kind: PcmKind::S32,
                device_name: "test".into(),
                positions: None,
            };
            let (core, _, fft) = Engine::make_core(neg.clone(), None);
            let (ip, ic) = ringbuf::channel::<i32>(64);
            let integers = [
                1_600_000_001,
                -1_600_000_003,
                37,
                -39,
                800_000_001,
                -800_000_003,
            ];
            assert!(ip.write_all(&integers));
            ip.finish();
            let (fp, fc) = ringbuf::channel::<f32>(64);
            let processed = [1.25f32, -1.25, 0.25, -0.25, 0.5, -0.5];
            assert!(fp.write_all(&processed));
            fp.finish();
            let make_reader = |instance, pipe| TrackReader {
                instance,
                queue_id: instance.to_string(),
                duration_ms: 1,
                seek_offset_ms: 0,
                pipe,
                bypass: false,
                neg: neg.clone(),
                ready: Arc::new(AtomicBool::new(true)),
                decode_error: Arc::new(OnceLock::new()),
            };
            let int_reader = make_reader(1, PipeReader::S32(ic));
            let float_reader = make_reader(2, PipeReader::F32(fc));
            let mut c = core.lock().unwrap();
            (c.active, c.next) = if integer_first {
                (Some(int_reader), Some(float_reader))
            } else {
                (Some(float_reader), Some(int_reader))
            };
            c.paused = false;
            c.volume = 0.5;
            let mut out = [0i32; 16];
            c.pull_s32(&mut out[..8]);
            c.pull_s32(&mut out[8..]);
            let int_expected: Vec<i32> = integers
                .iter()
                .map(|&v| (v as f64 * 0.5).round() as i32)
                .collect();
            let float_expected: Vec<i32> = processed
                .iter()
                .map(|&v| (v as f64 * 1_073_741_824.0).round() as i32)
                .collect();
            let expected: Vec<i32> = if integer_first {
                int_expected
                    .iter()
                    .chain(&float_expected)
                    .copied()
                    .collect()
            } else {
                float_expected
                    .iter()
                    .chain(&int_expected)
                    .copied()
                    .collect()
            };
            assert_eq!(&out[..12], expected);
            assert_eq!(&out[12..], &[0; 4]);
            let int_tap: Vec<f32> = integers
                .iter()
                .map(|&v| v as f32 / 2_147_483_648.0)
                .collect();
            let expected_tap: Vec<f32> = if integer_first {
                int_tap.iter().chain(&processed).copied().collect()
            } else {
                processed.iter().chain(&int_tap).copied().collect()
            };
            let mut tap = [0f32; 16];
            assert_eq!(fft.read(&mut tap), tap.len());
            assert_eq!(&tap[..12], expected_tap);
            assert_eq!(&tap[12..], &[0.0; 4]);
            assert!(matches!(c.events.front(), Some(CoreEvent::Boundary { .. })));
            assert!(matches!(c.events.back(), Some(CoreEvent::Ended(_))));
        }
    }

    fn make_feed() -> Arc<Feed> {
        Arc::new(Feed {
            buf: Mutex::new(VecDeque::new()),
            cv: Condvar::new(),
            closed: AtomicBool::new(false),
        })
    }

    /// A push into a full feed must block (real backpressure) and then error
    /// after the deadline instead of growing memory without bound.
    /// The device sinks' feeder, which the null sink never starts.
    #[test]
    fn the_device_feeder_parks_while_paused_and_wakes_to_render() {
        let neg = Negotiated {
            rate: 48_000,
            channels: 2,
            kind: PcmKind::F32,
            device_name: "test".into(),
            positions: None,
        };
        let (core, _tap, _fft) = Engine::make_core(neg, None);
        let wait_until = |what: &str, done: &dyn Fn() -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
            while !done() {
                assert!(std::time::Instant::now() < deadline, "{what}");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        let (staged, mut feeder) =
            crate::sink::spawn_feed(&core, OutputCore::pull_f32, 8192, 2).unwrap();
        wait_until("never parked while paused", &|| {
            !core.lock().unwrap().parked.is_empty()
        });
        assert_eq!(staged.available(), 0, "staged silence while paused");
        // A rebuild must not let a paused feeder stage silence either.
        {
            let mut c = core.lock().unwrap();
            c.rebuilding = true;
            c.wake_render();
        }
        wait_until("never parked again during a rebuild", &|| {
            !core.lock().unwrap().parked.is_empty()
        });
        assert_eq!(staged.available(), 0, "staged silence during a rebuild");

        let (producer, consumer) = ringbuf::channel::<f32>(1024);
        assert!(producer.write_all(&[0.5; 64]));
        {
            let mut c = core.lock().unwrap();
            c.rebuilding = false;
            c.paused = false;
            let neg = c.negotiated.clone();
            c.set_active(TrackReader {
                instance: 1,
                queue_id: "q".into(),
                duration_ms: 1_000,
                seek_offset_ms: 0,
                pipe: PipeReader::F32(consumer),
                bypass: false,
                neg,
                ready: Arc::new(AtomicBool::new(true)),
                decode_error: Arc::new(std::sync::OnceLock::new()),
            });
            c.wake_render();
        }
        wait_until("never woke to render", &|| staged.available() > 0);
        let mut first = [0f32; 64];
        assert_eq!(staged.read(&mut first), 64);
        assert_eq!(first, [0.5; 64]);
        // Stopping must reach a parked feeder too.
        core.lock().unwrap().paused = true;
        wait_until("never parked after the second pause", &|| {
            !core.lock().unwrap().parked.is_empty()
        });
        feeder.stop();
    }

    #[test]
    fn a_patient_push_outlasts_the_timeout_and_ends_on_close() {
        let feed = make_feed();
        feed.push(&vec![0u8; Feed::CAP]).unwrap();
        let waiting = Arc::clone(&feed);
        let writer = std::thread::spawn(move || waiting.push_within(&[1u8; 16], true));
        std::thread::sleep(Feed::PUSH_TIMEOUT * 2);
        assert!(!writer.is_finished(), "gave up while the stream was full");
        feed.close();
        let error = writer.join().unwrap().unwrap_err();
        assert!(format!("{error:#}").contains("closed"), "{error:#}");
    }

    #[test]
    fn feed_push_blocks_then_errors_when_full() {
        let feed = make_feed();
        feed.push(&vec![0u8; Feed::CAP]).unwrap(); // fills to CAP exactly
        let t0 = std::time::Instant::now();
        let err = feed.push(&[1u8; 16]).unwrap_err();
        assert!(format!("{err:#}").contains("feed full"), "{err:#}");
        let el = t0.elapsed();
        assert!(
            el >= std::time::Duration::from_millis(400),
            "push returned too early ({el:?}): no backpressure"
        );
        assert!(el < std::time::Duration::from_secs(5));
    }

    /// A blocked push must be interruptible by abort (and close).
    #[test]
    fn feed_push_unblocks_on_abort() {
        let feed = make_feed();
        feed.push(&vec![0u8; Feed::CAP]).unwrap();
        let f2 = Arc::clone(&feed);
        let t0 = std::time::Instant::now();
        let t = std::thread::spawn(move || f2.push(&[1u8; 16]));
        std::thread::sleep(std::time::Duration::from_millis(100));
        feed.abort();
        let err = t.join().unwrap().unwrap_err();
        assert!(format!("{err:#}").contains("closed"), "{err:#}");
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(450),
            "abort did not interrupt the push wait"
        );
    }

    /// advance_track must not free the ended reader's ring on the callback
    /// path — it parks it in `retired` for the monitor to reclaim.
    #[test]
    fn advance_track_parks_ended_reader_for_monitor() {
        let neg = Negotiated {
            rate: 48_000,
            channels: 2,
            kind: PcmKind::F32,
            device_name: "test".into(),
            positions: None,
        };
        let (core, _tap, _cons) = Engine::make_core(neg, None);
        let mut c = core.lock().unwrap();
        let (prod, cons) = ringbuf::channel::<f32>(64);
        prod.finish();
        c.active = Some(TrackReader {
            instance: 1,
            queue_id: "qa".into(),
            duration_ms: 1_000,
            seek_offset_ms: 0,
            pipe: PipeReader::F32(cons),
            bypass: false,
            neg: Negotiated {
                rate: 48_000,
                channels: 2,
                kind: PcmKind::F32,
                device_name: "test".into(),
                positions: None,
            },
            ready: Arc::new(AtomicBool::new(true)),
            decode_error: Arc::new(OnceLock::new()),
        });
        assert!(!c.advance_track()); // nothing behind it -> Ended
        assert_eq!(c.retired.len(), 1, "ended reader must be parked");
        assert_eq!(c.retired[0].queue_id, "", "queue_id moved into the event");
        assert!(
            matches!(c.events.back(), Some(CoreEvent::Ended(_))),
            "expected a pending Ended event"
        );
        // Monitor-side drain frees the ring off the callback thread.
        let retired: Vec<TrackReader> = c.retired.drain(..).collect();
        drop(retired);
        assert!(c.retired.is_empty());
    }

    /// pull_s16 must round-trip s16-representable values exactly — the
    /// f32→i16 conversion uses the 2^15 scale, not i16::MAX (issue #1).
    #[test]
    fn pull_s16_round_trips_exact() {
        let neg = Negotiated {
            rate: 48_000,
            channels: 2,
            kind: PcmKind::S16,
            device_name: "test".into(),
            positions: None,
        };
        let (core, _tap, _cons) = Engine::make_core(neg, None);
        let vals = [
            -1.0f32,
            -0.5,
            -1.0 / 32768.0,
            0.0,
            0.25,
            1.0 - 1.0 / 32768.0,
            1.0,
        ];
        let (prod, cons) = ringbuf::channel::<f32>(64);
        assert!(prod.write_all(&vals));
        prod.finish();
        {
            let mut c = core.lock().unwrap();
            c.active = Some(TrackReader {
                instance: 1,
                queue_id: "q".into(),
                duration_ms: 1_000,
                seek_offset_ms: 0,
                pipe: PipeReader::F32(cons),
                bypass: false,
                neg: Negotiated {
                    rate: 48_000,
                    channels: 2,
                    kind: PcmKind::F32,
                    device_name: "test".into(),
                    positions: None,
                },
                ready: Arc::new(AtomicBool::new(true)),
                decode_error: Arc::new(OnceLock::new()),
            });
            c.paused = false;
            let mut out = [0i16; 7];
            c.pull_s16(&mut out);
            assert_eq!(out, [-32768, -16384, -1, 0, 8192, 32767, 32767]);
        }
    }

    /// pull_s32 passes an s32 pipe through untouched and scales an f32 pipe
    /// at 2^31 — both bit-exact for representable values.
    #[test]
    fn pull_s32_paths_are_exact() {
        let neg = Negotiated {
            rate: 48_000,
            channels: 2,
            kind: PcmKind::S32,
            device_name: "test".into(),
            positions: None,
        };
        let (core, _tap, _cons) = Engine::make_core(neg, None);
        // s32 pipe: bit-exact passthrough (bypass path)
        let vals = [i32::MIN, -1_000_000_000, 0, 1_000_000_000, i32::MAX];
        let (prod, cons) = ringbuf::channel::<i32>(64);
        assert!(prod.write_all(&vals));
        prod.finish();
        {
            let mut c = core.lock().unwrap();
            c.active = Some(TrackReader {
                instance: 1,
                queue_id: "q".into(),
                duration_ms: 1_000,
                seek_offset_ms: 0,
                pipe: PipeReader::S32(cons),
                bypass: false,
                neg: Negotiated {
                    rate: 48_000,
                    channels: 2,
                    kind: PcmKind::S32,
                    device_name: "test".into(),
                    positions: None,
                },
                ready: Arc::new(AtomicBool::new(true)),
                decode_error: Arc::new(OnceLock::new()),
            });
            c.paused = false;
            let mut out = [0i32; 5];
            c.pull_s32(&mut out);
            assert_eq!(out, vals);
        }
        // f32 pipe -> s32 sink: 2^31 scale, representable values exact
        let fvals = [-1.0f32, -0.5, 0.0, 0.25, 1.0];
        let (prodf, consf) = ringbuf::channel::<f32>(64);
        assert!(prodf.write_all(&fvals));
        prodf.finish();
        {
            let mut c = core.lock().unwrap();
            c.active = Some(TrackReader {
                instance: 1,
                queue_id: "q2".into(),
                duration_ms: 1_000,
                seek_offset_ms: 0,
                pipe: PipeReader::F32(consf),
                bypass: false,
                neg: Negotiated {
                    rate: 48_000,
                    channels: 2,
                    kind: PcmKind::F32,
                    device_name: "test".into(),
                    positions: None,
                },
                ready: Arc::new(AtomicBool::new(true)),
                decode_error: Arc::new(OnceLock::new()),
            });
            let mut out = [0i32; 5];
            c.pull_s32(&mut out);
            assert_eq!(out, [i32::MIN, -1073741824, 0, 536870912, i32::MAX]);
        }
    }

    #[test]
    fn pull_s32_attenuates_processed_peaks_before_clipping() {
        let neg = Negotiated {
            rate: 48_000,
            channels: 2,
            kind: PcmKind::S32,
            device_name: "test".into(),
            positions: None,
        };
        let (core, _tap, fft) = Engine::make_core(neg.clone(), None);
        let values = [1.25f32, -1.25, 0.25, -0.25];
        let (prod, cons) = ringbuf::channel::<f32>(64);
        assert!(prod.write_all(&values));
        prod.finish();
        let mut c = core.lock().unwrap();
        c.active = Some(TrackReader {
            instance: 1,
            queue_id: "processed-headroom".into(),
            duration_ms: 1_000,
            seek_offset_ms: 0,
            pipe: PipeReader::F32(cons),
            bypass: false,
            neg,
            ready: Arc::new(AtomicBool::new(true)),
            decode_error: Arc::new(OnceLock::new()),
        });
        c.paused = false;
        c.volume = 0.5;
        let mut out = [0i32; 4];
        c.pull_s32(&mut out);
        assert_eq!(
            out,
            [1_342_177_280, -1_342_177_280, 268_435_456, -268_435_456]
        );
        let mut pre_volume = [0f32; 4];
        assert_eq!(fft.read(&mut pre_volume), values.len());
        assert_eq!(pre_volume, values);
    }

    /// Once the reader drains, a waiting push completes.
    #[test]
    fn feed_push_succeeds_after_drain() {
        let feed = make_feed();
        feed.push(&vec![7u8; Feed::CAP]).unwrap();
        let f2 = Arc::clone(&feed);
        let t = std::thread::spawn(move || f2.push(&vec![9u8; Feed::CAP / 4]));
        std::thread::sleep(std::time::Duration::from_millis(100));
        let mut out = vec![0u8; Feed::CAP];
        let n = feed.read(&mut out);
        assert_eq!(n, Feed::CAP, "expected a full drain");
        t.join().unwrap().unwrap();
        assert_eq!(feed.read(&mut out), Feed::CAP / 4);
        assert!(out[..8].iter().all(|b| *b == 9));
    }
}
