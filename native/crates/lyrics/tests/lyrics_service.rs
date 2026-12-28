use async_trait::async_trait;
use cadence_lyrics::service::{
    HttpRequest, HttpResponse, LrclibRecord, LyricsDeps, LyricsHttp, LyricsService, ProviderLyrics, ProviderLyricsAnswer, normalize_title,
    score_record,
};
use cadence_protocol::{CadenceError, LyricLine, LyricWord, LyricsRequest, LyricsResult, LyricsSource, Result, RouteId};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SYNCED: &str = "[00:01.00]I been tryna call\n[00:04.00]I've been on my own";
const PLAIN: &str = "I been tryna call\nI've been on my own";
const LYRICSFILE: &str = r#"version: '1.0'
metadata:
  title: Blinding Lights
lines:
- text: 'I been tryna call '
  start_ms: 27395
  end_ms: 28960
  words:
  - text: 'I '
    start_ms: 27395
    end_ms: 27549
  - text: 'been '
    start_ms: 27549
    end_ms: 27740
  - text: "tryna "
    start_ms: 27740
    end_ms: 28077
  - text: 'call '
    start_ms: 28077
    end_ms: 28960
- text: ''
  start_ms: 29000
- text: '''I''ve been'
  start_ms: 30189
  end_ms: 30642
  words:
  - text: '''I''ve '
    start_ms: 30189
    end_ms: 30396
  - text: been
    start_ms: 30396
    end_ms: 30642
plain: |-
  I been tryna call
"#;

fn request(over: impl FnOnce(&mut LyricsRequest)) -> LyricsRequest {
    let mut req = LyricsRequest {
        route: RouteId::SpotifyWeb,
        catalog_id: None,
        title: "Blinding Lights".into(),
        artists: vec!["The Weeknd".into()],
        album: Some("After Hours".into()),
        duration_ms: 200_000.0,
    };
    over(&mut req);
    req
}

fn base_request() -> LyricsRequest {
    request(|_| {})
}

#[derive(Clone)]
enum Answer {
    Json(Value),
    Status(u16),
    Error(String),
    Missing,
}

#[derive(Default)]
struct FakeHttp {
    routes: Mutex<HashMap<String, Answer>>,
    calls: Mutex<Vec<String>>,
    user_agents: Mutex<Vec<String>>,
}

