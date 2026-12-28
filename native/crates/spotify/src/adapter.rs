use std::path::PathBuf;
use std::sync::{Arc, Weak};

use async_trait::async_trait;
use cadence_protocol::{
    AdapterEvent, AdapterFeatures, AdapterSink, AudioCapabilities, BitDepth, CadenceError, CatalogCollection, CatalogEntry,
    CatalogEntryKind, CatalogPage, CatalogRequest, CatalogSection, PlaybackCapabilities, PlaybackEngine, PlaybackLease, PlaybackStatus,
    QueueItem, Result, RouteAdapter, RouteCapabilities, RouteId, RouteState, TrackSource, Tri, VisualsCapabilities, VisualsKind,
};
use parking_lot::Mutex;

use crate::backend::{
    AuthChoice, CODE_SESSION_LOST, CODE_TRACK_UNAVAILABLE, SessionEvent, SharedPcmWriter, SpotifyBackendFactory, SpotifyPlayerControl,
    SpotifySession, session_lost_error, unauthenticated_error,
};
use crate::catalog_convert::{
    TRACK_HYDRATION_LIMIT, album_container, album_section, artist_section, catalog_artist, empty_page, library_playlist_container,
    playlist_container, playlist_section, song_section, track_ref, unavailable_page,
};
use crate::credentials::{CredentialSource, SuppliedCredentials};
use crate::graph::{PcmEvent, PcmGraph, PcmSpec};

const QUALITY_CEILING: &str = "Ogg Vorbis 320kbps (Premium)";
const DETAIL_NO_CREDENTIALS: &str = "No Spotify credentials configured.";
const DETAIL_NOT_RUNNING: &str = "librespot not running yet.";
const DETAIL_KEY_REFUSED: &str = "Spotify refused the audio key. The web route is offered as a fallback.";
const DETAIL_PREMIUM: &str = "Spotify Premium is required for this route.";
const DETAIL_SESSION_LOST: &str = "Spotify session lost; sign in again if it does not reconnect.";

#[async_trait]
pub(crate) trait SignInFlow: Send + Sync {
    async fn access_token(&self) -> Result<String>;
}

#[derive(Default)]
struct MutableState {
    session: Option<Arc<dyn SpotifySession>>,
    generation: i64,
    queue_id: Option<Arc<str>>,
    track_uri: Option<String>,
    key_refused: bool,
    premium_required: bool,
    session_lost: bool,
}

pub(crate) struct AdapterShared {
    graph: Arc<dyn PcmGraph>,
    data_dir: PathBuf,
    credential_source: CredentialSource,
    factory: Arc<dyn SpotifyBackendFactory>,
    sign_in_flow: Arc<dyn SignInFlow>,
    pcm: SharedPcmWriter,
    sink: Mutex<Option<AdapterSink>>,
    state: Mutex<MutableState>,
    connect_lock: tokio::sync::Mutex<()>,
    this: Mutex<Weak<AdapterShared>>,
}

impl AdapterShared {
    fn emit(&self, event: AdapterEvent) {
        let sink = self.sink.lock().clone();
        if let Some(sink) = sink {
            sink(event);
        }
    }

    fn credentials_file(&self) -> PathBuf {
        self.data_dir.join("credentials.json")
    }

