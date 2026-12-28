mod lyricsfile;
mod netease;

pub use lyricsfile::parse_lyricsfile;
pub use netease::{NeteaseSong, clean_lrc, from_lyric_response, lyric_url, parse_yrc, search_url, songs_from};

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use cadence_protocol::{CadenceError, LyricLine, LyricsRequest, LyricsResult, LyricsSource, Result, RouteId};
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::watch;
use unicode_normalization::UnicodeNormalization;

const LRCLIB: &str = "https://lrclib.net/api";
const LOOKUP_TIMEOUT: Duration = Duration::from_millis(8_000);
const DURATION_SLACK_S: f64 = 3.0;
const CACHE_LIMIT: usize = 300;

/// Lyrics supplied by the route being played. `text` is raw LRC when it is synced and plain text
/// otherwise; `lines` is the provider's word timing when it has it.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderLyricsAnswer {
    pub text: String,
    pub lines: Option<Vec<LyricLine>>,
}

/// The route's own lyrics. Return `Ok(None)` when the route has none for this catalog song.
#[async_trait]
pub trait ProviderLyrics: Send + Sync {
    async fn lyrics(&self, route: RouteId, catalog_id: &str) -> Result<Option<ProviderLyricsAnswer>>;
}

/// One GET a lyrics source needs. The response body is UTF-8 JSON text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpRequest {
    pub url: String,
    pub user_agent: String,
    pub timeout_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

/// HTTP as the service uses it: one JSON GET, no redirects or cookies of its own. Tests inject a
/// table of answers; production uses [`ReqwestHttp`].
#[async_trait]
pub trait LyricsHttp: Send + Sync {
    async fn get(&self, request: &HttpRequest) -> Result<HttpResponse>;
}

/// The production HTTP client. Its `reqwest::Client` is built on the first request, not when the
/// service starts.
pub struct ReqwestHttp {
    client: OnceLock<std::result::Result<reqwest::Client, String>>,
}

impl ReqwestHttp {
    pub fn new() -> Self {
        Self { client: OnceLock::new() }
    }

    fn client(&self) -> Result<&reqwest::Client> {
        self.client
            .get_or_init(|| reqwest::Client::builder().use_rustls_tls().build().map_err(|e| e.to_string()))
            .as_ref()
            .map_err(|e| CadenceError::new(format!("lyrics HTTP client could not start: {e}")))
    }
}

impl Default for ReqwestHttp {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl LyricsHttp for ReqwestHttp {
    async fn get(&self, request: &HttpRequest) -> Result<HttpResponse> {
        let response = self
            .client()?
            .get(&request.url)
            .header(reqwest::header::USER_AGENT, &request.user_agent)
            .header(reqwest::header::ACCEPT, "application/json")
            .timeout(Duration::from_millis(request.timeout_ms))
            .send()
            .await
            .map_err(|e| CadenceError::new(e.to_string()))?;
        let status = response.status().as_u16();
        let body = response.text().await.map_err(|e| CadenceError::new(e.to_string()))?;
        Ok(HttpResponse { status, body })
    }
}

/// Dependencies for [`LyricsService`].
pub struct LyricsDeps {
    /// The app version used in the `Cadence/<version>` user agent LRCLIB asks for.
    pub app_version: String,
    /// Absent when no route has lyrics of its own.
    pub provider: Option<Arc<dyn ProviderLyrics>>,
    /// Injected in tests. `None` uses [`ReqwestHttp`], still without creating a client at startup.
    pub http: Option<Arc<dyn LyricsHttp>>,
    /// Diagnostic lines, matching the Electron service's optional logger.
    pub log: Option<Arc<dyn Fn(String) + Send + Sync>>,
}

/// One LRCLIB record, with the fields the scoring and result conversion read.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LrclibRecord {
    pub track_name: Option<String>,
    pub artist_name: Option<String>,
    pub album_name: Option<String>,
    pub duration: Option<f64>,
    pub instrumental: Option<bool>,
    pub plain_lyrics: Option<String>,
    pub synced_lyrics: Option<String>,
    pub has_word_sync: Option<bool>,
    pub lyricsfile: Option<String>,
}

