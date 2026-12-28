use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use bytes::Bytes;
use cadence_protocol::{ArtworkRef, CadenceError, LyricLine, LyricWord, Result};
use http::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use http::{HeaderValue, Method, Request};
use librespot_core::audio_key::AudioKeyError;
use librespot_core::authentication::Credentials;
use librespot_core::cache::Cache;
use librespot_core::error::ErrorKind;
use librespot_core::{Session, SessionConfig, SpotifyId, SpotifyUri};
use librespot_metadata::audio::{AudioFileFormat, AudioItem};
use librespot_metadata::availability::{Availabilities, UnavailabilityReason};
use librespot_metadata::image::Images;
use librespot_metadata::restriction::Restrictions;
use librespot_metadata::{Album, Artist, Metadata, Playlist, Track};
use librespot_oauth::OAuthClientBuilder;
use librespot_playback::audio_backend::{Sink, SinkError, SinkResult};
use librespot_playback::config::{Bitrate, PlayerConfig};
use librespot_playback::convert::Converter;
use librespot_playback::decoder::AudioPacket;
use librespot_playback::mixer::NoOpVolume;
use librespot_playback::player::{Player, PlayerEvent};
use librespot_protocol::playlist4_external::SelectedListContent;
use parking_lot::Mutex;
use protobuf::Message;
use serde_json::Value;

use crate::adapter::SignInFlow;
use crate::backend::{
    AlbumMeta, ArtistMeta, AuthChoice, LibraryPlaylistPage, LyricsMeta, NamedId, PlaylistMeta, PlaylistSummary, SearchCatalogRequest,
    SearchMeta, SessionEvent, SessionListener, SharedPcmWriter, SpotifyBackendFactory, SpotifyPlayerControl, SpotifySession, TrackMeta,
    audio_key_refused_error, premium_required_error, unauthenticated_error,
};
use crate::catalog_convert::spotify_id;

const KEYMASTER_CLIENT_ID: &str = "65b708073fc0480ea92a077233ca87bd";
const OAUTH_REDIRECT_URI: &str = "http://127.0.0.1:8898/login";
const PATHFINDER_URL: &str = "https://api-partner.spotify.com/pathfinder/v2/query";

const SEARCH_TRACKS_OP: (&str, &str) = ("searchTracks", "b02683192a98dde7966b5e6655a79eeb62713eab703eda9902c932818dd52751");
const SEARCH_ALBUMS_OP: (&str, &str) = ("searchAlbums", "202cb3305e31e5a0767ba7925f28bd728cf8f8b0217e6da43909056071cd70e9");
const SEARCH_ARTISTS_OP: (&str, &str) = ("searchArtists", "7bf95d754fdbe32c8b161fbbe54d1ae50974900df4dce4c8f1afcbcad153224d");
const SEARCH_PLAYLISTS_OP: (&str, &str) = ("searchPlaylists", "d520014e748f9ea44f7707d8df1819867ac1205e8b7f3e28f22fe5fc858921b1");

pub(crate) struct LibrespotBackendFactory {
    runtime: tokio::runtime::Handle,
    data_dir: PathBuf,
    next_instance: AtomicU64,
}

impl LibrespotBackendFactory {
    pub(crate) fn new(runtime: tokio::runtime::Handle, data_dir: PathBuf) -> Self {
        Self { runtime, data_dir, next_instance: AtomicU64::new(1) }
    }
}

fn cadence_error(context: &str, error: &librespot_core::Error) -> CadenceError {
    let message = format!("Spotify {context} failed: {}", error.error);
    match error.kind {
        ErrorKind::Unauthenticated | ErrorKind::PermissionDenied => CadenceError::unauthenticated("Spotify login failed."),
        ErrorKind::Cancelled | ErrorKind::DeadlineExceeded | ErrorKind::Unavailable | ErrorKind::ResourceExhausted | ErrorKind::Aborted => {
            CadenceError::new(message)
        }
        ErrorKind::NotFound => CadenceError::fatal(message),
        _ => CadenceError::new(message),
    }
}

pub(crate) fn prepare_credentials_file(data_dir: &std::path::Path) -> Result<()> {
    std::fs::create_dir_all(data_dir).map_err(|error| CadenceError::new(format!("could not create Spotify data directory: {error}")))?;
    let path = data_dir.join("credentials.json");
    if !path.exists() {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(&path).map_err(|error| CadenceError::new(format!("could not prepare Spotify credential cache: {error}")))?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .map_err(|error| CadenceError::new(format!("could not protect Spotify credential cache: {error}")))?;
    }
    Ok(())
}

