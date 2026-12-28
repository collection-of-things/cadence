//! Validation and JSON compatibility for the coordinator's `playback` settings section.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use cadence_protocol::{QueueItem, QueueState, RouteId, TrackRef};
use serde::Serialize;
use serde_json::{Map, Value};

pub const PLAYBACK_SECTION: &str = "playback";

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedPlayback {
    pub version: u8,
    pub queue: Arc<QueueState>,
    pub position_ms: f64,
    pub volume: f64,
    pub muted: bool,
    pub fidelity_mode: bool,
    pub replay_gain: bool,
    pub volume_by_route: BTreeMap<RouteId, f64>,
}

fn route_from_str(route: &str) -> Option<RouteId> {
    Some(match route {
        "local" => RouteId::Local,
        "spotify-librespot" => RouteId::SpotifyLibrespot,
        "spotify-web" => RouteId::SpotifyWeb,
        "apple-musickit" => RouteId::AppleMusickit,
        "youtube-music" => RouteId::YoutubeMusic,
        _ => return None,
    })
}

fn finite_number(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|n| n.is_finite())
}

fn integer_number(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    if let Some(i) = value.as_i64() {
        return Some(i);
    }
    let f = value.as_f64()?;
    if f.is_finite() && f.fract() == 0.0 && f >= i64::MIN as f64 && f <= i64::MAX as f64 { Some(f as i64) } else { None }
}

/// The track shape the Electron app's `isTrack` requires before a restore is trusted.
pub fn is_track_json(value: &Value) -> bool {
    let Some(track) = value.as_object() else { return false };
    if track.get("id").and_then(Value::as_str).is_none_or(str::is_empty) {
        return false;
    }
    if track.get("route").and_then(Value::as_str).and_then(route_from_str).is_none() {
        return false;
    }
    if track.get("provider").and_then(Value::as_str).is_none_or(str::is_empty) {
        return false;
    }
    if !track.get("title").is_some_and(Value::is_string) {
        return false;
    }
    let artists_ok = track
        .get("artists")
        .and_then(Value::as_array)
        .is_some_and(|artists| artists.iter().all(|artist| artist.get("name").is_some_and(Value::is_string)));
    if !artists_ok {
        return false;
    }
    if finite_number(track.get("durationMs")).is_none_or(|duration| duration < 0.0) {
        return false;
    }
    if !matches!(track.get("availability").and_then(Value::as_str), Some("available" | "unavailable" | "unknown")) {
        return false;
    }
    let Some(source) = track.get("source").and_then(Value::as_object) else { return false };
    match source.get("kind").and_then(Value::as_str) {
        Some("file") => source.get("path").is_some_and(Value::is_string),
        Some("provider") => source.get("providerItemId").is_some_and(Value::is_string),
        _ => false,
    }
}

fn is_queue_state(value: &Value) -> bool {
    let Some(queue) = value.as_object() else { return false };
    if !matches!(queue.get("owner").and_then(Value::as_str), Some("coordinator" | "provider")) {
        return false;
    }
    let Some(items) = queue.get("items").and_then(Value::as_array) else { return false };
    let Some(current_index) = integer_number(queue.get("currentIndex")) else { return false };
    if current_index < -1 || current_index >= items.len() as i64 {
        return false;
    }
    for item in items {
        let Some(item) = item.as_object() else { return false };
        if item.get("queueId").and_then(Value::as_str).is_none_or(str::is_empty) {
            return false;
        }
        if !item.get("track").is_some_and(is_track_json) {
            return false;
        }
    }
    if !queue.get("shuffle").is_some_and(Value::is_boolean) {
        return false;
    }
    let mut order_values = None;
    if let Some(order) = queue.get("shuffleOrder") {
        let Some(array) = order.as_array() else { return false };
        let mut parsed = Vec::with_capacity(array.len());
        for n in array {
            let Some(n) = integer_number(Some(n)) else { return false };
            parsed.push(n);
        }
        order_values = Some(parsed);
    }
    if queue.get("shuffle") == Some(&Value::Bool(true)) {
        let Some(order) = order_values else { return false };
        if order.len() != items.len() {
            return false;
        }
        let mut seen = HashSet::with_capacity(order.len());
        for n in order {
            if n < 0 || n as usize >= items.len() || !seen.insert(n) {
                return false;
            }
        }
    }
    matches!(queue.get("repeat").and_then(Value::as_str), Some("off" | "all" | "one"))
}