    fn cached_credentials_exist(&self) -> bool {
        std::fs::metadata(self.credentials_file()).is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0)
    }

    async fn resolve_credentials(&self) -> Result<Option<AuthChoice>> {
        let supplied = match &self.credential_source {
            CredentialSource::Environment => CredentialSource::environment_credentials(),
            CredentialSource::Cache => None,
            CredentialSource::EnvironmentThenCache => CredentialSource::environment_credentials(),
            CredentialSource::Supplied(credentials) => Some(credentials.clone()),
            CredentialSource::Provider(provider) => provider.credentials().await?,
            CredentialSource::None => None,
        };

        if let Some(credentials) = supplied.filter(|credentials| !credentials.is_empty()) {
            return Ok(Some(auth_from_supplied(credentials)));
        }

        let may_use_cache = matches!(self.credential_source, CredentialSource::Cache | CredentialSource::EnvironmentThenCache);
        if may_use_cache && self.cached_credentials_exist() {
            return Ok(Some(AuthChoice::Cached));
        }
        Ok(None)
    }

    fn current_session(&self) -> Option<Arc<dyn SpotifySession>> {
        self.state.lock().session.clone()
    }

    async fn ensure_session(&self, auth_override: Option<AuthChoice>) -> Result<Arc<dyn SpotifySession>> {
        let _guard = self.connect_lock.lock().await;

        if let Some(session) = self.current_session() {
            if !session.is_invalid() {
                return Ok(session);
            }
            self.state.lock().session = None;
            session.shutdown().await;
        }

        let auth = match auth_override {
            Some(auth) => Some(auth),
            None => self.resolve_credentials().await?,
        }
        .ok_or_else(unauthenticated_error)?;

        let weak = self.this.lock().clone();
        let listener: crate::backend::SessionListener = Arc::new(move |event| {
            if let Some(shared) = weak.upgrade() {
                handle_session_event(&shared, event);
            }
        });

        let session = self.factory.connect(auth, self.pcm.clone(), listener).await.inspect_err(|error| {
            if error.code.as_deref() == Some(crate::backend::CODE_PREMIUM_REQUIRED) {
                self.state.lock().premium_required = true;
                self.emit(AdapterEvent::CapabilitiesChanged);
            }
        })?;

        {
            let mut state = self.state.lock();
            state.session_lost = false;
            state.premium_required = false;
            state.session = Some(session.clone());
        }
        self.emit(AdapterEvent::CapabilitiesChanged);
        Ok(session)
    }

    async fn close_session(&self) {
        let session = self.state.lock().session.take();
        if let Some(session) = session {
            session.shutdown().await;
        }
    }

    fn current_player(&self) -> Result<Arc<dyn SpotifyPlayerControl>> {
        let session = self.current_session().ok_or_else(session_lost_error)?;
        if session.is_invalid() {
            return Err(session_lost_error());
        }
        session.player()
    }

    fn generation_matches(&self, lease: &PlaybackLease) -> bool {
        self.state.lock().generation == lease.generation_id
    }
}

fn auth_from_supplied(credentials: SuppliedCredentials) -> AuthChoice {
    if let Some(token) = credentials.access_token {
        AuthChoice::AccessToken(token)
    } else {
        AuthChoice::UsernamePassword {
            username: credentials.username.unwrap_or_default(),
            password: credentials.password.unwrap_or_default(),
        }
    }
}

/// Spotify route backed by librespot in process.
pub struct SpotifyAdapter {
    shared: Arc<AdapterShared>,
}

impl SpotifyAdapter {
    pub fn new(deps: crate::SpotifyDeps) -> Arc<Self> {
        let factory = Arc::new(crate::real::LibrespotBackendFactory::new(deps.runtime.clone(), deps.data_dir.clone()));
        let sign_in_flow = Arc::new(crate::real::LibrespotSignInFlow);
        Self::with_parts(deps.graph, deps.data_dir, deps.credentials, factory, sign_in_flow)
    }

    pub(crate) fn with_parts(
        graph: Arc<dyn PcmGraph>,
        data_dir: PathBuf,
        credentials: CredentialSource,
        factory: Arc<dyn SpotifyBackendFactory>,
        sign_in_flow: Arc<dyn SignInFlow>,
    ) -> Arc<Self> {
        let shared = Arc::new(AdapterShared {
            graph,
            data_dir,
            credential_source: credentials,
            factory,
            sign_in_flow,
            pcm: SharedPcmWriter::default(),
            sink: Mutex::new(None),
            state: Mutex::new(MutableState::default()),
            connect_lock: tokio::sync::Mutex::new(()),
            this: Mutex::new(Weak::new()),
        });
        *shared.this.lock() = Arc::downgrade(&shared);

        let weak = Arc::downgrade(&shared);
        shared.graph.subscribe(Arc::new(move |event| {
            if let Some(shared) = weak.upgrade() {
                handle_pcm_event(&shared, event);
            }
        }));

        Arc::new(Self { shared })
    }

