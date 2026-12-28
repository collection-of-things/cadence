//! Apple Music at the quality Apple's own app plays: lossless and hi-res.
//!
//! The browser engine behind the usual Apple Music route only ever gets 256 kbps AAC. Here Apple's Music
//! app plays the song, muted, and a helper process hands its samples to Cadence's audio engine, so
//! volume, EQ, spectrum and the output device work as for a local file. Cadence sees neither the stream
//! nor its keys, and never writes the sound to disk.
//!
//! [`LosslessApple`] wraps the sidecar's Apple route. Search, catalog, lyrics and sign-in stay with the
//! sidecar; only playback moves, and only while the listener has switched it on.

mod adapter;
mod bridge;
mod timeline;

pub use adapter::LosslessApple;
pub use bridge::{BRIDGE_ENV, discover};
