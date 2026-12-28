//! The root state every view reads, and the one place actions go through.

use std::any::{Any, TypeId};
use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use cadence_protocol::{
    Backend, BackendEvent, CadenceError, CoordinatorEvent, EqBand, FftFrame, LibraryAlbum, OriginKind, PlatformId, PlaybackCommand,
    QueueOrigin, RepeatMode, RouteId, RouteState, Task, TrackRef,
};
use parking_lot::Mutex;
use rune::{Color, Cx, El, KeyEvent, Tx, WakeKey, Waker};

use crate::cache::CatalogCache;
use crate::collection::Collection;
use crate::color::{CoverColors, DEFAULT_PALETTE, Rgb, TONES, Tone};
use crate::ear::{Ear, Listener, Listening};
use crate::light::Light;
use crate::nav::{History, Location};
use crate::player::{PlayIntent, Player, TOAST_SECONDS, queue_item};
use crate::prefs::Prefs;
use crate::routes::{needs_sign_in, route_label};
use crate::services::SERVICES;
use crate::storage::Storage;
use crate::theme::Theme;
use crate::tokens::metrics;
use crate::zoom::Zoomed;

type Job = Box<dyn FnOnce(&mut Ui, &mut Tx) -> bool + Send>;
type Timer = Box<dyn FnOnce(&mut Ui, &mut Tx) -> bool>;

/// Names a timer: its owner, and which one of the owner's it is.
pub type TimerKey = (&'static str, u64);

/// How long a seek waits for the one before it.
const SEEK_PATIENCE_S: f64 = 0.25;

const TIMER_WAKE: WakeKey = WakeKey::new(0xCADE);

/// Work other threads hand to the UI thread.
#[derive(Default)]
struct Inbox {
    jobs: Mutex<Vec<Job>>,
    /// The newest position, kept out of `jobs`: it never wakes the window by itself.
    position: Mutex<Option<CoordinatorEvent>>,
    waker: OnceLock<Waker>,
}

impl Inbox {
    fn push(&self, job: Job) {
        self.jobs.lock().push(job);
        if let Some(wake) = self.waker.get() {
            wake();
        }
    }
}

/// Moves work onto the UI thread from any other.
#[derive(Clone)]
pub struct UiHandle(Arc<Inbox>);

impl UiHandle {
    /// Run `f` on the UI thread and redraw.
    pub fn update(&self, f: impl FnOnce(&mut Ui, &mut Tx) + Send + 'static) {
        self.update_if(|ui, tx| {
            f(ui, tx);
            true
        });
    }

    /// [`Self::update`] for work that may change nothing: `f` says whether a view must redraw.
    pub fn update_if(&self, f: impl FnOnce(&mut Ui, &mut Tx) -> bool + Send + 'static) {
        self.0.push(Box::new(f));
    }
}

/// A view function a crate hands to another.
pub type View = fn(&Ui, &mut Cx<Ui>) -> El;
type Overlay = fn(&Ui, &mut Cx<Ui>) -> Option<El>;
/// Returns whether it used the key.
type KeyHook = fn(&mut Ui, &KeyEvent, &mut Tx) -> bool;

/// What feature crates add to the app. Each crate has an `install(&mut Ui)` that fills these in.
#[derive(Default)]
pub struct Hooks {
    /// Once, when the window exists, with the waker for background work.
    pub setup: Vec<fn(&mut Ui, &Waker)>,
    /// At the start of every frame or wake, with seconds since launch. Returns whether a view
    /// must redraw. Keep it to a few comparisons.
    pub poll: Vec<fn(&mut Ui, f64, &mut Tx) -> bool>,
    /// After the playing queue entry changed.
    pub track_changed: Vec<fn(&mut Ui, &mut Tx)>,
    /// After the location changed.
    pub navigated: Vec<fn(&mut Ui, &mut Tx)>,
    /// Keys no focused control used, in order, until one returns true.
    pub key: Vec<KeyHook>,
    /// Menus and dialogs, drawn over everything in order.
    pub overlays: Vec<Overlay>,
}

/// The light of the cover on the open page, for a page that is about one record or artist.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PageTint {
    /// A page with a cover is open.
    pub active: bool,
    /// `None` until the cover has been read. The page stays unlit for that moment, since a guess
    /// would be seen changing.
    pub light: Option<Light>,
    /// Keep the field in its old colours while an unseen cover loads. The page's
    /// controls never take that colour.
    previous: Option<Light>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelTab {
    Lyrics,
    Queue,
}

/// Which parts of the shell are open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shell {
    pub sidebar_open: bool,
    /// Now Playing covers the window. Read [`Ui::now_playing_open`], which also needs a track.
    now_playing: bool,
    /// Its own lyrics column, and the sidebar slid in over it. Both start over each time it opens.
    now_playing_lyrics: bool,
    now_playing_sidebar: bool,
    /// The right panel's two tabs. The queue wins when both are set.
    lyrics_open: bool,
    queue_open: bool,
    instant: bool,
}

