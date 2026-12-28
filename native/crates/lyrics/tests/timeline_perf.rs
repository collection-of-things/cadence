use cadence_lyrics::timing::{
    LetterBox, Line, LyricSampleBuffer, LyricTimeline, SampleParams, SungUnit, TimelineOptions, UnitMeasure, Word,
};
use std::hint::black_box;
use std::time::Instant;

fn measure(_line: usize, _unit: usize, unit: &SungUnit) -> UnitMeasure {
    let count = unit.letters.as_ref().map_or(1, Vec::len);
    UnitMeasure { font_px: 32.0, boxes: (0..count).map(|i| LetterBox::new(i as f64 * 10.0, 10.0)).collect() }
}

#[test]
fn print_60_line_sample_cost() {
    let lines: Vec<_> = (0..60)
        .map(|i| {
            let start = i as f64 * 2000.0;
            Line {
                time: start,
                text: "steady words tonight".into(),
                words: Some(vec![
                    Word::new("steady ", start, start + 300.0),
                    Word::new("words ", start + 300.0, start + 600.0),
                    Word::new("tonight ", start + 600.0, start + 1400.0),
                ]),
                bg: None,
            }
        })
        .collect();
    let timeline = LyricTimeline::from_lines(&lines, measure, TimelineOptions::default());
    let mut buffer = LyricSampleBuffer::new(&timeline);
    let measure_cost = |line_count, buffer: &mut LyricSampleBuffer| {
        let params = SampleParams {
            position_ms: 20_700.0,
            playing: true,
            jumped: false,
            first_line: if line_count == 5 { 8 } else { 0 },
            line_count,
        };
        timeline.sample(params, buffer);
        let iterations = 2_000;
        let started = Instant::now();
        for _ in 0..iterations {
            black_box(timeline.sample(black_box(params), black_box(buffer)));
        }
        started.elapsed().as_nanos() as f64 / iterations as f64
    };
    let visible = measure_cost(5, &mut buffer);
    let all = measure_cost(60, &mut buffer);
    println!(
        "sample cost for a 60-line song: {visible:.0} ns/call for a five-line visible window, {all:.0} ns/call for all lines (2000 calls each, debug build)"
    );
    assert!(buffer.lines().len() == 60);
}