/// Parse the settings section; `None` when absent, wrong version, or corrupt.
pub fn parse_persisted_playback(value: &Value) -> Option<PersistedPlayback> {
    let object = value.as_object()?;
    if object.get("version") != Some(&Value::from(1)) || !object.get("queue").is_some_and(is_queue_state) {
        return None;
    }
    let queue: QueueState = serde_json::from_value(object.get("queue")?.clone()).ok()?;
    let mut volume_by_route = BTreeMap::new();
    if let Some(volumes) = object.get("volumeByRoute").and_then(Value::as_object) {
        for (route, volume) in volumes {
            if let (Some(route), Some(volume)) = (route_from_str(route), finite_number(Some(volume))) {
                volume_by_route.insert(route, volume.clamp(0.0, 1.5));
            }
        }
    }
    Some(PersistedPlayback {
        version: 1,
        queue: Arc::new(queue),
        position_ms: finite_number(object.get("positionMs")).unwrap_or(0.0),
        volume: finite_number(object.get("volume")).map_or(1.0, |v| v.clamp(0.0, 1.5)),
        muted: object.get("muted") == Some(&Value::Bool(true)),
        fidelity_mode: object.get("fidelityMode") == Some(&Value::Bool(true)),
        replay_gain: object.get("replayGain") == Some(&Value::Bool(true)),
        volume_by_route,
    })
}

/// Parse a provider-reported queue. Entries whose track fails full validation are dropped;
/// queue ids are re-stamped by the caller.
pub fn parse_provider_queue_items(value: Option<&serde_json::Value>, mut stamp: impl FnMut(QueueItem) -> QueueItem) -> Vec<QueueItem> {
    let Some(array) = value.and_then(Value::as_array) else { return Vec::new() };
    let mut items = Vec::new();
    for raw in array {
        let Some(object) = raw.as_object() else { continue };
        let Some(track_value) = object.get("track").filter(|v| is_track_json(v)) else { continue };
        let Ok(track) = serde_json::from_value::<TrackRef>(track_value.clone()) else { continue };
        let queue_id = object.get("queueId").and_then(Value::as_str).unwrap_or_default();
        let origin = object.get("origin").and_then(|v| serde_json::from_value(v.clone()).ok());
        items.push(stamp(QueueItem { queue_id: Arc::from(queue_id), track: Arc::new(track), origin }));
    }
    items
}

pub fn persisted_to_value(state: &PersistedPlayback) -> serde_json::Result<Value> {
    let mut object = Map::new();
    object.insert("version".into(), Value::from(state.version));
    object.insert("queue".into(), serde_json::to_value(&*state.queue)?);
    object.insert("positionMs".into(), serde_json::to_value(state.position_ms)?);
    object.insert("volume".into(), serde_json::to_value(state.volume)?);
    object.insert("muted".into(), Value::from(state.muted));
    object.insert("fidelityMode".into(), Value::from(state.fidelity_mode));
    object.insert("replayGain".into(), Value::from(state.replay_gain));
    let volumes: Map<String, Value> = state
        .volume_by_route
        .iter()
        .map(|(route, volume)| (route.as_str().to_owned(), serde_json::to_value(volume).unwrap_or(Value::from(0))))
        .collect();
    object.insert("volumeByRoute".into(), Value::Object(volumes));
    Ok(Value::Object(object))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rejects_out_of_bounds_current_index() {
        let corrupt = json!({
            "version": 1,
            "queue": {"owner":"coordinator","items":[],"currentIndex":0,"shuffle":false,"repeat":"off"},
            "positionMs": 0,
        });
        assert!(parse_persisted_playback(&corrupt).is_none());
    }
}