pub struct Ui {
    pub player: Player,
    pub nav: History,
    pub shell: Shell,
    pub room: crate::Room,
    pub welcome: bool,
    pub prefs: Prefs,
    /// See `zoom.rs`. The view settles it, since only the view knows the window's size.
    pub(crate) zoomed: Cell<Zoomed>,
    pub(crate) zoom_shown: bool,
    pub collection: Collection,
    /// Unified memory + disk cache and in-flight deduplication for streaming catalog pages.
    pub cache: CatalogCache,
    /// From the playing cover, or the fixed accent.
    pub theme: Theme,
    pub page_tint: PageTint,
    /// How far the open page is scrolled, in points. The light behind it steps back for its rows.
    pub scrolled: rune::Live<f32>,
    pub hooks: Hooks,
    /// Test/harness seam: when set, the wall clock reads `base + window time`, so time-driven
    /// views can be compared frame for frame without the system clock.
    pub wall_clock_base: Option<f64>,
    /// Wall-clock milliseconds captured once at the start of `poll`, so `poll` and `view`
    /// observe the exact same instant within a frame.
    frame_wall_ms: Option<f64>,
    palette: Vec<Rgb>,
    /// What the playing cover throws.
    cover_light: Option<Light>,
    tones: Option<[Tone; TONES]>,
    backend: Arc<dyn Backend>,
    storage: Storage,
    inbox: Arc<Inbox>,
    features: HashMap<TypeId, Box<dyn Any>>,
    timers: Vec<(TimerKey, f64, Timer)>,
    listening: Listening,
    sign_in: Option<SignIn>,
    /// Counts the queues started here, see [`Self::queue_started`].
    queues_started: u64,
}

/// A sign-in the listener started here and has not finished.
struct SignIn {
    route: RouteId,
    /// The route has said that its window is open, so when it stops saying so the window is gone.
    opened: bool,
}

impl Ui {
    /// Subscribes to the backend and reads its state. Blocks on nothing but the small UI file.
    pub fn new(backend: Arc<dyn Backend>, storage: Storage) -> Self {
        let inbox = Arc::new(Inbox::default());
        let listening = Listening::default();
        let (sink, ear) = (inbox.clone(), listening.ear.clone());
        backend.subscribe(Arc::new(move |event| match event {
            BackendEvent::Coordinator(CoordinatorEvent::Fft(frame)) => ear.hear(frame),
            BackendEvent::Coordinator(event @ CoordinatorEvent::Position { .. }) => *sink.position.lock() = Some(event),
            event => sink.push(Box::new(move |ui, tx| ui.on_backend_event(event, tx))),
        }));
        let prefs: Prefs = storage.load("prefs");
        let SidebarOpen(sidebar_open) = storage.load("sidebarOpen");
        let mut player = Player::default();
        player.platform = backend.platform();
        player.remote = backend.remote_status();
        player.load(backend.snapshot(), backend.queue(), backend.capabilities());
        let mut nav = History::default();
        nav.set_platform(player.platform);
        let palette = DEFAULT_PALETTE.to_vec();
        let room: crate::Room = storage.load("room");
        let cache = CatalogCache::new(storage.data_dir());
        Self {
            player,
            nav,
            shell: Shell {
                sidebar_open,
                now_playing: false,
                now_playing_lyrics: false,
                now_playing_sidebar: false,
                lyrics_open: false,
                queue_open: false,
                instant: false,
            },
            theme: Theme { field: room.field(), ..Theme::from_palette(&palette, None) },
            room,
            welcome: false,
            prefs,
            zoomed: Cell::default(),
            zoom_shown: false,
            collection: storage.load("collection"),
            cache,
            page_tint: PageTint::default(),
            scrolled: rune::Live::new(0.0),
            hooks: Hooks::default(),
            wall_clock_base: None,
            frame_wall_ms: None,
            palette,
            tones: None,
            cover_light: None,
            backend,
            storage,
            inbox,
            features: HashMap::new(),
            timers: Vec::new(),
            listening,
            sign_in: None,
            queues_started: 0,
        }
    }

    // --- feature state ------------------------------------------------------