    async fn hydrate_tracks(
        session: &Arc<dyn SpotifySession>,
        uris: impl IntoIterator<Item = String>,
        limit: usize,
    ) -> Result<(Vec<Arc<cadence_protocol::TrackRef>>, bool)> {
        let mut all = uris.into_iter();
        let mut tracks = Vec::new();
        let mut truncated = false;
        for uri in all.by_ref() {
            if tracks.len() >= limit {
                truncated = true;
                break;
            }
            let meta = session.track(&uri).await?;
            tracks.push(track_ref(&meta));
        }
        if all.next().is_some() {
            truncated = true;
        }
        Ok((tracks, truncated))
    }
}

fn handle_pcm_event(shared: &AdapterShared, event: PcmEvent) {
    let outgoing = {
        let state = shared.state.lock();
        match event {
            PcmEvent::Position { generation_id, position_ms, at_ms } if generation_id == state.generation => {
                Some(AdapterEvent::Position { position_ms, at_ms, generation_id })
            }
            PcmEvent::TrackEnded { generation_id, queue_id } if generation_id == state.generation => {
                Some(AdapterEvent::Ended { generation_id, queue_id, gapless: None, continues: None })
            }
            PcmEvent::Error { generation_id, message, retriable } => {
                if generation_id.is_some_and(|generation| generation != state.generation) {
                    None
                } else {
                    Some(AdapterEvent::Error { message, retriable, code: None })
                }
            }
            _ => None,
        }
    };
    if let Some(event) = outgoing {
        shared.emit(event);
    }
}

fn handle_session_event(shared: &AdapterShared, event: SessionEvent) {
    enum Action {
        None,
        EndPcm,
    }

    let mut action = Action::None;
    let mut capabilities_changed = false;
    let outgoing = {
        let mut state = shared.state.lock();
        let current_instance = state.session.as_ref().map(|session| session.instance_id());
        let current_generation = state.generation;
        let current_track = state.track_uri.clone();
        let current_queue = state.queue_id.clone();

        let valid_instance = match &event {
            SessionEvent::Loading { instance, .. }
            | SessionEvent::Playing { instance, .. }
            | SessionEvent::Paused { instance, .. }
            | SessionEvent::EndOfTrack { instance, .. }
            | SessionEvent::Stopped { instance, .. }
            | SessionEvent::Unavailable { instance, .. }
            | SessionEvent::Position { instance, .. }
            | SessionEvent::Lost { instance } => current_instance == Some(*instance),
        };
        if !valid_instance {
            None
        } else {
            let track_matches = |track_uri: &str| current_track.as_deref() == Some(track_uri);
            match event {
                SessionEvent::Loading { track_uri, .. } if track_matches(&track_uri) => {
                    Some(AdapterEvent::State { status: PlaybackStatus::Loading, generation_id: current_generation, terminal: None })
                }
                SessionEvent::Playing { track_uri, .. } if track_matches(&track_uri) => {
                    Some(AdapterEvent::State { status: PlaybackStatus::Playing, generation_id: current_generation, terminal: None })
                }
                SessionEvent::Paused { track_uri, .. } if track_matches(&track_uri) => {
                    Some(AdapterEvent::State { status: PlaybackStatus::Paused, generation_id: current_generation, terminal: None })
                }
                // librespot's position events reflect decoder progress ahead of the PCM
                // feed, staging ring, and hardware output buffer. EngineGraph's
                // PcmEvent::Position tracks actual audible playout and is the sole clock.
                SessionEvent::Position { .. } => None,
                SessionEvent::EndOfTrack { track_uri, .. } if track_matches(&track_uri) => {
                    action = Action::EndPcm;
                    None
                }
                SessionEvent::Stopped { track_uri, .. } if track_matches(&track_uri) => {
                    Some(AdapterEvent::State { status: PlaybackStatus::Stopped, generation_id: current_generation, terminal: None })
                }
                SessionEvent::Unavailable { track_uri, .. } if track_matches(&track_uri) => Some(AdapterEvent::Error {
                    message: "Spotify could not load this track.".into(),
                    retriable: false,
                    code: Some(CODE_TRACK_UNAVAILABLE.into()),
                }),
                SessionEvent::Lost { .. } => {
                    state.session_lost = true;
                    capabilities_changed = true;
                    Some(AdapterEvent::Error { message: DETAIL_SESSION_LOST.into(), retriable: true, code: Some(CODE_SESSION_LOST.into()) })
                }
                _ => None,
            }
            .map(|event| {
                if let AdapterEvent::Ended { generation_id, queue_id, gapless, continues } = event {
                    AdapterEvent::Ended { generation_id, queue_id: queue_id.or(current_queue.clone()), gapless, continues }
                } else {
                    event
                }
            })
        }
    };

    if matches!(action, Action::EndPcm) {
        shared.pcm.end_current();
    }
    if let Some(event) = outgoing {
        shared.emit(event);
    }
    if capabilities_changed {
        shared.emit(AdapterEvent::CapabilitiesChanged);
    }
}

