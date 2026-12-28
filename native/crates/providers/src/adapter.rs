use std::sync::Arc;

use async_trait::async_trait;
use cadence_protocol::{
    AdapterFeatures, AdapterSink, CadenceError, CatalogPage, CatalogRequest, EqBand, PlaybackLease, QueueItem, Result, RouteAdapter,
    RouteId, TrackRef,
};
use serde_json::Value;

use crate::host::{HostInner, StartMode};

pub fn create_adapters(host: &Arc<HostInner>) -> Vec<Arc<dyn RouteAdapter>> {
    [RouteId::AppleMusickit, RouteId::YoutubeMusic, RouteId::SpotifyWeb]
        .into_iter()
        .map(|route| Arc::new(SidecarAdapter { host: host.clone(), route }) as Arc<dyn RouteAdapter>)
        .collect()
}

struct SidecarAdapter {
    host: Arc<HostInner>,
    route: RouteId,
}

impl SidecarAdapter {
    fn features_for(route: RouteId) -> AdapterFeatures {
        match route {
            RouteId::AppleMusickit => AdapterFeatures {
                prefetch: true,
                fidelity_mode: false,
                replay_gain: false,
                eq: true,
                search: true,
                catalog: true,
                sign_in: true,
                sign_out: true,
                restore_after_engine_restart: false,
            },
            RouteId::YoutubeMusic => AdapterFeatures {
                prefetch: false,
                fidelity_mode: false,
                replay_gain: false,
                eq: false,
                search: true,
                catalog: true,
                sign_in: true,
                sign_out: true,
                restore_after_engine_restart: false,
            },
            RouteId::SpotifyWeb => AdapterFeatures {
                prefetch: false,
                fidelity_mode: false,
                replay_gain: false,
                eq: false,
                search: false,
                catalog: false,
                sign_in: true,
                sign_out: false,
                restore_after_engine_restart: false,
            },
            _ => AdapterFeatures::default(),
        }
    }

    fn unavailable(&self, what: &str) -> CadenceError {
        CadenceError::fatal(format!("{what} is not available for route \"{}\"", self.route))
    }

    async fn call_unit(&self, method: &'static str, params: Value) -> Result<()> {
        self.host.call_route(self.route, method, params, StartMode::Start, true).await?;
        Ok(())
    }

    async fn call_unit_if_running(&self, method: &'static str, params: Value) -> Result<()> {
        self.host.call_route(self.route, method, params, StartMode::IfRunning, true).await?;
        Ok(())
    }

    async fn apply_route_preferences(&self) {
        let local = self.host.route_local(self.route);
        if let Some(volume) = local.volume {
            let _ =
                self.host.call_route(self.route, "setVolume", serde_json::json!({ "volume": volume }), StartMode::IfRunning, false).await;
        }
        if self.route == RouteId::YoutubeMusic {
            send_spectrum(&self.host, self.route).await;
        }
        if self.route == RouteId::AppleMusickit
            && let Some(bands) = local.eq_bands
        {
            let _ = self.host.call_route(self.route, "setEq", serde_json::json!({ "bands": bands }), StartMode::IfRunning, false).await;
        }
    }
}

/// Tell a running page whether to analyse what it plays. A page that can't just stays silent.
pub(crate) async fn send_spectrum(host: &Arc<HostInner>, route: RouteId) {
    let enabled = host.route_local(route).spectrum;
    let _ = host.call_route(route, "setSpectrum", serde_json::json!({ "enabled": enabled }), StartMode::IfRunning, false).await;
}

#[async_trait]
impl RouteAdapter for SidecarAdapter {
    fn route(&self) -> RouteId {
        self.route
    }

    fn features(&self) -> AdapterFeatures {
        Self::features_for(self.route)
    }

    fn set_event_sink(&self, sink: AdapterSink) {
        self.host.set_sink(self.route, sink);
    }

    async fn capabilities(&self) -> cadence_protocol::RouteCapabilities {
        self.host.capabilities(self.route).await
    }

    async fn prepare(&self, item: Option<&QueueItem>) -> Result<()> {
        let item = item.map(serde_json::to_value).transpose().map_err(|e| CadenceError::fatal(e.to_string()))?.unwrap_or(Value::Null);
        self.call_unit("prepare", serde_json::json!({ "item": item })).await
    }

    async fn play(&self, item: &QueueItem, lease: &PlaybackLease, position_ms: Option<f64>) -> Result<()> {
        // Volume and Apple EQ are process-local in the Electron adapter. Keep the same behaviour
        // across transparent sidecar restarts by re-applying the route's cached values before load.
        self.host.ensure_running().await?;
        self.apply_route_preferences().await;
        self.call_unit(
            "play",
            serde_json::json!({
                "item": item,
                "lease": lease,
                "positionMs": position_ms,
            }),
        )
        .await
    }

