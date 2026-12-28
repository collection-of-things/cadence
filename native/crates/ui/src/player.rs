//! Playback as the UI shows it: the coordinator's snapshot and queue, the phone that may own
//! playback, optimistic seeks, and the notices routes raise. Ports `apps/ui/src/store.ts`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use cadence_protocol::{
    ActiveOutput, CoordinatorEvent, EqBand, PlatformId, PlaybackLease, PlaybackSnapshot, PlaybackStatus, QueueItem, QueueOrigin,
    QueueState, RemoteStatus, RouteCapabilities, RouteId, RouteState, ScanPhase, ScanProgress, TrackRef, now_ms,
};

use crate::routes::needs_sign_in;

/// How long a route notice stays up.
pub const TOAST_SECONDS: f64 = 6.5;

#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub id: u64,
    pub route: RouteId,
    pub message: String,
    pub retriable: bool,
    /// `unauthenticated` shows a Sign in action instead of "Try again".
    pub code: Option<String>,
}

/// The playhead. It moves without events, so anything that draws it asks [`Clock::position_at`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    pub position_ms: f64,
    pub at_ms: f64,
    pub playing: bool,
    pub duration_ms: f64,
    /// Counts the listener's seeks, so a smoothed playhead knows to jump.
    pub seek_revision: u64,
}

impl Clock {
    pub fn position_at(&self, now_ms: f64) -> f64 {
        let position = if self.playing { self.position_ms + (now_ms - self.at_ms) } else { self.position_ms };
        if self.duration_ms > 0.0 { position.clamp(0.0, self.duration_ms) } else { position.max(0.0) }
    }

    pub fn now(&self) -> f64 {
        self.position_at(now_ms())
    }
}

#[derive(Clone, Copy, Debug)]
struct Tick {
    position_ms: f64,
    at_ms: f64,
}

#[derive(Clone, Debug)]
struct PendingSeek {
    position_ms: f64,
    at_ms: f64,
    queue_id: Option<Arc<str>>,
    generation: i64,
}

impl PendingSeek {
    /// Whether a report from after this seek is from where it went, and not from where the song still was.
    fn landed(&self, position_ms: f64, at_ms: f64) -> bool {
        const SLACK_MS: f64 = 50.0;
        let since = at_ms - self.at_ms;
        since > 0.0 && (self.position_ms - SLACK_MS..=self.position_ms + since + SLACK_MS).contains(&position_ms)
    }
}

pub struct Player {
    /// What the player shows: the computer's own state, or the phone's while it owns playback.
    pub snapshot: PlaybackSnapshot,
    /// The computer's own state, whoever owns playback.
    pub local_snapshot: PlaybackSnapshot,
    pub remote: RemoteStatus,
    pub queue: Arc<QueueState>,
    pub capabilities: Vec<RouteCapabilities>,
    pub toasts: Vec<Toast>,
    pub scan: ScanProgress,
    /// Grows whenever a scan finishes, so library data may have changed.
    pub scan_revision: u32,
    /// The active streaming platform; `Local` means none.
    pub platform: PlatformId,
    /// The last bands applied; the engine does not report them back.
    pub eq_bands: Vec<EqBand>,
    pub clock: Clock,
    generation: i64,
    /// The newest position, folded into the snapshot the next time one is built.
    tick: Option<Tick>,
    pending_seek: Option<PendingSeek>,
    seeks_in_flight: u32,
    queued_seek: Option<f64>,
    /// Commands that start a song and have not finished. They wait in line behind a slow start.
    pub(crate) starts_waiting: u32,
    /// How many of those replace the queue, which gives every item a new id.
    pub(crate) queues_waiting: u32,
    toast_seq: u64,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            snapshot: PlaybackSnapshot::default(),
            local_snapshot: PlaybackSnapshot::default(),
            remote: RemoteStatus::default(),
            queue: Arc::default(),
            capabilities: Vec::new(),
            toasts: Vec::new(),
            scan: ScanProgress::default(),
            scan_revision: 0,
            platform: PlatformId::Local,
            eq_bands: Vec::new(),
            clock: Clock::default(),
            generation: -1,
            tick: None,
            pending_seek: None,
            seeks_in_flight: 0,
            queued_seek: None,
            starts_waiting: 0,
            queues_waiting: 0,
            toast_seq: 0,
        }
    }
}

