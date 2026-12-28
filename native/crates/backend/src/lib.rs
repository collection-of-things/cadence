//! The real [`Backend`]: coordinator, audio engine, library, lyrics, provider routes and phone
//! sync in this process, wired as the Electron app's `main.ts` and `ipc.ts` wire them.

mod graph;

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use cadence_coordinator::{AdapterRegistry, Coordinator, CoordinatorDeps, make_placeholder_adapter, provider_routes};
use cadence_engine::{AudioEngine, EngineOptions, active_output};
use cadence_library::{Library, LibraryDeps};
use cadence_lyrics::{LyricsDeps, LyricsService, ProviderLyrics, ProviderLyricsAnswer};
use cadence_music_app::LosslessApple;
use cadence_protocol::{
    AudioDevice, Backend, BackendEvent, CadenceError, CatalogPage, CatalogRequest, CoordinatorEvent, EqBand, EventSink, LibraryAlbum,
    LibraryArtist, LibraryCounts, LibraryQuery, LyricsRequest, LyricsResult, PlatformId, PlaybackCommand, PlaybackSnapshot, ProviderId,
    QueueState, RemoteStatus, Result, RouteAdapter, RouteCapabilities, RouteId, Task, TrackRef,
};
use cadence_providers::{ProviderHost, SidecarOptions};
use cadence_remote::{CommandFuture, RemoteConfig, RemoteDeps, RemoteHost, RemoteService};
use cadence_settings::SettingsStore;
use cadence_spotify::{CredentialSource, SpotifyAdapter, SpotifyDeps};
use futures_util::future::join_all;
use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::runtime::{Handle, Runtime};
use tokio::time::timeout;

use crate::graph::EngineGraph;

/// A hung provider page must not leave a search or a page loading forever.
const CATALOG_TIMEOUT: Duration = Duration::from_secs(30);
const SHUTDOWN_DEADLINE: Duration = Duration::from_millis(1000);
const PLATFORM_SECTION: &str = "platform";
const APPLE_SECTION: &str = "appleMusic";
/// Settings lists the routes in this order.
const ROUTE_ORDER: [RouteId; 4] = [RouteId::YoutubeMusic, RouteId::AppleMusickit, RouteId::SpotifyLibrespot, RouteId::SpotifyWeb];

pub struct BackendOptions {
    /// The profile, shared with the Electron app.
    pub data_dir: PathBuf,
    pub app_version: String,
    pub audio: EngineOptions,
    /// How to start the DRM sidecar; `None` leaves its routes unavailable.
    pub sidecar: Option<SidecarOptions>,
    pub spotify: CredentialSource,
    pub remote: RemoteConfig,
    /// The helper that plays Apple Music through the Music app; `None` leaves only the sidecar.
    pub music_bridge: Option<PathBuf>,
}

impl BackendOptions {
    /// What the app uses for a profile. Tests replace the parts that reach devices or the network.
    pub fn for_profile(data_dir: PathBuf, app_version: impl Into<String>) -> Self {
        Self {
            sidecar: SidecarOptions::discover(data_dir.clone()),
            data_dir,
            app_version: app_version.into(),
            audio: EngineOptions::default(),
            spotify: CredentialSource::default(),
            remote: RemoteConfig::default(),
            music_bridge: cadence_music_app::discover(),
        }
    }
}

pub struct CadenceBackend {
    runtime: Mutex<Option<Runtime>>,
    handle: Handle,
    store: Arc<SettingsStore>,
    registry: Arc<AdapterRegistry>,
    coordinator: Arc<Coordinator>,
    engine: Arc<AudioEngine>,
    library: Arc<Library>,
    lyrics: Arc<LyricsService>,
    providers: Arc<ProviderHost>,
    /// `None` where the Music app or its helper is missing.
    lossless: Option<Arc<LosslessApple>>,
    remote: Arc<RemoteService>,
    sink: Arc<Mutex<Option<EventSink>>>,
    spectrum: Arc<AtomicBool>,
    started: AtomicBool,
}

