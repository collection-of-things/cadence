//! The JSON must match `packages/protocol` byte for key: the Electron app, the phone and the
//! DRM sidecar all read it.
use cadence_protocol::*;
use serde_json::{Value, json};

/// Parse, re-serialise and compare. Whole numbers may come back as floats, which JavaScript
/// reads as the same number, so compare with numbers normalised.
fn round_trip<T: serde::Serialize + serde::de::DeserializeOwned>(wire: Value) {
    let parsed: T = serde_json::from_value(wire.clone()).unwrap_or_else(|e| panic!("{e}: {wire}"));
    assert_eq!(normal(serde_json::to_value(&parsed).unwrap()), normal(wire));
}

fn normal(v: Value) -> Value {
    match v {
        Value::Number(n) => json!(n.as_f64()),
        Value::Array(a) => a.into_iter().map(normal).collect(),
        Value::Object(o) => o.into_iter().map(|(k, v)| (k, normal(v))).collect(),
        other => other,
    }
}

fn track() -> Value {
    json!({
        "id": "apple-musickit:1", "route": "apple-musickit", "provider": "apple", "title": "Song",
        "artists": [{"name": "A", "providerId": "9"}, {"name": "B"}], "durationMs": 1234.5, "trackNumber": 2,
        "artwork": {"url": "https://x/y.jpg", "width": 300}, "availability": "available",
        "source": {"kind": "provider", "providerItemId": "1", "catalogId": "1"}
    })
}

#[test]
fn tracks_and_queue() {
    round_trip::<TrackRef>(track());
    round_trip::<TrackRef>(json!({
        "id": "local:a", "route": "local", "provider": "local", "title": "T", "artists": [], "durationMs": 1,
        "source": {"kind": "file", "path": "/a.flac", "format": "flac"}, "availability": "unknown", "lyricsOffsetMs": -120
    }));
    round_trip::<QueueState>(json!({
        "owner": "coordinator", "items": [{"queueId": "q1", "track": track(), "origin": {"kind": "album", "id": "a"}}],
        "currentIndex": -1, "shuffle": true, "shuffleOrder": [0], "repeat": "one"
    }));
}

#[test]
fn snapshot_keeps_nulls() {
    round_trip::<PlaybackSnapshot>(json!({
        "status": "paused", "lease": null, "current": null, "positionMs": 0, "positionAtMs": 5, "durationMs": 0,
        "volume": 0.8, "muted": false
    }));
    round_trip::<PlaybackSnapshot>(json!({
        "status": "playing", "lease": {"generationId": 4, "route": "local", "queueId": "q1", "issuedAtMs": 1},
        "current": {"queueId": "q1", "track": track()}, "positionMs": 10.5, "positionAtMs": 5, "durationMs": 9,
        "volume": 1, "muted": true, "fidelityMode": true, "replayGain": false,
        "output": {"deviceName": "D", "sampleRateHz": 48000, "channels": 2, "bitDepth": "float", "fidelityBypass": false, "exclusive": false},
        "lastError": {"route": "local", "queueId": "q1", "message": "m", "retriable": true, "code": "x"}
    }));
}

#[test]
fn commands() {
    for wire in [
        json!({"kind": "setQueue", "items": [], "startIndex": 1, "autoplay": true}),
        json!({"kind": "insertNext", "items": []}),
        json!({"kind": "remove", "queueIds": ["a"]}),
        json!({"kind": "move", "fromIndex": 1, "toIndex": 0}),
        json!({"kind": "play"}),
        json!({"kind": "play", "queueId": "a"}),
        json!({"kind": "pause"}),
        json!({"kind": "seek", "positionMs": 5}),
        json!({"kind": "setRepeat", "repeat": "all"}),
        json!({"kind": "switchRoute", "queueId": "a", "route": "spotify-web"}),
        json!({"kind": "setFidelityMode", "enabled": true}),
    ] {
        round_trip::<PlaybackCommand>(wire);
    }
}

