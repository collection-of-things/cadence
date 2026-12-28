use cadence_lyrics::service::{clean_lrc, from_lyric_response, parse_yrc, songs_from};
use cadence_protocol::{LyricWord, LyricsSource};
use serde_json::json;

const CREDITS: [&str; 3] = [
    r#"{"t":0,"c":[{"tx":"作词: "},{"tx":"Freddie Mercury"}]}"#,
    r#"{"t":25,"c":[{"tx":"作曲: "},{"tx":"Freddie Mercury"}]}"#,
    r#"{"t":75,"c":[{"tx":"制作人: "},{"tx":"Roy Thomas Baker"},{"tx":"/"},{"tx":"Queen"}]}"#,
];

fn joined(rows: &[&str]) -> String {
    rows.join("\n")
}

fn lrc() -> String {
    let mut rows: Vec<&str> = CREDITS.to_vec();
    rows.extend(["[00:00.100]", "[00:00.136]Is this the real life", "[00:03.872]Is this just fantasy"]);
    joined(&rows)
}

fn yrc() -> String {
    let mut rows: Vec<&str> = CREDITS.to_vec();
    rows.extend([
        "[180,3180](180,450,0)Is (630,360,0)this (990,330,0)the (1320,900,0)real (2220,1140,0)life",
        "[3840,2820](3840,480,0)Is (4320,360,0)this (4680,390,0)just (5070,1590,0)fantasy",
    ]);
    joined(&rows)
}

fn word(text: &str, start_ms: f64, end_ms: f64) -> LyricWord {
    LyricWord { text: text.into(), start_ms, end_ms }
}

#[test]
fn reads_word_timing_and_skips_credit_rows() {
    let lines = parse_yrc(&yrc()).expect("valid yrc");
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].start_ms, 180.0);
    assert_eq!(lines[0].end_ms, 3360.0);
    assert_eq!(
        lines[0].words,
        vec![
            word("Is ", 180.0, 630.0),
            word("this ", 630.0, 990.0),
            word("the ", 990.0, 1320.0),
            word("real ", 1320.0, 2220.0),
            word("life", 2220.0, 3360.0),
        ]
    );
}

#[test]
fn keeps_parentheses_inside_a_words_text() {
    let lines = parse_yrc("[0,900](0,300,0)(oh (300,600,0)no)").expect("valid yrc");
    let texts: Vec<_> = lines[0].words.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(texts, ["(oh ", "no)"]);
}

#[test]
fn drops_credits_old_style_and_new_from_lrc() {
    assert_eq!(clean_lrc(&lrc()), "[00:00.100]\n[00:00.136]Is this the real life\n[00:03.872]Is this just fantasy");
    assert_eq!(clean_lrc("[00:00.00] 作词 : Max Martin\n[00:00.50]作曲：X\n[00:01.00]Real line"), "[00:01.00]Real line");
}

#[test]
fn returns_lrc_with_word_timing() {
    let got = from_lyric_response(&json!({ "lrc": {"lyric": lrc()}, "yrc": {"lyric": yrc()} })).expect("lyrics");
    assert!(got.synced);
    assert_eq!(got.source, LyricsSource::Netease);
    assert_eq!(got.text, clean_lrc(&lrc()));
    assert_eq!(got.lines.as_ref().map_or(0, Vec::len), 2);
}

#[test]
fn builds_line_stamps_from_words_when_lrc_missing() {
    let got = from_lyric_response(&json!({ "yrc": {"lyric": yrc()} })).expect("lyrics");
    assert_eq!(got.text, "[00:00.18]Is this the real life\n[00:03.84]Is this just fantasy");
}

#[test]
fn reports_instrumentals_and_no_lyrics() {
    let got = from_lyric_response(&json!({ "pureMusic": true, "lrc": {"lyric": "[00:00.00]纯音乐，请欣赏"} })).expect("instrumental");
    assert!(got.instrumental);
    assert!(from_lyric_response(&json!({ "nolyric": true })).is_none());
    assert!(from_lyric_response(&json!({ "lrc": {"lyric": CREDITS.join("\n")} })).is_none());
}

#[test]
fn keeps_plain_text_plain() {
    assert_eq!(
        from_lyric_response(&json!({ "lrc": {"lyric": "Is this the real life"} })),
        Some(cadence_protocol::LyricsResult {
            text: "Is this the real life".into(),
            synced: false,
            lines: None,
            instrumental: false,
            source: LyricsSource::Netease,
        })
    );
}

#[test]
fn reads_songs_from_search_response() {
    let songs = songs_from(&json!({ "result": { "songs": [{"id":1,"name":"A"},{"name":"no id"}] } }));
    assert_eq!(songs.len(), 1);
    assert_eq!(songs[0].id, 1);
    assert_eq!(songs[0].name, "A");
    assert!(songs_from(&json!({ "code": 400 })).is_empty());
}
