use std::sync::{Arc, Mutex};

use cadence_mock::{MockBackend, MockKind, MockOptions};
use cadence_protocol::{Backend, CatalogCollection, CatalogRequest, LibraryQuery, ProviderId, Result, RouteId, Task};
use serde_json::{Number, Value, json};

fn run<T: Send + 'static>(backend: &Arc<MockBackend>, task: Task<T>) -> Result<T> {
    let slot = Arc::new(Mutex::new(None));
    let written = slot.clone();
    backend.spawn(Box::pin(async move {
        let result = task.await;
        *written.lock().expect("fixture result slot poisoned") = Some(result);
    }));
    slot.lock().expect("fixture result slot poisoned").take().expect("spawned mock task did not complete")
}

fn fnv(text: &str) -> String {
    let mut hash = 14_695_981_039_346_656_037u64;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1_099_511_628_211);
    }
    format!("{hash:016x}")
}

fn normalize_string(text: &str) -> String {
    if let Some(position) = text.rfind("/demo-art/") {
        let file = &text[position + "/demo-art/".len()..];
        if file.ends_with(".jpg") && !file.contains('/') {
            return format!("demo-art:{file}");
        }
    }
    if text.starts_with("demo-art/") && text.ends_with(".jpg") {
        return format!("demo-art:{}", &text["demo-art/".len()..]);
    }
    let bytes = text.len();
    if bytes > 120 { format!("#fnv1a64:{bytes}:{}", fnv(text)) } else { text.into() }
}

fn normalize(value: Value) -> Value {
    match value {
        Value::String(text) => Value::String(normalize_string(&text)),
        Value::Array(items) => Value::Array(items.into_iter().map(normalize).collect()),
        Value::Object(object) => Value::Object(object.into_iter().map(|(key, value)| (key, normalize(value))).collect()),
        Value::Number(number) => {
            Value::Number(Number::from_f64(number.as_f64().expect("JSON number is finite")).expect("finite JSON number"))
        }
        value => value,
    }
}

fn normalized<T: serde::Serialize>(value: T) -> Value {
    normalize(serde_json::to_value(value).expect("mock data serializes"))
}

fn dump_kind(kind: MockKind) -> Value {
    let api = MockBackend::new(MockOptions { kind, signed_in: false, platform: ProviderId::Local, start_playing: false, tracks: None });
    let tracks = run(&api, api.library_tracks(LibraryQuery::default())).expect("tracks");
    let albums = run(&api, api.library_albums(LibraryQuery::default())).expect("albums");
    let artists = run(&api, api.library_artists(LibraryQuery::default())).expect("artists");
    let counts = run(&api, api.library_counts()).expect("counts");
    let query = |request: CatalogRequest| run(&api, api.catalog(RouteId::AppleMusickit, request)).expect("catalog page");
    normalized(json!({
        "library": {
            "tracks": tracks,
            "albums": albums,
            "artists": artists,
            "counts": counts,
        },
        "home": query(CatalogRequest::Home { offset: None }),
        "apple": {
            "browse": query(CatalogRequest::Browse { offset: None }),
            "radio": query(CatalogRequest::Radio),
            "songs": query(CatalogRequest::Library { collection: CatalogCollection::Songs, offset: Some(0), limit: Some(100) }),
            "albums": query(CatalogRequest::Library { collection: CatalogCollection::Albums, offset: None, limit: None }),
            "artists": query(CatalogRequest::Library { collection: CatalogCollection::Artists, offset: None, limit: None }),
            "playlists": query(CatalogRequest::Library { collection: CatalogCollection::Playlists, offset: None, limit: None }),
        }
    }))
}

fn first_diff(a: &Value, b: &Value, path: &mut String) -> Option<String> {
    if a == b {
        return None;
    }
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => {
            for key in a.keys().chain(b.keys()) {
                let base = path.clone();
                if !path.is_empty() {
                    path.push('.');
                }
                path.push_str(key);
                let found = match (a.get(key), b.get(key)) {
                    (Some(a), Some(b)) => first_diff(a, b, path),
                    (None, Some(b)) => Some(format!("{path}: missing in fixture, rust has {b}")),
                    (Some(a), None) => Some(format!("{path}: fixture has {a}, missing in rust")),
                    (None, None) => None,
                };
                if found.is_some() {
                    return found;
                }
                *path = base;
            }
            Some(format!("{path}: objects differ"))
        }
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                return Some(format!("{path}: array lengths {} and {}", a.len(), b.len()));
            }
            for (i, (a, b)) in a.iter().zip(b).enumerate() {
                let base = path.clone();
                path.push_str(&format!("[{i}]"));
                if let Some(found) = first_diff(a, b, path) {
                    return Some(found);
                }
                *path = base;
            }
            Some(format!("{path}: arrays differ"))
        }
        _ => Some(format!("{path}: fixture {a:?}, rust {b:?}")),
    }
}

#[test]
fn library_home_and_apple_shelves_match_react_fixture() {
    let fixture_text = include_str!("fixtures/react-mock-dump.json");
    assert!(fixture_text.len() < 200 * 1024, "fixture is {} bytes", fixture_text.len());
    let fixture = normalize(serde_json::from_str::<Value>(fixture_text).expect("fixture parses"));
    let rust = normalize(json!({
        "1": dump_kind(MockKind::Plain),
        "demo": dump_kind(MockKind::Demo),
        "worst": dump_kind(MockKind::Worst),
    }));
    if rust != fixture {
        panic!("{}", first_diff(&fixture, &rust, &mut String::new()).unwrap_or_else(|| "unknown difference".into()));
    }
}
