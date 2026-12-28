use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::Duration;

use async_trait::async_trait;
use cadence_engine::{AudioEngine, EngineEvent, PcmStream, StreamSpec};
use cadence_protocol::{
    AdapterEvent, AdapterFeatures, AdapterSink, BitDepth, CadenceError, CatalogPage, CatalogRequest, EqBand, PlaybackEngine, PlaybackLease,
    PlaybackStatus, QueueItem, Result, RouteAdapter, RouteCapabilities, RouteId, TrackRef, TrackSource, Tri, VisualsKind,
};
use parking_lot::Mutex;
use serde_json::json;
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use crate::bridge::{Bridge, Event, Message, Sound};
use crate::timeline::{Stretch, Timeline};

const FRAME_BYTES: usize = 8;
/// Sound gathered before the engine starts. Its output then never waits for the next capture, the spectrum is known
/// before it is heard, and so is news of a place where Music stood still. The output's own delay comes on top.
const CUSHION_MS: f64 = 100.0;
/// With more than this left from before a pause, the engine goes on at once and Music joins in time.
const RESUMES_AT_ONCE_MS: f64 = 110.0;
/// With only this much left the engine rests until there is a cushion again: one gap, and no crackle.
const DRY_MS: f64 = 40.0;
/// Captures of some 10 ms on their way to the engine.
const QUEUED_CAPTURES: usize = 2_048;
/// How long a resumed engine waits for Music to go on before it plays what it still holds.
const RESUME_PATIENCE: Duration = Duration::from_millis(1_500);
/// Longer than the helper waits for Music.
const START_PATIENCE: Duration = Duration::from_secs(15);
const SEEK_PATIENCE: Duration = Duration::from_secs(6);

/// The song this route plays through the Music app.
struct Active {
    generation: i64,
    queue_id: Arc<str>,
    song: String,
    /// The captured stream, one for each start and seek.
    session: u32,
    timeline: Timeline,
    stream: Option<Arc<PcmStream>>,
    /// The captured frame and the rate the engine's stream began with, and the frames it was given since.
    first_frame: f64,
    rate: f64,
    written: u64,
    paused: bool,
    /// The engine rests until it has a cushion.
    filling: bool,
    /// The listener was told that the song stands still.
    still: bool,
    /// Told when this session is heard; dropped when another takes its place.
    landed: Option<oneshot::Sender<()>>,
    /// The captured stream is complete.
    complete: bool,
    successor: Option<Successor>,
    exact_bits: Option<u32>,
}

impl Active {
    fn is_playing(&self) -> bool {
        self.stream.is_some() && !self.paused && !self.filling
    }

    fn frame_at(&self, stream_ms: f64) -> f64 {
        self.first_frame + stream_ms * self.rate / 1000.0
    }

    /// Sound the engine has and nobody has heard yet.
    fn ahead_ms(&self, stream_ms: f64) -> f64 {
        if self.rate > 0.0 { self.written as f64 * 1000.0 / self.rate - stream_ms } else { 0.0 }
    }

    /// Begin a stream of captures anew, at `position_ms` of the song.
    fn restart(&mut self, session: u32, position_ms: f64) -> oneshot::Receiver<()> {
        let (landed, lands) = oneshot::channel();
        self.session = session;
        self.timeline = Timeline::starting_at(position_ms);
        (self.first_frame, self.rate, self.written) = (0.0, 0.0, 0);
        (self.filling, self.still, self.complete) = (true, true, false);
        self.landed = Some(landed);
        lands
    }

    fn state(&self, status: PlaybackStatus) -> AdapterEvent {
        AdapterEvent::State { status, generation_id: self.generation, terminal: None }
    }

    fn place(&self, position_ms: f64, at_ms: f64) -> AdapterEvent {
        AdapterEvent::Position { position_ms, at_ms, generation_id: self.generation }
    }

    /// The next song takes this one's place.
    fn promote(&mut self, next: Successor) -> Vec<AdapterEvent> {
        let ended = std::mem::replace(&mut self.queue_id, next.queue_id.clone());
        (self.song, self.exact_bits) = (next.song, None);
        vec![
            AdapterEvent::Ended { generation_id: self.generation, queue_id: Some(ended), gapless: Some(true), continues: Some(true) },
            AdapterEvent::Started {
                generation_id: self.generation,
                duration_ms: Some(next.duration_ms).filter(|ms| *ms > 0.0),
                queue_id: Some(next.queue_id),
                promoted: Some(true),
            },
        ]
    }