fn is_synced(text: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^\s*\[\d+:\d{2}(?:[.:]\d{1,3})?\]").expect("static lyric timestamp regex is valid")).is_match(text)
}

fn strip_marks(s: &str) -> String {
    s.nfkd().filter(|c| !('\u{0300}'..='\u{036f}').contains(c)).collect()
}

fn words_and_numbers(s: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[^\p{L}\p{N}]+").expect("static Unicode punctuation regex is valid"))
        .replace_all(s, " ")
        .trim()
        .to_string()
}

/// Strip what catalogs disagree on: featured artists, remaster and edition tags, and punctuation.
/// `"Song (feat. X) - 2011 Remaster"` becomes `"song"`.
pub fn normalize_title(title: &str) -> String {
    static FEAT_PARENS: OnceLock<Regex> = OnceLock::new();
    static FEAT_TAIL: OnceLock<Regex> = OnceLock::new();
    static EDITION_PARENS: OnceLock<Regex> = OnceLock::new();
    static EDITION_TAIL: OnceLock<Regex> = OnceLock::new();
    let lower = title.to_lowercase();
    let without_feat = FEAT_PARENS
        .get_or_init(|| Regex::new(r"\s*[\(\[](?:feat|ft|with)\.?\s[^\)\]]*[\)\]]").expect("static feature regex is valid"))
        .replace_all(&lower, "");
    let without_tail = FEAT_TAIL
        .get_or_init(|| Regex::new(r"\s+(?:feat|ft)\.?\s.*$").expect("static feature-tail regex is valid"))
        .replace_all(&without_feat, "");
    let without_editions = EDITION_PARENS
        .get_or_init(|| {
            Regex::new(r"\s*[\(\[][^\)\]]*(?:remaster|version|edit|mix|mono|stereo|deluxe|live|explicit|clean)[^\)\]]*[\)\]]")
                .expect("static edition regex is valid")
        })
        .replace_all(&without_tail, "");
    let without_edition_tail = EDITION_TAIL
        .get_or_init(|| {
            Regex::new(r"\s+-\s+.*(?:remaster|version|edit|mix|mono|stereo|live|explicit|clean).*$")
                .expect("static edition-tail regex is valid")
        })
        .replace_all(&without_editions, "");
    words_and_numbers(&strip_marks(&without_edition_tail))
}

fn normalize_artist(artist: &str) -> String {
    words_and_numbers(&strip_marks(&artist.to_lowercase()))
}

/// Split `"A & B"`, `"A, B"`, `"A feat. B"` into normalized names.
fn artist_names(artists: &[String]) -> Vec<String> {
    static SPLIT: OnceLock<Regex> = OnceLock::new();
    let split = SPLIT.get_or_init(|| {
        Regex::new(r"(?i)\s*(?:,|&|\bx\b|\band\b|\bfeat\.?|\bft\.?|\bwith\b)\s*").expect("static artist split regex is valid")
    });
    artists
        .iter()
        .flat_map(|artist| split.split(artist).map(str::to_string).collect::<Vec<_>>())
        .map(|name| normalize_artist(&name))
        .filter(|name| !name.is_empty())
        .collect()
}

/// How far a catalog entry's length is from the request's, in seconds, or `None` when it is another
/// song, another artist or another edit.
pub fn match_gap(req: &LyricsRequest, title: &str, artists: &[String], duration_s: Option<f64>) -> Option<f64> {
    if normalize_title(title) != normalize_title(&req.title) {
        return None;
    }
    let wanted = artist_names(&req.artists);
    let got = artist_names(artists);
    if !wanted.is_empty() && !wanted.iter().any(|w| got.contains(w)) {
        return None;
    }
    let gap = match duration_s {
        Some(duration) if req.duration_ms > 0.0 => (duration - req.duration_ms / 1000.0).abs(),
        _ => 0.0,
    };
    (gap <= DURATION_SLACK_S).then_some(gap)
}