/// What to do about a press on play, decided by [`Player::toggle_play`].
#[derive(Clone, Debug, PartialEq)]
pub enum PlayIntent {
    Pause,
    Resume,
    Play(Option<Arc<str>>),
    NeedsSignIn(RouteId),
    Nothing,
}

impl Player {
    pub fn track(&self) -> Option<&Arc<TrackRef>> {
        self.snapshot.current.as_ref().map(|c| &c.track)
    }
    pub fn phone_owns_playback(&self) -> bool {
        self.remote.active_output.is_some()
    }

    /// Whether the main button shows Pause. YouTube Music may play an ad while its song buffers, and Apple Music's
    /// songs buffer for a moment after every jump.
    pub fn shows_pause(&self) -> bool {
        let goes_on = |l: &PlaybackLease| matches!(l.route, RouteId::YoutubeMusic | RouteId::AppleMusickit);
        let buffers = self.snapshot.status == PlaybackStatus::Buffering && self.snapshot.lease.as_ref().is_some_and(goes_on);
        self.snapshot.status == PlaybackStatus::Playing || buffers
    }

    /// The route playing now: the lease holder, else the loaded track's route.
    pub fn active_route(&self) -> Option<RouteId> {
        self.snapshot.lease.as_ref().map(|l| l.route).or_else(|| self.track().map(|t| t.route))
    }

    pub fn capabilities_of(&self, route: RouteId) -> Option<&RouteCapabilities> {
        self.capabilities.iter().find(|c| c.route == route)
    }
    pub fn route_state(&self, route: RouteId) -> Option<RouteState> {
        self.capabilities_of(route).map(|c| c.state)
    }
    pub fn needs_sign_in(&self, route: RouteId) -> bool {
        needs_sign_in(&self.capabilities, route)
    }

    /// The state at startup. Capability events that already arrived are newer, so they stay.
    pub(crate) fn load(&mut self, snapshot: PlaybackSnapshot, queue: Arc<QueueState>, capabilities: Vec<RouteCapabilities>) {
        for record in capabilities {
            if self.capabilities_of(record.route).is_none() {
                self.capabilities.push(record);
            }
        }
        self.generation = self.generation.max(snapshot.lease.as_ref().map_or(-1, |l| l.generation_id));
        self.queue = queue;
        self.show(snapshot);
    }

    /// Apply a coordinator event. Returns whether anything the view reads changed.
    pub(crate) fn apply(&mut self, event: CoordinatorEvent) -> bool {
        match event {
            CoordinatorEvent::Snapshot { snapshot } => {
                // A dying route must not reclaim playback after a handoff.
                let generation = snapshot.lease.as_ref().map_or(self.generation, |l| l.generation_id);
                if generation < self.generation {
                    return false;
                }
                self.generation = generation;
                self.show(snapshot);
                true
            }
            CoordinatorEvent::Queue { queue } => {
                self.queue = queue;
                self.show(self.local_now());
                true
            }
            CoordinatorEvent::Capabilities { route, capabilities } => {
                match self.capabilities.iter_mut().find(|c| c.route == route) {
                    Some(known) if *known == capabilities => return false,
                    Some(known) => *known = capabilities,
                    None => self.capabilities.push(capabilities),
                }
                true
            }
            CoordinatorEvent::Position { position_ms, at_ms, generation_id } => {
                if generation_id >= self.generation {
                    self.tick = Some(Tick { position_ms, at_ms });
                    let settled = self.pending_seek.as_ref().is_none_or(|seek| seek.landed(position_ms, at_ms));
                    if !self.phone_owns_playback() && settled {
                        self.clock.position_ms = position_ms;
                        self.clock.at_ms = at_ms;
                    }
                }
                false
            }
            CoordinatorEvent::TrackEnded { generation_id, .. } => {
                if generation_id < self.generation || self.phone_owns_playback() {
                    return false;
                }
                self.advance_display();
                true
            }
            CoordinatorEvent::Output { output } => {
                self.set_output(output);
                true
            }
            // Notices and spectrum frames are the caller's: see `Ui::on_backend_event`.
            CoordinatorEvent::Error { .. } | CoordinatorEvent::Fft(_) => false,
        }
    }

