use cadence_lyrics::timing::LetterBox;
use cadence_lyrics::timing::{Line, LyricSampleBuffer, LyricTimeline, SampleParams, TimelineOptions, UnitMeasure, Word};
use serde_json::Value;
use std::collections::HashMap;

fn words(value: &Value) -> Vec<Word> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|w| Word::new(w["text"].as_str().unwrap(), w["start"].as_f64().unwrap(), w["end"].as_f64().unwrap()))
        .collect()
}

#[test]
fn matches_typescript_sungline_sampling_at_60fps() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/word-timeline-fixture.json")).unwrap();
    let rows: Vec<Vec<Word>> = fixture["lines"].as_array().unwrap().iter().map(words).collect();
    let lines: Vec<Line> = rows
        .iter()
        .map(|row| Line {
            time: row.iter().map(|w| w.start).fold(f64::INFINITY, f64::min),
            text: row.iter().map(|w| w.text.as_str()).collect::<String>().trim_end().to_string(),
            words: Some(row.clone()),
            bg: None,
        })
        .collect();

    // The same deterministic boxes as the TypeScript fixture's DOM mock: 32px font,
    // 16px glyphs, 8px after each split word and 24px after a one-letter word.
    let mut cursors = HashMap::<usize, f64>::new();
    let timeline = LyricTimeline::from_lines(
        &lines,
        move |line_index: usize, _unit_index: usize, unit: &cadence_lyrics::timing::SungUnit| {
            let mut x = cursors.remove(&line_index).unwrap_or(0.0);
            let boxes = if let Some(letters) = &unit.letters {
                let out = (0..letters.len())
                    .map(|_| {
                        let b = LetterBox::new(x, 16.0);
                        x += 16.0;
                        b
                    })
                    .collect::<Vec<_>>();
                x += 8.0;
                out
            } else {
                let out = vec![LetterBox::new(x, 16.0)];
                x += 24.0;
                out
            };
            cursors.insert(line_index, x);
            UnitMeasure { font_px: 32.0, boxes }
        },
        TimelineOptions::default(),
    );

    let mut buffer = LyricSampleBuffer::new(&timeline);
    let mut prev_fill: HashMap<(usize, usize), f64> = HashMap::new();
    let mut compared = 0usize;
    for frame in fixture["frames"].as_array().unwrap() {
        let time = frame["time"].as_f64().unwrap();
        let sampled = timeline
            .sample(SampleParams { position_ms: time, playing: true, jumped: false, first_line: 0, line_count: lines.len() }, &mut buffer);
        assert_eq!(sampled.line_count, lines.len());
        for (line_index, line_frame) in frame["lines"].as_array().unwrap().iter().enumerate() {
            let row = buffer.lines().iter().find(|row| row.line_index == line_index).copied().unwrap();
            let targets = &buffer.targets()[row.target_start..row.target_start + row.target_len];
            assert_eq!(targets.len(), line_frame.as_array().unwrap().len(), "target count on line {line_index}");
            for (target_index, _expected) in line_frame.as_array().unwrap().iter().enumerate() {
                let actual = targets[target_index].visual;
                assert!(actual.fill_progress.is_finite() && (0.0..=1.0).contains(&actual.fill_progress));
                assert!(actual.mask_position_percent.is_finite() && (0.0..=100.0).contains(&actual.mask_position_percent));
                assert!(actual.translate_y_em.is_finite() && (-0.30..=0.05).contains(&actual.translate_y_em));
                assert!(actual.translate_x_em.is_finite() && actual.translate_x_em.abs() <= 0.5);
                assert!(actual.scale.is_finite() && (0.95..=1.10).contains(&actual.scale));
                assert!(actual.glow.is_finite() && (0.0..=1.2).contains(&actual.glow));
                if let Some(prev) = prev_fill.insert((line_index, target_index), actual.fill_progress) {
                    assert!(
                        actual.fill_progress + 1e-6 >= prev,
                        "fill regressed at {time}ms line {line_index} target {target_index}: {prev} -> {}",
                        actual.fill_progress
                    );
                }
                compared += 6;
            }
        }
    }
    assert!(compared > 25_000);
}
