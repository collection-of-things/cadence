//! Spotify playback through librespot in process, decoded into Cadence's shared PCM graph.

mod adapter;
mod backend;
mod catalog_convert;
mod credentials;
mod graph;
mod real;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::Arc;

pub use adapter::SpotifyAdapter;
pub use credentials::{CredentialProvider, CredentialSource, SuppliedCredentials};
pub use graph::{PcmEvent, PcmGraph, PcmSpec, PcmWriter};

/// Host-supplied dependencies for the Spotify route. Construction is inert: no connection,
/// thread or cache write starts before the route is used.
pub struct SpotifyDeps {
    pub graph: Arc<dyn PcmGraph>,
    pub runtime: tokio::runtime::Handle,
    pub data_dir: PathBuf,
    pub credentials: CredentialSource,
}