    pub fn set_remote(&mut self, remote: RemoteStatus) {
        self.remote = remote;
        self.show(self.local_now());
    }

    pub(crate) fn set_scan(&mut self, scan: ScanProgress) {
        if self.scan.phase == ScanPhase::Scanning && scan.phase != ScanPhase::Scanning {
            self.scan_revision += 1;
        }
        self.scan = scan;
    }

    fn set_output(&mut self, output: ActiveOutput) {
        let local = PlaybackSnapshot { output: Some(output), ..self.local_now() };
        self.show(local);
    }

    fn local_now(&self) -> PlaybackSnapshot {
        let mut local = self.local_snapshot.clone();
        if let Some(tick) = self.tick {
            local.position_ms = tick.position_ms;
            local.position_at_ms = tick.at_ms;
        }
        local
    }

    /// Keep the computer's snapshot and show it, or the phone's on top of it.
    fn show(&mut self, local: PlaybackSnapshot) {
        let mut shown = self.with_phone(&local);
        if let Some(seek) = &self.pending_seek {
            let generation = shown.lease.as_ref().map_or(self.generation, |l| l.generation_id);
            if shown.current.as_ref().map(|c| &c.queue_id) != seek.queue_id.as_ref() || generation != seek.generation {
                self.cancel_seek();
            } else if !seek.landed(shown.position_ms, shown.position_at_ms) {
                shown.position_ms = seek.position_ms;
                shown.position_at_ms = seek.at_ms;
            }
        }
        self.tick = None;
        self.clock = Clock {
            position_ms: shown.position_ms,
            at_ms: if shown.position_at_ms == 0.0 { now_ms() } else { shown.position_at_ms },
            playing: shown.status == PlaybackStatus::Playing,
            duration_ms: shown.duration_ms,
            seek_revision: self.clock.seek_revision,
        };
        self.local_snapshot = local;
        self.snapshot = shown;
    }

    fn with_phone(&self, local: &PlaybackSnapshot) -> PlaybackSnapshot {
        let Some(out) = &self.remote.active_output else { return local.clone() };
        let item = self.queue.items.iter().find(|i| i.queue_id == out.report.queue_id).or(local.current.as_ref()).cloned();
        let track_ms = item.as_ref().map_or(0.0, |i| i.track.duration_ms);
        PlaybackSnapshot {
            status: if out.report.playing { PlaybackStatus::Playing } else { PlaybackStatus::Paused },
            position_ms: out.report.position_ms,
            position_at_ms: out.reported_at_ms,
            duration_ms: if out.report.duration_ms > 0.0 { out.report.duration_ms } else { track_ms },
            volume: out.report.volume,
            muted: false,
            current: item,
            ..local.clone()
        }
    }

    /// Show the next track as loading the moment this one ends, ahead of the coordinator.
    fn advance_display(&mut self) {
        let next = self.queue.next_index().and_then(|i| self.queue.items.get(i)).cloned();
        let mut snapshot = PlaybackSnapshot { position_ms: 0.0, position_at_ms: now_ms(), ..self.snapshot.clone() };
        match next {
            Some(item) => {
                snapshot.status = PlaybackStatus::Loading;
                snapshot.duration_ms = item.track.duration_ms;
                snapshot.current = Some(item);
            }
            None => snapshot.status = PlaybackStatus::Stopped,
        }
        self.show(snapshot);
    }

