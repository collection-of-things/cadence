use cadence_lyrics::timing::{
    LetterBox, Line, LineRelation, LyricSampleBuffer, LyricTimeline, SampleParams, SungUnit, TimelineOptions, UnitMeasure, Word,
};

fn line(text: &str, start: f64, end: f64) -> Line {
    Line { time: start, text: text.trim_end().into(), words: Some(vec![Word::new(text, start, end)]), bg: None }
}

fn measure_ascii(_line: usize, _unit: usize, unit: &SungUnit) -> UnitMeasure {
    let count = unit.letters.as_ref().map_or(1, Vec::len);
    UnitMeasure { font_px: 32.0, boxes: (0..count).map(|i| LetterBox::new(i as f64 * 10.0, 10.0)).collect() }
}

fn params(position: f64, first_line: usize, line_count: usize) -> SampleParams {
    SampleParams { position_ms: position, playing: true, jumped: false, first_line, line_count }
}

#[test]
fn samples_only_requested_visible_lines() {
    let lines: Vec<_> = (0..60).map(|i| line("steady ", i as f64 * 2000.0, i as f64 * 2000.0 + 900.0)).collect();
    let timeline = LyricTimeline::from_lines(&lines, measure_ascii, TimelineOptions::default());
    let mut buffer = LyricSampleBuffer::new(&timeline);
    let frame = timeline.sample(params(20_100.0, 8, 3), &mut buffer);
    assert_eq!(frame.line_count, 3);
    assert_eq!(buffer.lines().iter().map(|line| line.line_index).collect::<Vec<_>>(), vec![8, 9, 10]);
    assert!(buffer.targets().iter().all(|target| (8..=10).contains(&target.line_index)));
    assert_eq!(buffer.lines()[2].relation, LineRelation::Active);
    assert_eq!(buffer.lines()[1].relation, LineRelation::Previous1);
    assert!(frame.target_count < timeline.target_count());
}

#[test]
fn same_position_is_pure_across_pause_and_seek_inputs() {
    let lines = vec![line("night ", 0.0, 1600.0), line("again ", 2000.0, 2800.0)];
    let timeline = LyricTimeline::from_lines(&lines, measure_ascii, TimelineOptions::default());
    let visuals = |playing: bool, jumped: bool| {
        let mut buffer = LyricSampleBuffer::new(&timeline);
        timeline.sample(SampleParams { position_ms: 700.0, playing, jumped, first_line: 0, line_count: 2 }, &mut buffer);
        buffer.targets().iter().map(|target| target.visual).collect::<Vec<_>>()
    };
    assert_eq!(visuals(true, false), visuals(false, false));
    assert_eq!(visuals(true, false), visuals(true, true));
}

#[test]
fn reduced_motion_lights_without_moving_or_glowing() {
    let lines = vec![line("glow ", 0.0, 520.0)];
    let timeline = LyricTimeline::from_lines(&lines, measure_ascii, TimelineOptions { reduced_motion: true, ..TimelineOptions::default() });
    let mut buffer = LyricSampleBuffer::new(&timeline);
    timeline.sample(params(100.0, 0, 1), &mut buffer);
    assert!(!buffer.targets().is_empty());
    for target in buffer.targets() {
        assert_eq!(target.visual.fill_progress, 1.0);
        assert_eq!(target.visual.translate_y_em, 0.0);
        assert_eq!(target.visual.translate_x_em, 0.0);
        assert_eq!(target.visual.scale, 1.0);
        assert_eq!(target.visual.glow, 0.0);
    }
}

#[test]
fn overlapping_line_release_fades_fill_and_eases_motion_home() {
    let lines = vec![line("night ", 0.0, 1600.0), line("again ", 1000.0, 1800.0)];
    let timeline = LyricTimeline::from_lines(&lines, measure_ascii, TimelineOptions::default());
    let mut buffer = LyricSampleBuffer::new(&timeline);
    let at = |time: f64, buffer: &mut LyricSampleBuffer| {
        timeline.sample(SampleParams { position_ms: time, playing: true, jumped: time == 1000.0, first_line: 0, line_count: 1 }, buffer);
        buffer.targets().iter().map(|target| target.visual).collect::<Vec<_>>()
    };
    let before = at(1599.0, &mut buffer);
    let middle = at(1800.0, &mut buffer);
    let after = at(2411.0, &mut buffer);
    assert_eq!(before.len(), middle.len());
    for (before, middle) in before.iter().zip(&middle) {
        assert!(middle.fill_visibility < before.fill_visibility);
        assert!(middle.glow <= before.glow + 1e-9);
    }
    for visual in &after {
        assert_eq!(visual.fill_visibility, 0.0);
        assert!((visual.translate_y_em + 0.12).abs() < 1e-9);
        assert!((visual.scale - 1.0).abs() < 1e-9);
        assert!(visual.glow < 1e-9);
    }
}

#[test]
fn emits_backing_vocals_after_lead_words_in_concatenated_order() {
    let lines = vec![Line {
        time: 0.0,
        text: "hello (oh)".into(),
        words: Some(vec![Word::new("hello ", 0.0, 500.0)]),
        bg: Some(vec![Word::new("(oh) ", 150.0, 700.0)]),
    }];
    let timeline = LyricTimeline::from_lines(&lines, measure_ascii, TimelineOptions::default());
    let mut buffer = LyricSampleBuffer::new(&timeline);
    timeline.sample(params(200.0, 0, 1), &mut buffer);
    let lead_len = "hello".len();
    let backing_len = "(oh)".len();
    assert_eq!(buffer.targets().len(), lead_len + backing_len);
    assert!(buffer.targets()[..lead_len].iter().all(|target| target.word_index == 0));
    assert!(buffer.targets()[lead_len..].iter().all(|target| target.word_index == 1));
    let text: String = (0..buffer.targets().len()).map(|target| timeline.target_text(0, target).unwrap()).collect();
    assert_eq!(text, "hello(oh)");
    assert_eq!(timeline.target_box(0, lead_len).unwrap().width, 10.0);
}

#[test]
fn next_change_wakes_for_line_and_animation_boundaries() {
    let lines = vec![line("one ", 1000.0, 1500.0), line("two ", 3000.0, 3500.0)];
    let timeline = LyricTimeline::from_lines(&lines, measure_ascii, TimelineOptions::default());
    assert_eq!(timeline.next_change_after(0.0), Some(920.0));
    assert_eq!(timeline.next_change_after(1100.0), Some(1100.0));
    assert!(timeline.next_change_after(5000.0).is_none());
}