fn track_uri_for(item: &QueueItem) -> Result<String> {
    match &item.track.source {
        TrackSource::Provider { provider_item_id, uri, .. } => {
            Ok(uri.clone().unwrap_or_else(|| format!("spotify:track:{provider_item_id}")))
        }
        TrackSource::File { .. } => Err(CadenceError::fatal("not a provider track")),
    }
}

async fn limited_uris(session: &Arc<dyn SpotifySession>, uris: &[String], limit: usize) -> Result<Vec<Arc<cadence_protocol::TrackRef>>> {
    let (tracks, _) = SpotifyAdapter::hydrate_tracks(session, uris.iter().take(limit).cloned(), limit).await?;
    Ok(tracks)
}

#[async_trait]
impl RouteAdapter for SpotifyAdapter {
    fn route(&self) -> RouteId {
        RouteId::SpotifyLibrespot
    }

    fn features(&self) -> AdapterFeatures {
        AdapterFeatures {
            prefetch: true,
            fidelity_mode: false,
            replay_gain: false,
            eq: false,
            search: true,
            catalog: true,
            sign_in: true,
            sign_out: true,
            restore_after_engine_restart: false,
        }
    }

    fn set_event_sink(&self, sink: AdapterSink) {
        *self.shared.sink.lock() = Some(sink);
    }