#[async_trait]
impl SpotifyBackendFactory for LibrespotBackendFactory {
    async fn connect(&self, auth: AuthChoice, pcm: SharedPcmWriter, listener: SessionListener) -> Result<Arc<dyn SpotifySession>> {
        let runtime = self.runtime.clone();
        let data_dir = self.data_dir.clone();
        let instance = self.next_instance.fetch_add(1, Ordering::Relaxed);
        runtime
            .spawn(async move { connect_librespot(instance, auth, data_dir, pcm, listener).await })
            .await
            .map_err(|error| CadenceError::new(format!("Spotify session task failed: {error}")))?
    }
}

async fn connect_librespot(
    instance: u64,
    auth: AuthChoice,
    data_dir: PathBuf,
    pcm: SharedPcmWriter,
    listener: SessionListener,
) -> Result<Arc<dyn SpotifySession>> {
    prepare_credentials_file(&data_dir)?;
    let cache = Cache::new(Some(&data_dir), None::<&PathBuf>, None::<&PathBuf>, None)
        .map_err(|error| cadence_error("opening its credential cache", &error))?;
    let credentials = match auth {
        AuthChoice::AccessToken(token) => Credentials::with_access_token(token),
        AuthChoice::UsernamePassword { username, password } => Credentials::with_password(username, password),
        AuthChoice::Cached => cache.credentials().ok_or_else(unauthenticated_error)?,
    };

    let session = Session::new(SessionConfig::default(), Some(cache));
    session.connect(credentials, true).await.map_err(|error| cadence_error("login", &error))?;

    // ProductInfo arrives just after authentication. Upstream librespot exits the host here for
    // a free account; the vendored copy only logs, so this adapter owns the user-visible failure.
    let mut account_type = session.get_user_attribute("type");
    for _ in 0..100 {
        if account_type.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        account_type = session.get_user_attribute("type");
    }
    match account_type.as_deref() {
        Some("premium") => {}
        Some(_) => {
            session.shutdown();
            return Err(premium_required_error());
        }
        None => {
            session.shutdown();
            return Err(CadenceError::new(
                "Spotify did not report the account type; playback is disabled to enforce the Premium requirement.",
            ));
        }
    }

    let player_pcm = pcm.clone();
    let config = PlayerConfig { bitrate: Bitrate::Bitrate320, gapless: true, normalisation: false, ..PlayerConfig::default() };
    let player = Player::new(config, session.clone(), Box::new(NoOpVolume), move || Box::new(GraphSink { pcm: player_pcm.clone() }));
    let events = player.get_player_event_channel();
    let player = Arc::new(LibrespotPlayer { player });

    let mut player_events = events;
    let player_listener = listener.clone();
    let player_instance = instance;
    let player_task = tokio::spawn(async move {
        while let Some(event) = player_events.recv().await {
            let Some(outgoing) = player_event(instance_event(player_instance, event)) else {
                continue;
            };
            player_listener(outgoing);
        }
    });

    let mut shutdown_watch = session.shutdown_watch();
    let loss_listener = listener;
    let loss_task = tokio::spawn(async move {
        loop {
            let changed = shutdown_watch.changed().await;
            if changed.is_err() {
                break;
            }
            if *shutdown_watch.borrow() {
                loss_listener(SessionEvent::Lost { instance });
                break;
            }
        }
    });

    Ok(Arc::new(LibrespotSession {
        instance,
        session,
        player: Mutex::new(Some(player)),
        player_task: Mutex::new(Some(player_task)),
        loss_task: Mutex::new(Some(loss_task)),
    }))
}

fn instance_event(instance: u64, event: PlayerEvent) -> (u64, PlayerEvent) {
    (instance, event)
}

fn player_event((instance, event): (u64, PlayerEvent)) -> Option<SessionEvent> {
    let uri = |track_id: &SpotifyUri| track_id.to_uri().unwrap_or_default();
    Some(match event {
        PlayerEvent::Loading { track_id, position_ms, .. } => SessionEvent::Loading { instance, track_uri: uri(&track_id), position_ms },
        PlayerEvent::Playing { track_id, position_ms, .. } => SessionEvent::Playing { instance, track_uri: uri(&track_id), position_ms },
        PlayerEvent::Paused { track_id, position_ms, .. } => SessionEvent::Paused { instance, track_uri: uri(&track_id), position_ms },
        PlayerEvent::EndOfTrack { track_id, .. } => SessionEvent::EndOfTrack { instance, track_uri: uri(&track_id) },
        PlayerEvent::Stopped { track_id, .. } => SessionEvent::Stopped { instance, track_uri: uri(&track_id) },
        PlayerEvent::Unavailable { track_id, .. } => SessionEvent::Unavailable { instance, track_uri: uri(&track_id) },
        PlayerEvent::PositionChanged { track_id, position_ms, .. }
        | PlayerEvent::PositionCorrection { track_id, position_ms, .. }
        | PlayerEvent::Seeked { track_id, position_ms, .. } => SessionEvent::Position { instance, track_uri: uri(&track_id), position_ms },
        _ => return None,
    })
}

