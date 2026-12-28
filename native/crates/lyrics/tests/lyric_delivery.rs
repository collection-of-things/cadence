use cadence_lyrics::timing::{Line, Voice, Word, WordKey, lyric_delivery};

fn track(durations: &[f64]) -> Vec<Word> {
    let mut end = 0.0;
    durations
        .iter()
        .map(|ms| {
            let start = end;
            end += ms;
            Word::new("word ", start, end)
        })
        .collect()
}

fn key(line: usize, voice: Voice, word: usize) -> WordKey {
    WordKey { line, voice, word }
}

#[test]
fn reads_pacing_across_lines_without_mixing_backing_part() {
    let words = track(&[40.0, 160.0, 45.0, 150.0, 145.0, 120.0, 120.0, 180.0]);
    let bg = track(&[620.0, 680.0, 730.0, 600.0]);
    let lines = vec![
        Line { time: 0.0, text: String::new(), words: Some(words[..4].to_vec()), bg: Some(bg) },
        Line { time: 395.0, text: String::new(), words: Some(words[4..].to_vec()), bg: None },
    ];
    let feel = lyric_delivery(&lines);
    for line in 0..2 {
        for word in 0..4 {
            assert_eq!(feel[&key(line, Voice::Lead, word)], cadence_lyrics::timing::Delivery { speed: 1.0, accent: 0.0 });
        }
    }
    for word in 0..4 {
        assert_eq!(feel[&key(0, Voice::Background, word)].speed, 0.0);
    }
}

#[test]
fn accents_relative_length_without_pulsing_every_steady_word() {
    let words = track(&[200.0, 220.0, 240.0, 530.0, 230.0, 250.0, 210.0]);
    let lines = vec![Line { text: String::new(), time: 0.0, words: Some(words), bg: None }];
    let feel = lyric_delivery(&lines);
    assert!(feel[&key(0, Voice::Lead, 3)].accent > 0.8);
    let even = track(&[530.0; 12]);
    let lines = vec![Line { text: String::new(), time: 0.0, words: Some(even), bg: None }];
    let other = lyric_delivery(&lines);
    for word in 0..12 {
        assert_eq!(other[&key(0, Voice::Lead, word)].accent, 0.0);
    }
}

#[test]
fn keeps_normal_singing_lush_and_never_marks_isolated_short_word_rapid() {
    let relaxed = track(&[390.0, 410.0, 380.0, 420.0, 400.0]);
    let lines = vec![Line { time: 0.0, text: String::new(), words: Some(relaxed), bg: None }];
    let feel = lyric_delivery(&lines);
    for word in 0..5 {
        assert_eq!(feel[&key(0, Voice::Lead, word)].speed, 0.0);
    }

    let upbeat = track(&[260.0, 280.0, 270.0, 290.0, 265.0]);
    let lines = vec![Line { time: 0.0, text: String::new(), words: Some(upbeat), bg: None }];
    let feel = lyric_delivery(&lines);
    for word in 0..5 {
        assert!(feel[&key(0, Voice::Lead, word)].speed > 0.3);
        assert!(feel[&key(0, Voice::Lead, word)].speed < 0.7);
    }

    let solo = vec![Word::new("hey ", 5000.0, 5150.0)];
    let lines = vec![Line { time: 5000.0, text: "hey".into(), words: Some(solo), bg: None }];
    let feel = lyric_delivery(&lines);
    assert_eq!(feel[&key(0, Voice::Lead, 0)].speed, 0.0);
}