    async fn capabilities(&self) -> RouteCapabilities {
        let credentials = self.shared.resolve_credentials().await.ok().flatten().is_some();
        let (backend_unavailable, key_refused, premium_required, session_lost, connected) = {
            let state = self.shared.state.lock();
            (
                self.shared.factory.availability_detail(),
                state.key_refused,
                state.premium_required,
                state.session_lost,
                state.session.as_ref().is_some_and(|session| !session.is_invalid()),
            )
        };

        let platform_available = backend_unavailable.is_none();
        let (state, detail) = if let Some(unavailable) = backend_unavailable {
            (RouteState::Unavailable, Some(unavailable))
        } else if !credentials {
            (RouteState::Unauthenticated, Some(DETAIL_NO_CREDENTIALS.into()))
        } else if premium_required {
            (RouteState::Degraded, Some(DETAIL_PREMIUM.into()))
        } else if session_lost {
            (RouteState::Error, Some(DETAIL_SESSION_LOST.into()))
        } else if key_refused {
            (RouteState::Degraded, Some(DETAIL_KEY_REFUSED.into()))
        } else if connected {
            (RouteState::Ready, None)
        } else {
            (RouteState::Degraded, Some(DETAIL_NOT_RUNNING.into()))
        };

        RouteCapabilities {
            route: self.route(),
            state,
            state_detail: detail,
            playback: PlaybackCapabilities {
                engine: if platform_available { PlaybackEngine::NativePcm } else { PlaybackEngine::None },
                can_play: platform_available,
                can_pause: true,
                can_seek: true,
                can_next_previous: true,
                gapless: Tri::Unknown,
                exclusive_output: Tri::No,
            },
            audio: AudioCapabilities {
                pcm_access: if platform_available { Tri::Yes } else { Tri::Unknown },
                eq: if platform_available { Tri::Yes } else { Tri::Unknown },
                replay_gain: Tri::Unknown,
                quality_ceiling: Some(QUALITY_CEILING.into()),
            },
            visuals: VisualsCapabilities { kind: if platform_available { VisualsKind::PcmFft } else { VisualsKind::Ambient } },
            can_sign_out: credentials,
            account_id: None,
            signing_in: false,
            ad_playing: false,
            notes: vec![
                "Premium account required; decoded PCM feeds the shared Rust graph (EQ + real FFT).".into(),
                "Playback is started directly by Spotify track URI; no Connect device or Web API token is required.".into(),
                "Login can succeed while the audio key is refused — reported as a distinct failure.".into(),
                "Spotify web player route remains as a fallback.".into(),
            ],
        }
    }

    async fn prepare(&self, item: Option<&QueueItem>) -> Result<()> {
        if let Some(item) = item {
            track_uri_for(item)?;
        }
        self.shared.ensure_session(None).await.map(|_| ())
    }

    async fn play(&self, item: &QueueItem, lease: &PlaybackLease, position_ms: Option<f64>) -> Result<()> {
        let track_uri = track_uri_for(item)?;
        let session = self.shared.ensure_session(None).await?;
        match session.check_track_key(&track_uri).await {
            Ok(()) => {
                if self.shared.state.lock().key_refused {
                    self.shared.state.lock().key_refused = false;
                    self.shared.emit(AdapterEvent::CapabilitiesChanged);
                }
            }
            Err(error) => {
                if error.code.as_deref() == Some(crate::backend::CODE_AUDIO_KEY_REFUSED) {
                    self.shared.state.lock().key_refused = true;
                    self.shared.emit(AdapterEvent::CapabilitiesChanged);
                }
                return Err(error);
            }
        }

        if let Some(mut old) = self.shared.pcm.take() {
            old.abort();
        }
        {
            let mut state = self.shared.state.lock();
            state.generation = lease.generation_id;
            state.queue_id = Some(item.queue_id.clone());
            state.track_uri = Some(track_uri.clone());
        }

        let position = position_ms.unwrap_or(0.0).max(0.0).round() as u32;
        let writer = self
            .shared
            .graph
            .open_stream(PcmSpec {
                queue_id: item.queue_id.clone(),
                generation_id: lease.generation_id,
                sample_rate_hz: 44_100,
                channels: 2,
                bit_depth: BitDepth::Bits(16),
                position_ms: u64::from(position),
            })
            .await?;
        if let Some(mut old) = self.shared.pcm.install(writer) {
            old.abort();
        }

        let player = session.player()?;
        player.load(&track_uri, true, position).inspect_err(|_| {
            self.shared.pcm.abort_current();
        })?;

        self.shared.emit(AdapterEvent::Started {
            generation_id: lease.generation_id,
            duration_ms: Some(item.track.duration_ms),
            queue_id: None,
            promoted: None,
        });
        Ok(())
    }

    async fn pause(&self, lease: &PlaybackLease) -> Result<()> {
        if !self.shared.generation_matches(lease) {
            return Ok(());
        }
        let player = self.shared.current_player()?;
        player.pause()?;
        self.shared.graph.pause(lease.generation_id).await
    }

