use serde::{Deserialize, Serialize};

use crate::RouteId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LyricsSource {
    AppleMusic,
    Lrclib,
    Netease,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsRequest {
    pub route: RouteId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_id: Option<String>,
    pub title: String,
    /// Every credited artist, lead first.
    pub artists: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    pub duration_ms: f64,
}

/// One sung word or syllable. Its text carries its own trailing space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricWord {
    pub text: String,
    pub start_ms: f64,
    pub end_ms: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricLine {
    pub start_ms: f64,
    pub end_ms: f64,
    pub words: Vec<LyricWord>,
    /// Backing vocals sung under the line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Vec<LyricWord>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LyricsResult {
    /// LRC when synced, otherwise plain lines. Empty for an instrumental.
    pub text: String,
    pub synced: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<Vec<LyricLine>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub instrumental: bool,
    pub source: LyricsSource,
}