struct GraphSink {
    pcm: SharedPcmWriter,
}

impl Sink for GraphSink {
    fn write(&mut self, packet: AudioPacket, converter: &mut Converter) -> SinkResult<()> {
        let bytes = match packet {
            AudioPacket::Samples(samples) => {
                let samples = converter.f64_to_s16(&samples);
                let mut bytes = Vec::with_capacity(samples.len() * 2);
                for sample in samples {
                    bytes.extend_from_slice(&sample.to_le_bytes());
                }
                bytes
            }
            AudioPacket::Raw(samples) => samples,
        };
        self.pcm.write(&bytes).map_err(|error| SinkError::OnWrite(error.message))
    }
}

struct LibrespotPlayer {
    player: Arc<Player>,
}

fn playable_uri(track_uri: &str) -> Result<SpotifyUri> {
    let uri = SpotifyUri::from_uri(track_uri).map_err(|error| CadenceError::fatal(format!("invalid Spotify track URI: {error}")))?;
    if !matches!(uri, SpotifyUri::Track { .. } | SpotifyUri::Episode { .. }) {
        return Err(CadenceError::fatal("Spotify playback needs a track or episode URI"));
    }
    Ok(uri)
}

impl SpotifyPlayerControl for LibrespotPlayer {
    fn load(&self, track_uri: &str, start_playing: bool, position_ms: u32) -> Result<()> {
        let uri = playable_uri(track_uri)?;
        self.player.load(uri, start_playing, position_ms);
        Ok(())
    }

    fn preload(&self, track_uri: &str) -> Result<()> {
        let uri = playable_uri(track_uri)?;
        self.player.preload(uri);
        Ok(())
    }

    fn play(&self) -> Result<()> {
        self.player.play();
        Ok(())
    }

    fn pause(&self) -> Result<()> {
        self.player.pause();
        Ok(())
    }

    fn stop(&self) -> Result<()> {
        self.player.stop();
        Ok(())
    }

    fn seek(&self, position_ms: u32) -> Result<()> {
        self.player.seek(position_ms);
        Ok(())
    }
}