fn trimmed_nonempty(value: &Option<String>) -> bool {
    value.as_deref().is_some_and(|s| !s.trim().is_empty())
}

/// How well an LRCLIB record matches the request, or `None` when it is the wrong song. Synced text
/// and a closer duration score higher.
pub fn score_record(req: &LyricsRequest, rec: &LrclibRecord) -> Option<f64> {
    if !trimmed_nonempty(&rec.synced_lyrics) && !trimmed_nonempty(&rec.plain_lyrics) && rec.instrumental != Some(true) {
        return None;
    }
    let artists = [rec.artist_name.clone().unwrap_or_default()];
    let gap = match_gap(req, rec.track_name.as_deref().unwrap_or(""), &artists, rec.duration)?;
    let mut score = 10.0 - gap;
    if trimmed_nonempty(&rec.synced_lyrics) {
        score += 20.0;
    }
    if trimmed_nonempty(&rec.synced_lyrics)
        && rec.has_word_sync == Some(true)
        && rec.lyricsfile.as_deref().and_then(parse_lyricsfile).is_some()
    {
        score += 10.0;
    }
    if req.album.as_deref().is_some_and(|album| normalize_title(rec.album_name.as_deref().unwrap_or("")) == normalize_title(album)) {
        score += 2.0;
    }
    Some(score)
}

fn from_record(rec: &LrclibRecord) -> Option<LyricsResult> {
    if let Some(synced) = rec.synced_lyrics.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let lines = if rec.has_word_sync == Some(true) { rec.lyricsfile.as_deref().and_then(parse_lyricsfile) } else { None };
        return Some(LyricsResult { text: synced.to_string(), synced: true, lines, instrumental: false, source: LyricsSource::Lrclib });
    }
    if let Some(plain) = rec.plain_lyrics.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        return Some(LyricsResult {
            text: plain.to_string(),
            synced: false,
            lines: None,
            instrumental: false,
            source: LyricsSource::Lrclib,
        });
    }
    if rec.instrumental == Some(true) {
        return Some(LyricsResult { text: String::new(), synced: false, lines: None, instrumental: true, source: LyricsSource::Lrclib });
    }
    None
}

/// Word-timed > line-timed > plain > nothing.
fn rank(result: Option<&LyricsResult>) -> u8 {
    match result {
        None => 0,
        Some(r) if r.lines.as_ref().is_some_and(|lines| !lines.is_empty()) => 3,
        Some(r) if r.synced => 2,
        Some(_) => 1,
    }
}

#[derive(Debug)]
struct LookupFailed(String);

impl fmt::Display for LookupFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LookupFailed {}

struct PendingLookup {
    complete: watch::Sender<bool>,
    result: Mutex<Option<Option<LyricsResult>>>,
}

impl PendingLookup {
    fn new() -> Self {
        let (complete, _) = watch::channel(false);
        Self { complete, result: Mutex::new(None) }
    }

    fn finish(&self, result: Option<LyricsResult>) {
        *self.result.lock().unwrap_or_else(|p| p.into_inner()) = Some(result);
        self.complete.send_replace(true);
    }

