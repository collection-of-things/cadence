use cadence_lyrics::timing::{Line, Word, from_timed, parse_lyrics, step_line};
use cadence_protocol::{LyricLine, LyricWord, LyricsSource};

fn word(text: &str, start_ms: f64, end_ms: f64) -> LyricWord {
    LyricWord { text: text.into(), start_ms, end_ms }
}

fn line(start_ms: f64, end_ms: f64, words: Vec<LyricWord>) -> LyricLine {
    LyricLine { start_ms, end_ms, words, background: None }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

fn word_eq(w: &Word, start: f64, end: f64, text: &str) -> bool {
    close(w.start, start) && close(w.end, end) && w.text == text
}

fn bare(line: &Line) -> (f64, &str, bool) {
    (line.time, line.text.as_str(), line.words.is_some())
}

fn starts(words: &[Word]) -> Vec<f64> {
    words.iter().map(|w| w.start).collect()
}

fn ends(words: &[Word]) -> Vec<f64> {
    words.iter().map(|w| w.end).collect()
}

fn lrclib(rows: &[LyricLine], raw: Option<&str>) -> Vec<Line> {
    from_timed(rows, Some(LyricsSource::Lrclib), raw)
}

#[test]
fn keeps_untimed_text_before_first_word_stamp() {
    let lines = parse_lyrics("[00:01.00]Hello <00:01.50>world");
    assert_eq!(lines.len(), 1);
    assert_eq!(bare(&lines[0]), (1000.0, "Hello world", false));
}

#[test]
fn reads_plain_lrc_as_line_timing() {
    let lines = parse_lyrics("[00:01.50]One\n[00:04.00]Two");
    assert_eq!(lines.iter().map(bare).collect::<Vec<_>>(), vec![(1500.0, "One", false), (4000.0, "Two", false)]);
}

#[test]
fn reads_enhanced_lrc_word_stamps() {
    let lines = parse_lyrics("[00:01.00]<00:01.00>Some<00:01.40>thing <00:01.90>here <00:02.50>\n[00:05.00]<00:05.00>Next <00:05.60>line");
    assert_eq!(lines[0].time, 1000.0);
    assert_eq!(lines[0].text, "Something here");
    let words = lines[0].words.as_ref().unwrap();
    assert!(word_eq(&words[0], 1000.0, 1400.0, "Some"));
    assert!(word_eq(&words[1], 1400.0, 1900.0, "thing "));
    assert!(word_eq(&words[2], 1900.0, 2500.0, "here "));
    assert!(word_eq(&lines[1].words.as_ref().unwrap()[1], 5600.0, 6600.0, "line"));
    let held = parse_lyrics("[00:01.00]<00:01.00>Hold\n[00:09.00]<00:09.00>Later")[0].words.as_ref().unwrap()[0].clone();
    assert!(word_eq(&held, 1000.0, 4000.0, "Hold"));
}

#[test]
fn times_out_of_order_word_stamps_as_whole_line() {
    let lines = parse_lyrics("[00:01.00]<00:02.00>Back<00:01.50>wards <00:03.00>");
    assert_eq!(lines.iter().map(bare).collect::<Vec<_>>(), vec![(1000.0, "Backwards", false)]);
}

#[test]
fn applies_offset_tag_to_word_times_too() {
    let line = parse_lyrics("[offset:500]\n[00:01.00]<00:01.00>Hi <00:01.50>").remove(0);
    assert_eq!(line.time, 500.0);
    assert!(word_eq(&line.words.as_ref().unwrap()[0], 500.0, 1000.0, "Hi "));
}

#[test]
fn drops_word_timing_unless_every_line_has_it() {
    let lines = parse_lyrics("[00:01.00]<00:01.00>Timed <00:01.50>\n[00:03.00]Untimed");
    assert!(lines.iter().all(|l| l.words.is_none()));
}

#[test]
fn builds_lines_from_a_sources_word_timing() {
    let mut input = line(4200.0, 6000.0, vec![word("I'm ", 4200.0, 4500.0), word("here", 4500.0, 5000.0)]);
    input.background = Some(vec![word("(here)", 5000.0, 6000.0)]);
    let lines = from_timed(&[input], None, None);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].time, 4200.0);
    assert_eq!(lines[0].text, "I'm here");
    assert!(word_eq(&lines[0].words.as_ref().unwrap()[0], 4200.0, 4500.0, "I'm "));
    assert!(word_eq(&lines[0].words.as_ref().unwrap()[1], 4500.0, 5000.0, "here"));
    assert!(word_eq(&lines[0].bg.as_ref().unwrap()[0], 5000.0, 6000.0, "(here)"));
}

