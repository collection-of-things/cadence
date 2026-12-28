//! Typed in-process engine events. The stdio RPC uses `to_json`; native
//! embedding can subscribe to this enum directly and keep position/FFT hot
//! paths out of serde entirely.

use crate::decode::BitDepth;
use serde_json::{json, Value};
use std::sync::Arc;

/// An in-process event subscriber. Called on engine threads: keep it cheap.
pub type EventSink = Arc<dyn Fn(EngineEvent) + Send + Sync>;

#[derive(Clone, Debug)]
pub enum EngineEvent {
    State {
        generation_id: u64,
        state: &'static str,
        detail: Option<String>,
    },
    Output {
        device_name: String,
        sample_rate_hz: u32,
        channels: u32,
        bit_depth: BitDepth,
        exclusive: bool,
        fidelity_bypass: bool,
    },
    Error {
        generation_id: u64,
        queue_id: Option<String>,
        message: String,
        retriable: bool,
        terminal: bool,
    },
    TrackStarted {
        generation_id: u64,
        queue_id: String,
        duration_ms: u64,
        gapless: bool,
    },
    TrackEnded {
        generation_id: u64,
        queue_id: String,
        gapless: bool,
        continues: bool,
    },
    Position {
        generation_id: u64,
        position_ms: u64,
        duration_ms: u64,
        at_ms: u64,
    },
    Buffering {
        generation_id: u64,
        queue_id: String,
    },
    PrefetchReady {
        generation_id: u64,
        queue_id: String,
    },
    Fft {
        generation_id: u64,
        bands: Arc<[f32]>,
        peak: f32,
        at_ms: u64,
    },
}

impl EngineEvent {
    pub fn to_json(&self) -> Value {
        let params = match self {
            EngineEvent::State {
                generation_id,
                state,
                detail,
            } => {
                let mut p = json!({ "generationId": generation_id, "state": state });
                if let Some(detail) = detail {
                    p["detail"] = json!(detail);
                }
                p
            }
            EngineEvent::Output {
                device_name,
                sample_rate_hz,
                channels,
                bit_depth,
                exclusive,
                fidelity_bypass,
            } => json!({
                "deviceName": device_name,
                "sampleRateHz": sample_rate_hz,
                "channels": channels,
                "bitDepth": bit_depth,
                "exclusive": exclusive,
                "fidelityBypass": fidelity_bypass,
            }),
            EngineEvent::Error {
                generation_id,
                queue_id,
                message,
                retriable,
                terminal,
            } => {
                let mut p = json!({
                    "generationId": generation_id,
                    "message": message,
                    "retriable": retriable,
                });
                if let Some(queue_id) = queue_id {
                    p["queueId"] = json!(queue_id);
                }
                if *terminal {
                    p["terminal"] = json!(true);
                }
                p
            }
            EngineEvent::TrackStarted {
                generation_id,
                queue_id,
                duration_ms,
                gapless,
            } => json!({
                "generationId": generation_id,
                "queueId": queue_id,
                "durationMs": duration_ms,
                "gapless": gapless,
            }),
            EngineEvent::TrackEnded {
                generation_id,
                queue_id,
                gapless,
                continues,
            } => json!({
                "generationId": generation_id,
                "queueId": queue_id,
                "gapless": gapless,
                "continues": continues,
            }),
            EngineEvent::Position {
                generation_id,
                position_ms,
                duration_ms,
                at_ms,
            } => json!({
                "generationId": generation_id,
                "positionMs": position_ms,
                "durationMs": duration_ms,
                "atMs": at_ms,
            }),
            EngineEvent::Buffering {
                generation_id,
                queue_id,
            } => json!({
                "generationId": generation_id,
                "queueId": queue_id,
            }),
            EngineEvent::PrefetchReady {
                generation_id,
                queue_id,
            } => json!({
                "generationId": generation_id,
                "queueId": queue_id,
            }),
            EngineEvent::Fft {
                generation_id,
                bands,
                peak,
                at_ms,
            } => json!({
                "generationId": generation_id,
                "bands": bands.to_vec(),
                "peak": peak,
                "atMs": at_ms,
            }),
        };
        json!({
            "jsonrpc": "2.0",
            "method": self.method(),
            "params": params,
        })
    }

    pub fn method(&self) -> &'static str {
        match self {
            EngineEvent::State { .. } => "event.state",
            EngineEvent::Output { .. } => "event.output",
            EngineEvent::Error { .. } => "event.error",
            EngineEvent::TrackStarted { .. } => "event.trackStarted",
            EngineEvent::TrackEnded { .. } => "event.trackEnded",
            EngineEvent::Position { .. } => "event.position",
            EngineEvent::Buffering { .. } => "event.buffering",
            EngineEvent::PrefetchReady { .. } => "event.prefetchReady",
            EngineEvent::Fft { .. } => "event.fft",
        }
    }
}
