use cadence_lyrics::timing::{
    LetterBox, Line, LyricSampleBuffer, LyricTimeline, SampleParams, SungUnit, TimelineOptions, UnitMeasure, Word,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

struct CountingAllocator;

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn measure(_line: usize, _unit: usize, unit: &SungUnit) -> UnitMeasure {
    let count = unit.letters.as_ref().map_or(1, Vec::len);
    UnitMeasure { font_px: 32.0, boxes: (0..count).map(|i| LetterBox::new(i as f64 * 10.0, 10.0)).collect() }
}

#[test]
fn sampling_a_preallocated_buffer_does_not_allocate() {
    let lines: Vec<_> = (0..60)
        .map(|i| Line {
            time: i as f64 * 2000.0,
            text: "steady".into(),
            words: Some(vec![Word::new("steady ", i as f64 * 2000.0, i as f64 * 2000.0 + 900.0)]),
            bg: None,
        })
        .collect();
    let timeline = LyricTimeline::from_lines(&lines, measure, TimelineOptions::default());
    let mut buffer = LyricSampleBuffer::new(&timeline);
    let params = |position| SampleParams { position_ms: position, playing: true, jumped: false, first_line: 8, line_count: 5 };
    timeline.sample(params(20_100.0), &mut buffer);
    let before = ALLOCATIONS.load(Ordering::Relaxed);
    for frame in 0..200 {
        timeline.sample(params(20_100.0 + frame as f64), &mut buffer);
    }
    let after = ALLOCATIONS.load(Ordering::Relaxed);
    assert_eq!(after, before, "sample allocated {} times", after - before);
}