impl CadenceBackend {
    /// Open the profile and restore the paused queue. Opens no audio device, socket or child
    /// process; [`CadenceBackend::start`] does the work that can wait.
    pub fn open(options: BackendOptions) -> Result<Arc<Self>> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("cadence-backend")
            .thread_keep_alive(Duration::from_secs(5))
            .enable_all()
            .build()
            .map_err(|e| CadenceError::fatal(format!("Could not start the background runtime: {e}")))?;
        let handle = runtime.handle().clone();
        let store = Arc::new(SettingsStore::new(&options.data_dir));
        let library = Library::open(LibraryDeps { data_dir: options.data_dir.clone(), store: store.clone(), runtime: handle.clone() })?;

        let engine = AudioEngine::new(options.audio);
        let providers = ProviderHost::new(options.sidecar, handle.clone());
        let registry = Arc::new(AdapterRegistry::new());
        registry.register(engine.local_adapter());
        let mut lossless = None;
        let mut routes: Vec<Arc<dyn RouteAdapter>> = providers
            .adapters()
            .into_iter()
            .map(|adapter| match &options.music_bridge {
                Some(helper) if adapter.route() == RouteId::AppleMusickit => {
                    let enabled = apple_lossless(&store);
                    let route = LosslessApple::new(adapter, engine.clone(), handle.clone(), helper.clone(), enabled);
                    lossless = Some(route.clone());
                    route
                }
                _ => adapter,
            })
            .collect();
        routes.push(SpotifyAdapter::new(SpotifyDeps {
            graph: Arc::new(EngineGraph(engine.clone())),
            runtime: handle.clone(),
            data_dir: options.data_dir,
            credentials: options.spotify,
        }));
        routes.sort_by_key(|adapter| ROUTE_ORDER.iter().position(|route| *route == adapter.route()));
        for adapter in routes {
            registry.register(adapter);
        }
        for route in provider_routes() {
            if registry.get(route).is_none() {
                registry.register(make_placeholder_adapter(route));
            }
        }

        let coordinator = Coordinator::new(CoordinatorDeps { registry: registry.clone(), store: store.clone(), runtime: handle.clone() });
        let output_target = Arc::downgrade(&coordinator);
        engine.subscribe(Arc::new(move |event| {
            if let (Some(coordinator), Some(output)) = (output_target.upgrade(), active_output(event)) {
                coordinator.notify_output(output);
            }
        }));

        let remote = RemoteService::new_with_config(
            RemoteDeps {
                host: Arc::new(PhoneHost { coordinator: coordinator.clone(), library: library.clone() }),
                store: store.clone(),
                runtime: handle.clone(),
                host_name: cadence_system::host_name().unwrap_or_else(|| "this computer".into()),
                app_version: options.app_version.clone(),
            },
            options.remote,
        );
        let lyrics = Arc::new(LyricsService::new(LyricsDeps {
            app_version: options.app_version,
            provider: Some(Arc::new(CatalogLyrics(registry.clone()))),
            http: None,
            log: Some(Arc::new(|line| log::debug!("[lyrics] {line}"))),
        }));

        let backend = Arc::new(Self {
            runtime: Mutex::new(Some(runtime)),
            handle,
            store,
            registry,
            coordinator,
            engine,
            library,
            lyrics,
            providers,
            lossless,
            remote,
            sink: Arc::new(Mutex::new(None)),
            spectrum: Arc::new(AtomicBool::new(false)),
            started: AtomicBool::new(false),
        });
        backend.forward_events();
        backend.engine.set_spectrum_enabled(false);
        Ok(backend)
    }

    /// Watch and rescan the library folders and start phone sync if it is on. Call once the first
    /// frame is on screen.
    pub fn start(&self) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        let (library, remote) = (self.library.clone(), self.remote.clone());
        self.handle.spawn_blocking(move || library.start());
        self.handle.spawn(async move { remote.start_if_enabled().await });
    }

    /// Call `f` once when the terminal or the session asks this process to end, so the app can quit
    /// the normal way.
    pub fn on_terminate(&self, f: impl FnOnce() + Send + 'static) {
        self.handle.spawn(async move {
            if terminated().await.is_ok() {
                f();
            }
        });
    }

    fn forward_events(&self) {
        let (sink, spectrum, phones) = (self.sink.clone(), self.spectrum.clone(), Arc::downgrade(&self.remote));
        self.coordinator.subscribe(Arc::new(move |event| {
            if matches!(event, CoordinatorEvent::Fft(_)) {
                // A provider route sends its spectrum whether or not anyone listens.
                if !spectrum.load(Ordering::Relaxed) {
                    return;
                }
            } else if let Some(phones) = phones.upgrade() {
                phones.publish(&event);
            }
            emit(&sink, BackendEvent::Coordinator(event));
        }));
        let sink = self.sink.clone();
        self.library.subscribe(Arc::new(move |progress| emit(&sink, BackendEvent::Scan(progress))));
        let sink = self.sink.clone();
        self.remote.subscribe(Arc::new(move |status| emit(&sink, BackendEvent::Remote(status))));
    }

    fn adapter(&self, route: RouteId) -> Option<Arc<dyn RouteAdapter>> {
        self.registry.get(route)
    }

    fn with_library<T, F>(&self, call: impl FnOnce(Arc<Library>) -> F) -> Task<T>
    where
        F: Future<Output = Result<T>> + Send + 'static,
    {
        Box::pin(call(self.library.clone()))
    }

    fn with_remote<F>(&self, call: impl FnOnce(Arc<RemoteService>) -> F) -> Task<RemoteStatus>
    where
        F: Future<Output = Result<RemoteStatus>> + Send + 'static,
    {
        Box::pin(call(self.remote.clone()))
    }
}