#[test]
fn step_line_takes_lines_one_a_frame_while_playing_on() {
    assert_eq!(step_line(4, 2, true, false), 3);
    assert_eq!(step_line(4, 3, true, false), 4);
}

#[test]
fn step_line_goes_straight_there_on_seek_pause_or_first_line() {
    assert_eq!(step_line(9, 2, true, true), 9);
    assert_eq!(step_line(9, 2, false, false), 9);
    assert_eq!(step_line(5, -2, true, false), 5);
    assert_eq!(step_line(1, 4, true, false), 1);
}

fn repeated_row() -> LyricLine {
    let calls = [23610.0, 24587.0, 26401.0, 30030.0, 32522.0, 33270.0];
    let repeated: Vec<_> =
        calls.iter().skip(1).enumerate().map(|(i, end)| word(if i == 2 { "Call, " } else { "call " }, calls[i], *end)).collect();
    line(calls[0], calls[calls.len() - 1], repeated)
}

#[test]
fn finishes_repeated_calls_before_long_gaps_without_moving_attacks() {
    let row = repeated_row();
    let expected_starts: Vec<_> = row.words.iter().map(|w| w.start_ms).collect();
    let original_end = row.words[2].end_ms;
    let row_end = row.end_ms;
    let lines = lrclib(&[row], None);
    let words = lines[0].words.as_ref().unwrap();
    assert_eq!(starts(words), expected_starts);
    assert!(words[2].end - words[2].start < 600.0);
    assert_eq!(original_end, 30030.0);
    assert_eq!(words.last().unwrap().end, row_end);
}

#[test]
fn leaves_rapid_calls_separate_end_stamps_and_other_sources_alone() {
    let row = repeated_row();
    for source in [LyricsSource::AppleMusic, LyricsSource::Netease] {
        assert_eq!(from_timed(std::slice::from_ref(&row), Some(source), None)[0].words.as_ref().unwrap()[2].end, 30030.0);
    }
    let mut separate = row.clone();
    separate.words[2].end_ms = 29000.0;
    assert_eq!(lrclib(&[separate], None)[0].words.as_ref().unwrap()[2].end, 29000.0);
    let quick: Vec<_> = row.words.iter().enumerate().map(|(i, w)| word(&w.text, i as f64 * 100.0, (i + 1) as f64 * 100.0)).collect();
    assert_eq!(
        lrclib(&[line(0.0, 500.0, quick)], None)[0].words.as_ref().unwrap().iter().map(|w| w.end).collect::<Vec<_>>(),
        vec![100.0, 200.0, 300.0, 400.0, 500.0]
    );
}

#[test]
fn leaves_rest_after_padded_line_ending_preserving_next_line_and_backing_voice() {
    let words: Vec<_> = ["one ", "two ", "three ", "stop"]
        .iter()
        .enumerate()
        .map(|(i, text)| word(text, i as f64 * 200.0, if i == 3 { 2200.0 } else { (i + 1) as f64 * 200.0 }))
        .collect();
    let mut first = line(0.0, 2200.0, words.clone());
    first.background = Some(vec![words[3].clone()]);
    let lines = lrclib(&[first, line(2200.0, 2500.0, vec![word("next", 2200.0, 2500.0)])], None);
    assert!(lines[0].words.as_ref().unwrap()[3].end < 1350.0);
    assert_eq!(lines[0].bg.as_ref().unwrap()[0].end, 2200.0);
    assert_eq!(lines[1].time, 2200.0);
}

fn repeated_text_row(start_ms: f64, end_ms: f64, texts: &[&str]) -> LyricLine {
    let at = |i: usize| start_ms + ((end_ms - start_ms) * i as f64 / texts.len() as f64).round();
    line(start_ms, end_ms, texts.iter().enumerate().map(|(i, text)| word(text, at(i), at(i + 1))).collect())
}

