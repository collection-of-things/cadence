//! The audio engine as the Spotify route sees it: a place to push decoded PCM.

use std::sync::Arc;

use async_trait::async_trait;
use cadence_engine::{AudioEngine, EngineEvent, PcmStream, StreamSpec};
use cadence_protocol::Result;
use cadence_spotify::{PcmEvent, PcmGraph, PcmSpec, PcmWriter};

pub(crate) struct EngineGraph(pub Arc<AudioEngine>);

#[async_trait]
impl PcmGraph for EngineGraph {
    async fn open_stream(&self, spec: PcmSpec) -> Result<Box<dyn PcmWriter>> {
        let stream = self
            .0
            .open_stream(StreamSpec {
                queue_id: spec.queue_id.to_string(),
                generation_id: spec.generation_id,
                sample_rate_hz: spec.sample_rate_hz,
                channels: u32::from(spec.channels),
                bit_depth: spec.bit_depth,
                position_ms: spec.position_ms,
            })
            .await?;
        Ok(Box::new(EngineWriter(stream)))
    }

    async fn play(&self, generation_id: i64) -> Result<()> {
        self.0.play(generation_id).await
    }

    async fn pause(&self, generation_id: i64) -> Result<()> {
        self.0.pause(generation_id).await
    }

    async fn stop(&self, generation_id: i64) -> Result<()> {
        self.0.cancel(generation_id).await
    }

    async fn set_volume(&self, volume: f64) -> Result<()> {
        self.0.set_volume_gain(volume).await
    }

    fn subscribe(&self, f: Arc<dyn Fn(PcmEvent) + Send + Sync>) {
        self.0.subscribe(Arc::new(move |event| {
            if let Some(event) = pcm_event(event) {
                f(event);
            }
        }));
    }
}

fn pcm_event(event: EngineEvent) -> Option<PcmEvent> {
    match event {
        EngineEvent::Position { generation_id, position_ms, at_ms, .. } => Some(PcmEvent::Position {
            generation_id: i64::try_from(generation_id).ok()?,
            position_ms: position_ms as f64,
            at_ms: at_ms as f64,
        }),
        EngineEvent::TrackEnded { generation_id, queue_id, .. } => {
            Some(PcmEvent::TrackEnded { generation_id: i64::try_from(generation_id).ok()?, queue_id: Some(queue_id.into()) })
        }
        EngineEvent::Error { generation_id, message, retriable, .. } => {
            Some(PcmEvent::Error { generation_id: i64::try_from(generation_id).ok(), message, retriable })
        }
        _ => None,
    }
}

struct EngineWriter(PcmStream);

impl PcmWriter for EngineWriter {
    fn write(&mut self, bytes: &[u8]) -> Result<()> {
        self.0.write(bytes)
    }

    fn end(&mut self) {
        self.0.end();
    }

    fn abort(&mut self) {
        self.0.abort();
    }
}