    /// What the listener has to know now that the stream's `stream_ms` is heard.
    fn hear(&mut self, stream_ms: f64, at_ms: f64) -> Vec<AdapterEvent> {
        let mut events = Vec::new();
        let (position_ms, began) = self.timeline.heard(self.frame_at(stream_ms), self.rate);
        if began && let Some(next) = self.successor.take() {
            events = self.promote(next);
        }
        let still = self.timeline.is_still();
        if std::mem::replace(&mut self.still, still) != still {
            events.push(self.state(if still { PlaybackStatus::Buffering } else { PlaybackStatus::Playing }));
        }
        events.push(self.place(position_ms, at_ms));
        events
    }
}

#[derive(Clone)]
struct Successor {
    queue_id: Arc<str>,
    song: String,
    /// As Music reports it once it has begun, and as the catalog says until then.
    duration_ms: f64,
}

enum Feed {
    /// Have an output ready for this session, before its first sound.
    Open(u32),
    Sound(Sound),
    Place(u32, Stretch),
    End(u32),
}

struct Shared {
    program: PathBuf,
    engine: Arc<AudioEngine>,
    runtime: Handle,
    enabled: AtomicBool,
    bridge: Mutex<Option<Arc<Bridge>>>,
    active: Mutex<Option<Active>>,
    next_session: Mutex<u32>,
    sink: Mutex<Option<AdapterSink>>,
    feed: SyncSender<Feed>,
    /// The rate of the latest captures.
    rate: AtomicU32,
    engine_turn: Mutex<()>,
}

/// The Apple Music route with playback through Apple's Music app.
pub struct LosslessApple {
    inner: Arc<dyn RouteAdapter>,
    shared: Arc<Shared>,
}

impl LosslessApple {
    /// `program` is the helper from [`crate::discover`].
    pub fn new(inner: Arc<dyn RouteAdapter>, engine: Arc<AudioEngine>, runtime: Handle, program: PathBuf, enabled: bool) -> Arc<Self> {
        let (feed, sounds) = sync_channel(QUEUED_CAPTURES);
        let shared = Arc::new(Shared {
            program,
            engine,
            runtime,
            enabled: AtomicBool::new(enabled),
            bridge: Mutex::new(None),
            active: Mutex::new(None),
            next_session: Mutex::new(0),
            sink: Mutex::new(None),
            feed,
            rate: AtomicU32::new(0),
            engine_turn: Mutex::new(()),
        });
        let weak = Arc::downgrade(&shared);
        shared.engine.subscribe(Arc::new(move |event| {
            if let Some(shared) = weak.upgrade() {
                shared.on_engine(event);
            }
        }));
        let weak = Arc::downgrade(&shared);
        let _ = std::thread::Builder::new().name("music-app-feed".into()).spawn(move || run_feed(&sounds, &weak));
        Arc::new(Self { inner, shared })
    }

    pub fn enabled(&self) -> bool {
        self.shared.enabled.load(Ordering::Relaxed)
    }

    /// Takes effect with the next song.
    pub fn set_enabled(&self, enabled: bool) {
        if self.shared.enabled.swap(enabled, Ordering::Relaxed) != enabled {
            self.shared.emit(AdapterEvent::CapabilitiesChanged);
        }
    }

    /// The catalog song Music would play for `item`; stations and uploads stay with the sidecar.
    fn song_for(&self, item: &QueueItem) -> Option<String> {
        if self.enabled() { catalog_song(&item.track) } else { None }
    }

    fn owns(&self, lease: &PlaybackLease) -> bool {
        self.shared.active.lock().as_ref().is_some_and(|active| active.generation == lease.generation_id)
    }
}

fn catalog_song(track: &TrackRef) -> Option<String> {
    let TrackSource::Provider { provider_item_id, catalog_id, uri } = &track.source else { return None };
    if uri.as_deref().is_some_and(|uri| uri.starts_with("am:station:")) {
        return None;
    }
    let id = catalog_id.as_ref().unwrap_or(provider_item_id);
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then(|| id.clone())
}

impl Shared {
    fn emit(&self, event: AdapterEvent) {
        let sink = self.sink.lock().clone();
        if let Some(sink) = sink {
            sink(event);
        }
    }

