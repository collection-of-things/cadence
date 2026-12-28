//! NetEase Cloud Music's public, token-free JSON lyrics endpoints.

use cadence_protocol::{LyricLine, LyricWord, LyricsResult, LyricsSource};
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;
use std::sync::OnceLock;

const API: &str = "https://music.163.com/api";

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct NeteaseArtist {
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NeteaseSong {
    pub id: u64,
    pub name: String,
    pub artists: Option<Vec<NeteaseArtist>>,
    pub album: Option<NeteaseAlbum>,
    /// Milliseconds.
    pub duration: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NeteaseAlbum {
    pub name: String,
}

pub fn search_url(query: &str) -> String {
    url_with_params(&format!("{API}/search/get"), &[("s", query), ("type", "1"), ("limit", "10")])
}

pub fn lyric_url(id: u64) -> String {
    let id = id.to_string();
    url_with_params(&format!("{API}/song/lyric/v1"), &[("id", &id), ("lv", "-1"), ("yv", "-1")])
}

fn url_with_params(base: &str, params: &[(&str, &str)]) -> String {
    let mut url = reqwest::Url::parse(base).expect("NetEase base URLs are valid constants");
    {
        let mut pairs = url.query_pairs_mut();
        for (key, value) in params {
            pairs.append_pair(key, value);
        }
    }
    url.into()
}

/// Songs from a search response; anything malformed is dropped.
pub fn songs_from(body: &Value) -> Vec<NeteaseSong> {
    let Some(songs) = body.get("result").and_then(|r| r.get("songs")).and_then(Value::as_array) else {
        return Vec::new();
    };
    songs
        .iter()
        .filter_map(|song| {
            let id = song.get("id")?.as_u64()?;
            let name = song.get("name")?.as_str()?.to_string();
            let artists = song.get("artists").and_then(Value::as_array).map(|artists| {
                artists
                    .iter()
                    .filter_map(|artist| artist.get("name").and_then(Value::as_str).map(|name| NeteaseArtist { name: name.to_string() }))
                    .collect()
            });
            let album = song
                .get("album")
                .and_then(|album| album.get("name"))
                .and_then(Value::as_str)
                .map(|name| NeteaseAlbum { name: name.to_string() });
            let duration = song.get("duration").and_then(Value::as_f64);
            Some(NeteaseSong { id, name, artists, album, duration })
        })
        .collect()
}

fn credit_regex() -> &'static Regex {
    static CREDIT: OnceLock<Regex> = OnceLock::new();
    CREDIT.get_or_init(|| {
        Regex::new(
            r"(?i)^\s*(?:作词|作詞|作曲|编曲|編曲|制作人|製作人|监制|監製|混音|母带|母帶|和声|和聲|录音|錄音|吉他|贝斯|鼓|键盘|弦乐|出品|发行|企划|统筹|词|曲|Lyrics|Lyricist|Composer|Composed|Written|Producer|Produced|Arranger|Arranged|Mixed|Mastered)[^:：]{0,20}[:：]",
        )
        .expect("static NetEase credit regex is valid")
    })
}

fn is_credit(text: &str) -> bool {
    credit_regex().is_match(text)
}

fn is_synced(text: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^\s*\[\d+:\d{2}(?:[.:]\d{1,3})?\]").expect("static lyric timestamp regex is valid")).is_match(text)
}

/// NetEase's LRC without the JSON credit rows and credit lines.
pub fn clean_lrc(src: &str) -> String {
    static STAMPS: OnceLock<Regex> = OnceLock::new();
    let stamps = STAMPS.get_or_init(|| Regex::new(r"^(?:\[[^\]]*\])+").expect("static LRC stamp strip regex is valid"));
    src.split('\n')
        .map(|row| row.strip_suffix('\r').unwrap_or(row))
        .filter(|row| {
            let t = row.trim();
            if t.is_empty() || t.starts_with('{') {
                return false;
            }
            !is_credit(stamps.replace(t, "").as_ref())
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

/// Word-timed lines from `yrc`, or `None` unless every sung line has words.
pub fn parse_yrc(src: &str) -> Option<Vec<LyricLine>> {
    static HEAD: OnceLock<Regex> = OnceLock::new();
    static STAMP: OnceLock<Regex> = OnceLock::new();
    static OFFSET: OnceLock<Regex> = OnceLock::new();
    let head_re = HEAD.get_or_init(|| Regex::new(r"^\[(\d+),(\d+)\]").expect("static YRC line regex is valid"));
    let stamp_re = STAMP.get_or_init(|| Regex::new(r"\((\d+),(\d+),\d+\)").expect("static YRC word regex is valid"));
    let offset_re = OFFSET.get_or_init(|| Regex::new(r"(?i)^\[offset:\s*([+-]?\d+)\s*\]$").expect("static YRC offset regex is valid"));
    let mut out = Vec::new();
    let mut offset_ms = 0.0;
    for row in src.split('\n').map(|row| row.strip_suffix('\r').unwrap_or(row)) {
        if let Some(off) = offset_re.captures(row.trim()) {
            offset_ms = off.get(1).and_then(|x| x.as_str().parse().ok()).unwrap_or(0.0);
            continue;
        }
        let Some(head) = head_re.captures(row) else { continue };
        let body = &row[head.get(0).map_or(0, |m| m.end())..];
        if body.trim().is_empty() || is_credit(body) {
            continue;
        }
        let stamps: Vec<_> = stamp_re.captures_iter(body).collect();
        // Text before the first stamp would be untimed.
        if stamps.is_empty() || !body[..stamps[0].get(0).map_or(0, |m| m.start())].trim().is_empty() {
            return None;
        }
        let mut words: Vec<LyricWord> = Vec::new();
        for (index, m) in stamps.iter().enumerate() {
            let whole = m.get(0)?;
            let end = stamps.get(index + 1).and_then(|next| next.get(0)).map_or(body.len(), |next| next.start());
            let raw_text = &body[whole.end()..end];
            if raw_text.is_empty() {
                continue;
            }
            if raw_text.trim().is_empty() {
                if let Some(prev) = words.last_mut()
                    && !prev.text.ends_with(char::is_whitespace)
                {
                    prev.text.push(' ');
                }
                continue;
            }
            let text = if raw_text.starts_with(char::is_whitespace) {
                if let Some(prev) = words.last_mut()
                    && !prev.text.ends_with(char::is_whitespace)
                {
                    prev.text.push(' ');
                }
                raw_text.trim_start().to_string()
            } else {
                raw_text.to_string()
            };
            let start_ms = (m.get(1)?.as_str().parse::<f64>().ok()? - offset_ms).max(0.0);
            let length = m.get(2)?.as_str().parse::<f64>().ok()?.max(0.0);
            words.push(LyricWord { text, start_ms, end_ms: start_ms + length });
        }
        let line: String = words.iter().map(|w| w.text.as_str()).collect();
        if line.trim().is_empty() || is_credit(&line) {
            continue;
        }
        let start_ms = (head.get(1)?.as_str().parse::<f64>().ok()? - offset_ms).max(0.0);
        let length = head.get(2)?.as_str().parse::<f64>().ok()?.max(0.0);
        out.push(LyricLine { start_ms, end_ms: start_ms + length, words, background: None });
    }
    (!out.is_empty()).then_some(out)
}

fn stamp(ms: f64) -> String {
    let cs = (ms / 10.0).round() as i64;
    let m = cs.div_euclid(6000);
    let seconds = (cs.rem_euclid(6000) as f64) / 100.0;
    format!("[{m:02}:{seconds:05.2}]")
}

fn nested_lyric<'a>(body: &'a Value, key: &str) -> Option<&'a str> {
    body.get(key).and_then(|v| v.get("lyric")).and_then(Value::as_str)
}

/// The lyrics a lyric response holds, best form first.
pub fn from_lyric_response(body: &Value) -> Option<LyricsResult> {
    let lrc = clean_lrc(nested_lyric(body, "lrc").unwrap_or(""));
    let pure_music =
        body.get("pureMusic").and_then(Value::as_bool) == Some(true) || lrc.contains("纯音乐，请欣赏") || lrc.contains("純音樂，請欣賞");
    if pure_music {
        return Some(LyricsResult { text: String::new(), synced: false, lines: None, instrumental: true, source: LyricsSource::Netease });
    }
    let lines = nested_lyric(body, "yrc").and_then(parse_yrc);
    let lrc_synced = is_synced(&lrc);
    // Without synced LRC alongside, the word lines supply the line times.
    let text = if !lrc.is_empty() && (lrc_synced || lines.is_none()) {
        lrc
    } else {
        lines
            .as_ref()
            .map(|lines| {
                lines
                    .iter()
                    .map(|line| {
                        format!("{}{}", stamp(line.start_ms), line.words.iter().map(|w| w.text.as_str()).collect::<String>().trim())
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default()
    };
    if text.is_empty() {
        return None;
    }
    if lines.is_none() && !lrc_synced {
        return Some(LyricsResult { text, synced: false, lines: None, instrumental: false, source: LyricsSource::Netease });
    }
    Some(LyricsResult { text, synced: true, lines, instrumental: false, source: LyricsSource::Netease })
}
