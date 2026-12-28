use cadence_lyrics::service::parse_lyricsfile;
use cadence_protocol::{LyricLine, LyricWord};

fn word(text: &str, start_ms: f64, end_ms: f64) -> LyricWord {
    LyricWord { text: text.into(), start_ms, end_ms }
}

#[test]
fn reads_lines_and_words_in_every_quoting_style() {
    let lines = parse_lyricsfile(
        r#"version: '1.0'
lines:
- text: '''Cause I''m here'
  start_ms: 1000
  end_ms: 2000
  words:
  - text: '''Cause '
    start_ms: 1000
    end_ms: 1400
  - text: "I\u2019m "
    start_ms: 1400
    end_ms: 1700
  - text: here
    start_ms: 1700
    end_ms: 2000
- text: '채영이가 '
  start_ms: 3000
  words:
  - text: '채영'
    start_ms: 3000
  - text: '이가 '
    start_ms: 3300
    end_ms: 3600
plain: |-
  'Cause I'm here
"#,
    );
    assert_eq!(
        lines,
        Some(vec![
            LyricLine {
                start_ms: 1000.0,
                end_ms: 2000.0,
                words: vec![word("'Cause ", 1000.0, 1400.0), word("I’m ", 1400.0, 1700.0), word("here", 1700.0, 2000.0)],
                background: None,
            },
            LyricLine {
                start_ms: 3000.0,
                end_ms: 3600.0,
                words: vec![word("채영", 3000.0, 3300.0), word("이가 ", 3300.0, 3600.0)],
                background: None,
            },
        ])
    );
}

#[test]
fn folds_a_quoted_value_that_wraps_onto_the_next_row() {
    let lines = parse_lyricsfile(
        r#"lines:
- text: "a long
    line"
  start_ms: 0
  words:
  - text: 'a long
      line'
    start_ms: 0
    end_ms: 10
"#,
    );
    assert_eq!(lines.as_ref().and_then(|l| l.first()).and_then(|l| l.words.first()).map(|w| w.text.as_str()), Some("a long line"));
}

#[test]
fn returns_none_unless_every_sung_line_has_word_timing() {
    assert!(
        parse_lyricsfile(
            r#"lines:
- text: 'timed'
  start_ms: 0
  words:
  - text: 'timed'
    start_ms: 0
    end_ms: 5
- text: 'only a line'
  start_ms: 10
"#,
        )
        .is_none()
    );
    assert!(parse_lyricsfile("lines: []\n").is_none());
}
