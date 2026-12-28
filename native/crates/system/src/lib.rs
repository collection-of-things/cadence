//! Operating-system integration for native Cadence: profile location, single instance,
//! Now Playing/media keys, and what to do about sleep. Rune delivers the power and window events
//! themselves.
//!
//! None of these APIs poll. Media commands arrive from the OS, while the
//! single-instance listener parks a thread in `accept`. `MediaSession` must be created on the
//! UI/main thread; on macOS and Windows the OS objects it registers belong to that thread's
//! event loop. Its command callback, and the callback of [`acquire_instance`], may be invoked on
//! another thread and must marshal work back to the UI.

mod data_dir;
mod host_name;
mod instance;
mod media;
mod power;

pub use data_dir::data_dir;
pub use host_name::host_name;
pub use instance::{Acquire, InstanceGuard, acquire_instance};
pub use media::{MediaArtwork, MediaCommand, MediaInfo, MediaSession};
pub use power::{SuspendAction, SuspendPolicy};
