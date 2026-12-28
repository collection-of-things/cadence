use std::sync::{Arc, Mutex};

use cadence_mock::{MockBackend, MockKind, MockOptions};
use cadence_protocol::{Backend, CatalogCollection, CatalogRequest, LibraryQuery, ProviderId, Result, RouteId, Task};
use serde_json::{Value, json};

fn run<T: Send + 'static>(backend: &Arc<MockBackend>, task: Task<T>) -> Result<T> {
    let slot = Arc::new(Mutex::new(None));
    let written = slot.clone();
    backend.spawn(Box::pin(async move {
        let result = task.await;
        *written.lock().expect("dump result slot poisoned") = Some(result);
    }));
    slot.lock().expect("dump result slot poisoned").take().expect("spawned mock task did not complete")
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

fn main() {
    let out = json!({
        "1": dump_kind(MockKind::Plain),
        "demo": dump_kind(MockKind::Demo),
        "worst": dump_kind(MockKind::Worst),
    });
    println!("{}", serde_json::to_string(&out).expect("dump serializes"));
}
