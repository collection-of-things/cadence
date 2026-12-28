//! Shared contracts for native Cadence: the Rust mirror of `packages/protocol`.
//!
//! Every type here serialises to exactly the JSON its TypeScript twin does, because three
//! things outside this workspace read it: `cadence-settings.json` (shared with the Electron
//! app), the phone's LAN protocol, and the DRM sidecar's IPC.
//!
//! Times are `f64` milliseconds, as in JavaScript. `atMs` values are Unix-epoch milliseconds.

mod adapter;
mod backend;
mod catalog;
mod error;
mod library;
mod lyrics;
mod playback;
mod remote;
mod routes;
mod track;
mod volume;

pub use adapter::*;
pub use backend::*;
pub use catalog::*;
pub use error::*;
pub use library::*;
pub use lyrics::*;
pub use playback::*;
pub use remote::*;
pub use routes::*;
pub use track::*;
pub use volume::*;

/// Milliseconds since the Unix epoch: the clock every `atMs` uses.
pub fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}
