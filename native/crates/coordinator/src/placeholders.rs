use std::sync::Arc;

use async_trait::async_trait;
use cadence_protocol::{
    AdapterFeatures, AdapterSink, CadenceError, PlaybackCapabilities, PlaybackEngine, PlaybackLease, QueueItem, Result, RouteAdapter,
    RouteCapabilities, RouteId, RouteState, Tri, VisualsKind,
};
use parking_lot::Mutex;

use crate::route_error;

struct PlaceholderSpec {
    state: RouteState,
    state_detail: &'static str,
    notes: &'static [&'static str],
}

fn spec(route: RouteId) -> PlaceholderSpec {
    match route {
        RouteId::YoutubeMusic => PlaceholderSpec {
            state: RouteState::Unauthenticated,
            state_detail: "YouTube Music adapter pending; sign-in opens an authenticated music.youtube.com player in a sandboxed view.",
            notes: &[
                "Planned: authenticated music.youtube.com player for playback, InnerTube for catalog.",
                "PCM/EQ access via Web Audio varies per track and runtime — not established.",
                "Provider-owned queue; next-item mirroring only when provider state confirms it.",
            ],
        },
        RouteId::AppleMusickit => PlaceholderSpec {
            state: RouteState::Unauthenticated,
            state_detail: "Apple Music adapter pending; sign-in runs MusicKit JS in an isolated view backed by a developer-token service.",
            notes: &[
                "Planned: MusicKit JS playback in an isolated ECS view.",
                "Browser playback owns the stream; PCM, EQ, lossless and gapless are not established.",
                "Provider-owned queue.",
            ],
        },
        RouteId::SpotifyLibrespot => PlaceholderSpec {
            state: RouteState::Unavailable,
            state_detail: "Spotify librespot session integration is pending (Premium account required).",
            notes: &[
                "Planned: librespot session feeding decoded PCM into the Cadence graph (EQ + real visuals).",
                "Audio-key refusal can affect accounts after login succeeds — failures stay local to this route.",
                "Will use the coordinator-owned queue and the PcmStreamSink interface once implemented.",
            ],
        },
        RouteId::SpotifyWeb => PlaceholderSpec {
            state: RouteState::Unauthenticated,
            state_detail: "Spotify web-player fallback pending; packaged DRM playback is unproven.",
            notes: &["Fallback route for accounts the librespot route cannot serve.", "Provider-owned queue; PCM access unknown."],
        },
        RouteId::Local => PlaceholderSpec {
            state: RouteState::Unavailable,
            state_detail: "Adapter not implemented.",
            notes: &["No adapter implementation is registered for this route."],
        },
    }
}

/// The honest "no adapter" record for a route: it reports the route truthfully and refuses playback.
pub struct PlaceholderAdapter {
    route: RouteId,
    sink: Mutex<Option<AdapterSink>>,
}

impl PlaceholderAdapter {
    pub fn new(route: RouteId) -> Self {
        Self { route, sink: Mutex::new(None) }
    }

    fn pending(&self, op: &str) -> CadenceError {
        route_error(format!("{op} is not available for route \"{}\" yet", self.route), false, None)
    }
}

#[async_trait]
impl RouteAdapter for PlaceholderAdapter {
    fn route(&self) -> RouteId {
        self.route
    }

    fn features(&self) -> AdapterFeatures {
        AdapterFeatures::default()
    }

    fn set_event_sink(&self, sink: AdapterSink) {
        *self.sink.lock() = Some(sink);
    }

    async fn capabilities(&self) -> RouteCapabilities {
        let spec = spec(self.route);
        RouteCapabilities {
            route: self.route,
            state: spec.state,
            state_detail: Some(spec.state_detail.into()),
            playback: PlaybackCapabilities {
                engine: PlaybackEngine::ProviderEngine,
                can_play: false,
                can_pause: false,
                can_seek: false,
                can_next_previous: false,
                gapless: Tri::Unknown,
                exclusive_output: Tri::Unknown,
            },
            audio: cadence_protocol::AudioCapabilities {
                pcm_access: Tri::Unknown,
                eq: Tri::Unknown,
                replay_gain: Tri::Unknown,
                quality_ceiling: None,
            },
            visuals: cadence_protocol::VisualsCapabilities { kind: VisualsKind::Ambient },
            can_sign_out: false,
            account_id: None,
            signing_in: false,
            ad_playing: false,
            notes: spec.notes.iter().map(|note| (*note).to_owned()).collect(),
        }
    }

    async fn prepare(&self, _item: Option<&QueueItem>) -> Result<()> {
        Ok(())
    }

    async fn play(&self, _item: &QueueItem, _lease: &PlaybackLease, _position_ms: Option<f64>) -> Result<()> {
        Err(self.pending("play"))
    }

    async fn pause(&self, _lease: &PlaybackLease) -> Result<()> {
        Err(self.pending("pause"))
    }

    async fn resume(&self, _lease: &PlaybackLease) -> Result<()> {
        Err(self.pending("resume"))
    }

    async fn stop(&self, _lease: &PlaybackLease) -> Result<()> {
        Ok(())
    }

    async fn seek(&self, _lease: &PlaybackLease, _position_ms: f64) -> Result<()> {
        Err(self.pending("seek"))
    }

    async fn set_volume(&self, _volume: f64) -> Result<()> {
        Ok(())
    }

    async fn release_idle(&self) -> Result<()> {
        Ok(())
    }

    async fn dispose(&self) -> Result<()> {
        Ok(())
    }
}

/// Routes for which the TypeScript ships honest placeholders.
pub fn provider_routes() -> Vec<RouteId> {
    vec![RouteId::YoutubeMusic, RouteId::AppleMusickit, RouteId::SpotifyLibrespot, RouteId::SpotifyWeb]
}

/// Convenience constructor matching the TypeScript factory.
pub fn make_placeholder_adapter(route: RouteId) -> Arc<dyn RouteAdapter> {
    Arc::new(PlaceholderAdapter::new(route))
}
