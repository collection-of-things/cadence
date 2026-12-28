use std::sync::Arc;

use async_trait::async_trait;
use cadence_protocol::{BitDepth, Result};

/// Format of one PCM stream in the shared audio graph.
#[derive(Clone, Debug, PartialEq)]
pub struct PcmSpec {
    pub queue_id: Arc<str>,
    pub generation_id: i64,
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub bit_depth: BitDepth,
    pub position_ms: u64,
}

/// Events produced by the shared audio graph.
#[derive(Clone, Debug, PartialEq)]
pub enum PcmEvent {
    Position { generation_id: i64, position_ms: f64, at_ms: f64 },
    TrackEnded { generation_id: i64, queue_id: Option<Arc<str>> },
    Error { generation_id: Option<i64>, message: String, retriable: bool },
}

/// The shared audio graph. `PcmWriter::write` blocks for backpressure.
#[async_trait]
pub trait PcmGraph: Send + Sync + 'static {
    async fn open_stream(&self, spec: PcmSpec) -> Result<Box<dyn PcmWriter>>;
    async fn play(&self, generation_id: i64) -> Result<()>;
    async fn pause(&self, generation_id: i64) -> Result<()>;
    async fn stop(&self, generation_id: i64) -> Result<()>;
    async fn set_volume(&self, volume: f64) -> Result<()>;
    fn subscribe(&self, f: Arc<dyn Fn(PcmEvent) + Send + Sync>);
}

/// One writable PCM stream. `end` finishes the stream normally; `abort` discards it.
pub trait PcmWriter: Send {
    fn write(&mut self, bytes: &[u8]) -> Result<()>;
    fn end(&mut self);
    fn abort(&mut self);
}