struct LibrespotSession {
    instance: u64,
    session: Session,
    player: Mutex<Option<Arc<LibrespotPlayer>>>,
    player_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    loss_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl LibrespotSession {
    fn uri_for(&self, id_or_uri: &str, kind: &str) -> Result<SpotifyUri> {
        let text = id_or_uri.trim();
        let uri_text = if text.starts_with("spotify:") { text.to_string() } else { format!("spotify:{kind}:{text}") };
        let uri = SpotifyUri::from_uri(&uri_text).map_err(|error| CadenceError::fatal(format!("invalid Spotify {kind} id: {error}")))?;
        let matches = matches!(
            (kind, &uri),
            ("track", SpotifyUri::Track { .. })
                | ("album", SpotifyUri::Album { .. })
                | ("artist", SpotifyUri::Artist { .. })
                | ("playlist", SpotifyUri::Playlist { .. })
        );
        if !matches {
            return Err(CadenceError::fatal(format!("not a Spotify {kind} id")));
        }
        Ok(uri)
    }

    fn image_url(&self) -> String {
        self.session.get_user_attribute("image-url").unwrap_or_else(|| "https://i.scdn.co/image/{file_id}".into())
    }

    async fn pathfinder(&self, operation: (&str, &str), variables: Value) -> Result<Value> {
        let body = serde_json::json!({
            "variables": variables,
            "operationName": operation.0,
            "extensions": {
                "persistedQuery": {
                    "version": 1,
                    "sha256Hash": operation.1,
                }
            }
        });
        let body = serde_json::to_vec(&body).map_err(|error| CadenceError::new(format!("could not encode Spotify search: {error}")))?;
        let token = self.session.login5().auth_token().await.map_err(|error| cadence_error("search authorization", &error))?;
        let mut request = Request::builder()
            .method(Method::POST)
            .uri(PATHFINDER_URL)
            .header(ACCEPT, HeaderValue::from_static("application/json"))
            .header(CONTENT_TYPE, HeaderValue::from_static("application/json"))
            .header(
                AUTHORIZATION,
                HeaderValue::from_str(&format!("{} {}", token.token_type, token.access_token))
                    .map_err(|_| CadenceError::new("Spotify search authorization was invalid"))?,
            )
            .body(Bytes::copy_from_slice(&body))
            .map_err(|error| CadenceError::new(format!("could not build Spotify search: {error}")))?;
        if let Ok(client_token) = self.session.spclient().client_token().await
            && let Ok(value) = HeaderValue::from_str(&client_token)
        {
            request.headers_mut().insert(librespot_core::spclient::CLIENT_TOKEN, value);
        }
        let response = self.session.http_client().request_body(request).await.map_err(|error| cadence_error("search", &error))?;
        let value: Value =
            serde_json::from_slice(&response).map_err(|error| CadenceError::new(format!("could not decode Spotify search: {error}")))?;
        let data = value.get("data").cloned().filter(|data| !data.is_null()).ok_or_else(|| {
            let message = value
                .get("errors")
                .and_then(|errors| errors.as_array())
                .and_then(|errors| errors.first())
                .and_then(|error| error.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("Spotify search returned no data");
            CadenceError::new(format!("Spotify search failed: {message}"))
        })?;
        Ok(data)
    }

    async fn search_one(&self, operation: (&str, &str), query: &str, limit: u32, offset: u32) -> Result<Value> {
        let variables = serde_json::json!({
            "searchTerm": query,
            "offset": offset,
            "limit": limit,
            "numberOfTopResults": 20,
            "includeAudiobooks": true,
            "includePreReleases": false,
            "includeAuthors": true,
            "includeEpisodeContentRatingsV2": true,
        });
        let data = self.pathfinder(operation, variables).await?;
        data.get("searchV2").cloned().filter(|v| !v.is_null()).ok_or_else(|| CadenceError::new("Spotify search response changed shape"))
    }
}

fn uri_string(uri: &SpotifyUri) -> String {
    uri.to_uri().unwrap_or_default()
}

fn named_id(uri: &SpotifyUri, name: &str) -> NamedId {
    NamedId { id: uri.to_id().unwrap_or_default(), name: name.into() }
}

fn artwork_from_images(images: &Images, template: &str) -> Option<ArtworkRef> {
    images.iter().max_by_key(|image| image.width * image.height).and_then(|image| {
        let id = image.id.to_base16().ok()?;
        (!id.is_empty()).then(|| ArtworkRef {
            url: template.replace("{file_id}", &id),
            width: (image.width > 0).then_some(image.width as f64),
            height: (image.height > 0).then_some(image.height as f64),
        })
    })
}

fn artwork_from_url(url: Option<&str>) -> Option<ArtworkRef> {
    url.filter(|url| !url.is_empty()).map(|url| ArtworkRef { url: url.into(), width: None, height: None })
}

fn availability(
    availability_data: &Availabilities,
    restrictions: &Restrictions,
    user_data: &librespot_core::session::UserData,
) -> (Option<bool>, Option<String>) {
    let available = if availability_data.is_empty()
        || availability_data.iter().any(|availability| librespot_core::date::Date::now_utc() >= availability.start)
    {
        Ok(())
    } else {
        Err(UnavailabilityReason::Embargo)
    };
    let result = available.and_then(|_| {
        let country = &user_data.country;
        let catalogue = user_data.attributes.get("catalogue").map_or("premium", String::as_str);
        for restriction in restrictions.iter().filter(|restriction| restriction.catalogue_strs.iter().any(|value| value == catalogue)) {
            if let Some(allowed) = &restriction.countries_allowed {
                if allowed.iter().any(|allowed| allowed == country) {
                    return Ok(());
                }
                return Err(UnavailabilityReason::NotWhitelisted);
            }
            if let Some(forbidden) = &restriction.countries_forbidden {
                if forbidden.iter().any(|forbidden| forbidden == country) {
                    return Err(UnavailabilityReason::Blacklisted);
                }
                return Ok(());
            }
        }
        Ok(())
    });
    match result {
        Ok(()) => (Some(true), None),
        Err(reason) => (Some(false), Some(reason.to_string())),
    }
}

fn track_meta(track: Track, image_template: &str, user_data: &librespot_core::session::UserData) -> TrackMeta {
    let artists = if track.artists.is_empty() {
        track.artists_with_role.iter().map(|artist| named_id(&artist.id, &artist.name)).collect()
    } else {
        track.artists.iter().map(|artist| named_id(&artist.id, &artist.name)).collect()
    };
    let album = (!track.album.name.is_empty()).then(|| named_id(&track.album.id, &track.album.name));
    let (available, detail) = availability(&track.availability, &track.restrictions, user_data);
    TrackMeta {
        id: track.id.to_id().unwrap_or_default(),
        uri: uri_string(&track.id),
        title: track.name,
        artists,
        album,
        duration_ms: f64::from(track.duration),
        track_number: (track.number > 0).then_some(f64::from(track.number)),
        disc_number: (track.disc_number > 0).then_some(f64::from(track.disc_number)),
        year: Some(f64::from(track.album.date.year())),
        artwork: artwork_from_images(&track.album.covers, image_template),
        available,
        availability_detail: detail,
    }
}

fn album_meta(album: Album, image_template: &str) -> AlbumMeta {
    let track_uris: Vec<String> = album.tracks().map(uri_string).collect();
    let item_count = Some(track_uris.len() as f64);
    AlbumMeta {
        id: album.id.to_id().unwrap_or_default(),
        uri: uri_string(&album.id),
        title: album.name,
        artists: album.artists.iter().map(|artist| named_id(&artist.id, &artist.name)).collect(),
        artwork: artwork_from_images(&album.covers, image_template),
        year: Some(f64::from(album.date.year())),
        track_uris,
        item_count,
    }
}

fn playlist_artwork(images: &librespot_metadata::image::PictureSizes) -> Option<ArtworkRef> {
    images.iter().find_map(|image| artwork_from_url(Some(image.url.as_str())))
}

fn json_string<'a>(value: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut current = value;
    for key in path {
        current = current.get(*key)?;
    }
    current.as_str()
}

fn json_f64(value: &Value, path: &[&str]) -> Option<f64> {
    let mut current = value;
    for key in path {
        current = current.get(*key)?;
    }
    current.as_f64().or_else(|| current.as_str()?.parse().ok())
}

fn json_items<'a>(value: &'a Value, key: &str) -> Vec<&'a Value> {
    value.get(key).and_then(|page| page.get("items")).and_then(Value::as_array).map(|items| items.iter().collect()).unwrap_or_default()
}

