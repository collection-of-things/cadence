//! Deterministic canned backend for native Cadence UI development.

mod artist;
mod backend;
mod data;
mod search;
mod youtube;

pub use backend::{MockBackend, MockKind, MockOptions};