    async fn pause(&self, lease: &PlaybackLease) -> Result<()> {
        self.call_unit("pause", serde_json::json!({ "lease": lease })).await
    }

    async fn resume(&self, lease: &PlaybackLease) -> Result<()> {
        self.call_unit("resume", serde_json::json!({ "lease": lease })).await
    }

    async fn stop(&self, lease: &PlaybackLease) -> Result<()> {
        if !self.host.is_running() {
            return Ok(());
        }
        match self.call_unit_if_running("stop", serde_json::json!({ "lease": lease })).await {
            Ok(()) => Ok(()),
            Err(_) if !self.host.is_running() => Ok(()),
            Err(error) => Err(error),
        }
    }

    async fn seek(&self, lease: &PlaybackLease, position_ms: f64) -> Result<()> {
        self.call_unit("seek", serde_json::json!({ "lease": lease, "positionMs": position_ms })).await
    }

    async fn set_volume(&self, volume: f64) -> Result<()> {
        self.host.set_route_volume(self.route, volume);
        if !self.host.is_running() {
            return Ok(());
        }
        self.call_unit_if_running("setVolume", serde_json::json!({ "volume": volume })).await
    }

    async fn prefetch(&self, item: &QueueItem) -> Result<bool> {
        if !self.features().prefetch || !self.host.is_running() {
            return Ok(false);
        }
        let value = self.host.call_route(self.route, "prefetch", serde_json::json!({ "item": item }), StartMode::IfRunning, true).await?;
        Ok(value.as_bool().unwrap_or(false))
    }

    async fn clear_prefetch(&self) -> Result<()> {
        if !self.features().prefetch || !self.host.is_running() {
            return Ok(());
        }
        self.call_unit_if_running("clearPrefetch", Value::Object(serde_json::Map::new())).await
    }

    async fn release_idle(&self) -> Result<()> {
        if !self.host.is_running() {
            return Ok(());
        }
        // YouTube implements this as an intentional no-op today; forwarding still preserves the
        // provider hook when it gains real teardown behaviour.
        self.call_unit_if_running("releaseIdle", Value::Object(serde_json::Map::new()))
            .await
            .or_else(|error| if error.retriable { Err(error) } else { Ok(()) })
    }

    async fn set_fidelity_mode(&self, _enabled: bool) -> Result<()> {
        Ok(())
    }

    async fn set_replay_gain(&self, _enabled: bool) -> Result<()> {
        Ok(())
    }

    async fn set_eq(&self, bands: &[EqBand]) -> Result<()> {
        if !self.features().eq {
            return Ok(());
        }
        let bands = bands.to_vec();
        self.host.set_route_eq(self.route, bands.clone());
        if !self.host.is_running() {
            return Ok(());
        }
        self.call_unit_if_running("setEq", serde_json::json!({ "bands": bands })).await
    }

    async fn search(&self, text: &str) -> Result<Vec<Arc<TrackRef>>> {
        if !self.features().search {
            return Err(self.unavailable("search"));
        }
        let value = self.host.call_route(self.route, "search", serde_json::json!({ "text": text }), StartMode::Start, true).await?;
        serde_json::from_value(value).map_err(|e| CadenceError::new(format!("sidecar returned an invalid search response: {e}")))
    }

    async fn catalog(&self, request: CatalogRequest) -> Result<CatalogPage> {
        if !self.features().catalog {
            return Err(self.unavailable("catalog"));
        }
        let request = serde_json::to_value(request).map_err(|e| CadenceError::fatal(e.to_string()))?;
        let value = self.host.call_route(self.route, "catalog", serde_json::json!({ "request": request }), StartMode::Start, true).await?;
        serde_json::from_value(value).map_err(|e| CadenceError::new(format!("sidecar returned an invalid catalog response: {e}")))
    }

    async fn sign_in(&self) -> Result<()> {
        if !self.features().sign_in {
            return Err(self.unavailable("sign-in"));
        }
        self.call_unit("signIn", Value::Object(serde_json::Map::new())).await
    }

    async fn sign_out(&self) -> Result<()> {
        if !self.features().sign_out {
            return Err(self.unavailable("sign-out"));
        }
        self.call_unit("signOut", Value::Object(serde_json::Map::new())).await
    }

    async fn dispose(&self) -> Result<()> {
        if !self.host.is_running() {
            return Ok(());
        }
        self.call_unit_if_running("dispose", Value::Object(serde_json::Map::new())).await
    }
}