#[test]
fn events() {
    for wire in [
        json!({"kind": "position", "positionMs": 5, "atMs": 6, "generationId": 7}),
        json!({"kind": "trackEnded", "queueId": "a", "generationId": 7}),
        json!({"kind": "error", "route": "local", "message": "m", "retriable": false, "code": "unauthenticated"}),
        json!({"kind": "fft", "bands": [0.5, 0.25], "peak": 0.5, "atMs": 6, "generationId": 7}),
    ] {
        round_trip::<CoordinatorEvent>(wire);
    }
    for wire in [
        json!({"kind": "started", "generationId": 1, "queueId": "a", "promoted": true}),
        json!({"kind": "state", "status": "buffering", "generationId": 1}),
        json!({"kind": "ended", "generationId": 1, "gapless": true, "continues": true}),
        json!({"kind": "capabilitiesChanged"}),
    ] {
        round_trip::<AdapterEvent>(wire);
    }
}

#[test]
fn catalog() {
    for wire in [
        json!({"kind": "search", "text": "x", "types": ["song"], "limit": 5}),
        json!({"kind": "library", "collection": "songs", "offset": 100}),
        json!({"kind": "libraryDetail", "collection": "albums", "id": "l.1"}),
        json!({"kind": "lyrics", "songId": "1"}),
        json!({"kind": "addToLibrary", "ids": {"music-videos": ["1"]}}),
    ] {
        round_trip::<CatalogRequest>(wire);
    }
    let container =
        json!({"kind": "album", "id": "1", "route": "apple-musickit", "provider": "apple", "title": "A", "isLibraryItem": true});
    let artist = json!({"kind": "artist", "id": "1", "route": "apple-musickit", "provider": "apple", "name": "A", "genre": "Grunge"});
    let station = json!({"kind": "station", "id": "1", "route": "apple-musickit", "provider": "apple", "name": "S"});
    round_trip::<CatalogPage>(json!({
        "title": "P", "nextOffset": 25, "truncated": true,
        "lyricsLines": [{"startMs": 0, "endMs": 2, "words": [{"text": "hi ", "startMs": 0, "endMs": 1}]}],
        "sections": [{"id": "s", "title": "S", "entries": [
            {"kind": "song", "track": track()}, {"kind": "album", "album": container},
            {"kind": "artist", "artist": artist}, {"kind": "station", "station": station}
        ]}]
    }));
}

#[test]
fn remote() {
    let report = json!({"queueId": "q", "playing": true, "positionMs": 1, "durationMs": 2, "volume": 0.5});
    round_trip::<RemoteClientMessage>(json!({"kind": "output", "output": report}));
    round_trip::<RemoteClientMessage>(json!({"kind": "command", "command": {"kind": "setVolume", "volume": 0.5}}));
    assert!(
        serde_json::from_value::<RemoteClientMessage>(json!({"kind": "command", "command": {"kind": "setQueue", "items": []}})).is_err()
    );
    round_trip::<RemoteServerMessage>(json!({"kind": "session", "activeDeviceId": null, "serverNowMs": 1}));
    round_trip::<RemoteStatus>(json!({
        "enabled": true, "server": {"kind": "on", "port": 47820, "addresses": ["10.0.0.1"]}, "pairing": null,
        "devices": [{"id": "d", "name": "P", "pairedAtMs": 1, "lastSeenAtMs": null, "online": false}],
        "activeOutput": {"queueId": "q", "playing": true, "positionMs": 1, "durationMs": 2, "volume": 0.5,
            "deviceId": "d", "deviceName": "P", "reportedAtMs": 3}
    }));
}

#[test]
fn next_index_follows_shuffle_and_repeat() {
    let item =
        |id: &str| QueueItem { queue_id: id.into(), track: std::sync::Arc::new(serde_json::from_value(track()).unwrap()), origin: None };
    let mut q = QueueState { items: vec![item("a"), item("b"), item("c")], current_index: 2, ..QueueState::default() };
    assert_eq!(q.next_index(), None);
    q.repeat = RepeatMode::All;
    assert_eq!(q.next_index(), Some(0));
    q.shuffle = true;
    q.shuffle_order = Some(vec![2, 0, 1]);
    assert_eq!(q.next_index(), Some(0));
    q.current_index = 1;
    assert_eq!(q.next_index(), Some(2));
    q.repeat = RepeatMode::One;
    assert_eq!(q.next_index(), Some(1));
}

#[test]
fn volume_taper() {
    assert_eq!(volume_level_to_gain(0.5), 0.125);
    assert_eq!(volume_level_to_gain(1.2), 1.2);
    assert_eq!(volume_level_to_gain(f64::NAN), 0.0);
    assert!((volume_gain_to_level(volume_level_to_gain(0.37)) - 0.37).abs() < 1e-12);
}