#[cfg(unix)]
async fn terminated() -> std::io::Result<()> {
    use tokio::signal::unix::{SignalKind, signal};
    let (mut interrupt, mut terminate) = (signal(SignalKind::interrupt())?, signal(SignalKind::terminate())?);
    tokio::select! { _ = interrupt.recv() => {} _ = terminate.recv() => {} }
    Ok(())
}

#[cfg(not(unix))]
async fn terminated() -> std::io::Result<()> {
    tokio::signal::ctrl_c().await
}

fn emit(sink: &Mutex<Option<EventSink>>, event: BackendEvent) {
    let sink = sink.lock().clone();
    if let Some(sink) = sink {
        sink(event);
    }
}

fn active_platform(store: &SettingsStore) -> PlatformId {
    let section = store.load_section(PLATFORM_SECTION);
    let active = section.as_ref().and_then(|section| section.get("active")).cloned().unwrap_or(Value::Null);
    serde_json::from_value(active).unwrap_or(ProviderId::Local)
}

fn apple_lossless(store: &SettingsStore) -> bool {
    store.load_section(APPLE_SECTION).and_then(|section| section.get("lossless")?.as_bool()).unwrap_or(false)
}

async fn save_platform(store: Arc<SettingsStore>, platform: PlatformId) -> Result<()> {
    tokio::task::spawn_blocking(move || store.save_section(PLATFORM_SECTION, json!({ "active": platform })))
        .await
        .map_err(|e| CadenceError::new(e.to_string()))?
        .map_err(|e| CadenceError::new(format!("Could not save the platform: {e}")))
}

/// Apply the EQ to every engine and report only a failure of the route that is playing.
async fn apply_eq(bands: Vec<EqBand>, engine: Arc<AudioEngine>, routes: Vec<Arc<dyn RouteAdapter>>, active: Option<RouteId>) -> Result<()> {
    let playing = routes.iter().position(|adapter| Some(adapter.route()) == active);
    let (engine_result, route_results) =
        tokio::join!(engine.set_eq(bands.clone()), join_all(routes.iter().map(|adapter| adapter.set_eq(&bands))));
    match playing.and_then(|index| route_results.into_iter().nth(index)) {
        Some(result) => result,
        None => engine_result,
    }
}

/// What phone sync may reach.
struct PhoneHost {
    coordinator: Arc<Coordinator>,
    library: Arc<Library>,
}

impl RemoteHost for PhoneHost {
    fn snapshot(&self) -> PlaybackSnapshot {
        self.coordinator.snapshot()
    }

    fn queue(&self) -> Arc<QueueState> {
        self.coordinator.queue()
    }

    fn media_file(&self, track_id: &str) -> Option<PathBuf> {
        self.library.media_file(track_id)
    }

    fn artwork_file(&self, track_id: &str) -> Option<PathBuf> {
        self.library.artwork_file(track_id)
    }

    fn handle_command(&self, command: PlaybackCommand) -> CommandFuture {
        Box::pin(self.coordinator.handle_command(command))
    }
}