    async fn resume(&self, lease: &PlaybackLease) -> Result<()> {
        if !self.shared.generation_matches(lease) {
            return Ok(());
        }
        self.shared.graph.play(lease.generation_id).await?;
        self.shared.current_player()?.play()
    }

    async fn stop(&self, lease: &PlaybackLease) -> Result<()> {
        if !self.shared.generation_matches(lease) {
            return Ok(());
        }
        if let Some(session) = self.shared.current_session()
            && let Ok(player) = session.player()
        {
            let _ = player.stop();
        }
        self.shared.pcm.end_current();
        self.shared.graph.stop(lease.generation_id).await
    }

    async fn seek(&self, lease: &PlaybackLease, position_ms: f64) -> Result<()> {
        if !self.shared.generation_matches(lease) {
            return Ok(());
        }
        let position = position_ms.max(0.0).round() as u32;
        let queue_id = self.shared.state.lock().queue_id.clone();
        // Flush stale buffered PCM and re-anchor EngineGraph's audible playout clock
        // at the seek target before asking librespot to seek.
        if let Some(queue_id) = queue_id {
            if let Some(mut old) = self.shared.pcm.take() {
                old.abort();
            }
            let writer = self
                .shared
                .graph
                .open_stream(PcmSpec {
                    queue_id,
                    generation_id: lease.generation_id,
                    sample_rate_hz: 44_100,
                    channels: 2,
                    bit_depth: BitDepth::Bits(16),
                    position_ms: u64::from(position),
                })
                .await?;
            if let Some(mut old) = self.shared.pcm.install(writer) {
                old.abort();
            }
        }
        self.shared.current_player()?.seek(position)
    }

    async fn set_volume(&self, volume: f64) -> Result<()> {
        self.shared.graph.set_volume(volume).await
    }

    async fn prefetch(&self, item: &QueueItem) -> Result<bool> {
        let track_uri = track_uri_for(item)?;
        let session = self.shared.ensure_session(None).await?;
        session.player()?.preload(&track_uri)?;
        // librespot only warms the decoder; it does not arm an automatic handoff.
        Ok(false)
    }

    async fn clear_prefetch(&self) -> Result<()> {
        // librespot exposes preload but no cancellation command. A stale preload is
        // inert until a matching load asks for it, so there is nothing audible to clear.
        Ok(())
    }

    async fn release_idle(&self) -> Result<()> {
        self.shared.close_session().await;
        self.shared.emit(AdapterEvent::CapabilitiesChanged);
        Ok(())
    }

    async fn search(&self, text: &str) -> Result<Vec<Arc<cadence_protocol::TrackRef>>> {
        let query = text.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let session = self.shared.ensure_session(None).await?;
        let results = session
            .search_catalog(crate::backend::SearchCatalogRequest {
                query: query.into(),
                songs: true,
                limit: 20,
                ..crate::backend::SearchCatalogRequest::default()
            })
            .await?;
        Ok(results.tracks.iter().map(track_ref).collect())
    }