impl FakeHttp {
    fn new(routes: impl IntoIterator<Item = (&'static str, Answer)>) -> Arc<Self> {
        Arc::new(Self { routes: Mutex::new(routes.into_iter().map(|(k, v)| (k.to_string(), v)).collect()), ..Self::default() })
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn set(&self, key: &str, answer: Answer) {
        self.routes.lock().unwrap().insert(key.into(), answer);
    }
}

#[async_trait]
impl LyricsHttp for FakeHttp {
    async fn get(&self, request: &HttpRequest) -> Result<HttpResponse> {
        let url = reqwest::Url::parse(&request.url).map_err(|e| CadenceError::new(e.to_string()))?;
        self.user_agents.lock().unwrap().push(request.user_agent.clone());
        let query = url.query_pairs().into_owned().collect::<HashMap<_, _>>();
        let path = url.path().trim_start_matches("/api/");
        let key = if path == "search" {
            format!("search:{}", query.get("q").or_else(|| query.get("track_name")).map_or("", String::as_str))
        } else {
            path.to_string()
        };
        let shown = format!("{}?{}", url.path(), url.query().unwrap_or(""));
        self.calls.lock().unwrap().push(shown);
        let answer = self.routes.lock().unwrap().get(&key).cloned().unwrap_or(Answer::Missing);
        match answer {
            Answer::Json(value) => Ok(HttpResponse { status: 200, body: serde_json::to_string(&value).unwrap() }),
            Answer::Status(status) => Ok(HttpResponse { status, body: String::new() }),
            Answer::Error(message) => Err(CadenceError::new(message)),
            Answer::Missing => Ok(HttpResponse { status: 404, body: "{}".into() }),
        }
    }
}

fn record(over: Value) -> Value {
    let mut base = json!({
        "trackName": "Blinding Lights",
        "artistName": "The Weeknd",
        "albumName": "After Hours",
        "duration": 200,
        "instrumental": false,
        "plainLyrics": PLAIN,
        "syncedLyrics": SYNCED,
    });
    if let (Some(base), Some(over)) = (base.as_object_mut(), over.as_object()) {
        for (key, value) in over {
            base.insert(key.clone(), value.clone());
        }
    }
    base
}

fn lrclib_record(over: Value) -> LrclibRecord {
    serde_json::from_value(record(over)).expect("test record shape")
}

fn service(http: Arc<FakeHttp>, provider: Option<Arc<dyn ProviderLyrics>>) -> LyricsService {
    LyricsService::new(LyricsDeps { app_version: "9".into(), provider, http: Some(http), log: None })
}

struct StaticProvider(Option<ProviderLyricsAnswer>);

#[async_trait]
impl ProviderLyrics for StaticProvider {
    async fn lyrics(&self, _route: RouteId, _catalog_id: &str) -> Result<Option<ProviderLyricsAnswer>> {
        Ok(self.0.clone())
    }
}

fn apple(text: &str, lines: Option<Vec<LyricLine>>) -> Arc<dyn ProviderLyrics> {
    Arc::new(StaticProvider(Some(ProviderLyricsAnswer { text: text.into(), lines })))
}

#[test]
fn matches_complete_artist_names_including_collaboration() {
    let req = request(|r| r.artists = vec!["Air".into()]);
    assert!(score_record(&req, &lrclib_record(json!({"artistName":"Air Supply"}))).is_none());
    assert!(score_record(&req, &lrclib_record(json!({"artistName":"Air feat. Someone"}))).is_some());
}

#[tokio::test]
async fn chooses_usable_word_timing_over_incomplete_exact_match() {
    let http = FakeHttp::new([
        ("get", Answer::Json(record(json!({"hasWordSync":true,"lyricsfile":"invalid"})))),
        ("search:Blinding Lights", Answer::Json(json!([record(json!({"hasWordSync":true,"lyricsfile":LYRICSFILE}))]))),
    ]);
    let got = service(http, None).find(base_request()).await.expect("lookup");
    assert_eq!(got.and_then(|g| g.lines).map_or(0, |l| l.len()), 2);
}

struct HangingProvider;

#[async_trait]
impl ProviderLyrics for HangingProvider {
    async fn lyrics(&self, _route: RouteId, _catalog_id: &str) -> Result<Option<ProviderLyricsAnswer>> {
        std::future::pending().await
    }
}

#[tokio::test(start_paused = true)]
async fn falls_back_and_allows_retry_if_provider_never_answers() {
    let http = FakeHttp::new([("get", Answer::Json(record(json!({"hasWordSync":true,"lyricsfile":LYRICSFILE}))))]);
    let service = Arc::new(service(http.clone(), Some(Arc::new(HangingProvider))));
    for i in 1..=2 {
        let svc = service.clone();
        let pending = tokio::spawn(async move {
            svc.find(request(|r| {
                r.route = RouteId::AppleMusickit;
                r.catalog_id = Some("123".into());
            }))
            .await
        });
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_millis(8100)).await;
        tokio::task::yield_now().await;
        assert_eq!(http.calls().len(), i);
        let got = pending.await.expect("task").expect("lookup");
        assert_eq!(got.map(|g| g.source), Some(LyricsSource::Lrclib));
    }
}

#[tokio::test]
async fn prefers_provider_word_timed_lyrics_and_skips_lrclib() {
    let http = FakeHttp::new([("get", Answer::Json(record(json!({}))))]);
    let lines = vec![LyricLine {
        start_ms: 2000.0,
        end_ms: 3000.0,
        words: vec![
            LyricWord { text: "Apple ".into(), start_ms: 2000.0, end_ms: 2500.0 },
            LyricWord { text: "line".into(), start_ms: 2500.0, end_ms: 3000.0 },
        ],
        background: None,
    }];
    let got = service(http.clone(), Some(apple("[00:02.00]Apple line", Some(lines.clone()))))
        .find(request(|r| {
            r.route = RouteId::AppleMusickit;
            r.catalog_id = Some("123".into());
        }))
        .await
        .expect("lookup");
    assert_eq!(
        got,
        Some(LyricsResult {
            text: "[00:02.00]Apple line".into(),
            synced: true,
            lines: Some(lines),
            instrumental: false,
            source: LyricsSource::AppleMusic
        })
    );
    assert!(http.calls().is_empty());
}

#[tokio::test]
async fn keeps_provider_line_timing_when_lrclib_has_no_word_timing_either() {
    let http = FakeHttp::new([("get", Answer::Json(record(json!({}))))]);
    let got = service(http, Some(apple("[00:02.00]Apple line", None)))
        .find(request(|r| {
            r.route = RouteId::AppleMusickit;
            r.catalog_id = Some("123".into());
        }))
        .await
        .expect("lookup");
    assert_eq!(
        got,
        Some(LyricsResult {
            text: "[00:02.00]Apple line".into(),
            synced: true,
            lines: None,
            instrumental: false,
            source: LyricsSource::AppleMusic
        })
    );
}

#[tokio::test]
async fn takes_lrclib_word_timing_over_provider_line_timing() {
    let http = FakeHttp::new([("get", Answer::Json(record(json!({"hasWordSync":true,"lyricsfile":LYRICSFILE}))))]);
    let got = service(http, Some(apple("[00:02.00]Apple line", None)))
        .find(request(|r| {
            r.route = RouteId::AppleMusickit;
            r.catalog_id = Some("123".into());
        }))
        .await
        .expect("lookup")
        .expect("lyrics");
    assert_eq!(got.source, LyricsSource::Lrclib);
    let texts: Vec<_> = got.lines.as_ref().unwrap()[0].words.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(texts, ["I ", "been ", "tryna ", "call "]);
}

#[tokio::test]
async fn searches_for_word_timed_upload_when_exact_has_only_line_timing() {
    let http = FakeHttp::new([
        ("get", Answer::Json(record(json!({})))),
        ("search:Blinding Lights", Answer::Json(json!([record(json!({"albumName":"Hits","hasWordSync":true,"lyricsfile":LYRICSFILE}))]))),
    ]);
    let got = service(http, None).find(base_request()).await.expect("lookup");
    assert_eq!(got.and_then(|g| g.lines).map_or(0, |l| l.len()), 2);
}

#[tokio::test]
async fn takes_lrclib_synced_over_provider_plain_text() {
    let http = FakeHttp::new([("get", Answer::Json(record(json!({}))))]);
    let got = service(http, Some(apple("Apple line", None)))
        .find(request(|r| {
            r.route = RouteId::AppleMusickit;
            r.catalog_id = Some("123".into());
        }))
        .await
        .expect("lookup")
        .expect("lyrics");
    assert_eq!(got.text, SYNCED);
    assert!(got.synced);
    assert_eq!(got.source, LyricsSource::Lrclib);
}

#[tokio::test]
async fn keeps_provider_plain_when_lrclib_has_nothing_synced() {
    let http = FakeHttp::new([("get", Answer::Json(record(json!({"syncedLyrics":null}))))]);
    let got = service(http, Some(apple("Apple line", None)))
        .find(request(|r| {
            r.route = RouteId::AppleMusickit;
            r.catalog_id = Some("123".into());
        }))
        .await
        .expect("lookup")
        .expect("lyrics");
    assert_eq!(got.text, "Apple line");
    assert!(!got.synced);
    assert_eq!(got.source, LyricsSource::AppleMusic);
}

#[tokio::test]
async fn falls_back_to_lrclib_when_provider_has_no_lyrics() {
    let http = FakeHttp::new([("get", Answer::Json(record(json!({}))))]);
    let no_lyrics: Arc<dyn ProviderLyrics> = Arc::new(StaticProvider(None));
    let got = service(http, Some(no_lyrics))
        .find(request(|r| {
            r.route = RouteId::AppleMusickit;
            r.catalog_id = Some("123".into());
        }))
        .await
        .expect("lookup")
        .expect("lyrics");
    assert_eq!(got.source, LyricsSource::Lrclib);
    assert!(got.synced);
}

#[tokio::test]
async fn searches_when_exact_misses_matching_across_catalog_spellings() {
    let http = FakeHttp::new([(
        "search:Blinding Lights - 2020 Remaster",
        Answer::Json(json!([
            record(json!({"trackName":"Something Else"})),
            record(json!({"duration":263,"albumName":"The Weeknd Videos"})),
            record(json!({"trackName":"Blinding Lights","duration":201,"syncedLyrics":null})),
            record(json!({"trackName":"Blinding Lights","duration":200.4,"albumName":"Essentials"})),
        ])),
    )]);
    let got = service(http.clone(), None)
        .find(request(|r| r.title = "Blinding Lights - 2020 Remaster".into()))
        .await
        .expect("lookup")
        .expect("lyrics");
    assert_eq!(got.text, SYNCED);
    assert!(got.synced);
    assert_eq!(got.source, LyricsSource::Lrclib);
    let calls = http.calls();
    assert!(calls[0].starts_with("/api/get?"));
    assert!(calls[1].starts_with("/api/search?"));
}

#[tokio::test]
async fn reports_instrumentals() {
    let http = FakeHttp::new([("get", Answer::Json(record(json!({"instrumental":true,"plainLyrics":null,"syncedLyrics":null}))))]);
    let got = service(http, None).find(base_request()).await.expect("lookup");
    assert_eq!(
        got,
        Some(LyricsResult { text: String::new(), synced: false, lines: None, instrumental: true, source: LyricsSource::Lrclib })
    );
}

#[tokio::test]
async fn returns_none_when_no_source_has_lyrics_and_caches_answer() {
    let http = FakeHttp::new([]);
    let svc = service(http.clone(), None);
    assert!(svc.find(base_request()).await.expect("lookup").is_none());
    let made = http.calls().len();
    assert!(svc.find(base_request()).await.expect("lookup").is_none());
    assert_eq!(http.calls().len(), made);
}

#[tokio::test]
async fn does_not_cache_lookup_that_could_not_reach_lrclib() {
    let http = FakeHttp::new([("get", Answer::Error("fetch failed".into()))]);
    let svc = service(http.clone(), None);
    assert!(svc.find(base_request()).await.expect("lookup").is_none());
    http.set("get", Answer::Json(record(json!({}))));
    assert!(svc.find(base_request()).await.expect("lookup").is_some_and(|r| r.synced));
}

#[tokio::test]
async fn still_searches_after_exact_fails_and_retries_later() {
    let http = FakeHttp::new([("get", Answer::Status(503)), ("search:Blinding Lights", Answer::Json(json!([record(json!({}))])))]);
    let svc = service(http.clone(), None);
    let got = svc.find(base_request()).await.expect("lookup").expect("lyrics");
    assert_eq!(got.source, LyricsSource::Lrclib);
    assert!(got.synced);
    svc.find(base_request()).await.expect("lookup");
    assert_eq!(http.calls().iter().filter(|url| url.starts_with("/api/get?")).count(), 2);
}

#[tokio::test]
async fn keeps_exact_match_when_search_cannot_be_reached_and_retries_later() {
    let http = FakeHttp::new([("get", Answer::Json(record(json!({})))), ("search:Blinding Lights", Answer::Error("fetch failed".into()))]);
    let svc = service(http.clone(), None);
    assert!(svc.find(base_request()).await.expect("lookup").is_some_and(|r| r.synced && r.source == LyricsSource::Lrclib));
    let before = http.calls().len();
    svc.find(base_request()).await.expect("lookup");
    assert!(http.calls().len() > before);
}

fn netease_song(over: Value) -> Value {
    let mut base = json!({"id":7,"name":"Blinding Lights","artists":[{"name":"The Weeknd"}],"duration":200_045});
    if let (Some(base), Some(over)) = (base.as_object_mut(), over.as_object()) {
        for (key, value) in over {
            base.insert(key.clone(), value.clone());
        }
    }
    base
}

fn netease_lyric() -> Value {
    json!({
        "lrc":{"lyric":"[00:27.24]I've been tryna call"},
        "yrc":{"lyric":"[27360,1290](27360,240,0)I've (27600,90,0)been (27690,360,0)tryna (28050,600,0)call"},
    })
}

#[tokio::test]
async fn asks_netease_for_word_timing_when_lrclib_has_only_line_timing() {
    let http = FakeHttp::new([
        ("get", Answer::Json(record(json!({})))),
        (
            "search/get",
            Answer::Json(json!({"result":{"songs":[netease_song(json!({"id":1,"duration":260_000})),netease_song(json!({}))]}})),
        ),
        ("song/lyric/v1", Answer::Json(netease_lyric())),
    ]);
    let got = service(http.clone(), None).find(base_request()).await.expect("lookup").expect("lyrics");
    assert_eq!(got.source, LyricsSource::Netease);
    assert!(got.synced);
    assert_eq!(got.text, "[00:27.24]I've been tryna call");
    let texts: Vec<_> = got.lines.as_ref().unwrap()[0].words.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(texts, ["I've ", "been ", "tryna ", "call"]);
    assert!(http.calls().last().is_some_and(|c| c.contains("id=7")));
}

#[tokio::test]
async fn does_not_ask_netease_once_lrclib_has_word_timing() {
    let http = FakeHttp::new([("get", Answer::Json(record(json!({"hasWordSync":true,"lyricsfile":LYRICSFILE}))))]);
    service(http.clone(), None).find(base_request()).await.expect("lookup");
    assert!(!http.calls().iter().any(|c| c.starts_with("/api/search/get")));
}

#[tokio::test]
async fn keeps_lrclib_when_netease_matches_another_song_or_has_less() {
    let other = FakeHttp::new([
        ("get", Answer::Json(record(json!({})))),
        (
            "search/get",
            Answer::Json(json!({"result":{"songs":[netease_song(json!({"name":"Blinding Lights (Remix)","artists":[{"name":"DJ"}]}))]}})),
        ),
    ]);
    let got = service(other, None).find(base_request()).await.expect("lookup").expect("lyrics");
    assert_eq!(got.source, LyricsSource::Lrclib);

    let plain = FakeHttp::new([
        ("get", Answer::Json(record(json!({})))),
        ("search/get", Answer::Json(json!({"result":{"songs":[netease_song(json!({}))]}}))),
        ("song/lyric/v1", Answer::Json(json!({"lrc":{"lyric":"Just text"}}))),
    ]);
    let got = service(plain, None).find(base_request()).await.expect("lookup").expect("lyrics");
    assert_eq!(got.source, LyricsSource::Lrclib);
}

#[tokio::test]
async fn keeps_lrclib_when_netease_cannot_be_reached_and_retries_later() {
    let http = FakeHttp::new([("get", Answer::Json(record(json!({})))), ("search/get", Answer::Error("fetch failed".into()))]);
    let svc = service(http.clone(), None);
    let got = svc.find(base_request()).await.expect("lookup").expect("lyrics");
    assert_eq!(got.source, LyricsSource::Lrclib);
    assert!(got.synced);
    let before = http.calls().len();
    svc.find(base_request()).await.expect("lookup");
    assert!(http.calls().len() > before);
}

#[tokio::test]
async fn names_itself_to_lrclib() {
    let http = FakeHttp::new([("get", Answer::Json(record(json!({}))))]);
    service(http.clone(), None).find(base_request()).await.expect("lookup");
    assert_eq!(http.user_agents.lock().unwrap().first().map(String::as_str), Some("Cadence/9"));
}

#[test]
fn normalizes_catalog_title_variants() {
    assert_eq!(normalize_title("Blinding Lights (feat. Someone)"), "blinding lights");
    assert_eq!(normalize_title("Don't Stop Me Now - Remastered 2011"), "don t stop me now");
    assert_eq!(normalize_title("Hey Jude [2015 Remaster]"), "hey jude");
    assert_eq!(normalize_title("Café del Mar"), "cafe del mar");
}

#[test]
fn rejects_another_artist_or_different_edit() {
    assert!(score_record(&base_request(), &lrclib_record(json!({"artistName":"Someone Else"}))).is_none());
    assert!(score_record(&base_request(), &lrclib_record(json!({"duration":260}))).is_none());
    let duet = request(|r| r.artists = vec!["The Weeknd".into(), "Rosalía".into()]);
    assert!(score_record(&duet, &lrclib_record(json!({}))).is_some());
}

#[tokio::test]
async fn bounds_cache_at_three_hundred_lookups() {
    let http = FakeHttp::new([("get", Answer::Json(record(json!({"hasWordSync":true,"lyricsfile":LYRICSFILE}))))]);
    let svc = service(http.clone(), None);
    let req = |album: String| {
        request(|r| {
            r.album = Some(album);
            r.catalog_id = None;
        })
    };
    for i in 0..300 {
        svc.find(req(format!("album {i}"))).await.expect("lookup");
    }
    let calls_after_fill = http.calls().len();
    svc.find(req("album 0".into())).await.expect("lookup");
    assert_eq!(http.calls().len(), calls_after_fill, "the oldest entry should still be cached at the limit");

    svc.find(req("album 300".into())).await.expect("lookup");
    let calls_after_insert = http.calls().len();
    assert!(calls_after_insert > calls_after_fill);
    svc.find(req("album 1".into())).await.expect("lookup");
    assert!(http.calls().len() > calls_after_insert, "the oldest entry should have been evicted");
}

#[tokio::test]
async fn cache_key_rounds_duration_to_seconds() {
    let http = FakeHttp::new([("get", Answer::Json(record(json!({"hasWordSync":true,"lyricsfile":LYRICSFILE}))))]);
    let svc = service(http.clone(), None);
    svc.find(request(|r| r.duration_ms = 200_100.0)).await.expect("lookup");
    let calls = http.calls().len();
    svc.find(request(|r| r.duration_ms = 200_400.0)).await.expect("lookup");
    assert_eq!(http.calls().len(), calls);
}

struct GatedErrorHttp {
    entered: AtomicUsize,
    gate: Arc<tokio::sync::Mutex<()>>,
}

#[async_trait]
impl LyricsHttp for GatedErrorHttp {
    async fn get(&self, _request: &HttpRequest) -> Result<HttpResponse> {
        self.entered.fetch_add(1, Ordering::SeqCst);
        let _permit = self.gate.lock().await;
        Err(CadenceError::new("fetch failed"))
    }
}

#[tokio::test]
async fn concurrent_calls_share_one_failed_lookup() {
    let gate = Arc::new(tokio::sync::Mutex::new(()));
    let permit = gate.lock().await;
    let http = Arc::new(GatedErrorHttp { entered: AtomicUsize::new(0), gate: gate.clone() });
    let svc = Arc::new(LyricsService::new(LyricsDeps { app_version: "9".into(), provider: None, http: Some(http.clone()), log: None }));
    let first = {
        let svc = svc.clone();
        tokio::spawn(async move { svc.find(base_request()).await })
    };
    let second = {
        let svc = svc.clone();
        tokio::spawn(async move { svc.find(base_request()).await })
    };
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert_eq!(http.entered.load(Ordering::SeqCst), 1);
    drop(permit);
    assert!(first.await.expect("first task").expect("lookup").is_none());
    assert!(second.await.expect("second task").expect("lookup").is_none());
    assert_eq!(http.entered.load(Ordering::SeqCst), 3);
}