fn json_next_offset(value: &Value, key: &str) -> Option<u32> {
    value
        .get(key)
        .and_then(|page| page.get("pagingInfo"))
        .and_then(|paging| paging.get("nextOffset"))
        .and_then(Value::as_u64)
        .and_then(|offset| u32::try_from(offset).ok())
}

fn best_json_artwork(value: &Value, path: &[&str]) -> Option<ArtworkRef> {
    let mut current = value;
    for key in path {
        current = current.get(*key)?;
    }
    let sources = current.get("sources").and_then(Value::as_array)?;
    let best = sources.iter().max_by_key(|source| {
        let width = source.get("width").and_then(Value::as_f64).unwrap_or(0.0);
        let height = source.get("height").and_then(Value::as_f64).unwrap_or(width);
        (width * height) as u64
    })?;
    artwork_from_url(best.get("url").and_then(Value::as_str)).map(|mut artwork| {
        artwork.width = best.get("width").and_then(Value::as_f64);
        artwork.height = best.get("height").and_then(Value::as_f64);
        artwork
    })
}

fn parse_search_track(wrapper: &Value) -> Option<TrackMeta> {
    let data = wrapper.get("item").and_then(|item| item.get("data")).unwrap_or(wrapper);
    let uri = json_string(data, &["uri"])?.to_string();
    let artists = data
        .get("artists")
        .and_then(|artists| artists.get("items"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|artist| {
            Some(NamedId {
                id: artist.get("uri").and_then(Value::as_str).map(spotify_id)?,
                name: json_string(artist, &["profile", "name"])?.into(),
            })
        })
        .collect();
    let album = json_string(data, &["albumOfTrack", "name"])
        .map(|name| NamedId { id: json_string(data, &["albumOfTrack", "uri"]).map(spotify_id).unwrap_or_default(), name: name.into() });
    Some(TrackMeta {
        id: spotify_id(&uri),
        uri,
        title: json_string(data, &["name"])?.into(),
        artists,
        album,
        duration_ms: json_f64(data, &["duration", "totalMilliseconds"]).unwrap_or_default(),
        artwork: best_json_artwork(data, &["albumOfTrack", "coverArt"]),
        ..TrackMeta::default()
    })
}

fn parse_search_album(wrapper: &Value) -> Option<AlbumMeta> {
    let data = wrapper.get("data").unwrap_or(wrapper);
    let uri = json_string(data, &["uri"])?.to_string();
    let artists = data
        .get("artists")
        .and_then(|artists| artists.get("items"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|artist| {
            Some(NamedId {
                id: artist.get("uri").and_then(Value::as_str).map(spotify_id)?,
                name: json_string(artist, &["profile", "name"])?.into(),
            })
        })
        .collect();
    Some(AlbumMeta {
        id: spotify_id(&uri),
        uri,
        title: json_string(data, &["name"])?.into(),
        artists,
        artwork: best_json_artwork(data, &["coverArt"]),
        year: json_f64(data, &["date", "year"]),
        ..AlbumMeta::default()
    })
}

fn parse_search_artist(wrapper: &Value) -> Option<ArtistMeta> {
    let data = wrapper.get("data").unwrap_or(wrapper);
    let uri = json_string(data, &["uri"])?.to_string();
    Some(ArtistMeta {
        id: spotify_id(&uri),
        uri,
        name: json_string(data, &["profile", "name"])?.into(),
        artwork: best_json_artwork(data, &["visuals", "avatarImage"]),
        ..ArtistMeta::default()
    })
}

fn parse_search_playlist(wrapper: &Value) -> Option<PlaylistMeta> {
    let data = wrapper.get("data").unwrap_or(wrapper);
    let uri = json_string(data, &["uri"])?.to_string();
    let artwork = data
        .get("images")
        .and_then(|images| images.get("items"))
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|image| best_json_artwork(image, &[]));
    Some(PlaylistMeta {
        id: spotify_id(&uri),
        uri,
        title: json_string(data, &["name"])?.into(),
        owner: json_string(data, &["ownerV2", "data", "name"]).map(Into::into),
        description: json_string(data, &["description"]).map(Into::into),
        artwork,
        ..PlaylistMeta::default()
    })
}

fn format_lrc_time(ms: f64) -> String {
    let total_seconds = ms / 1000.0;
    let minutes = (total_seconds / 60.0).floor() as u64;
    let seconds = total_seconds - minutes as f64 * 60.0;
    format!("{minutes:02}:{seconds:05.2}")
}

#[async_trait]
impl SpotifySession for LibrespotSession {
    fn instance_id(&self) -> u64 {
        self.instance
    }

    fn is_invalid(&self) -> bool {
        self.session.is_invalid()
    }

    fn player(&self) -> Result<Arc<dyn SpotifyPlayerControl>> {
        self.player
            .lock()
            .clone()
            .map(|player| player as Arc<dyn SpotifyPlayerControl>)
            .ok_or_else(|| CadenceError::new("Spotify player is closed"))
    }

    async fn shutdown(&self) {
        self.session.shutdown();
        if let Some(task) = self.player_task.lock().take() {
            task.abort();
        }
        if let Some(task) = self.loss_task.lock().take() {
            task.abort();
        }
        let player = self.player.lock().take();
        if let Some(player) = player {
            let _ = tokio::task::spawn_blocking(move || drop(player)).await;
        }
    }

    async fn check_track_key(&self, track_uri: &str) -> Result<()> {
        let uri = playable_uri(track_uri)?;
        let audio_item =
            AudioItem::get_file(&self.session, uri.clone()).await.map_err(|error| cadence_error("loading track metadata", &error))?;
        if let Err(reason) = audio_item.availability {
            return Err(
                CadenceError::fatal(format!("Spotify track is unavailable: {reason}")).with_code(crate::backend::CODE_TRACK_UNAVAILABLE)
            );
        }
        let formats = [
            AudioFileFormat::OGG_VORBIS_320,
            AudioFileFormat::MP3_320,
            AudioFileFormat::MP3_256,
            AudioFileFormat::OGG_VORBIS_160,
            AudioFileFormat::MP3_160,
            AudioFileFormat::OGG_VORBIS_96,
            AudioFileFormat::MP3_96,
        ];
        let Some((_, file_id)) = formats.iter().find_map(|format| audio_item.files.get(format).map(|file_id| (*format, *file_id))) else {
            return Err(CadenceError::fatal("Spotify track is unavailable in a supported audio format")
                .with_code(crate::backend::CODE_TRACK_UNAVAILABLE));
        };
        let track_id = SpotifyId::try_from(&uri).map_err(|error| cadence_error("reading track id", &error))?;
        self.session.audio_key().request(track_id, file_id).await.map(|_| ()).map_err(|error| {
            if error.error.downcast_ref::<AudioKeyError>().is_some_and(|kind| matches!(kind, AudioKeyError::AesKey)) {
                audio_key_refused_error()
            } else {
                cadence_error("requesting the audio key", &error)
            }
        })
    }

    async fn search_catalog(&self, request: SearchCatalogRequest) -> Result<SearchMeta> {
        let query = request.query.as_str();
        let songs = request.songs;
        let albums = request.albums;
        let artists = request.artists;
        let playlists = request.playlists;
        let limit = request.limit;
        let offset = request.offset;
        let mut result = SearchMeta::default();
        let mut first_error = None;
        let mut next_offsets = Vec::new();

        if songs {
            match self.search_one(SEARCH_TRACKS_OP, query, limit, offset).await {
                Ok(page) => {
                    result.tracks = json_items(&page, "tracksV2").into_iter().filter_map(parse_search_track).collect();
                    next_offsets.extend(json_next_offset(&page, "tracksV2"));
                }
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        if albums {
            match self.search_one(SEARCH_ALBUMS_OP, query, limit, offset).await {
                Ok(page) => {
                    result.albums = json_items(&page, "albumsV2").into_iter().filter_map(parse_search_album).collect();
                    next_offsets.extend(json_next_offset(&page, "albumsV2"));
                }
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        if artists {
            match self.search_one(SEARCH_ARTISTS_OP, query, limit, offset).await {
                Ok(page) => {
                    result.artists = json_items(&page, "artists").into_iter().filter_map(parse_search_artist).collect();
                    next_offsets.extend(json_next_offset(&page, "artists"));
                }
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        if playlists {
            match self.search_one(SEARCH_PLAYLISTS_OP, query, limit, offset).await {
                Ok(page) => {
                    result.playlists = json_items(&page, "playlists").into_iter().filter_map(parse_search_playlist).collect();
                    next_offsets.extend(json_next_offset(&page, "playlists"));
                }
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }

        result.next_offset = next_offsets.into_iter().max();
        let empty = result.tracks.is_empty() && result.albums.is_empty() && result.artists.is_empty() && result.playlists.is_empty();
        if empty && let Some(error) = first_error {
            return Err(error);
        }
        Ok(result)
    }

    async fn track(&self, id_or_uri: &str) -> Result<TrackMeta> {
        let uri = self.uri_for(id_or_uri, "track")?;
        let track = Track::get(&self.session, &uri).await.map_err(|error| cadence_error("loading track metadata", &error))?;
        Ok(track_meta(track, &self.image_url(), &self.session.user_data()))
    }

    async fn album(&self, id_or_uri: &str) -> Result<AlbumMeta> {
        let uri = self.uri_for(id_or_uri, "album")?;
        let album = Album::get(&self.session, &uri).await.map_err(|error| cadence_error("loading album metadata", &error))?;
        Ok(album_meta(album, &self.image_url()))
    }

    async fn artist(&self, id_or_uri: &str) -> Result<ArtistMeta> {
        let uri = self.uri_for(id_or_uri, "artist")?;
        let artist = Artist::get(&self.session, &uri).await.map_err(|error| cadence_error("loading artist metadata", &error))?;
        let country = self.session.country();
        let top = artist.top_tracks.for_country(&country);
        let top_track_uris = top.iter().map(uri_string).collect();
        let album_uris = artist.albums_current().map(uri_string).collect();
        let single_uris = artist.singles_current().map(uri_string).collect();
        let artwork = artwork_from_images(&artist.portraits, &self.image_url());
        Ok(ArtistMeta {
            id: artist.id.to_id().unwrap_or_default(),
            uri: uri_string(&artist.id),
            name: artist.name,
            artwork,
            top_track_uris,
            album_uris,
            single_uris,
        })
    }

    async fn playlist(&self, id_or_uri: &str) -> Result<PlaylistMeta> {
        let uri = self.uri_for(id_or_uri, "playlist")?;
        let playlist = Playlist::get(&self.session, &uri).await.map_err(|error| cadence_error("loading playlist metadata", &error))?;
        let owner = match &playlist.id {
            SpotifyUri::Playlist { user, .. } => user.clone(),
            _ => None,
        };
        Ok(PlaylistMeta {
            id: playlist.id.to_id().unwrap_or_default(),
            uri: uri_string(&playlist.id),
            title: playlist.attributes.name.clone(),
            owner,
            description: (!playlist.attributes.description.is_empty()).then(|| playlist.attributes.description.clone()),
            artwork: playlist_artwork(&playlist.attributes.picture_sizes),
            track_uris: playlist.tracks().filter(|uri| matches!(uri, SpotifyUri::Track { .. })).map(uri_string).collect(),
            item_count: (playlist.length >= 0).then_some(f64::from(playlist.length)),
        })
    }

    async fn library_playlists(&self, offset: u32, limit: u32) -> Result<LibraryPlaylistPage> {
        let response = self
            .session
            .spclient()
            .get_rootlist(offset as usize, Some(limit as usize))
            .await
            .map_err(|error| cadence_error("loading the playlist library", &error))?;
        let content = SelectedListContent::parse_from_bytes(&response)
            .map_err(|error| CadenceError::new(format!("could not decode Spotify playlist library: {error}")))?;
        let contents = content.contents.get_or_default();
        let mut playlists = Vec::new();
        for (index, item) in contents.items.iter().enumerate() {
            let uri = item.uri();
            if !(uri.starts_with("spotify:playlist:") || (uri.starts_with("spotify:user:") && uri.contains(":playlist:"))) {
                continue;
            }
            let meta = contents.meta_items.get(index);
            let attributes = meta.and_then(|meta| meta.attributes.as_ref());
            let title = attributes
                .map(|attributes| attributes.name().to_string())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| "Untitled playlist".into());
            let artwork =
                attributes.and_then(|attributes| attributes.picture_size.iter().find_map(|image| artwork_from_url(Some(image.url()))));
            playlists.push(PlaylistSummary {
                id: spotify_id(uri),
                uri: uri.into(),
                title,
                owner: meta.map(|meta| meta.owner_username().to_string()).filter(|owner| !owner.is_empty()),
                artwork,
                item_count: meta.map(|meta| f64::from(meta.length())),
            });
        }
        let count = u32::try_from(contents.items.len()).unwrap_or(0);
        Ok(LibraryPlaylistPage { playlists, next_offset: contents.truncated().then_some(offset.saturating_add(count)) })
    }

    async fn lyrics(&self, id_or_uri: &str) -> Result<LyricsMeta> {
        let uri = self.uri_for(id_or_uri, "track")?;
        let track_id = SpotifyId::try_from(&uri).map_err(|error| cadence_error("reading track id", &error))?;
        let bytes = self.session.spclient().get_lyrics(&track_id).await.map_err(|error| cadence_error("loading lyrics", &error))?;
        let lyrics = librespot_metadata::lyrics::Lyrics::try_from(&bytes).map_err(|error| cadence_error("decoding lyrics", &error))?;
        let synced = matches!(lyrics.lyrics.sync_type, librespot_metadata::lyrics::SyncType::LineSynced);
        let mut text = String::new();
        let mut lines = Vec::new();
        for line in &lyrics.lyrics.lines {
            let start_ms = line.start_time_ms.parse::<f64>().unwrap_or_default();
            let end_ms = line.end_time_ms.parse::<f64>().unwrap_or(start_ms);
            if synced {
                text.push_str(&format!("[{}]{}\n", format_lrc_time(start_ms), line.words));
            } else {
                text.push_str(&line.words);
                text.push('\n');
            }
            lines.push(LyricLine {
                start_ms,
                end_ms,
                words: vec![LyricWord { text: line.words.clone(), start_ms, end_ms }],
                background: None,
            });
        }
        let instrumental = lyrics.lyrics.lines.is_empty();
        Ok(LyricsMeta { text, lines: (!lines.is_empty()).then_some(lines), instrumental })
    }
}

impl Drop for LibrespotSession {
    fn drop(&mut self) {
        self.session.shutdown();
        if let Some(task) = self.player_task.get_mut().take() {
            task.abort();
        }
        if let Some(task) = self.loss_task.get_mut().take() {
            task.abort();
        }
        if let Some(player) = self.player.get_mut().take() {
            std::thread::spawn(move || drop(player));
        }
    }
}

pub(crate) struct LibrespotSignInFlow;

#[async_trait]
impl SignInFlow for LibrespotSignInFlow {
    async fn access_token(&self) -> Result<String> {
        tokio::task::spawn_blocking(|| {
            let client = OAuthClientBuilder::new(KEYMASTER_CLIENT_ID, OAUTH_REDIRECT_URI, vec!["streaming"])
                .open_in_browser()
                .with_custom_message("Spotify sign-in finished. Return to Cadence.")
                .build()
                .map_err(|error| CadenceError::new(format!("Spotify sign-in could not start: {error}")))?;
            client
                .get_access_token()
                .map(|token| token.access_token)
                .map_err(|error| CadenceError::new(format!("Spotify sign-in failed: {error}")))
        })
        .await
        .map_err(|error| CadenceError::new(format!("Spotify sign-in task failed: {error}")))?
    }
}