    fn new_session(&self) -> u32 {
        let mut next = self.next_session.lock();
        *next = next.wrapping_add(1);
        *next
    }

    fn running(&self) -> Option<Arc<Bridge>> {
        self.bridge.lock().clone().filter(|bridge| bridge.is_running())
    }

    fn bridge(self: &Arc<Self>) -> Result<Arc<Bridge>> {
        let mut held = self.bridge.lock();
        if let Some(bridge) = held.as_ref().filter(|bridge| bridge.is_running()) {
            return Ok(bridge.clone());
        }
        let weak = Arc::downgrade(self);
        let bridge = Bridge::start(&self.program, move |message| {
            let Some(shared) = weak.upgrade() else { return };
            match message {
                Message::Sound(sound) => {
                    let _ = shared.feed.send(Feed::Sound(sound));
                }
                Message::Event(event) => shared.on_bridge(event),
                Message::Gone => shared.fail("The Music helper stopped unexpectedly."),
            }
        })?;
        *held = Some(bridge.clone());
        Ok(bridge)
    }

    /// Playback broke with no call waiting for it.
    fn fail(&self, message: &str) {
        let Some(active) = self.active.lock().take() else { return };
        if let Some(stream) = &active.stream {
            stream.abort();
        }
        self.emit(AdapterEvent::Error { message: message.into(), retriable: true, code: None });
        self.emit(AdapterEvent::State { status: PlaybackStatus::Error, generation_id: active.generation, terminal: Some(true) });
    }

    fn on_bridge(self: &Arc<Self>, event: Event) {
        match event {
            Event::Place { session, frame, rate, position_ms, still } => {
                let _ = self.feed.send(Feed::Place(session, Stretch { frame, rate: f64::from(rate), position_ms, still, begins: false }));
            }
            Event::Clock { session, rate, exact_bits, gain_db } => {
                let mut held = self.active.lock();
                let Some(active) = held.as_mut().filter(|active| active.session == session) else { return };
                if let Some(bits) = exact_bits
                    && active.exact_bits != Some(bits)
                {
                    active.exact_bits = Some(bits);
                    log::info!("[music-app] {}: {rate} Hz, {}, {:+.2} dB by Music", active.song, describe(bits), gain_db.unwrap_or(0.0));
                }
            }
            Event::Next { session, frame, rate, duration_ms, position_ms } => {
                {
                    let mut held = self.active.lock();
                    let Some(active) = held.as_mut().filter(|active| active.session == session) else { return };
                    let Some(successor) = active.successor.as_mut() else { return };
                    if duration_ms > 0.0 {
                        successor.duration_ms = duration_ms;
                    }
                }
                let _ =
                    self.feed.send(Feed::Place(session, Stretch { frame, rate: f64::from(rate), position_ms, still: false, begins: true }));
            }
            Event::Wrong { session } => self.ask_anew(session),
            Event::Ended { session } => {
                let _ = self.feed.send(Feed::End(session));
            }
            Event::Paused { session } => {
                let generation = {
                    let mut held = self.active.lock();
                    let Some(active) = held.as_mut().filter(|active| active.session == session) else { return };
                    active.paused = true;
                    active.landed = None;
                    active.generation
                };
                let shared = self.clone();
                self.runtime.spawn(async move { shared.settled().await });
                self.tell_paused(generation);
            }
            Event::Output { rate, wireless } => {
                self.rate.store(rate, Ordering::Relaxed);
                let session = self.active.lock().as_ref().map(|active| active.session);
                if let Some(session) = session {
                    let _ = self.feed.send(Feed::Open(session));
                }
                log::info!("[music-app] capturing at {rate} Hz{}", if wireless { ", wireless" } else { "" })
            }
            Event::Failed { message } => self.fail(&message),
            Event::Other => {}
        }
    }