fn refrain_fixture() -> (LyricLine, String) {
    let calls = repeated_text_row(14640.0, 19120.0, &["go "; 8]);
    let raw = [14600.0, 15080.0, 15530.0, 16000.0, 16420.0, 16900.0, 17340.0, 17780.0, 18130.0]
        .iter()
        .map(|t| format!("[00:{:05.2}]Go", t / 1000.0))
        .collect::<Vec<_>>()
        .join("\n");
    (calls, raw)
}

#[test]
fn recovers_missing_attacks_and_groups_them_into_readable_rows() {
    let (calls, raw) = refrain_fixture();
    let aligned = lrclib(&[calls], Some(&raw));
    assert_eq!(aligned.iter().map(|l| l.time).collect::<Vec<_>>(), vec![14600.0, 16900.0]);
    let starts: Vec<_> = aligned.iter().flat_map(|l| l.words.as_ref().unwrap().iter().map(|w| w.start)).collect();
    assert_eq!(starts, vec![14600.0, 15080.0, 15530.0, 16000.0, 16420.0, 16900.0, 17340.0, 17780.0, 18130.0]);
}

fn same_lines(a: &[Line], b: &[Line]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.time == b.time
                && a.text == b.text
                && a.words.as_ref().map(|w| w.iter().map(|w| (w.start, w.end, w.text.as_str())).collect::<Vec<_>>())
                    == b.words.as_ref().map(|w| w.iter().map(|w| (w.start, w.end, w.text.as_str())).collect::<Vec<_>>())
        })
}

#[test]
fn keeps_word_file_when_cues_sparse_unrelated_or_other_source() {
    let (calls, raw) = refrain_fixture();
    let before = lrclib(std::slice::from_ref(&calls), None);
    assert!(same_lines(&lrclib(std::slice::from_ref(&calls), Some(&raw.replace("Go", "No"))), &before));
    let sparse = raw.split('\n').skip(1).collect::<Vec<_>>().join("\n");
    assert!(same_lines(&lrclib(std::slice::from_ref(&calls), Some(&sparse)), &before));
    assert!(same_lines(
        &from_timed(std::slice::from_ref(&calls), Some(LyricsSource::AppleMusic), Some(&raw)),
        &from_timed(&[calls], None, None)
    ));
}

#[test]
fn keeps_overlapping_lead_words_and_times_repeated_backing_voice_separately() {
    let middle = repeated_text_row(2000.0, 4000.0, &["a ", "different ", "line"]);
    let rows = [repeated_text_row(0.0, 2000.0, &["go "; 3]), middle, repeated_text_row(4000.0, 6000.0, &["go "; 3])];
    let lines = lrclib(&rows, Some("[00:02.00]Go\n[00:02.00](a)\n[00:02.50]Go\n[00:03.00]Go, go"));
    assert_eq!(lines[1].text, "a different line");
    let starts: Vec<_> = lines[1].bg.as_ref().unwrap().iter().map(|w| w.start).collect();
    assert_eq!(starts, vec![2000.0, 2500.0, 3000.0, 3500.0]);
}

fn verse(pace: f64, tail: f64, gap: f64) -> Vec<LyricLine> {
    let words: Vec<_> = ["one ", "more ", "quick ", "step ", "back"]
        .iter()
        .enumerate()
        .map(|(i, text)| word(text, i as f64 * pace, i as f64 * pace + if i == 4 { tail } else { pace }))
        .collect();
    let end_ms = 4.0 * pace + tail;
    let start_ms = end_ms + gap;
    vec![line(0.0, end_ms, words), line(start_ms, start_ms + 300.0, vec![word("next", start_ms, start_ms + 300.0)])]
}

#[test]
fn follows_quick_words_even_across_small_row_gap_or_end_of_track() {
    for rows in [verse(200.0, 1640.0, 120.0), verse(200.0, 1640.0, 0.0).into_iter().take(1).collect::<Vec<_>>()] {
        let lines = lrclib(&rows, None);
        let last = lines[0].words.as_ref().unwrap().last().unwrap();
        assert_eq!(last.start, 800.0);
        assert!(last.end - last.start < 300.0, "duration was {}", last.end - last.start);
    }
}