    /// What a press on play should do now.
    pub fn toggle_play(&self) -> PlayIntent {
        if self.shows_pause() {
            return PlayIntent::Pause;
        }
        // A song is already on its way. Asking again would start it over, or name one that is gone.
        if self.starts_waiting > 0 {
            return PlayIntent::Nothing;
        }
        let target = self.snapshot.current.as_ref().or_else(|| self.queue.current()).or_else(|| self.queue.items.first());
        let Some(target) = target else { return PlayIntent::Nothing };
        if self.needs_sign_in(target.track.route) {
            return PlayIntent::NeedsSignIn(target.track.route);
        }
        match (self.snapshot.status, &self.snapshot.current) {
            (PlaybackStatus::Paused | PlaybackStatus::Buffering, _) => PlayIntent::Resume,
            (_, Some(current)) => PlayIntent::Play(Some(current.queue_id.clone())),
            (_, None) => PlayIntent::Play(None),
        }
    }

    /// Move the playhead at once. Returns the position to send now, or `None` when a seek is
    /// already on its way and this one goes out after it, or by [`Self::next_seek`].
    pub(crate) fn begin_seek(&mut self, position_ms: f64) -> Option<f64> {
        let duration = self.snapshot.duration_ms;
        let target = if duration > 0.0 { position_ms.min(duration) } else { position_ms }.max(0.0);
        let at_ms = now_ms();
        self.clock.position_ms = target;
        self.clock.at_ms = at_ms;
        self.clock.seek_revision += 1;
        self.snapshot.position_ms = target;
        self.snapshot.position_at_ms = at_ms;
        if !self.phone_owns_playback() {
            self.tick = None;
            self.local_snapshot.position_ms = target;
            self.local_snapshot.position_at_ms = at_ms;
        }
        self.pending_seek = Some(PendingSeek {
            position_ms: target,
            at_ms,
            queue_id: self.snapshot.current.as_ref().map(|c| c.queue_id.clone()),
            generation: self.generation,
        });
        self.queued_seek = Some(target);
        if self.seeks_in_flight > 0 { None } else { self.next_seek() }
    }

    /// The newest seek that has not been sent yet, to send now.
    pub(crate) fn next_seek(&mut self) -> Option<f64> {
        let next = self.queued_seek.take();
        self.seeks_in_flight += u32::from(next.is_some());
        next
    }

    /// The sent seek finished. Returns the newest one still waiting.
    pub(crate) fn finish_seek(&mut self) -> Option<f64> {
        self.seeks_in_flight -= 1;
        let next = self.next_seek();
        if self.seeks_in_flight == 0 {
            self.pending_seek = None;
        }
        next
    }

    /// Forget a seek the next command makes pointless.
    pub(crate) fn cancel_seek(&mut self) {
        self.pending_seek = None;
        self.queued_seek = None;
    }

    pub(crate) fn set_volume(&mut self, volume: f64) {
        self.snapshot.volume = volume;
        self.snapshot.muted = false;
        if !self.phone_owns_playback() {
            self.local_snapshot.volume = volume;
            self.local_snapshot.muted = false;
        }
    }

    pub(crate) fn set_muted(&mut self, muted: bool) {
        self.snapshot.muted = muted;
        self.local_snapshot.muted = muted;
    }

    /// One notice per cause: a repeat replaces the live one instead of stacking under it.
    pub(crate) fn push_toast(&mut self, route: RouteId, message: String, retriable: bool, code: Option<String>) -> u64 {
        self.toasts.retain(|t| t.route != route || if code.is_some() { t.code != code } else { t.message != message });
        let extra = self.toasts.len().saturating_sub(3);
        self.toasts.drain(..extra);
        self.toast_seq += 1;
        self.toasts.push(Toast { id: self.toast_seq, route, message, retriable, code });
        self.toast_seq
    }

    pub(crate) fn dismiss_toast(&mut self, id: u64) -> bool {
        let before = self.toasts.len();
        self.toasts.retain(|t| t.id != id);
        self.toasts.len() != before
    }
}

static QUEUE_SEQ: AtomicU64 = AtomicU64::new(1);

/// A new queue entry for a track, with an id no other entry has.
pub fn queue_item(track: &Arc<TrackRef>, origin: Option<QueueOrigin>) -> QueueItem {
    let seq = QUEUE_SEQ.fetch_add(1, Ordering::Relaxed);
    QueueItem { queue_id: format!("ui-{seq}-{}", track.id).into(), track: track.clone(), origin }
}