    /// The engine's clock says what is heard; the timeline says which song that is.
    fn on_engine(&self, event: EngineEvent) {
        match event {
            EngineEvent::Position { generation_id, position_ms, at_ms, .. } => {
                let events = {
                    let mut held = self.active.lock();
                    let Some(active) = held.as_mut().filter(|a| a.is_playing() && u64::try_from(a.generation) == Ok(generation_id)) else {
                        return;
                    };
                    active.hear(position_ms as f64, at_ms as f64)
                };
                events.into_iter().for_each(|event| self.emit(event));
            }
            EngineEvent::TrackEnded { generation_id, .. } => {
                let ended = {
                    let mut held = self.active.lock();
                    if !held.as_ref().is_some_and(|a| a.complete && u64::try_from(a.generation) == Ok(generation_id)) {
                        return;
                    }
                    held.take()
                };
                if let Some(active) = ended {
                    self.emit_ended(active);
                }
            }
            EngineEvent::Error { generation_id, message, terminal: true, .. } => {
                if self.active.lock().as_ref().is_some_and(|a| a.stream.is_some() && u64::try_from(a.generation) == Ok(generation_id)) {
                    self.fail(&message);
                }
            }
            _ => {}
        }
    }

    /// Ask for the song that should play now by itself, from its beginning.
    fn ask_anew(self: &Arc<Self>, session: u32) {
        let next = self.new_session();
        let anew = self.on_active(session, |active| {
            let mut events = Vec::new();
            // Its beginning may not have been heard yet.
            if let Some(next) = active.successor.take() {
                events = active.promote(next);
            }
            let stream = active.stream.take();
            // Nobody waits for it to be heard.
            drop(active.restart(next, 0.0));
            events.push(active.state(PlaybackStatus::Buffering));
            events.push(active.place(0.0, cadence_protocol::now_ms()));
            (active.song.clone(), stream, events)
        });
        let Some((song, stream, events)) = anew else { return };
        if let Some(stream) = stream {
            stream.abort();
        }
        events.into_iter().for_each(|event| self.emit(event));
        let _ = self.feed.send(Feed::Open(next));
        let shared = self.clone();
        self.runtime.spawn(async move {
            let Ok(bridge) = shared.bridge() else { return };
            let asked = bridge.call("play", json!({ "song": song, "positionMs": 0.0, "session": next })).await;
            if let Err(error) = asked
                && shared.on_active(next, |_| ()).is_some()
            {
                shared.fail(&error.message);
            }
        });
    }

    fn on_active<T>(&self, session: u32, f: impl FnOnce(&mut Active) -> T) -> Option<T> {
        self.active.lock().as_mut().filter(|active| active.session == session).map(f)
    }

    /// The pause the listener sees, at the place that was heard last.
    fn tell_paused(&self, generation: i64) {
        let heard = self.engine.heard_ms();
        let events = {
            let mut held = self.active.lock();
            let Some(active) = held.as_mut().filter(|active| active.generation == generation) else { return };
            let mut events = Vec::new();
            if active.stream.is_some() && active.rate > 0.0 {
                events = active.hear(heard, cadence_protocol::now_ms());
                events.retain(|event| !matches!(event, AdapterEvent::State { .. }));
            }
            events.insert(0, active.state(PlaybackStatus::Paused));
            events
        };
        events.into_iter().for_each(|event| self.emit(event));
    }

    /// Have the engine play or rest, as the song's state says now. One at a time and with the state read last, so
    /// that a pause and a start that cross each other never leave it the wrong way round. Blocks.
    fn settle(&self) {
        let _turn = self.engine_turn.lock();
        let wanted =
            self.active.lock().as_ref().filter(|active| active.stream.is_some()).map(|active| (active.generation, active.is_playing()));
        let _ = match wanted {
            Some((generation, true)) => self.runtime.block_on(self.engine.play(generation)),
            Some((generation, false)) => self.runtime.block_on(self.engine.pause(generation)),
            None => Ok(()),
        };
    }

    async fn settled(self: &Arc<Self>) {
        let shared = self.clone();
        let _ = tokio::task::spawn_blocking(move || shared.settle()).await;
    }

    /// The engine plays from now on, and the song goes on for the listener. Blocks.
    fn begin(&self, session: u32) {
        let begins = self.on_active(session, |active| {
            let begins = !active.paused && active.stream.is_some();
            active.filling &= !begins;
            begins
        });
        if begins != Some(true) {
            return;
        }
        self.settle();
        let heard = self.engine.heard_ms();
        let told = self.on_active(session, |active| {
            // A pause came in between, or the sound ran out again.
            if !active.is_playing() {
                return None;
            }
            active.still = true;
            Some((active.hear(heard, cadence_protocol::now_ms()), active.landed.take()))
        });
        if let Some(Some((events, landed))) = told {
            events.into_iter().for_each(|event| self.emit(event));
            if let Some(landed) = landed {
                let _ = landed.send(());
            }
        }
    }