#[test]
fn keeps_slow_delivery_independent_rest_and_provider_end_stamps() {
    assert_eq!(lrclib(&verse(500.0, 600.0, 0.0), None)[0].words.as_ref().unwrap().last().unwrap().end, 2600.0);
    assert_eq!(lrclib(&verse(200.0, 1600.0, 900.0), None)[0].words.as_ref().unwrap().last().unwrap().end, 2400.0);
    assert_eq!(
        from_timed(&verse(200.0, 1600.0, 0.0), Some(LyricsSource::AppleMusic), None)[0].words.as_ref().unwrap().last().unwrap().end,
        2400.0
    );
}

fn bursts(times: &[f64]) -> LyricLine {
    let labels = ["one ", "step ", "two ", "steps ", "go ", "back ", "a ", "beat"];
    line(times[0], *times.last().unwrap(), times.iter().skip(1).enumerate().map(|(i, end)| word(labels[i], times[i], *end)).collect())
}

#[test]
fn finishes_short_phrases_inside_rest_without_advancing_next_attack() {
    let row = bursts(&[113860.0, 114200.0, 114860.0, 115020.0, 115680.0, 115880.0, 116560.0, 116760.0, 117340.0]);
    let next = bursts(&[117370.0, 117587.0]);
    let expected_starts: Vec<_> = row.words.iter().map(|w| w.start_ms).collect();
    let expected_ends: Vec<_> = row.words.iter().map(|w| w.end_ms).collect();
    let words = lrclib(&[row, next], None)[0].words.as_ref().unwrap().clone();
    assert_eq!(starts(&words), expected_starts);
    for (i, w) in words.iter().enumerate() {
        if i % 2 == 1 {
            assert!(w.end - w.start < 300.0, "word {i} duration {}", w.end - w.start);
        } else {
            assert_eq!(w.end, expected_ends[i], "word {i}");
        }
    }
    let row = bursts(&[113860.0, 114200.0, 114860.0, 115020.0, 115680.0, 115880.0, 116560.0, 116760.0, 117340.0]);
    let next = bursts(&[117370.0, 117587.0]);
    assert_eq!(from_timed(&[row, next], Some(LyricsSource::AppleMusic), None)[0].words.as_ref().unwrap()[1].end, 114860.0);
}

#[test]
fn preserves_isolated_holds_explicit_gaps_and_slow_sustained_words() {
    let mut row = bursts(&[0.0, 200.0, 860.0, 1060.0, 1720.0, 1910.0]);
    row.words[1].end_ms = 720.0;
    assert_eq!(ends(lrclib(&[row], None)[0].words.as_ref().unwrap()), vec![200.0, 720.0, 1060.0, 1720.0, 1910.0]);
    let slow = bursts(&[0.0, 500.0, 1160.0, 1670.0, 2320.0, 2820.0]);
    assert_eq!(ends(lrclib(&[slow], None)[0].words.as_ref().unwrap()), vec![500.0, 1160.0, 1670.0, 2320.0, 2820.0]);
}

#[test]
fn protects_slow_sustains_and_long_words_inside_fast_phrase() {
    let row = |durations: &[f64], words: &[&str]| {
        let mut end_ms = 0.0;
        let timed: Vec<_> = durations
            .iter()
            .enumerate()
            .map(|(i, ms)| {
                let start_ms = end_ms;
                end_ms += ms;
                word(&format!("{} ", words[i]), start_ms, end_ms)
            })
            .collect();
        lrclib(&[line(0.0, end_ms, timed)], None)[0].words.as_ref().unwrap().clone()
    };
    let slow = row(&[500.0, 500.0, 500.0, 2400.0], &["slow", "and", "stay", "here"]);
    assert_eq!(slow.last().unwrap().end, 3900.0);
    let quick = row(&[190.0, 680.0, 210.0, 630.0, 200.0], &["a", "celebration", "a", "melody", "now"]);
    assert_eq!(quick[1].end, 870.0);
    assert_eq!(quick[3].end, 1710.0);
}
