//! DRM provider routes hosted by the hidden Electron sidecar.
//!
//! The crate owns process lifecycle, newline-delimited JSON transport, capability caching and the
//! three `RouteAdapter` implementations. It never starts Electron merely to answer capabilities.

mod adapter;
mod host;
mod options;

pub use options::SidecarOptions;

use std::sync::Arc;

use cadence_protocol::{RouteAdapter, RouteId};
use host::HostInner;

/// Shared owner of the sidecar process. Construction is inert: Electron starts only when a
/// route call genuinely needs it.
pub struct ProviderHost {
    pub(crate) inner: Arc<HostInner>,
}

impl ProviderHost {
    pub fn new(options: Option<SidecarOptions>, runtime: tokio::runtime::Handle) -> Arc<Self> {
        Arc::new(Self { inner: HostInner::new(options, runtime) })
    }

    /// The three browser-engine routes. The adapters are lightweight handles over the same host;
    /// constructing them starts neither Electron nor any provider view.
    pub fn adapters(self: &Arc<Self>) -> Vec<Arc<dyn RouteAdapter>> {
        adapter::create_adapters(&self.inner)
    }

    /// Whether anyone draws the spectrum. Apple Music's page always sends one, because its sound goes
    /// through a graph of ours anyway; YouTube Music's copies its sound only while asked to.
    pub fn set_spectrum_enabled(&self, enabled: bool) {
        self.inner.set_route_spectrum(RouteId::YoutubeMusic, enabled);
        let host = self.inner.clone();
        self.inner.runtime().spawn(async move {
            if host.is_running() {
                adapter::send_spectrum(&host, RouteId::YoutubeMusic).await;
            }
        });
    }

    /// Close stdin and end the sidecar. Calls already waiting fail retriably when the process exits.
    pub fn shutdown(&self) {
        self.inner.shutdown();
    }
}

#[cfg(test)]
mod tests;