    /// Tell what changes at just this moment, and how long until something does again. The engine speaks up ten
    /// times a second only, which is too coarse for a place where the song stands still.
    fn look(&self) -> Option<Duration> {
        let (heard, delay) = (self.engine.heard_ms(), self.engine.output_delay_ms());
        let (events, dry, wait) = {
            let mut held = self.active.lock();
            let active = held.as_mut().filter(|active| active.is_playing())?;
            let frame = active.frame_at(heard);
            let next_ms = active.timeline.next_in_ms(frame, active.rate);
            let left_ms = active.ahead_ms(heard) - DRY_MS - delay;
            let dry = left_ms <= 0.0 && !active.complete;
            let events =
                if dry || next_ms.is_some_and(|ms| ms <= 0.0) { active.hear(heard, cadence_protocol::now_ms()) } else { Vec::new() };
            let mut told = None;
            if dry {
                active.filling = true;
                told = (!active.still).then(|| active.state(PlaybackStatus::Buffering));
                active.still = true;
            }
            let next_ms = active.timeline.next_in_ms(frame, active.rate).unwrap_or(f64::INFINITY);
            let wait_ms = if active.complete { next_ms } else { next_ms.min(left_ms) };
            let wait = (!dry && wait_ms.is_finite()).then(|| Duration::from_secs_f64(wait_ms.max(1.0) / 1000.0));
            let events: Vec<_> = events.into_iter().chain(told).collect();
            (events, dry, wait)
        };
        if dry {
            self.settle();
        }
        events.into_iter().for_each(|event| self.emit(event));
        wait
    }

    fn emit_ended(&self, active: Active) {
        self.emit(AdapterEvent::Ended {
            generation_id: active.generation,
            queue_id: Some(active.queue_id),
            gapless: Some(false),
            continues: Some(false),
        });
    }
}

fn describe(bits: u32) -> String {
    if bits == 0 { "not bit-exact".into() } else { format!("bit-exact {bits}-bit") }
}

