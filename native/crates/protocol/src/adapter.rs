use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::{
    CatalogPage, CatalogRequest, EqBand, FftFrame, PlaybackLease, PlaybackStatus, QueueItem, Result, RouteCapabilities, RouteId, TrackRef,
};

/// Adapter to coordinator.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum AdapterEvent {
    Fft(FftFrame),
    Started {
        generation_id: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration_ms: Option<f64>,
        /// Set when the engine promoted a prefetched successor itself.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        queue_id: Option<Arc<str>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        promoted: Option<bool>,
    },
    Position {
        position_ms: f64,
        at_ms: f64,
        generation_id: i64,
    },
    State {
        status: PlaybackStatus,
        generation_id: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal: Option<bool>,
    },
    Ended {
        generation_id: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        queue_id: Option<Arc<str>>,
        /// The engine started the successor seamlessly itself.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gapless: Option<bool>,
        /// When set, the engine has resolved who owns the next start.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        continues: Option<bool>,
    },
    QueueChanged {
        generation_id: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider_queue: Option<serde_json::Value>,
    },
    /// The provider stopped unconditionally (sign-out, teardown). Not a queue-advance signal.
    Stopped {
        generation_id: i64,
    },
    /// Only for failures no caller is waiting on; a failed call rejects instead.
    Error {
        message: String,
        retriable: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
    },
    CapabilitiesChanged,
}

pub type AdapterSink = Arc<dyn Fn(AdapterEvent) + Send + Sync>;

/// What the route's adapter supports beyond the required calls. The TypeScript coordinator
/// checks for optional methods; here the adapter says so.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AdapterFeatures {
    pub prefetch: bool,
    pub fidelity_mode: bool,
    pub replay_gain: bool,
    pub eq: bool,
    pub search: bool,
    pub catalog: bool,
    pub sign_in: bool,
    pub sign_out: bool,
    pub restore_after_engine_restart: bool,
}

/// Drives one playback engine. Failures stay local to the route.
///
/// Error ownership: a failure of an awaited call is reported ONLY by returning `Err`.
/// [`AdapterEvent::Error`] is for failures no caller is waiting on. Doing both reports twice.
#[async_trait]
pub trait RouteAdapter: Send + Sync + 'static {
    fn route(&self) -> RouteId;
    fn features(&self) -> AdapterFeatures;
    /// Called once, before any other call. Never call the sink while holding a lock.
    fn set_event_sink(&self, sink: AdapterSink);

    async fn capabilities(&self) -> RouteCapabilities;
    /// Prepare the engine and check the item's prerequisites before handoff. Idempotent.
    async fn prepare(&self, item: Option<&QueueItem>) -> Result<()>;
    /// Load and start an item under this lease.
    async fn play(&self, item: &QueueItem, lease: &PlaybackLease, position_ms: Option<f64>) -> Result<()>;
    async fn pause(&self, lease: &PlaybackLease) -> Result<()>;
    async fn resume(&self, lease: &PlaybackLease) -> Result<()>;
    /// Must leave nothing audible.
    async fn stop(&self, lease: &PlaybackLease) -> Result<()>;
    async fn seek(&self, lease: &PlaybackLease, position_ms: f64) -> Result<()>;
    async fn set_volume(&self, volume: f64) -> Result<()>;

    /// Best-effort prefetch. `Ok(false)` means no automatic handoff was armed.
    async fn prefetch(&self, _item: &QueueItem) -> Result<bool> {
        Ok(false)
    }
    async fn clear_prefetch(&self) -> Result<()> {
        Ok(())
    }
    /// Release idle engine resources without discarding the login session.
    async fn release_idle(&self) -> Result<()> {
        Ok(())
    }
    async fn set_fidelity_mode(&self, _enabled: bool) -> Result<()> {
        Ok(())
    }
    async fn set_replay_gain(&self, _enabled: bool) -> Result<()> {
        Ok(())
    }
    async fn set_eq(&self, _bands: &[EqBand]) -> Result<()> {
        Ok(())
    }
    /// Reload an item paused at `position_ms` after the engine restarted underneath the route.
    async fn restore_after_engine_restart(&self, _item: &QueueItem, _position_ms: f64) -> Result<()> {
        Ok(())
    }
    async fn search(&self, _text: &str) -> Result<Vec<Arc<TrackRef>>> {
        Err(unavailable("search", self.route()))
    }
    async fn catalog(&self, _request: CatalogRequest) -> Result<CatalogPage> {
        Err(unavailable("catalog", self.route()))
    }
    async fn sign_in(&self) -> Result<()> {
        Err(unavailable("sign-in", self.route()))
    }
    async fn sign_out(&self) -> Result<()> {
        Err(unavailable("sign-out", self.route()))
    }
    async fn dispose(&self) -> Result<()> {
        Ok(())
    }
}

fn unavailable(what: &str, route: RouteId) -> crate::CadenceError {
    crate::CadenceError::fatal(format!("{what} is not available for route \"{route}\""))
}