    fn result(&self) -> Option<Option<LyricsResult>> {
        self.result.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

enum CacheEntry {
    Ready(Option<LyricsResult>),
    Pending(Arc<PendingLookup>),
}

#[derive(Default)]
struct Cache {
    entries: HashMap<String, CacheEntry>,
    recency: VecDeque<String>,
}

impl Cache {
    fn get_ready(&mut self, key: &str) -> Option<Option<LyricsResult>> {
        if !matches!(self.entries.get(key), Some(CacheEntry::Ready(_))) {
            return None;
        }
        if let Some(pos) = self.recency.iter().position(|k| k == key)
            && let Some(k) = self.recency.remove(pos)
        {
            self.recency.push_back(k);
        }
        match self.entries.get(key) {
            Some(CacheEntry::Ready(result)) => Some(result.clone()),
            _ => None,
        }
    }

    fn pending(&self, key: &str) -> Option<Arc<PendingLookup>> {
        match self.entries.get(key) {
            Some(CacheEntry::Pending(notify)) => Some(notify.clone()),
            _ => None,
        }
    }

    fn insert_pending(&mut self, key: String, pending: Arc<PendingLookup>) {
        self.recency.push_back(key.clone());
        self.entries.insert(key, CacheEntry::Pending(pending));
    }

    fn finish(&mut self, key: &str, result: Option<LyricsResult>, failed: bool) {
        if failed {
            if let Some(pos) = self.recency.iter().position(|k| k == key) {
                self.recency.remove(pos);
            }
            self.entries.remove(key);
            return;
        }
        self.entries.insert(key.to_string(), CacheEntry::Ready(result));
        while self.entries.len() > CACHE_LIMIT {
            let Some(oldest) = self.recency.pop_front() else { break };
            self.entries.remove(&oldest);
        }
    }
}

/// Finds the best lyrics for a track across sources.
pub struct LyricsService {
    provider: Option<Arc<dyn ProviderLyrics>>,
    http: Arc<dyn LyricsHttp>,
    user_agent: String,
    log: Option<Arc<dyn Fn(String) + Send + Sync>>,
    cache: Mutex<Cache>,
}

impl LyricsService {
    pub fn new(deps: LyricsDeps) -> Self {
        Self {
            provider: deps.provider,
            http: deps.http.unwrap_or_else(|| Arc::new(ReqwestHttp::new())),
            user_agent: format!("Cadence/{}", deps.app_version),
            log: deps.log,
            cache: Mutex::new(Cache::default()),
        }
    }

    /// Best lyrics for a track, or `Ok(None)` when no source has any. Concurrent calls for the same
    /// track share one lookup; successful negative answers are cached, transport failures are not.
    pub async fn find(&self, request: LyricsRequest) -> Result<Option<LyricsResult>> {
        let key = serde_json::to_string(&serde_json::json!([
            request.route.as_str(),
            request.catalog_id.as_deref().unwrap_or(""),
            request.title,
            request.artists,
            request.album.as_deref().unwrap_or(""),
            (request.duration_ms / 1000.0).round(),
        ]))
        .map_err(|e| CadenceError::fatal(format!("lyrics cache key could not be encoded: {e}")))?;

        enum CacheState {
            Wait(Arc<PendingLookup>),
            Leader(Arc<PendingLookup>),
        }
        let notify = loop {
            let state = {
                let mut cache = self.cache.lock().unwrap_or_else(|p| p.into_inner());
                if let Some(hit) = cache.get_ready(&key) {
                    return Ok(hit);
                }
                if let Some(pending) = cache.pending(&key) {
                    CacheState::Wait(pending)
                } else {
                    let pending = Arc::new(PendingLookup::new());
                    cache.insert_pending(key.clone(), pending.clone());
                    CacheState::Leader(pending)
                }
            };
            match state {
                CacheState::Wait(pending) => {
                    let mut complete = pending.complete.subscribe();
                    if let Some(result) = pending.result() {
                        return Ok(result);
                    }
                    if complete.changed().await.is_ok()
                        && let Some(result) = pending.result()
                    {
                        return Ok(result);
                    }
                }
                CacheState::Leader(pending) => break pending,
            }
        };

        let mut failed = false;
        let result = self.lookup(&request, &mut failed).await;
        {
            let mut cache = self.cache.lock().unwrap_or_else(|p| p.into_inner());
            cache.finish(&key, result.clone(), failed);
        }
        notify.finish(result.clone());
        Ok(result)
    }

    fn log(&self, line: String) {
        if let Some(log) = &self.log {
            log(line);
        }
    }

    async fn lookup(&self, req: &LyricsRequest, failed: &mut bool) -> Option<LyricsResult> {
        let own = match self.provider_lookup(req).await {
            Ok(own) => own,
            Err(e) => {
                *failed = true;
                self.log(format!("provider lyrics failed: {e}"));
                None
            }
        };
        if rank(own.as_ref()) == 3 {
            return own;
        }
        let open = match self.lrclib_lookup(req, failed).await {
            Ok(open) => open,
            Err(e) => {
                *failed = true;
                self.log(format!("LRCLIB lookup failed: {e}"));
                None
            }
        };
        // On a tie the provider's lyrics are for this exact recording.
        let best = if rank(open.as_ref()) > rank(own.as_ref()) { open } else { own };
        if rank(best.as_ref()) == 3 || best.as_ref().is_some_and(|r| r.instrumental) {
            return best;
        }
        let netease = match self.netease_lookup(req).await {
            Ok(netease) => netease,
            Err(e) => {
                *failed = true;
                self.log(format!("NetEase lookup failed: {e}"));
                None
            }
        };
        if rank(netease.as_ref()) > rank(best.as_ref()) { netease } else { best }
    }

    async fn provider_lookup(&self, req: &LyricsRequest) -> std::result::Result<Option<LyricsResult>, LookupFailed> {
        let (Some(catalog_id), Some(provider)) = (req.catalog_id.as_deref(), self.provider.as_ref()) else {
            return Ok(None);
        };
        let got = match tokio::time::timeout(LOOKUP_TIMEOUT, provider.lyrics(req.route, catalog_id)).await {
            Ok(Ok(got)) => got,
            Ok(Err(e)) => return Err(LookupFailed(e.message)),
            Err(_) => return Err(LookupFailed("provider timed out".into())),
        };
        let Some(got) = got else { return Ok(None) };
        let text = got.text.trim();
        if text.is_empty() {
            return Ok(None);
        }
        let synced = is_synced(text);
        Ok(Some(LyricsResult {
            text: text.to_string(),
            synced,
            lines: if synced { got.lines.filter(|lines| !lines.is_empty()) } else { None },
            instrumental: false,
            source: LyricsSource::AppleMusic,
        }))
    }

    async fn lrclib_lookup(&self, req: &LyricsRequest, failed: &mut bool) -> std::result::Result<Option<LyricsResult>, LookupFailed> {
        let artist = req.artists.join(", ");
        if req.title.trim().is_empty() || artist.trim().is_empty() {
            return Ok(None);
        }
        let mut best_score = f64::NEG_INFINITY;
        let mut best: Option<LrclibRecord> = None;
        fn consider(req: &LyricsRequest, best_score: &mut f64, best: &mut Option<LrclibRecord>, rec: Option<LrclibRecord>) {
            if let Some(rec) = rec
                && let Some(score) = score_record(req, &rec)
                && score > *best_score
            {
                *best_score = score;
                *best = Some(rec);
            }
        }
        let result = |best: &Option<LrclibRecord>| best.as_ref().and_then(from_record);
        let done = |best: &Option<LrclibRecord>| {
            let r = result(best);
            rank(r.as_ref()) == 3 || r.as_ref().is_some_and(|r| r.instrumental)
        };

        if req.duration_ms > 0.0 {
            let duration = (req.duration_ms / 1000.0).round().to_string();
            let mut params = vec![("track_name", req.title.as_str()), ("artist_name", artist.as_str()), ("duration", duration.as_str())];
            if let Some(album) = &req.album {
                params.insert(2, ("album_name", album.as_str()));
            }
            match self.lrclib_record("get", &params).await {
                Ok(rec) => consider(req, &mut best_score, &mut best, rec),
                Err(e) => {
                    *failed = true;
                    self.log(format!("LRCLIB exact lookup failed: {e}"));
                }
            }
            if done(&best) {
                return Ok(result(&best));
            }
        }

        let queries = [
            vec![("track_name", req.title.clone()), ("artist_name", req.artists.first().cloned().unwrap_or_else(|| artist.clone()))],
            vec![("q", format!("{} {}", normalize_title(&req.title), normalize_artist(req.artists.first().unwrap_or(&artist))))],
        ];
        for query in queries {
            match self.lrclib_list("search", &query.iter().map(|(k, v)| (*k, v.as_str())).collect::<Vec<_>>()).await {
                Ok(list) => {
                    for rec in list.unwrap_or_default() {
                        consider(req, &mut best_score, &mut best, Some(rec));
                    }
                    if done(&best) || best.as_ref().and_then(|r| r.synced_lyrics.as_ref()).is_some() {
                        break;
                    }
                }
                Err(e) => {
                    if best.is_none() {
                        return Err(e);
                    }
                    *failed = true;
                    self.log(format!("LRCLIB search failed: {e}"));
                    break;
                }
            }
        }
        Ok(result(&best))
    }

    async fn netease_lookup(&self, req: &LyricsRequest) -> std::result::Result<Option<LyricsResult>, LookupFailed> {
        let artist = req.artists.first().cloned().unwrap_or_default();
        if req.title.trim().is_empty() || artist.trim().is_empty() {
            return Ok(None);
        }
        let body = self.json_value(&search_url(&format!("{} {}", normalize_title(&req.title), artist))).await?;
        let songs = body.as_ref().map(songs_from).unwrap_or_default();
        let mut best: Option<(f64, u64)> = None;
        for song in songs {
            let artists = song.artists.clone().unwrap_or_default().into_iter().map(|a| a.name).collect::<Vec<_>>();
            if let Some(gap) = match_gap(req, &song.name, &artists, song.duration.map(|d| d / 1000.0))
                && best.is_none_or(|(best_gap, _)| gap < best_gap)
            {
                best = Some((gap, song.id));
            }
        }
        let Some((_, id)) = best else { return Ok(None) };
        let body = self.json_value(&lyric_url(id)).await?;
        Ok(body.as_ref().and_then(from_lyric_response))
    }

    async fn lrclib_record(&self, path: &str, params: &[(&str, &str)]) -> std::result::Result<Option<LrclibRecord>, LookupFailed> {
        let url = url_with_params(&format!("{LRCLIB}/{path}"), params);
        let body = self.json_text(&url).await?;
        body.map(|body| serde_json::from_str(&body).map_err(|e| LookupFailed(e.to_string()))).transpose()
    }

    async fn lrclib_list(&self, path: &str, params: &[(&str, &str)]) -> std::result::Result<Option<Vec<LrclibRecord>>, LookupFailed> {
        let url = url_with_params(&format!("{LRCLIB}/{path}"), params);
        let body = self.json_text(&url).await?;
        body.map(|body| serde_json::from_str(&body).map_err(|e| LookupFailed(e.to_string()))).transpose()
    }

    async fn json_value(&self, url: &str) -> std::result::Result<Option<Value>, LookupFailed> {
        let body = self.json_text(url).await?;
        body.map(|body| serde_json::from_str(&body).map_err(|e| LookupFailed(e.to_string()))).transpose()
    }

    /// One JSON GET. `Ok(None)` on 404; `Err` when unreachable or malformed.
    async fn json_text(&self, url: &str) -> std::result::Result<Option<String>, LookupFailed> {
        let request =
            HttpRequest { url: url.to_string(), user_agent: self.user_agent.clone(), timeout_ms: LOOKUP_TIMEOUT.as_millis() as u64 };
        let response = self.http.get(&request).await.map_err(|e| LookupFailed(e.message))?;
        if response.status == 404 {
            return Ok(None);
        }
        if !(200..300).contains(&response.status) {
            return Err(LookupFailed(format!("HTTP {}", response.status)));
        }
        Ok(Some(response.body))
    }
}

fn url_with_params(base: &str, params: &[(&str, &str)]) -> String {
    let mut url = reqwest::Url::parse(base).expect("lyrics source base URLs are valid constants");
    {
        let mut pairs = url.query_pairs_mut();
        for (key, value) in params {
            pairs.append_pair(key, value);
        }
    }
    url.into()
}