/// Hands captures to the engine. A thread of its own, because the engine makes it wait while it is full.
fn run_feed(items: &Receiver<Feed>, shared: &std::sync::Weak<Shared>) {
    let mut wait = None;
    loop {
        let item = match wait {
            Some(wait) => items.recv_timeout(wait),
            None => items.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let Some(shared) = shared.upgrade() else { return };
        match item {
            Ok(Feed::Open(session)) => {
                let rate = shared.rate.load(Ordering::Relaxed);
                let wanted = |active: &mut Active| active.written == 0 && active.rate != f64::from(rate);
                if rate != 0 && shared.on_active(session, wanted) == Some(true) {
                    open_stream(&shared, session, rate, 0.0);
                }
            }
            Ok(Feed::Sound(sound)) => feed_sound(&shared, &sound),
            Ok(Feed::Place(session, stretch)) => {
                shared.on_active(session, |active| active.timeline.push(stretch));
            }
            Ok(Feed::End(session)) => end_stream(&shared, session),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        wait = shared.look();
    }
}

fn feed_sound(shared: &Arc<Shared>, sound: &Sound) {
    let (session, rate) = (sound.session, f64::from(sound.rate));
    let Some((fits, playing)) = shared.on_active(session, |active| (active.stream.is_some() && active.rate == rate, active.is_playing()))
    else {
        return;
    };
    if !fits {
        // The output's rate changed in the middle of a song. What was captured before is heard first.
        if playing {
            let heard = shared.engine.heard_ms();
            let left_ms = shared.on_active(session, |active| active.ahead_ms(heard)).unwrap_or(0.0);
            std::thread::sleep(Duration::from_secs_f64(left_ms.clamp(0.0, 500.0) / 1000.0));
        }
        open_stream(shared, session, sound.rate, sound.first_frame as f64);
    }
    let Some(Some(stream)) = shared.on_active(session, |active| {
        if active.written == 0 {
            active.first_frame = sound.first_frame as f64;
        }
        active.stream.clone()
    }) else {
        return;
    };
    if stream.write(&sound.bytes).is_err() {
        return;
    }
    let (heard, delay) = (shared.engine.heard_ms(), shared.engine.output_delay_ms());
    let ready = shared.on_active(session, |active| {
        active.written += (sound.bytes.len() / FRAME_BYTES) as u64;
        active.filling && !active.paused && active.ahead_ms(heard) >= CUSHION_MS + delay
    });
    if ready == Some(true) {
        shared.begin(session);
    }
}

fn end_stream(shared: &Arc<Shared>, session: u32) {
    let ended = {
        let mut held = shared.active.lock();
        let Some(active) = held.as_mut().filter(|active| active.session == session) else { return };
        active.complete = true;
        match active.stream.clone().filter(|_| active.written > 0) {
            Some(stream) => {
                stream.end();
                // A last note shorter than the cushion.
                Err(active.filling && !active.paused)
            }
            None => Ok(held.take()),
        }
    };
    match ended {
        Ok(Some(active)) => shared.emit_ended(active),
        Err(true) => shared.begin(session),
        _ => {}
    }
}

/// A silent output for `session`, whose first capture is `first_frame`.
fn open_stream(shared: &Arc<Shared>, session: u32, rate: u32, first_frame: f64) {
    let opened = shared.on_active(session, |active| {
        let old = active.stream.take();
        let mut events = Vec::new();
        if old.is_some() && active.written > 0 {
            // The place in the song carries over when only the rate changed.
            let frame = active.first_frame + active.written as f64;
            events = active.hear(active.written as f64 * 1000.0 / active.rate, cadence_protocol::now_ms());
            let (position_ms, _) = active.timeline.heard(frame, active.rate);
            active.timeline.push(Stretch { frame: first_frame, rate: f64::from(rate), position_ms, still: false, begins: false });
            active.filling = true;
        }
        (active.first_frame, active.rate, active.written) = (first_frame, f64::from(rate), 0);
        let spec = StreamSpec {
            queue_id: active.queue_id.to_string(),
            generation_id: active.generation,
            sample_rate_hz: rate,
            channels: 2,
            bit_depth: BitDepth::Float,
            position_ms: 0,
        };
        (spec, old, events)
    });
    let Some((spec, old, events)) = opened else { return };
    events.into_iter().for_each(|event| shared.emit(event));
    if let Some(old) = old {
        old.abort();
    }
    match shared.runtime.block_on(shared.engine.open_stream_paused(spec)) {
        Ok(stream) => {
            let stream = Arc::new(stream);
            if shared.on_active(session, |active| active.stream = Some(stream.clone())).is_none() {
                stream.abort();
            }
        }
        Err(error) => {
            if shared.on_active(session, |_| ()).is_some() {
                shared.fail(&error.message);
            }
        }
    }
}

#[async_trait]
impl RouteAdapter for LosslessApple {
    fn route(&self) -> RouteId {
        self.inner.route()
    }

    fn features(&self) -> AdapterFeatures {
        self.inner.features()
    }

    fn set_event_sink(&self, sink: AdapterSink) {
        *self.shared.sink.lock() = Some(sink.clone());
        self.inner.set_event_sink(sink);
    }

    async fn capabilities(&self) -> RouteCapabilities {
        let mut capabilities = self.inner.capabilities().await;
        if self.enabled() {
            capabilities.playback.engine = PlaybackEngine::NativePcm;
            capabilities.audio.pcm_access = Tri::Yes;
            capabilities.audio.eq = Tri::Yes;
            capabilities.audio.quality_ceiling = Some("Lossless and hi-res, as set in the Music app".into());
            capabilities.visuals.kind = VisualsKind::PcmFft;
            capabilities.notes = vec!["Apple's Music app plays the song and Cadence's engine puts it out.".into()];
        }
        capabilities
    }

    async fn prepare(&self, item: Option<&QueueItem>) -> Result<()> {
        if item.is_some_and(|item| self.song_for(item).is_some()) {
            return self.shared.bridge().map(|_| ());
        }
        self.inner.prepare(item).await
    }

    async fn play(&self, item: &QueueItem, lease: &PlaybackLease, position_ms: Option<f64>) -> Result<()> {
        if let Some(old) = self.shared.active.lock().take().and_then(|active| active.stream) {
            old.abort();
        }
        let Some(song) = self.song_for(item) else {
            if let Some(bridge) = self.shared.running() {
                bridge.call("stop", json!({})).await?;
            }
            return self.inner.play(item, lease, position_ms).await;
        };
        let bridge = self.shared.bridge()?;
        let position_ms = position_ms.unwrap_or(0.0).max(0.0);
        let session = self.shared.new_session();
        let mut active = Active {
            generation: lease.generation_id,
            queue_id: item.queue_id.clone(),
            song: song.clone(),
            session,
            timeline: Timeline::default(),
            stream: None,
            first_frame: 0.0,
            rate: 0.0,
            written: 0,
            paused: false,
            filling: true,
            still: true,
            landed: None,
            complete: false,
            successor: None,
            exact_bits: None,
        };
        let lands = active.restart(session, position_ms);
        *self.shared.active.lock() = Some(active);
        let _ = self.shared.feed.send(Feed::Open(session));
        let started = bridge.call("play", json!({ "song": song, "positionMs": position_ms, "session": session })).await;
        let landed = match &started {
            // The song plays once it is heard; until then it loads.
            Ok(_) => tokio::time::timeout(START_PATIENCE, lands).await.is_ok(),
            Err(_) => false,
        };
        let mine = |active: &Option<Active>| active.as_ref().is_some_and(|active| active.session == session);
        let mut held = self.shared.active.lock();
        match started {
            Ok(reply) if landed => {
                let ours = mine(&held);
                drop(held);
                if ours {
                    let duration_ms = reply["durationMs"].as_f64().filter(|ms| *ms > 0.0).or(Some(item.track.duration_ms));
                    self.shared.emit(AdapterEvent::Started {
                        generation_id: lease.generation_id,
                        duration_ms,
                        queue_id: None,
                        promoted: None,
                    });
                }
                Ok(())
            }
            failed => {
                if mine(&held) {
                    *held = None;
                }
                Err(failed.err().unwrap_or_else(|| CadenceError::new("The Music app did not start the song. Try again.")))
            }
        }
    }

    async fn pause(&self, lease: &PlaybackLease) -> Result<()> {
        if !self.owns(lease) {
            return self.inner.pause(lease).await;
        }
        let opened = {
            let mut held = self.shared.active.lock();
            let Some(active) = held.as_mut() else { return Ok(()) };
            active.paused = true;
            active.landed = None;
            active.stream.is_some()
        };
        if opened {
            self.shared.settled().await;
        }
        self.shared.tell_paused(lease.generation_id);
        self.shared.bridge()?.call("pause", json!({})).await.map(|_| ())
    }

    async fn resume(&self, lease: &PlaybackLease) -> Result<()> {
        if !self.owns(lease) {
            return self.inner.resume(lease).await;
        }
        let bridge = self.shared.bridge()?;
        let (heard, delay) = (self.shared.engine.heard_ms(), self.shared.engine.output_delay_ms());
        let (session, at_once, lands) = {
            let mut held = self.shared.active.lock();
            let Some(active) = held.as_mut() else { return Ok(()) };
            let (landed, lands) = oneshot::channel();
            let at_once = active.stream.is_some() && (active.complete || active.ahead_ms(heard) >= RESUMES_AT_ONCE_MS + delay);
            (active.paused, active.filling, active.still) = (false, true, true);
            active.landed = Some(landed);
            (active.session, at_once, lands)
        };
        let generation = lease.generation_id;
        if at_once {
            let shared = self.shared.clone();
            let _ = tokio::task::spawn_blocking(move || shared.begin(session)).await;
        } else {
            // The button answers now, and the place waits for the sound.
            self.shared.emit(AdapterEvent::State { status: PlaybackStatus::Buffering, generation_id: generation, terminal: None });
        }
        bridge.call("resume", json!({})).await?;
        if tokio::time::timeout(RESUME_PATIENCE, lands).await.is_err() {
            let waits = self.shared.on_active(session, |active| active.filling && active.written > 0);
            if waits == Some(true) {
                let shared = self.shared.clone();
                let _ = tokio::task::spawn_blocking(move || shared.begin(session)).await;
            }
        }
        Ok(())
    }

    async fn stop(&self, lease: &PlaybackLease) -> Result<()> {
        if !self.owns(lease) {
            return self.inner.stop(lease).await;
        }
        let stream = self.shared.active.lock().take().and_then(|active| active.stream);
        if let Some(stream) = stream {
            stream.abort();
        }
        let silenced = self.shared.engine.cancel(lease.generation_id).await;
        if let Some(bridge) = self.shared.running() {
            bridge.call("stop", json!({})).await?;
        }
        silenced
    }

    async fn seek(&self, lease: &PlaybackLease, position_ms: f64) -> Result<()> {
        if !self.owns(lease) {
            return self.inner.seek(lease, position_ms).await;
        }
        let position_ms = position_ms.max(0.0);
        let session = self.shared.new_session();
        let (stream, paused, lands, events) = {
            let mut held = self.shared.active.lock();
            let Some(active) = held.as_mut() else { return Ok(()) };
            let stream = active.stream.take();
            let lands = active.restart(session, position_ms);
            // The place waits at the target until its sound is there.
            let mut events = vec![active.place(position_ms, cadence_protocol::now_ms())];
            if !active.paused {
                events.insert(0, active.state(PlaybackStatus::Buffering));
            }
            (stream, active.paused, lands, events)
        };
        if let Some(stream) = stream {
            stream.abort();
        }
        events.into_iter().for_each(|event| self.shared.emit(event));
        let _ = self.shared.feed.send(Feed::Open(session));
        self.shared.bridge()?.call("seek", json!({ "positionMs": position_ms, "session": session })).await?;
        // The sound is on its way. A pause must not wait for it, so a seek that fails says so by itself.
        if !paused {
            let shared = Arc::downgrade(&self.shared);
            self.shared.runtime.spawn(async move {
                if tokio::time::timeout(SEEK_PATIENCE, lands).await.is_err()
                    && let Some(shared) = shared.upgrade()
                    && shared.on_active(session, |active| active.landed.is_some()) == Some(true)
                {
                    shared.fail("Couldn’t get to that part of the song. Try again.");
                }
            });
        }
        Ok(())
    }

    async fn set_volume(&self, volume: f64) -> Result<()> {
        if self.enabled() || self.shared.active.lock().is_some() {
            self.shared.engine.set_volume_gain(volume).await?;
        }
        self.inner.set_volume(volume).await
    }

    async fn prefetch(&self, item: &QueueItem) -> Result<bool> {
        if self.shared.active.lock().is_none() {
            return self.inner.prefetch(item).await;
        }
        let song = self.song_for(item);
        let armed = {
            let mut held = self.shared.active.lock();
            let Some(active) = held.as_mut() else { return Ok(false) };
            // Music reports a song change by its name, so the same song twice has to start anew.
            active.successor = song.filter(|song| *song != active.song).map(|song| Successor {
                queue_id: item.queue_id.clone(),
                song,
                duration_ms: item.track.duration_ms,
            });
            active.successor.clone()
        };
        let song = armed.as_ref().map_or("", |next| next.song.as_str());
        self.shared
            .bridge()?
            .call("successor", json!({ "song": song, "title": item.track.title, "durationMs": item.track.duration_ms }))
            .await?;
        Ok(armed.is_some())
    }

    async fn clear_prefetch(&self) -> Result<()> {
        let ours = self.shared.active.lock().as_mut().map(|active| active.successor = None).is_some();
        match self.shared.running() {
            Some(bridge) if ours => bridge.call("successor", json!({ "song": "" })).await.map(|_| ()),
            _ => self.inner.clear_prefetch().await,
        }
    }

    async fn release_idle(&self) -> Result<()> {
        if let Some(bridge) = self.shared.running() {
            let _ = bridge.call("release", json!({})).await;
        }
        self.inner.release_idle().await
    }

    async fn set_eq(&self, bands: &[EqBand]) -> Result<()> {
        // The engine has them already: the backend sets its bands for every route.
        self.inner.set_eq(bands).await
    }

    async fn search(&self, text: &str) -> Result<Vec<Arc<TrackRef>>> {
        self.inner.search(text).await
    }

    async fn catalog(&self, request: CatalogRequest) -> Result<CatalogPage> {
        self.inner.catalog(request).await
    }

    async fn sign_in(&self) -> Result<()> {
        self.inner.sign_in().await
    }

    async fn sign_out(&self) -> Result<()> {
        self.inner.sign_out().await
    }

    async fn dispose(&self) -> Result<()> {
        if let Some(stream) = self.shared.active.lock().take().and_then(|active| active.stream) {
            stream.abort();
        }
        let bridge = self.shared.bridge.lock().take();
        if let Some(bridge) = bridge {
            let _ = tokio::task::spawn_blocking(move || bridge.quit()).await.map_err(|e| CadenceError::new(e.to_string()));
        }
        self.inner.dispose().await
    }
}