/// Apple Music is the only route with lyrics of its own.
struct CatalogLyrics(Arc<AdapterRegistry>);

#[async_trait]
impl ProviderLyrics for CatalogLyrics {
    async fn lyrics(&self, route: RouteId, catalog_id: &str) -> Result<Option<ProviderLyricsAnswer>> {
        if route.provider() != ProviderId::Apple {
            return Ok(None);
        }
        let Some(adapter) = self.0.get(route).filter(|adapter| adapter.features().catalog) else { return Ok(None) };
        match adapter.catalog(CatalogRequest::Lyrics { song_id: catalog_id.to_owned() }).await {
            Ok(page) => Ok(page.lyrics.filter(|text| !text.is_empty()).map(|text| ProviderLyricsAnswer { text, lines: page.lyrics_lines })),
            Err(error) if is_not_found(&error.message) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

/// Apple answers 404 for a song without lyrics: that is "none", not a failure.
fn is_not_found(message: &str) -> bool {
    message.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').any(|word| word == "404")
        || message.to_ascii_lowercase().contains("not found")
}

impl Backend for CadenceBackend {
    fn spawn(&self, task: Pin<Box<dyn Future<Output = ()> + Send + 'static>>) {
        self.handle.spawn(task);
    }

    fn subscribe(&self, sink: EventSink) {
        *self.sink.lock() = Some(sink);
    }

    fn set_spectrum_enabled(&self, enabled: bool) {
        self.spectrum.store(enabled, Ordering::Relaxed);
        self.engine.set_spectrum_enabled(enabled);
        self.providers.set_spectrum_enabled(enabled);
    }

    fn send_command(&self, command: PlaybackCommand) -> Task<()> {
        // While a phone owns playback, the player bar drives the phone.
        if self.remote.route_command(&command) {
            return Box::pin(async { Ok(()) });
        }
        Box::pin(self.coordinator.handle_command(command))
    }

    fn snapshot(&self) -> PlaybackSnapshot {
        self.coordinator.snapshot()
    }

    fn queue(&self) -> Arc<QueueState> {
        self.coordinator.queue()
    }

    fn capabilities(&self) -> Vec<RouteCapabilities> {
        self.coordinator.capabilities()
    }

    fn library_tracks(&self, query: LibraryQuery) -> Task<Vec<Arc<TrackRef>>> {
        self.with_library(|library| async move { library.tracks(query).await })
    }

    fn library_albums(&self, query: LibraryQuery) -> Task<Vec<Arc<LibraryAlbum>>> {
        self.with_library(|library| async move { library.albums(query).await })
    }

    fn library_artists(&self, query: LibraryQuery) -> Task<Vec<LibraryArtist>> {
        self.with_library(|library| async move { library.artists(query).await })
    }

    fn library_track(&self, id: String) -> Task<Option<Arc<TrackRef>>> {
        self.with_library(|library| async move { library.track(&id).await })
    }

    fn library_counts(&self) -> Task<LibraryCounts> {
        self.with_library(|library| async move { library.counts().await })
    }

    fn library_roots(&self) -> Vec<PathBuf> {
        self.library.roots()
    }

    fn library_add_roots(&self, paths: Vec<PathBuf>) -> Task<()> {
        self.with_library(|library| async move { library.add_roots(paths).await })
    }

    fn library_rescan(&self) -> Task<()> {
        self.with_library(|library| async move { library.rescan().await })
    }

    fn library_remove_roots(&self, paths: Vec<PathBuf>) -> Task<()> {
        self.with_library(|library| async move { library.remove_roots(paths).await })
    }

    fn library_import_lyrics(&self, track_id: String, file: PathBuf) -> Task<Arc<TrackRef>> {
        self.with_library(|library| async move { library.import_lyrics(&track_id, &file).await })
    }

    fn library_set_lyrics_offset(&self, track_id: String, offset_ms: f64) -> Task<Arc<TrackRef>> {
        self.with_library(|library| async move { library.set_lyrics_offset(&track_id, offset_ms).await })
    }

    fn set_eq(&self, bands: Vec<EqBand>) -> Task<()> {
        let routes = self.registry.all().into_iter().filter(|a| a.route() != RouteId::Local && a.features().eq).collect();
        Box::pin(apply_eq(bands, self.engine.clone(), routes, self.coordinator.active_route()))
    }

    fn list_devices(&self) -> Task<Vec<AudioDevice>> {
        let engine = self.engine.clone();
        Box::pin(async move { engine.list_devices().await })
    }

    fn set_device(&self, name: Option<String>) -> Task<()> {
        let engine = self.engine.clone();
        Box::pin(async move { engine.set_device(name).await })
    }

    fn apple_lossless(&self) -> Option<bool> {
        self.lossless.as_ref().map(|route| route.enabled())
    }

    fn set_apple_lossless(&self, enabled: bool) -> Task<()> {
        let (route, store) = (self.lossless.clone(), self.store.clone());
        Box::pin(async move {
            let Some(route) = route else { return Ok(()) };
            route.set_enabled(enabled);
            tokio::task::spawn_blocking(move || store.save_section(APPLE_SECTION, json!({ "lossless": enabled })))
                .await
                .map_err(|e| CadenceError::new(e.to_string()))?
                .map_err(|e| CadenceError::new(format!("Could not save the setting: {e}")))
        })
    }

    fn sign_in(&self, route: RouteId) -> Task<()> {
        let adapter = self.adapter(route).filter(|adapter| adapter.features().sign_in);
        Box::pin(async move {
            match adapter {
                Some(adapter) => adapter.sign_in().await,
                None => Err(CadenceError::fatal(format!("route \"{route}\" has no sign-in flow"))),
            }
        })
    }

    fn sign_out(&self, route: RouteId) -> Task<()> {
        let adapter = self.adapter(route).filter(|adapter| adapter.features().sign_out);
        let store = self.store.clone();
        Box::pin(async move {
            let Some(adapter) = adapter else {
                return Err(CadenceError::fatal(format!("sign-out is not available for route \"{route}\"")));
            };
            adapter.sign_out().await?;
            // Signing out of the active provider drops the platform back to local.
            if active_platform(&store) == route.provider() {
                save_platform(store, ProviderId::Local).await?;
            }
            Ok(())
        })
    }

    fn platform(&self) -> PlatformId {
        active_platform(&self.store)
    }

    fn set_platform(&self, platform: PlatformId) -> Task<()> {
        Box::pin(save_platform(self.store.clone(), platform))
    }

    fn catalog(&self, route: RouteId, request: CatalogRequest) -> Task<CatalogPage> {
        let adapter = self.adapter(route).filter(|adapter| adapter.features().catalog);
        Box::pin(async move {
            let Some(adapter) = adapter else {
                return Err(CadenceError::fatal(format!("catalog is not available for route \"{route}\"")));
            };
            timeout(CATALOG_TIMEOUT, adapter.catalog(request)).await.map_err(|_| CadenceError::new("That took too long to load."))?
        })
    }

    fn search_provider(&self, route: RouteId, text: String) -> Task<Vec<Arc<TrackRef>>> {
        let adapter = self.adapter(route).filter(|adapter| adapter.features().search);
        Box::pin(async move {
            let Some(adapter) = adapter else {
                return Err(CadenceError::fatal(format!("search is not available for route \"{route}\"")));
            };
            timeout(CATALOG_TIMEOUT, adapter.search(&text)).await.map_err(|_| CadenceError::new("The search took too long."))?
        })
    }

    fn find_lyrics(&self, request: LyricsRequest) -> Task<Option<LyricsResult>> {
        let lyrics = self.lyrics.clone();
        Box::pin(async move { lyrics.find(request).await })
    }

    fn remote_status(&self) -> RemoteStatus {
        self.remote.status()
    }

    fn remote_set_enabled(&self, enabled: bool) -> Task<RemoteStatus> {
        self.with_remote(|remote| async move { remote.set_enabled(enabled).await })
    }

    fn remote_start_pairing(&self) -> Task<RemoteStatus> {
        self.with_remote(|remote| async move { remote.start_pairing().await })
    }

    fn remote_cancel_pairing(&self) -> Task<RemoteStatus> {
        self.with_remote(|remote| async move { remote.cancel_pairing().await })
    }

    fn remote_revoke(&self, device_id: String) -> Task<RemoteStatus> {
        self.with_remote(|remote| async move { remote.revoke(&device_id).await })
    }

    fn remote_handoff(&self, device_id: String) -> Task<RemoteStatus> {
        self.with_remote(|remote| async move { remote.handoff(&device_id).await })
    }

    fn remote_reclaim(&self) -> Task<RemoteStatus> {
        self.with_remote(|remote| async move { remote.reclaim().await })
    }

    fn shutdown(&self) {
        let Some(runtime) = self.runtime.lock().take() else { return };
        self.coordinator.flush();
        self.remote.shutdown();
        let adapters = self.registry.all();
        let engine = self.engine.clone();
        // A stalled provider must not keep the app running.
        let _ = runtime.block_on(async {
            timeout(SHUTDOWN_DEADLINE, async {
                let silence = tokio::task::spawn_blocking(move || engine.shutdown());
                let (_, silenced) = tokio::join!(join_all(adapters.iter().map(|adapter| adapter.dispose())), silence);
                silenced
            })
            .await
        });
        // The sidecar also ends by itself once this process is gone.
        self.providers.shutdown();
        runtime.shutdown_background();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_protocol::{AdapterFeatures, AdapterSink, PlaybackLease, QueueItem};

    struct EqRoute {
        route: RouteId,
        fails: bool,
        applied: Mutex<Vec<EqBand>>,
    }

    impl EqRoute {
        fn new(route: RouteId, fails: bool) -> Arc<Self> {
            Arc::new(Self { route, fails, applied: Mutex::new(Vec::new()) })
        }
    }

    #[async_trait]
    impl RouteAdapter for EqRoute {
        fn route(&self) -> RouteId {
            self.route
        }
        fn features(&self) -> AdapterFeatures {
            AdapterFeatures { eq: true, ..Default::default() }
        }
        fn set_event_sink(&self, _: AdapterSink) {}
        async fn capabilities(&self) -> RouteCapabilities {
            unreachable!()
        }
        async fn prepare(&self, _: Option<&QueueItem>) -> Result<()> {
            Ok(())
        }
        async fn play(&self, _: &QueueItem, _: &PlaybackLease, _: Option<f64>) -> Result<()> {
            Ok(())
        }
        async fn pause(&self, _: &PlaybackLease) -> Result<()> {
            Ok(())
        }
        async fn resume(&self, _: &PlaybackLease) -> Result<()> {
            Ok(())
        }
        async fn stop(&self, _: &PlaybackLease) -> Result<()> {
            Ok(())
        }
        async fn seek(&self, _: &PlaybackLease, _: f64) -> Result<()> {
            Ok(())
        }
        async fn set_volume(&self, _: f64) -> Result<()> {
            Ok(())
        }
        async fn set_eq(&self, bands: &[EqBand]) -> Result<()> {
            *self.applied.lock() = bands.to_vec();
            if self.fails { Err(CadenceError::new(format!("{} failed", self.route))) } else { Ok(()) }
        }
    }

    #[tokio::test]
    async fn the_equalizer_reaches_every_route_and_only_the_playing_one_can_fail_the_call() {
        let engine = AudioEngine::new(EngineOptions { null_sink: true, ..Default::default() });
        let (apple, youtube) = (EqRoute::new(RouteId::AppleMusickit, true), EqRoute::new(RouteId::YoutubeMusic, false));
        let bands = vec![EqBand { freq_hz: 60.0, gain_db: 4.0 }];
        let apply = |active| {
            let routes: Vec<Arc<dyn RouteAdapter>> = vec![apple.clone(), youtube.clone()];
            apply_eq(bands.clone(), engine.clone(), routes, active)
        };
        assert!(apply(None).await.is_ok());
        assert_eq!((apple.applied.lock().len(), youtube.applied.lock().len()), (1, 1));
        assert!(apply(Some(RouteId::YoutubeMusic)).await.is_ok());
        assert!(apply(Some(RouteId::Local)).await.is_ok());
        assert_eq!(apply(Some(RouteId::AppleMusickit)).await.unwrap_err().message, "apple-musickit failed");
        engine.shutdown();
    }

    #[test]
    fn a_missing_lyrics_answer_is_told_apart_from_a_failure() {
        assert!(is_not_found("Apple Music request failed: 404"));
        assert!(is_not_found("Resource Not Found"));
        assert!(!is_not_found("Apple Music request failed: 500 (id 14042)"));
    }
}
