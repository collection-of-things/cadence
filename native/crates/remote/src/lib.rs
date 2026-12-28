//! Phone LAN sync: pairing, live playback events, command routing and local media streaming.
//!
//! The wire format and settings file are shared with the Electron app. `remote.rs` in
//! `cadence-protocol` owns the contract types; this crate owns the server and device secrets.

mod devices;
mod http;
mod mdns;
mod serve;
mod service;
mod util;
mod ws;

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use cadence_protocol::{CoordinatorEvent, PlaybackCommand, PlaybackSnapshot, QueueState, RemoteStatus, Result};
use cadence_settings::SettingsStore;

pub use cadence_protocol::REMOTE_PROTOCOL_VERSION;
pub use devices::{PAIRING_MAX_ATTEMPTS, PAIRING_WINDOW_MS, RemoteDevices, StoredDevice};
pub use serve::ServerLimits;
pub use util::{ByteRange, RangeParse, parse_range};

/// A coordinator command running on the host's own runtime/owner.
pub type CommandFuture = Pin<Box<dyn Future<Output = Result<()>> + Send + 'static>>;

/// What the server needs from the rest of the app.
pub trait RemoteHost: Send + Sync + 'static {
    fn snapshot(&self) -> PlaybackSnapshot;
    fn queue(&self) -> Arc<QueueState>;
    fn media_file(&self, track_id: &str) -> Option<PathBuf>;
    fn artwork_file(&self, track_id: &str) -> Option<PathBuf>;
    fn handle_command(&self, command: PlaybackCommand) -> CommandFuture;
}

pub struct RemoteDeps {
    pub host: Arc<dyn RemoteHost>,
    pub store: Arc<SettingsStore>,
    pub runtime: tokio::runtime::Handle,
    pub host_name: String,
    pub app_version: String,
}

#[derive(Clone, Debug)]
pub struct AdvertiseRequest {
    pub port: u16,
    pub host_id: String,
    pub name: String,
}

pub type AdvertiseStop = Box<dyn FnOnce() + Send + 'static>;
pub type AdvertiseHook = Arc<dyn Fn(AdvertiseRequest) -> AdvertiseStop + Send + Sync>;
pub type AddressListHook = Arc<dyn Fn() -> Vec<String> + Send + Sync>;

/// Test and embedding hooks. Production uses the default: bind all IPv4 interfaces,
/// enumerate LAN addresses locally, and announce with `mdns-sd`.
#[derive(Clone)]
pub struct RemoteConfig {
    pub bind_host: IpAddr,
    pub list_addresses: Option<AddressListHook>,
    pub advertise: AdvertiseMode,
    pub limits: ServerLimits,
}

#[derive(Clone)]
pub enum AdvertiseMode {
    Mdns,
    Disabled,
    Hook(AdvertiseHook),
}

impl Default for RemoteConfig {
    fn default() -> Self {
        Self {
            bind_host: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            list_addresses: None,
            advertise: AdvertiseMode::Mdns,
            limits: ServerLimits::default(),
        }
    }
}

impl RemoteConfig {
    /// Loopback-only, no LAN announcement and a deterministic address list: the
    /// configuration integration tests use with port 0.
    pub fn loopback_for_tests() -> Self {
        Self {
            bind_host: IpAddr::V4(Ipv4Addr::LOCALHOST),
            list_addresses: Some(Arc::new(|| vec!["127.0.0.1".into()])),
            advertise: AdvertiseMode::Disabled,
            limits: ServerLimits::default(),
        }
    }
}

pub struct RemoteService {
    inner: Arc<service::ServiceInner>,
}

impl RemoteService {
    /// Construct the service. This binds nothing and starts no timer or socket.
    pub fn new(deps: RemoteDeps) -> Arc<Self> {
        Self::new_with_config(deps, RemoteConfig::default())
    }

    pub fn new_with_config(deps: RemoteDeps, config: RemoteConfig) -> Arc<Self> {
        let devices = Arc::new(RemoteDevices::new(deps.store.clone()));
        Arc::new(Self {
            inner: Arc::new(service::ServiceInner::new(deps.host, devices, deps.runtime, deps.host_name, deps.app_version, config)),
        })
    }

    /// Start the listener if the user left sync enabled last time.
    pub async fn start_if_enabled(&self) {
        if !self.inner.devices.enabled() {
            return;
        }
        let inner = self.inner.clone();
        let runner = inner.clone();
        let _ = inner.runtime.spawn(async move { runner.start().await }).await;
    }

    /// Forward a coordinator event to phones. FFT frames never leave the desktop.
    pub fn publish(&self, event: &CoordinatorEvent) {
        self.inner.publish(event);
    }

    /// True when a phone owns playback and took the command, so the coordinator must not.
    pub fn route_command(&self, command: &PlaybackCommand) -> bool {
        self.inner.route_command(command)
    }

    pub fn status(&self) -> RemoteStatus {
        self.inner.status()
    }

    pub fn subscribe(&self, f: Arc<dyn Fn(RemoteStatus) + Send + Sync>) {
        self.inner.subscribe(f);
    }

    pub async fn set_enabled(&self, enabled: bool) -> Result<RemoteStatus> {
        self.inner.devices.set_enabled(enabled).map_err(|e| cadence_protocol::CadenceError::new(e.to_string()))?;
        let inner = self.inner.clone();
        let runner = inner.clone();
        inner
            .runtime
            .spawn(async move {
                if enabled {
                    runner.start().await;
                } else {
                    runner.stop().await;
                }
            })
            .await
            .map_err(|e| cadence_protocol::CadenceError::new(e.to_string()))?;
        Ok(self.status())
    }

    pub async fn start_pairing(&self) -> Result<RemoteStatus> {
        self.inner.start_pairing()
    }

    pub async fn cancel_pairing(&self) -> Result<RemoteStatus> {
        Ok(self.inner.cancel_pairing())
    }

    pub async fn revoke(&self, device_id: &str) -> Result<RemoteStatus> {
        self.inner.revoke(device_id)
    }

    pub async fn handoff(&self, device_id: &str) -> Result<RemoteStatus> {
        self.inner.handoff(device_id)
    }

    pub async fn reclaim(&self) -> Result<RemoteStatus> {
        let inner = self.inner.clone();
        let runner = inner.clone();
        inner.runtime.spawn(async move { runner.reclaim().await }).await.map_err(|e| cadence_protocol::CadenceError::new(e.to_string()))?
    }

    /// Stop the server without changing the user's enabled preference.
    pub fn shutdown(&self) {
        self.inner.shutdown();
    }

    /// Access to the paired-device store, primarily for migration and tests.
    pub fn devices(&self) -> Arc<RemoteDevices> {
        self.inner.devices.clone()
    }
}