    /// Add a feature crate's own state. Once, from its `install`.
    pub fn install<T: 'static>(&mut self, state: T) {
        let replaced = self.features.insert(TypeId::of::<T>(), Box::new(state));
        debug_assert!(replaced.is_none(), "{} installed twice", std::any::type_name::<T>());
    }

    /// A feature's state. Panics when its crate was not installed, which is a wiring mistake.
    pub fn feature<T: 'static>(&self) -> &T {
        let state = self.features.get(&TypeId::of::<T>()).and_then(|s| s.downcast_ref());
        state.unwrap_or_else(|| panic!("{} is not installed", std::any::type_name::<T>()))
    }

    pub fn feature_mut<T: 'static>(&mut self) -> &mut T {
        let state = self.features.get_mut(&TypeId::of::<T>()).and_then(|s| s.downcast_mut());
        state.unwrap_or_else(|| panic!("{} is not installed", std::any::type_name::<T>()))
    }

    // --- background work ----------------------------------------------------

    /// Wall-clock milliseconds for a frame at window time `now`.
    pub fn wall_ms(&self, now: f64) -> f64 {
        self.wall_clock_base.map_or_else(|| self.frame_wall_ms.unwrap_or_else(cadence_protocol::now_ms), |base| base + now * 1000.0)
    }

    pub fn backend(&self) -> &Arc<dyn Backend> {
        &self.backend
    }
    pub fn storage(&self) -> &Storage {
        &self.storage
    }
    pub fn handle(&self) -> UiHandle {
        UiHandle(self.inbox.clone())
    }

    /// Run a backend task and hand its result back on the UI thread, then redraw.
    ///
    /// The state may have moved on by then: compare what you asked for with what is wanted now
    /// before you use an answer.
    pub fn run<T: Send + 'static>(&self, task: Task<T>, done: impl FnOnce(&mut Self, &mut Tx, Result<T, CadenceError>) + Send + 'static) {
        let handle = self.handle();
        self.backend.spawn(Box::pin(async move {
            let result = task.await;
            handle.update(move |ui, tx| done(ui, tx, result));
        }));
    }

    /// Call `f` on the UI thread after `seconds`, replacing a timer with the same key. The
    /// window sleeps until then. `f` returns whether a view must redraw.
    pub fn after(&mut self, tx: &mut Tx, key: TimerKey, seconds: f64, f: impl FnOnce(&mut Self, &mut Tx) -> bool + 'static) {
        self.timers.retain(|(k, ..)| *k != key);
        self.timers.push((key, tx.clock() + seconds, Box::new(f)));
        self.arm_timers(tx);
    }

    pub fn cancel(&mut self, key: TimerKey) {
        self.timers.retain(|(k, ..)| *k != key);
    }

    fn arm_timers(&self, tx: &mut Tx) {
        if let Some(due) = self.timers.iter().map(|(_, due, _)| *due).min_by(f64::total_cmp) {
            tx.wake_at_key(TIMER_WAKE, due);
        }
    }

    /// For `AppSpec::setup`.
    pub fn setup(&mut self, waker: Waker) {
        // Set the waker before starting async preload so its completion wakes frame 1 immediately.
        let _ = self.inbox.waker.set(waker.clone());
        CatalogCache::start_preload(self);
        for hook in self.hooks.setup.clone() {
            hook(self, &waker);
        }
    }

    /// For `AppSpec::poll`.
    pub fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut changed = false;
        self.frame_wall_ms = Some(cadence_protocol::now_ms());
        // Drain queued jobs (snapshots, track changes) before the latest coalesced position tick
        // so an older Snapshot never overwrites a newer Position timestamp.
        for _ in 0..16 {
            let jobs = std::mem::take(&mut *self.inbox.jobs.lock());
            if jobs.is_empty() {
                break;
            }
            for job in jobs {
                changed |= job(self, tx);
            }
        }
        let position = self.inbox.position.lock().take();
        if let Some(event) = position {
            self.player.apply(event);
        }
        if self.timers.iter().any(|(_, due, _)| *due <= now) {
            let (due, later) = std::mem::take(&mut self.timers).into_iter().partition(|(_, due, _)| *due <= now);
            self.timers = later;
            for (_, _, f) in due {
                changed |= f(self, tx);
            }
        }
        self.arm_timers(tx);
        for hook in self.hooks.poll.clone() {
            changed |= hook(self, now, tx);
        }
        CatalogCache::arm_hover_prefetch(self, tx);
        changed
    }

    /// For `AppSpec::on_key`.
    pub fn on_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        self.hooks.key.clone().into_iter().any(|hook| hook(self, event, tx))
    }

    fn on_backend_event(&mut self, event: BackendEvent, tx: &mut Tx) -> bool {
        let before = self.player.snapshot.current.as_ref().map(|c| c.queue_id.clone());
        let changed = match event {
            BackendEvent::Coordinator(CoordinatorEvent::Error { route, message, retriable, code, .. }) => {
                self.toast_with(tx, route, message, retriable, code);
                true
            }
            BackendEvent::Coordinator(CoordinatorEvent::Capabilities { route, capabilities }) => {
                let changed = self.player.apply(CoordinatorEvent::Capabilities { route, capabilities });
                CatalogCache::reconcile_account(self, route);
                self.follow_sign_in(route, tx);
                changed
            }
            BackendEvent::Coordinator(event) => self.player.apply(event),
            BackendEvent::Scan(scan) => {
                self.player.set_scan(scan);
                true
            }
            BackendEvent::Remote(remote) => {
                self.player.set_remote(remote);
                true
            }
        };
        let current = self.player.snapshot.current.as_ref().map(|c| c.queue_id.clone());
        if current != before {
            // Nobody pressed anything, so say that the new track may dissolve in over the last one.
            if before.is_some() && self.moves() {
                tx.animated();
            }
            self.on_track_changed(tx);
        }
        changed
    }

    fn on_track_changed(&mut self, tx: &mut Tx) {
        match self.player.track().cloned() {
            // Cleared here so the overlay does not come back when the next queue starts.
            None => self.shell.now_playing = false,
            Some(track) => {
                if self.collection.record_played(&track) {
                    self.storage.save(&*self.backend, "collection", &self.collection);
                }
            }
        }
        for hook in self.hooks.track_changed.clone() {
            hook(self, tx);
        }
    }

    // --- playback -----------------------------------------------------------

    fn failed_route(&self) -> RouteId {
        self.player.snapshot.lease.as_ref().map_or(RouteId::Local, |l| l.route)
    }

    pub fn send(&mut self, command: PlaybackCommand) {
        let queues = u32::from(matches!(command, PlaybackCommand::SetQueue { .. }));
        let starts =
            queues + u32::from(matches!(command, PlaybackCommand::Next | PlaybackCommand::Previous | PlaybackCommand::Play { .. }));
        if starts > 0 || matches!(command, PlaybackCommand::Remove { .. }) {
            self.player.cancel_seek();
        }
        self.queues_started += u64::from(queues);
        self.player.starts_waiting += starts;
        self.player.queues_waiting += queues;
        self.run(self.backend.send_command(command), move |ui, tx, result| {
            ui.player.starts_waiting -= starts;
            ui.player.queues_waiting -= queues;
            if let Err(e) = result {
                ui.toast_with(tx, ui.failed_route(), e.message, true, None);
            }
        });
    }

    /// `from_button`: an explicit press on Play, which may open sign-in. Space and media keys
    /// say why in a toast instead of popping a window.
    pub fn toggle_play(&mut self, tx: &mut Tx, from_button: bool) {
        match self.player.toggle_play() {
            PlayIntent::Pause => self.send(PlaybackCommand::Pause),
            PlayIntent::Resume => self.send(PlaybackCommand::Resume),
            PlayIntent::Play(queue_id) => self.send(PlaybackCommand::Play { queue_id }),
            PlayIntent::NeedsSignIn(route) if from_button => self.sign_in(route),
            PlayIntent::NeedsSignIn(route) => {
                let message = format!("Sign in to {} to play.", route_label(route));
                self.toast_with(tx, route, message, false, Some(CadenceError::UNAUTHENTICATED.into()));
            }
            PlayIntent::Nothing => {}
        }
    }

    pub fn next(&mut self) {
        self.send(PlaybackCommand::Next);
    }
    pub fn previous(&mut self) {
        self.send(PlaybackCommand::Previous);
    }

    /// Moves the playhead at once. While one seek is being carried out only the newest of the
    /// rest is sent, so dragging never queues up. One that takes long, because its place is still
    /// loading, does not hold up the next.
    pub fn seek(&mut self, position_ms: f64) {
        if let Some(target) = self.player.begin_seek(position_ms) {
            return self.send_seek(target);
        }
        self.handle().update(|ui, tx| {
            ui.after(tx, ("seek", 0), SEEK_PATIENCE_S, |ui, _| {
                if let Some(next) = ui.player.next_seek() {
                    ui.send_seek(next);
                }
                false
            });
        });
    }

    pub fn seek_by(&mut self, delta_ms: f64) {
        self.seek(self.player.clock.now() + delta_ms);
    }

    fn send_seek(&mut self, position_ms: f64) {
        self.run(self.backend.send_command(PlaybackCommand::Seek { position_ms }), |ui, tx, result| {
            if let Err(e) = result {
                ui.toast_with(tx, ui.failed_route(), e.message, true, None);
            }
            if let Some(next) = ui.player.finish_seek() {
                ui.send_seek(next);
            }
        });
    }

    pub fn set_volume(&mut self, level: f64) {
        let volume = level.clamp(0.0, 1.0);
        self.player.set_volume(volume);
        self.send(PlaybackCommand::SetVolume { volume });
    }

    pub fn toggle_mute(&mut self) {
        // The phone link has no mute; its volume slider covers that.
        if self.player.phone_owns_playback() {
            return;
        }
        let muted = !self.player.snapshot.muted;
        self.player.set_muted(muted);
        self.send(PlaybackCommand::SetMuted { muted });
    }

    pub fn cycle_repeat(&mut self) {
        let repeat = match self.player.queue.repeat {
            RepeatMode::Off => RepeatMode::All,
            RepeatMode::All => RepeatMode::One,
            RepeatMode::One => RepeatMode::Off,
        };
        self.send(PlaybackCommand::SetRepeat { repeat });
    }

    pub fn toggle_shuffle(&mut self) {
        self.send(PlaybackCommand::SetShuffle { shuffle: !self.player.queue.shuffle });
    }

    /// Replace the queue and start at `start`. On a route that needs an account this opens its
    /// sign-in and leaves the queue alone.
    pub fn play_tracks(&mut self, tracks: &[Arc<TrackRef>], start: usize, origin: Option<QueueOrigin>) {
        let Some(first) = tracks.get(start).or_else(|| tracks.first()) else { return };
        if needs_sign_in(&self.player.capabilities, first.route) {
            self.sign_in(first.route);
            return;
        }
        let origin = origin.unwrap_or(QueueOrigin { kind: OriginKind::Album, id: None, name: None });
        let items = tracks.iter().map(|t| queue_item(t, Some(origin.clone()))).collect();
        self.send(PlaybackCommand::SetQueue { items, start_index: Some(start), autoplay: Some(true) });
    }

    pub fn play_shuffled(&mut self, tracks: &[Arc<TrackRef>], origin: Option<QueueOrigin>) {
        let mut tracks = tracks.to_vec();
        shuffle(&mut tracks);
        self.play_tracks(&tracks, 0, origin);
    }

    pub fn insert_next(&mut self, tracks: &[Arc<TrackRef>]) {
        if !tracks.is_empty() {
            self.send(PlaybackCommand::InsertNext { items: manual_items(tracks) });
        }
    }

    pub fn append(&mut self, tracks: &[Arc<TrackRef>]) {
        if !tracks.is_empty() {
            self.send(PlaybackCommand::Append { items: manual_items(tracks), shuffled: false });
        }
    }

    pub fn play_queue_id(&mut self, queue_id: Arc<str>) {
        let queue = &self.player.queue;
        let Some(index) = queue.items.iter().position(|i| i.queue_id == queue_id) else { return };
        let route = queue.items[index].track.route;
        if self.player.needs_sign_in(route) {
            self.sign_in(route);
        } else if self.player.queues_waiting > 0 {
            // Another queue takes this one's place before the command gets its turn, so bring back
            // the queue this song was picked from.
            let items = queue.items.clone();
            self.send(PlaybackCommand::SetQueue { items, start_index: Some(index), autoplay: Some(true) });
        } else {
            self.send(PlaybackCommand::Play { queue_id: Some(queue_id) });
        }
    }

    /// Which queue is on, so that the rest of a long list only joins the queue it belongs to.
    pub fn queue_started(&self) -> u64 {
        self.queues_started
    }

    /// Add the rest of the list the queue was started from to its end (or interleaved when shuffled).
    pub fn extend_queue(&mut self, tracks: &[Arc<TrackRef>], origin: &QueueOrigin, shuffled: bool) {
        if !tracks.is_empty() {
            let items = tracks.iter().map(|t| queue_item(t, Some(origin.clone()))).collect();
            self.send(PlaybackCommand::Append { items, shuffled });
        }
    }

    pub fn set_eq(&mut self, bands: Vec<EqBand>) {
        let route = self.failed_route();
        self.player.eq_bands.clone_from(&bands);
        self.run(self.backend.set_eq(bands), move |ui, tx, result| {
            if result.is_err() {
                ui.toast(tx, route, "Could not apply EQ", true);
            }
        });
    }

    pub fn set_device(&mut self, name: Option<String>) {
        let route = self.failed_route();
        self.run(self.backend.set_device(name), move |ui, tx, result| {
            if result.is_err() {
                ui.toast(tx, route, "Could not switch output device", true);
            }
        });
    }

    /// Start or stop listening to the spectrum of what is playing. Only while something on screen
    /// needs it: without a listener nothing is analysed.
    pub fn listen(&mut self, listener: Listener, on: bool) {
        if self.listening.turn(listener, on) {
            self.backend.set_spectrum_enabled(self.listening.any());
        }
    }

    /// The next frame a listener has not had, of the song that is on, once it is `due`. Frames can
    /// arrive before they are heard; [`FftFrame::at_ms`] says when they are.
    pub fn next_frame(&mut self, listener: Listener, due: impl Fn(&FftFrame) -> bool) -> Option<FftFrame> {
        let generation = self.player.snapshot.lease.as_ref().map(|lease| lease.generation_id);
        self.listening.next(listener, generation, due)
    }

    /// Forget what a listener has not had yet, as after a seek or a pause.
    pub fn skip_frames(&mut self, listener: Listener) {
        self.listening.skip(listener);
    }

    /// Where frames go. The backend writes to it, and so do tools that play a recorded song back.
    pub fn ear(&self) -> Ear {
        self.listening.ear.clone()
    }

    // --- routes, platform, phone ----------------------------------------------

    /// Open a route's sign-in, or bring its window forward when it is already open. Its own
    /// capabilities say how that ends, see [`Self::follow_sign_in`].
    pub fn sign_in(&mut self, route: RouteId) {
        if self.sign_in.as_ref().is_none_or(|started| started.route != route) {
            self.sign_in = Some(SignIn { route, opened: false });
        }
        self.run(self.backend.sign_in(route), move |ui, tx, result| match result {
            // The account may have been there all along, with nothing to report.
            Ok(()) => ui.follow_sign_in(route, tx),
            Err(e) => {
                ui.sign_in = None;
                ui.toast(tx, route, e.message, true);
            }
        });
    }

    /// Take the listener into the service once the sign-in they started is through. One they
    /// closed leaves them where they are.
    fn follow_sign_in(&mut self, route: RouteId, tx: &mut Tx) {
        let Some(started) = self.sign_in.as_mut().filter(|started| started.route == route) else { return };
        let Some(capabilities) = self.player.capabilities_of(route) else { return };
        if capabilities.state == RouteState::Ready {
            self.sign_in = None;
            self.enter_service(route, tx);
        } else if capabilities.signing_in {
            started.opened = true;
        } else if started.opened {
            self.sign_in = None;
        }
    }

    fn enter_service(&mut self, route: RouteId, tx: &mut Tx) {
        let Some(service) = SERVICES.iter().find(|service| service.route == Some(route)) else { return };
        // Signing in from one of its own pages, to play or save something, comes back to it.
        let on_its_page = self.player.platform == service.platform
            && !matches!(self.nav.location(), Location::Settings(_) | Location::Sources | Location::Favorites);
        if on_its_page {
            return;
        }
        if self.moves() {
            tx.animated();
        }
        self.open_service(service.platform, tx);
    }

    /// Go to a service's first page.
    pub fn open_service(&mut self, platform: PlatformId, tx: &mut Tx) {
        self.open_page(platform, Location::Home, tx);
    }

    /// A credit in the queue or player can belong to a different service.
    pub fn open_page(&mut self, platform: PlatformId, page: Location, tx: &mut Tx) {
        self.show_platform(platform);
        if self.nav.navigate_in(platform, page) {
            self.on_navigated(tx);
        }
        self.set_now_playing_open(false);
    }

    pub fn sign_out(&mut self, route: RouteId) {
        // Purge cached signed-in data immediately so nothing survives even before the sidecar responds.
        CatalogCache::purge_route_signed_in(self, route, None);
        self.run(self.backend.sign_out(route), move |ui, tx, result| match result {
            // Signing out of the active platform drops the shell back to local files.
            Ok(()) if ui.player.platform == route.provider() => ui.set_platform(PlatformId::Local),
            Ok(()) => {}
            Err(e) => ui.toast(tx, route, e.message, true),
        });
    }

    /// Play Apple Music through Apple's Music app, from the next song on.
    pub fn set_apple_lossless(&mut self, enabled: bool) {
        self.run(self.backend.set_apple_lossless(enabled), |ui, tx, result| {
            if let Err(e) = result {
                ui.toast(tx, RouteId::AppleMusickit, e.message, true);
            }
        });
    }

    pub fn set_platform(&mut self, platform: PlatformId) {
        self.show_platform(platform);
        self.nav.set_platform(platform);
    }

    fn show_platform(&mut self, platform: PlatformId) {
        if self.player.platform == platform {
            return;
        }
        self.player.platform = platform;
        self.run(self.backend.set_platform(platform), |_, _, result| {
            if let Err(e) = result {
                log::warn!("could not save the active platform: {e}");
            }
        });
    }

    /// Ask a paired phone to take over playback.
    pub fn play_on_phone(&mut self, device_id: String) {
        self.run_remote(self.backend.remote_handoff(device_id));
    }

    /// Bring playback back from the phone.
    pub fn play_here(&mut self) {
        self.run_remote(self.backend.remote_reclaim());
    }

    /// Run a phone-sync call, show its new status, and say so when it fails.
    pub fn run_remote(&self, task: Task<cadence_protocol::RemoteStatus>) {
        self.run(task, |ui, tx, result| match result {
            Ok(status) => ui.player.set_remote(status),
            Err(e) => ui.toast(tx, RouteId::Local, e.message, true),
        });
    }

    // --- notices --------------------------------------------------------------

    pub fn toast(&mut self, tx: &mut Tx, route: RouteId, message: impl Into<String>, retriable: bool) {
        self.toast_with(tx, route, message.into(), retriable, None);
    }

    fn toast_with(&mut self, tx: &mut Tx, route: RouteId, message: String, retriable: bool, code: Option<String>) {
        let id = self.player.push_toast(route, message, retriable, code);
        self.after(tx, ("toast", id), TOAST_SECONDS, move |ui, _| ui.player.dismiss_toast(id));
    }

    pub fn dismiss_toast(&mut self, id: u64) {
        self.player.dismiss_toast(id);
        self.cancel(("toast", id));
    }

    // --- navigation and shell ---------------------------------------------------

    pub fn navigate(&mut self, to: Location, tx: &mut Tx) {
        if self.nav.navigate(to) {
            self.on_navigated(tx);
        }
    }

    pub fn go_back(&mut self, tx: &mut Tx) {
        if self.nav.go_back() {
            self.show_platform(self.nav.platform());
            self.on_navigated(tx);
        }
    }

    pub fn go_forward(&mut self, tx: &mut Tx) {
        if self.nav.go_forward() {
            self.show_platform(self.nav.platform());
            self.on_navigated(tx);
        }
    }

    fn on_navigated(&mut self, tx: &mut Tx) {
        if tx.focus_visible() {
            tx.instant();
        } else {
            tx.unclipped_flights();
        }
        self.page_tint = PageTint { active: false, light: self.nav.remembered_light(), previous: Some(self.field_light()) };
        self.scrolled.snap(0.0);
        for hook in self.hooks.navigated.clone() {
            hook(self, tx);
        }
    }

    /// The song that is on was started from this album, playlist or artist.
    pub fn playing_from(&self, kind: OriginKind, id: &str) -> bool {
        self.player
            .queue
            .current()
            .and_then(|item| item.origin.as_ref())
            .is_some_and(|origin| origin.kind == kind && origin.id.as_deref() == Some(id))
    }

    /// Move the field without guessing a new colour while its source is loading.
    pub fn await_page_light(&mut self) {
        self.page_tint.active = true;
    }

    /// Light the open page with its cover, or use the playing cover when there is none.
    pub fn set_page_light(&mut self, light: Option<Light>) {
        self.nav.remember_light(light);
        self.page_tint = PageTint { active: true, light, previous: None };
    }

    /// What lights the field behind the pages: the open page's own cover, else the one that is playing,
    /// else the room.
    pub fn field_light(&self) -> Light {
        let page = self.page_tint;
        let field = if page.active { page.light.or(page.previous) } else { page.light };
        field.or(self.cover_light).unwrap_or_else(|| self.room.light())
    }

    /// What lights the open page: its own cover once that has been read, else the room.
    pub fn page_light(&self) -> Light {
        self.page_tint.light.unwrap_or_else(|| self.room.light())
    }

    /// The colour of what is on, chosen or under way. The room's, except in Now Playing, which is
    /// the cover's own page.
    pub fn accent(&self) -> Color {
        if self.now_playing_open() { self.theme.acc } else { self.room.light()[1] }
    }

    /// [`Ui::accent`] as a light, for a row that is on.
    pub fn light(&self) -> Light {
        if self.now_playing_open() { [self.theme.acc; 3] } else { self.room.light() }
    }

    /// Text and glyphs on [`Ui::accent`] and [`Ui::paper`].
    pub fn accent_ink(&self) -> Color {
        if self.now_playing_open() { self.theme.acc_ink } else { self.room.stage() }
    }

    /// What Play is made of everywhere: the paper of the record's label.
    pub fn paper(&self) -> Color {
        self.room.light()[2]
    }

    pub fn now_playing_open(&self) -> bool {
        self.shell.now_playing && self.player.track().is_some()
    }

    pub fn set_now_playing_open(&mut self, open: bool) {
        let open = open && self.player.track().is_some();
        if open && !self.now_playing_open() {
            self.shell.now_playing_lyrics = self.prefs.lyrics_in_now_playing;
            self.shell.now_playing_sidebar = false;
        }
        self.shell.now_playing = open;
        // The panel does not fall back to lyrics under Now Playing's own.
        if !self.shell.now_playing && self.shell.queue_open {
            self.shell.lyrics_open = false;
        }
    }

    /// Whether Now Playing shows lyrics beside the cover when its queue is closed. It opens the way
    /// the preference says; turning them off there lasts until it closes.
    pub fn now_playing_lyrics(&self) -> bool {
        self.shell.now_playing_lyrics
    }

    /// Now Playing's lyrics button: the column, or back to it from the queue.
    pub fn toggle_now_playing_lyrics(&mut self) {
        if self.shell.queue_open {
            self.toggle_queue();
            self.shell.now_playing_lyrics = true;
        } else {
            self.shell.now_playing_lyrics = !self.shell.now_playing_lyrics;
        }
    }

    /// The sidebar drawn over Now Playing; picking a page there leaves Now Playing for it.
    pub fn now_playing_sidebar(&self) -> bool {
        self.shell.now_playing_sidebar && self.now_playing_open()
    }

    pub fn toggle_now_playing_sidebar(&mut self) {
        self.shell.now_playing_sidebar = !self.shell.now_playing_sidebar;
    }

    /// The right panel's tab, or `None` while it is closed. Now Playing has its own queue and
    /// lyrics, so the shell hides the panel under it but keeps its space.
    pub fn panel(&self) -> Option<PanelTab> {
        if self.shell.queue_open {
            Some(PanelTab::Queue)
        } else if self.shell.lyrics_open && self.player.track().is_some() {
            Some(PanelTab::Lyrics)
        } else {
            None
        }
    }

    pub fn set_panel(&mut self, tab: Option<PanelTab>) {
        self.shell.queue_open = tab == Some(PanelTab::Queue);
        self.shell.lyrics_open = tab == Some(PanelTab::Lyrics);
    }

    /// The lyrics button and L: show lyrics, or close the panel when they already show.
    pub fn toggle_lyrics(&mut self) {
        let tab = if self.shell.lyrics_open && !self.shell.queue_open { None } else { Some(PanelTab::Lyrics) };
        self.set_panel(tab);
    }

    /// The queue button and Q. Closing it closes the panel instead of uncovering lyrics.
    pub fn toggle_queue(&mut self) {
        self.shell.queue_open = !self.shell.queue_open;
        // Now Playing has its own lyrics column, so what was open under it stays as it was.
        if self.shell.queue_open && !self.shell.now_playing {
            self.shell.lyrics_open = false;
        }
    }

    /// The stage card's width once any slide has settled. Pages lay out for this, so they do it
    /// once per slide instead of on every frame of it.
    pub fn stage_w(&self, window_w: f32) -> f32 {
        let left = if self.shell.sidebar_open { metrics::sidebar_w(window_w) } else { metrics::GAP };
        let docked = self.panel().is_some() && metrics::docks_panel(window_w);
        let right = if docked { metrics::rail_w(window_w) } else { metrics::GAP };
        window_w - left - right
    }

    /// The top bar's padding on the left. Beside a narrow or hidden sidebar it makes room for the
    /// traffic lights, which macOS draws at the same size at every zoom.
    pub fn lights_pad(&self, window_w: f32) -> f32 {
        let room = if !cfg!(target_os = "macos") {
            0.0
        } else if self.shell.sidebar_open {
            74.0 / self.zoom() - metrics::sidebar_w(window_w)
        } else {
            88.0 / self.zoom() - metrics::GAP
        };
        room.max(10.0)
    }

    /// Run a change that must land on the next frame, as every keyboard shortcut does. The same
    /// change made with the pointer keeps its motion.
    pub fn without_motion(&mut self, tx: &mut Tx, change: impl FnOnce(&mut Self, &mut Tx)) {
        self.shell.instant = true;
        tx.instant();
        change(self, tx);
        self.after(tx, ("instant", 0), 0.05, |ui, _| {
            ui.shell.instant = false;
            false
        });
    }

    /// Whether views give their transitions a duration. False right after a keyboard shortcut.
    pub fn moves(&self) -> bool {
        !self.shell.instant
    }

    pub fn toggle_sidebar(&mut self) {
        self.shell.sidebar_open = !self.shell.sidebar_open;
        self.storage.save(&*self.backend, "sidebarOpen", &SidebarOpen(self.shell.sidebar_open));
    }

    // --- things the app remembers -------------------------------------------------

    /// The playing cover's colours. Empty means it has none worth using.
    pub fn set_palette(&mut self, palette: Vec<Rgb>) {
        self.set_cover_colors(CoverColors { hues: palette, ..CoverColors::default() });
    }

    /// Start the page field from an already visible thumbnail. Now Playing still
    /// takes its tones from the original picture.
    pub fn preview_cover_light(&mut self, light: Light) {
        self.cover_light = Some(light);
    }

    /// [`Ui::set_palette`] with the tones Now Playing flows between.
    pub fn set_cover_colors(&mut self, colors: CoverColors) {
        self.palette = if colors.hues.is_empty() { DEFAULT_PALETTE.to_vec() } else { colors.hues };
        self.tones = colors.tones;
        self.cover_light = colors.light;
        self.retheme();
    }

    pub(crate) fn retheme(&mut self) {
        self.theme = Theme::from_palette(&self.palette, None);
        if let Some(tones) = self.tones {
            self.theme.tones = tones;
        }
        self.theme.field = self.room.field();
    }

    pub fn change_prefs(&mut self, change: impl FnOnce(&mut Prefs)) {
        change(&mut self.prefs);
        self.retheme();
        self.storage.save(&*self.backend, "prefs", &self.prefs);
    }

    pub fn toggle_favorite(&mut self, track: &Arc<TrackRef>) {
        self.collection.toggle_favorite(track);
        self.storage.save(&*self.backend, "collection", &self.collection);
    }

    pub fn toggle_pin(&mut self, album: &Arc<LibraryAlbum>) {
        self.collection.toggle_pin(album);
        self.storage.save(&*self.backend, "collection", &self.collection);
    }
}

/// Open unless the listener hid it.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
struct SidebarOpen(bool);

impl Default for SidebarOpen {
    fn default() -> Self {
        Self(true)
    }
}

fn manual_items(tracks: &[Arc<TrackRef>]) -> Vec<cadence_protocol::QueueItem> {
    let origin = QueueOrigin { kind: OriginKind::Manual, id: None, name: None };
    tracks.iter().map(|t| queue_item(t, Some(origin.clone()))).collect()
}

/// Fisher-Yates over the standard library's per-process random state.
pub fn shuffle<T>(items: &mut [T]) {
    let random = RandomState::new();
    for i in (1..items.len()).rev() {
        let j = random.hash_one(i) % (i as u64 + 1);
        items.swap(i, j as usize);
    }
}

/// How long the shell's panels take to slide.
pub const SHELL_MOVE: Duration = Duration::from_millis(260);