    async fn catalog(&self, request: CatalogRequest) -> Result<CatalogPage> {
        match request {
            CatalogRequest::Search { text, types, limit, offset } => {
                let query = text.trim();
                if query.is_empty() {
                    return Ok(empty_page(Some("Search".into())));
                }
                let all = types.as_ref().is_none_or(Vec::is_empty);
                let wants = |kind| all || types.as_ref().is_some_and(|types| types.contains(&kind));
                let session = self.shared.ensure_session(None).await?;
                let result = session
                    .search_catalog(crate::backend::SearchCatalogRequest {
                        query: query.into(),
                        songs: wants(CatalogEntryKind::Song),
                        albums: wants(CatalogEntryKind::Album),
                        artists: wants(CatalogEntryKind::Artist),
                        playlists: wants(CatalogEntryKind::Playlist),
                        limit: limit.unwrap_or(20).clamp(1, 50),
                        offset: offset.unwrap_or(0),
                    })
                    .await?;
                let mut sections = Vec::new();
                if let Some(section) = song_section("songs", "Songs", result.tracks.iter().map(track_ref).collect()) {
                    sections.push(section);
                }
                if let Some(section) = album_section("albums", "Albums", result.albums.iter().map(album_container).collect()) {
                    sections.push(section);
                }
                if let Some(section) = artist_section("artists", "Artists", result.artists.iter().map(catalog_artist).collect()) {
                    sections.push(section);
                }
                if let Some(section) = playlist_section("playlists", "Playlists", result.playlists.iter().map(playlist_container).collect())
                {
                    sections.push(section);
                }
                Ok(CatalogPage {
                    title: Some(format!("Search: {query}")),
                    sections,
                    next_offset: result.next_offset,
                    ..CatalogPage::default()
                })
            }
            CatalogRequest::Album { id, .. } => {
                let session = self.shared.ensure_session(None).await?;
                let album = session.album(&id).await?;
                let tracks = limited_uris(&session, &album.track_uris, TRACK_HYDRATION_LIMIT).await?;
                let mut page = CatalogPage {
                    title: Some(album.title.clone()),
                    subtitle: album.artists.first().map(|artist| artist.name.clone()),
                    artwork: album.artwork.clone(),
                    truncated: album.track_uris.len() > TRACK_HYDRATION_LIMIT,
                    ..CatalogPage::default()
                };
                if let Some(section) = song_section("tracks", "Tracks", tracks) {
                    page.sections.push(section);
                }
                Ok(page)
            }
            CatalogRequest::Playlist { id, .. } | CatalogRequest::LibraryDetail { collection: CatalogCollection::Playlists, id, .. } => {
                let session = self.shared.ensure_session(None).await?;
                let playlist = session.playlist(&id).await?;
                let tracks = limited_uris(&session, &playlist.track_uris, TRACK_HYDRATION_LIMIT).await?;
                let mut page = CatalogPage {
                    title: Some(playlist.title.clone()),
                    subtitle: playlist.owner.clone(),
                    artwork: playlist.artwork.clone(),
                    truncated: playlist.track_uris.len() > TRACK_HYDRATION_LIMIT,
                    ..CatalogPage::default()
                };
                if let Some(section) = song_section("tracks", "Tracks", tracks) {
                    page.sections.push(section);
                }
                Ok(page)
            }
            CatalogRequest::Artist { id } => {
                let session = self.shared.ensure_session(None).await?;
                let artist = session.artist(&id).await?;
                let top_tracks = limited_uris(&session, &artist.top_track_uris, 10).await?;
                let mut albums = Vec::new();
                for uri in artist.album_uris.iter().take(10) {
                    albums.push(album_container(&session.album(uri).await?));
                }
                let mut singles = Vec::new();
                for uri in artist.single_uris.iter().take(10) {
                    singles.push(album_container(&session.album(uri).await?));
                }
                let mut sections = Vec::new();
                if let Some(section) = song_section("artist-top-songs", "Top Songs", top_tracks) {
                    sections.push(section);
                }
                if let Some(section) = album_section("artist-full-albums", "Albums", albums) {
                    sections.push(section);
                }
                if let Some(section) = album_section("artist-singles", "Singles & EPs", singles) {
                    sections.push(section);
                }
                Ok(CatalogPage { title: Some(artist.name.clone()), artwork: artist.artwork.clone(), sections, ..CatalogPage::default() })
            }
            CatalogRequest::Library { collection: CatalogCollection::Playlists, offset, limit } => {
                let session = self.shared.ensure_session(None).await?;
                let page = session.library_playlists(offset.unwrap_or(0), limit.unwrap_or(50).clamp(1, 120)).await?;
                let playlists = page.playlists.iter().map(library_playlist_container).collect();
                let sections = playlist_section("playlists", "Playlists", playlists).into_iter().collect();
                Ok(CatalogPage { title: Some("Playlists".into()), sections, next_offset: page.next_offset, ..CatalogPage::default() })
            }
            CatalogRequest::Library { collection, .. } => Err(unavailable_page(match collection {
                CatalogCollection::Songs => "Spotify liked-songs library",
                CatalogCollection::Albums => "Spotify saved-albums library",
                CatalogCollection::Artists => "Spotify followed-artists library",
                CatalogCollection::Playlists => "Spotify playlist library",
            })),
            CatalogRequest::LibraryDetail { collection, .. } => Err(unavailable_page(match collection {
                CatalogCollection::Songs => "Spotify liked-songs detail",
                CatalogCollection::Albums => "Spotify saved-album detail",
                CatalogCollection::Artists => "Spotify artist library detail",
                CatalogCollection::Playlists => "Spotify playlist detail",
            })),
            CatalogRequest::Lyrics { song_id } => {
                let session = self.shared.ensure_session(None).await?;
                let lyrics = session.lyrics(&song_id).await?;
                Ok(CatalogPage {
                    title: Some("Lyrics".into()),
                    lyrics: Some(lyrics.text),
                    lyrics_lines: lyrics.lines,
                    ..CatalogPage::default()
                })
            }
            CatalogRequest::SongLinks { song_id } => {
                let session = self.shared.ensure_session(None).await?;
                let track = session.track(&song_id).await?;
                let mut entries = Vec::new();
                if let Some(album_id) = track.album.as_ref().map(|album| album.id.clone()).filter(|id| !id.is_empty()) {
                    let album = session.album(&album_id).await?;
                    entries.push(CatalogEntry::Album { album: album_container(&album) });
                }
                for artist in track.artists.iter().take(4) {
                    if artist.id.is_empty() {
                        continue;
                    }
                    let meta = session.artist(&artist.id).await?;
                    entries.push(CatalogEntry::Artist { artist: catalog_artist(&meta) });
                }
                Ok(CatalogPage {
                    sections: vec![CatalogSection { id: "song-links".into(), title: String::new(), subtitle: None, entries }],
                    ..CatalogPage::default()
                })
            }
            CatalogRequest::Beats { .. } => Err(unavailable_page("Spotify beats")),
            CatalogRequest::Home { .. } => Err(unavailable_page("Spotify home")),
            CatalogRequest::Browse { .. } => Err(unavailable_page("Spotify browse")),
            CatalogRequest::Radio => Err(unavailable_page("Spotify radio")),
            CatalogRequest::AddToLibrary { .. } => Err(unavailable_page("Spotify add-to-library")),
        }
    }

    async fn sign_in(&self) -> Result<()> {
        self.shared.close_session().await;
        let token = self.shared.sign_in_flow.access_token().await?;
        self.shared.ensure_session(Some(AuthChoice::AccessToken(token))).await.map(|_| ())
    }

    async fn sign_out(&self) -> Result<()> {
        let generation = self.shared.state.lock().generation;
        self.shared.pcm.abort_current();
        self.shared.close_session().await;
        if generation != 0 {
            let _ = self.shared.graph.stop(generation).await;
        }
        let path = self.shared.credentials_file();
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(CadenceError::new(format!("could not remove Spotify credentials: {error}"))),
        }
        {
            let mut state = self.shared.state.lock();
            state.key_refused = false;
            state.premium_required = false;
            state.session_lost = false;
        }
        self.shared.emit(AdapterEvent::CapabilitiesChanged);
        Ok(())
    }

    async fn dispose(&self) -> Result<()> {
        let generation = self.shared.state.lock().generation;
        self.shared.pcm.abort_current();
        self.shared.close_session().await;
        if generation != 0 {
            let _ = self.shared.graph.stop(generation).await;
        }
        Ok(())
    }
}
