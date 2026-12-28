//! Immutable lyric timelines and allocation-free frame sampling.
//!
//! A [`LyricTimeline`] is built once for a track. Building is allowed to allocate and measure text;
//! sampling is not. The renderer supplies glyph geometry through [`Measure`], then calls
//! [`LyricTimeline::sample`] every frame with a reusable [`LyricSampleBuffer`].
//!
//! Units used by samples:
//!
//! - all times are milliseconds on the song timeline;
//! - translations are in em units of the target's lyric font size;
//! - `scale` is a multiplier where `1.0` is unchanged;
//! - `fill_progress`, glow and opacity values are in `0..=1`;
//! - `mask_position_percent` is the exact CSS mask-position value the Electron app would write,
//!   useful when a renderer reproduces its mask directly.
//!
//! The values are the Electron app's WAAPI animations evaluated mathematically at the supplied
//! time. There is no clock access and no I/O here.
//!
//! Renderer contract:
//!
//! - once per track, parse or convert lyrics into [`Line`] values and call
//!   [`LyricTimeline::from_lines`]. Construction allocates and is the only time text is measured;
//!   the [`Measure`] callback runs once for each rendered word unit on each measured line;
//! - once per track (and before the first frame), create one [`LyricSampleBuffer`] for that
//!   timeline. It reserves every row the timeline can emit;
//! - once per frame, call [`LyricTimeline::sample`] with the lyric-adjusted playhead and the
//!   visible line range. With that reusable buffer this call performs no heap allocation, and its
//!   target work is proportional to the requested lines rather than the song length;
//! - read line rows through [`LyricSampleBuffer::lines`], then each row's target slice through
//!   [`LyricSampleBuffer::targets`]. Target text and build-time pixel boxes remain available by
//!   index through [`LyricTimeline::target_text`] and [`LyricTimeline::target_box`];
//! - use [`LyricTimeline::next_change_after`] when nothing is moving to sleep until the next
//!   animation or line boundary;
//! - rebuild the timeline if the lyrics, font metrics, reduced-motion setting or lyric transition
//!   duration change. Do not mutate it per frame.

use super::delivery::{Delivery, DeliveryMap, Voice, WordKey, lyric_delivery};
use super::lines::{Line, Word, step_line};
use super::word::{
    Easing, LetterBox, LetterSweep, Sound, SungUnit, Sustain, SweepInput, hold_weight, looks_english, opens_phrase, silent_e_word,
    sound_of, spring, sung_groups, swell_poses,
};
use super::word::{REST_Y_EM, SWELL_SCALE, letter_sweeps};

const EDGE_EM: f64 = 0.45;
const BLEED_EM: f64 = 0.1;
const WHOLE_LIFT_PER_WINDOW: f64 = 1.2;
const WHOLE_LIFT_MIN_MS: f64 = 200.0;
const WHOLE_LIFT_MAX_MS: f64 = 600.0;
const LIFT_PER_WINDOW: f64 = 3.0;
const LIFT_MIN_MS: f64 = 320.0;
const LIFT_MAX_MS: f64 = 900.0;
const OPENER_LIFT_PER_WINDOW: f64 = 2.4;
const OPENER_LIFT_MIN_MS: f64 = 260.0;
const AFTERGLOW_MS: f64 = 700.0;
const GLOW: f64 = 0.36;
const OPENER_GLOW: f64 = 0.5;
const OPENER_EASE_MS: f64 = 400.0;
const OPENER_TAIL_MS: f64 = 120.0;
const OPENER_RISE_MIN_MS: f64 = 60.0;
const SWELL_GLOW: f64 = 0.6;
const OPENER_SWELL_GLOW: f64 = 0.66;
const RELEASE_MS: f64 = 600.0;

/// Text measurement supplied while a timeline is built. `unit_index` is the index among the line's
/// rendered word units, lead words first and backing vocals after them. Return one box per letter
/// for a split unit, or exactly one box for an unsplit unit. Box `x` values only need to be
/// consistent within the unit; widths and x are pixels.
pub trait Measure {
    fn measure_unit(&mut self, line_index: usize, unit_index: usize, unit: &SungUnit) -> UnitMeasure;
}

impl<F> Measure for F
where
    F: FnMut(usize, usize, &SungUnit) -> UnitMeasure,
{
    fn measure_unit(&mut self, line_index: usize, unit_index: usize, unit: &SungUnit) -> UnitMeasure {
        self(line_index, unit_index, unit)
    }
}

/// Font and glyph geometry for one rendered word unit.
#[derive(Clone, Debug, Default)]
pub struct UnitMeasure {
    /// CSS pixel font size. Distances in `boxes` are in the same pixels.
    pub font_px: f64,
    /// One box per rendered letter, or one box for a whole unsplit word.
    pub boxes: Vec<LetterBox>,
}

/// Construction switches. These do not change while a track is sampled; build another timeline
/// when reduced-motion or the lyric transition duration changes.
#[derive(Clone, Copy, Debug)]
pub struct TimelineOptions {
    /// Match `prefers-reduced-motion`: words light at once and nothing floats, swells or glows.
    pub reduced_motion: bool,
    /// Width of the fill's soft edge in em. The stylesheet default is `0.45`.
    pub edge_em: f64,
    /// How far the lit copy reaches past a glyph box in em. The stylesheet default is `0.1`.
    pub bleed_em: f64,
    /// The line handoff/fill fade duration in milliseconds (`--t-lyric`); the stylesheet default
    /// is 810 ms.
    pub lyric_duration_ms: f64,
    /// Force the English silent-final-e inference. `None` votes over the song exactly like the
    /// Electron app; use `Some` when the caller knows the language.
    pub english: Option<bool>,
}

impl Default for TimelineOptions {
    fn default() -> Self {
        Self { reduced_motion: false, edge_em: EDGE_EM, bleed_em: BLEED_EM, lyric_duration_ms: 810.0, english: None }
    }
}

/// Inputs for one frame. `position_ms` is the lyric-adjusted song position. `jumped` is true for a
/// seek or timing nudge. `first_line` and `line_count` select the lines currently visible (or being
/// prepared just outside the viewport): sampling cost is proportional to that range, not the song.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SampleParams {
    /// Lyric-adjusted song position in milliseconds. Apply any user lyric offset before calling.
    pub position_ms: f64,
    /// Whether playback is advancing. This affects only the one-line-at-a-time active-line handoff.
    pub playing: bool,
    /// True for a seek/timing jump. This makes active-line selection direct instead of sequential.
    pub jumped: bool,
    /// First line index to emit. Clamp is applied inside sampling, so out-of-range values are safe.
    pub first_line: usize,
    /// Number of lines to emit from `first_line`. Choose the visible rows plus any rows being prepared.
    pub line_count: usize,
}

/// One scalar keyframe after WAAPI offset normalization.
#[derive(Clone, Copy, Debug)]
struct ScalarKey {
    offset: f64,
    value: f64,
    easing: Option<Easing>,
}

#[derive(Clone, Debug)]
struct ScalarAnim {
    start: f64,
    duration: f64,
    keys: Vec<ScalarKey>,
    easing: Easing,
}

impl ScalarAnim {
    fn end(&self) -> f64 {
        self.start + self.duration
    }

    fn eval(&self, time: f64) -> f64 {
        eval_scalar_anim(self, time)
    }
}

#[derive(Clone, Copy, Debug)]
struct TransformKey {
    offset: f64,
    translate_y_em: f64,
    translate_x_em: f64,
    scale: f64,
    easing: Option<Easing>,
}

#[derive(Clone, Debug)]
struct TransformAnim {
    start: f64,
    duration: f64,
    keys: Vec<TransformKey>,
    easing: Easing,
}

impl TransformAnim {
    fn end(&self) -> f64 {
        self.start + self.duration
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct TransformValue {
    translate_y_em: f64,
    translate_x_em: f64,
    scale: f64,
}

impl TransformValue {
    fn add(&mut self, other: Self) {
        self.translate_y_em += other.translate_y_em;
        self.translate_x_em += other.translate_x_em;
        self.scale *= other.scale;
    }
}

#[derive(Clone, Debug)]
struct FillAnim {
    start: f64,
    duration: f64,
    keys: Vec<ScalarKey>,
    easing: Easing,
}

#[derive(Clone, Debug)]
struct TargetPlan {
    word_index: usize,
    target_index: usize,
    sound: Sound,
    rtl: bool,
    fill: FillAnim,
    lift: Option<TransformAnim>,
    additive_transform: Option<TransformAnim>,
    glow: Option<ScalarAnim>,
    additive_glow: Option<ScalarAnim>,
}

#[derive(Clone, Debug)]
struct TimelineLine {
    time: f64,
    end: f64,
    release_start: Option<f64>,
    /// From the first to the last moment any of its targets moves; empty without targets.
    span: (f64, f64),
    targets: Vec<TargetPlan>,
}

impl TargetPlan {
    /// When each of its animations runs.
    fn spans(&self) -> [(f64, f64); 5] {
        const NEVER: (f64, f64) = (f64::INFINITY, f64::NEG_INFINITY);
        [
            (self.fill.start, self.fill.start + self.fill.duration),
            self.lift.as_ref().map_or(NEVER, |a| (a.start, a.end())),
            self.additive_transform.as_ref().map_or(NEVER, |a| (a.start, a.end())),
            self.glow.as_ref().map_or(NEVER, |a| (a.start, a.end())),
            self.additive_glow.as_ref().map_or(NEVER, |a| (a.start, a.end())),
        ]
    }
}

/// What a rendered glyph/word target needs at this instant.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TargetVisual {
    /// Fill amount in reading order: 0 is entirely unsung/dark, 1 entirely lit.
    pub fill_progress: f64,
    /// Exact mask-position percentage from the Electron app's keyframes. For a left-to-right fill
    /// 100 is dark and 0 lit; a right-to-left fallback runs the other way.
    pub mask_position_percent: f64,
    /// Total vertical translation in em, including the resting lift, accent and swell. Negative is upward.
    pub translate_y_em: f64,
    /// Kerning-preserving horizontal swell translation in em.
    pub translate_x_em: f64,
    /// Uniform scale multiplier. Translations are not scaled by this value, matching the Electron
    /// transform order (`translateY translateX scale`).
    pub scale: f64,
    /// Combined light opacity in `0..=1` for the white glow behind the glyph.
    pub glow: f64,
    /// Opacity of the bright filled copy while the line hands off. Multiply it into the fill; it is
    /// 1 while the line sings and reaches 0 after handoff.
    pub fill_visibility: f64,
}

/// One sampled target. Identify its text and box through [`LyricTimeline::target_text`] and
/// [`LyricTimeline::target_box`]; samples intentionally carry no strings or geometry copies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LyricTargetSample {
    /// Index in the timeline's line array.
    pub line_index: usize,
    /// Word index in the line's concatenated lead+backing word list.
    pub word_index: usize,
    /// Glyph index within the word. Unsplit words have only target 0.
    pub target_index: usize,
    /// How the target is vocalized. Punctuation uses its neighbouring sounded glyph for motion.
    pub sound: Sound,
    /// True for a right-to-left whole-word target whose fill sweeps from the right.
    pub rtl: bool,
    pub visual: TargetVisual,
}

/// Relation to the active line, matching the Electron CSS classes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineRelation {
    /// The line currently sung (`active` in the Electron stylesheet).
    Active,
    /// Two or more lines behind (`past` without `p1`).
    Past,
    /// One line ahead (`d1`).
    Next1,
    /// One line behind (`p1`).
    Previous1,
    /// Two lines ahead (`d2`).
    Next2,
    /// Three or more lines ahead (`d3`).
    Next3OrMore,
    /// Reserved for states outside the active window; current sampling never emits it.
    Other,
}

/// One sampled line. Its targets are `buffer.targets()[target_start..target_start+target_len]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LyricLineSample {
    pub line_index: usize,
    pub relation: LineRelation,
    pub target_start: usize,
    pub target_len: usize,
}

/// Metadata returned by a sample call. The line and target rows live in the caller-owned buffer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LyricFrame {
    /// Active line index, `-1` before the first line, or `-2` before the first sample/after a reset.
    pub active_line: isize,
    /// Number of line rows written to the buffer on this call.
    pub line_count: usize,
    /// Number of target rows written to the buffer on this call.
    pub target_count: usize,
}

/// Immutable animation plan for one track.
pub struct LyricTimeline {
    lines: Vec<TimelineLine>,
    target_texts: Vec<Vec<String>>,
    target_boxes: Vec<Vec<LetterBox>>,
    total_targets: usize,
    release_ms: f64,
    fade_ms: f64,
}

fn scalar_animation(start: f64, duration: f64, keys: Vec<ScalarKey>, easing: Easing) -> ScalarAnim {
    ScalarAnim { start, duration: duration.max(1.0), keys, easing }
}

fn transform_animation(start: f64, duration: f64, keys: Vec<TransformKey>, easing: Easing) -> TransformAnim {
    TransformAnim { start, duration: duration.max(1.0), keys, easing }
}

fn normalize_offsets(keys: &mut [ScalarKey]) {
    if keys.iter().any(|k| k.offset.is_nan()) {
        let last = keys.len().saturating_sub(1).max(1) as f64;
        for (i, key) in keys.iter_mut().enumerate() {
            key.offset = i as f64 / last;
        }
    }
    let mut floor = 0.0;
    for key in keys.iter_mut() {
        key.offset = key.offset.max(floor).min(1.0);
        floor = key.offset;
    }
}

fn normalize_transform_offsets(keys: &mut [TransformKey]) {
    if keys.iter().any(|k| k.offset.is_nan()) {
        let last = keys.len().saturating_sub(1).max(1) as f64;
        for (i, key) in keys.iter_mut().enumerate() {
            key.offset = i as f64 / last;
        }
    }
    let mut floor = 0.0;
    for key in keys.iter_mut() {
        key.offset = key.offset.max(floor).min(1.0);
        floor = key.offset;
    }
}

trait TimelineKeyframe: Copy {
    fn offset(&self) -> f64;
    fn easing(&self) -> Option<Easing>;
    fn interpolate(&self, other: &Self, amount: f64) -> Self;
}

impl TimelineKeyframe for ScalarKey {
    fn offset(&self) -> f64 {
        self.offset
    }

    fn easing(&self) -> Option<Easing> {
        self.easing
    }

    fn interpolate(&self, other: &Self, amount: f64) -> Self {
        Self { offset: 0.0, value: self.value + (other.value - self.value) * amount, easing: None }
    }
}

impl TimelineKeyframe for TransformKey {
    fn offset(&self) -> f64 {
        self.offset
    }

    fn easing(&self) -> Option<Easing> {
        self.easing
    }

    fn interpolate(&self, other: &Self, amount: f64) -> Self {
        Self {
            offset: 0.0,
            translate_y_em: self.translate_y_em + (other.translate_y_em - self.translate_y_em) * amount,
            translate_x_em: self.translate_x_em + (other.translate_x_em - self.translate_x_em) * amount,
            scale: self.scale + (other.scale - self.scale) * amount,
            easing: None,
        }
    }
}

fn eval_keyed<K: TimelineKeyframe>(time: f64, start: f64, duration: f64, keys: &[K], default_easing: Easing) -> K {
    if keys.is_empty() {
        panic!("timeline animation keyframes are never empty");
    }
    let progress = ((time - start) / duration).clamp(0.0, 1.0);
    if progress <= 0.0 {
        return keys[0];
    }
    if progress >= 1.0 {
        return keys[keys.len() - 1];
    }
    let mut index = 0usize;
    for (i, key) in keys.iter().enumerate().skip(1) {
        if key.offset() <= progress {
            index = i;
        } else {
            break;
        }
    }
    let a = &keys[index];
    let b = keys.get(index + 1).unwrap_or(&keys[keys.len() - 1]);
    let span = b.offset() - a.offset();
    if span <= 0.0 {
        return *b;
    }
    let raw = (progress - a.offset()) / span;
    let amount = a.easing().unwrap_or(default_easing).apply(raw);
    a.interpolate(b, amount)
}

fn eval_scalar_anim(anim: &ScalarAnim, time: f64) -> f64 {
    eval_keyed(time, anim.start, anim.duration, &anim.keys, anim.easing).value
}

fn eval_transform_anim(anim: &TransformAnim, time: f64) -> TransformValue {
    eval_keyed(time, anim.start, anim.duration, &anim.keys, anim.easing).into()
}

impl From<TransformKey> for TransformValue {
    fn from(k: TransformKey) -> Self {
        Self { translate_y_em: k.translate_y_em, translate_x_em: k.translate_x_em, scale: k.scale }
    }
}

fn eval_fill_anim(anim: &FillAnim, time: f64) -> f64 {
    eval_keyed(time, anim.start, anim.duration, &anim.keys, anim.easing).value
}

fn timed_scalar(from: f64, frames: &[(f64, f64, Option<Easing>)]) -> (Vec<ScalarKey>, f64) {
    let last = frames.last().map_or(from, |f| f.0);
    let span = (last - from).max(1.0);
    let mut keys: Vec<_> =
        frames.iter().map(|(at, value, easing)| ScalarKey { offset: (*at - from) / span, value: *value, easing: *easing }).collect();
    normalize_offsets(&mut keys);
    (keys, span)
}

/// Budget at most a fifth of a measured gap to either neighbour. Bound
/// the entire ending about its common anchor so the extra room beside
/// the prefix and the expansion share that same budget. Lift and glow
/// are independent of how much horizontal space the typography permits.
fn swell_room(boxes: &[LetterBox], anchor: Option<f64>, centered: bool) -> f64 {
    let (Some(first), Some(last)) = (boxes.first(), boxes.last()) else { return 1.0 };
    let span = last.x + last.width - first.x;
    let pivot = anchor.unwrap_or(span * 0.5);
    let limit = |gap: Option<f64>, reach: f64| match gap {
        Some(px) if reach > 0.0 => (0.2 * px / (reach * SWELL_SCALE)).clamp(0.0, 1.0),
        _ => 1.0,
    };
    let left = if centered { limit(first.gaps[0], pivot) } else { 1.0 };
    left.min(limit(last.gaps[1], span - pivot))
}

fn timed_transform(from: f64, frames: &[super::word::PoseKeyframe], room: f64) -> (Vec<TransformKey>, f64) {
    let last = frames.last().map_or(from, |f| f.at);
    let span = (last - from).max(1.0);
    let mut keys: Vec<_> = frames
        .iter()
        .map(|pose| TransformKey {
            offset: (pose.at - from) / span,
            translate_y_em: pose.translate_y_em,
            translate_x_em: pose.translate_x_em * room,
            scale: 1.0 + (pose.scale - 1.0) * room,
            easing: Some(pose.easing),
        })
        .collect();
    normalize_transform_offsets(&mut keys);
    (keys, span)
}

#[derive(Clone, Copy)]
struct GlowTiming {
    reach: f64,
    lit: f64,
    settled: f64,
    afterglow: f64,
    opener: bool,
    peak: f64,
    eased: f64,
    glow_level: f64,
    accent: f64,
}

fn glow_animation(timing: GlowTiming) -> ScalarAnim {
    let frames = if timing.opener {
        vec![
            (timing.reach, 0.0, Some(Easing::Sway)),
            (timing.peak, OPENER_GLOW + 0.05 * timing.accent, Some(Easing::Spring)),
            (timing.eased, timing.glow_level, None),
            (timing.settled, timing.glow_level, Some(Easing::Spring)),
            (timing.settled + timing.afterglow, 0.0, None),
        ]
    } else {
        vec![
            (timing.reach, 0.0, Some(Easing::Sway)),
            (timing.lit, timing.glow_level, None),
            (timing.settled, timing.glow_level, Some(Easing::Spring)),
            (timing.settled + timing.afterglow, 0.0, None),
        ]
    };
    let (keys, span) = timed_scalar(timing.reach, &frames);
    scalar_animation(timing.reach, span, keys, Easing::Linear)
}

fn make_fill(w: &Word, sweep: &LetterSweep, reduced: bool) -> FillAnim {
    if reduced {
        let first = sweep.frames.first().map_or(100.0, |f| f.mask_position);
        let last = sweep.frames.last().map_or(0.0, |f| f.mask_position);
        let keys = vec![ScalarKey { offset: 0.0, value: first, easing: None }, ScalarKey { offset: 1.0, value: last, easing: None }];
        return FillAnim { start: w.start, duration: (w.end - w.start).max(1.0), keys, easing: Easing::StepsOneJumpStart };
    }
    let mut keys: Vec<_> = sweep
        .frames
        .iter()
        .map(|frame| ScalarKey { offset: frame.offset.unwrap_or(f64::NAN), value: frame.mask_position, easing: None })
        .collect();
    normalize_offsets(&mut keys);
    FillAnim { start: sweep.from, duration: (sweep.to - sweep.from).max(1.0), keys, easing: Easing::Linear }
}

fn fits_animation(end: f64, release_at: f64) -> bool {
    release_at >= end || end - release_at <= RELEASE_MS
}

impl LyricTimeline {
    /// Build the immutable plan for `lines`. The measurement callback is invoked once per rendered
    /// word unit during construction only. Lines should come from [`super::lines::parse_lyrics`] or
    /// [`super::lines::from_timed`].
    pub fn from_lines<M: Measure>(lines: &[Line], mut measure: M, options: TimelineOptions) -> Self {
        let all_words: Vec<Word> = lines
            .iter()
            .flat_map(|line| line.words.clone().unwrap_or_default().into_iter().chain(line.bg.clone().unwrap_or_default()))
            .collect();
        let english = options.english.or_else(|| looks_english(&all_words));
        let delivery = if options.reduced_motion { DeliveryMap::default() } else { lyric_delivery(lines) };
        let mut planned = Vec::with_capacity(lines.len());
        let mut target_texts = Vec::with_capacity(lines.len());
        let mut target_boxes = Vec::with_capacity(lines.len());
        let mut total_targets = 0usize;

        for (line_index, line) in lines.iter().enumerate() {
            let mut word_entries: Vec<(WordKey, Word, bool)> = Vec::new();
            if let Some(words) = &line.words {
                for (word_index, word) in words.iter().enumerate() {
                    word_entries.push((WordKey { line: line_index, voice: Voice::Lead, word: word_index }, word.clone(), false));
                }
            }
            if let Some(words) = &line.bg {
                for (word_index, word) in words.iter().enumerate() {
                    word_entries.push((WordKey { line: line_index, voice: Voice::Background, word: word_index }, word.clone(), true));
                }
            }
            let mut units: Vec<(usize, usize, SungUnit)> = Vec::new();
            let mut next_group_id = 0usize;
            if let Some(words) = &line.words {
                for group in sung_groups(words) {
                    let group_id = next_group_id;
                    next_group_id += 1;
                    for unit in group {
                        units.push((unit.index, group_id, unit));
                    }
                }
            }
            let lead_count = line.words.as_ref().map_or(0, Vec::len);
            if let Some(words) = &line.bg {
                for group in sung_groups(words) {
                    let group_id = next_group_id;
                    next_group_id += 1;
                    for unit in group {
                        let index = unit.index + lead_count;
                        units.push((index, group_id, SungUnit { index, ..unit }));
                    }
                }
            }

            #[derive(Clone, Copy)]
            struct UnifiedSustain {
                sustain: Sustain,
                anchor_x_abs: f64,
                room: f64,
                opens: bool,
            }

            struct PreparedUnit {
                concat_word_index: usize,
                group_id: usize,
                unit: SungUnit,
                w: Word,
                boxes: Vec<LetterBox>,
                em: f64,
                target_chars: Vec<String>,
                sounded: Vec<bool>,
                sweeps: Vec<LetterSweep>,
                opens: bool,
                rhythm: Delivery,
                joined_left: bool,
                joined_right: bool,
                unified: Option<UnifiedSustain>,
            }

            // Pass 1: Measure every unit in timeline order and compute its fill sweeps.
            let mut prepared: Vec<PreparedUnit> = Vec::with_capacity(units.len());
            for (unit_index, (concat_word_index, group_id, unit)) in units.iter().enumerate() {
                let Some((key, w, _)) = word_entries.get(*concat_word_index) else { continue };
                let measured = measure.measure_unit(line_index, unit_index, unit);
                let split = unit.letters.as_ref();
                let target_count = split.map_or(1, Vec::len);
                let mut boxes = measured.boxes;
                if boxes.len() != target_count {
                    // Measurement mistakes are a renderer bug, but timing must remain total. Use
                    // even boxes rather than dropping a word from the song.
                    let width = boxes.first().map_or(10.0, |b| b.width.max(1.0));
                    boxes = (0..target_count).map(|i| LetterBox::new(i as f64 * width, width)).collect();
                }
                let wrapped_rows = boxes.windows(2).any(|pair| pair[1].x + 0.5 < pair[0].x);
                if unit.wrap || wrapped_rows {
                    let mut advance = 0.0;
                    for b in &mut boxes {
                        b.x = advance;
                        advance += b.width;
                    }
                }
                let em = measured.font_px.max(0.0);
                let target_chars: Vec<String> = if let Some(letters) = split { letters.clone() } else { vec![unit.body.clone()] };
                if split.is_some() {
                    let first_sound = target_chars.iter().position(|ch| sound_of(ch, false) != Sound::Silent).unwrap_or(0);
                    for (i, (b, ch)) in boxes.iter_mut().zip(&target_chars).enumerate() {
                        b.sound = Some(sound_of(ch, i == first_sound));
                        b.silent_e = ch.eq_ignore_ascii_case("e");
                        b.y = ch.eq_ignore_ascii_case("y");
                    }
                }
                let prev_unit_entry = unit_index.checked_sub(1).and_then(|pi| units.get(pi));
                let next_unit_entry = units.get(unit_index + 1);
                let prev_same_voice = prev_unit_entry.and_then(|(pwi, _, pu)| {
                    word_entries.get(*pwi).filter(|(_, _, bg)| *bg == word_entries[*concat_word_index].2).map(|(_, pw, _)| (pu, pw))
                });
                let next_same_voice = next_unit_entry.and_then(|(nwi, _, nu)| {
                    word_entries.get(*nwi).filter(|(_, _, bg)| *bg == word_entries[*concat_word_index].2).map(|(_, nw, _)| (nu, nw))
                });
                let joined_left = prev_same_voice
                    .is_some_and(|(pu, pw)| pu.space.is_empty() && !pu.wrap && !unit.wrap && (w.start - pw.end).abs() <= 45.0);
                let joined_right = next_same_voice
                    .is_some_and(|(nu, nw)| unit.space.is_empty() && !unit.wrap && !nu.wrap && (nw.start - w.end).abs() <= 45.0);
                let input = SweepInput {
                    rtl: unit.rtl,
                    bleed: options.bleed_em * em,
                    english: english.unwrap_or_else(|| silent_e_word(&w.text)),
                    word: w.text.trim().to_lowercase().chars().filter(|c| c.is_alphabetic()).collect(),
                    letters: if split.is_some() { target_chars.clone() } else { Vec::new() },
                    joined_left,
                    joined_right,
                };
                let sweeps = letter_sweeps(w.start, w.end, &boxes, options.edge_em * em, &input);
                let sounded: Vec<bool> = target_chars.iter().map(|ch| sound_of(ch, false) != Sound::Silent).collect();
                let prev = concat_word_index.checked_sub(1).and_then(|i| word_entries.get(i)).map(|(_, w, _)| w);
                let after_line = if *concat_word_index == 0 {
                    line_index.checked_sub(1).and_then(|previous| lines.get(previous)).and_then(|line| {
                        line.words
                            .as_ref()
                            .filter(|words| !words.is_empty())
                            .map(|words| words.iter().map(|w| w.source_end.unwrap_or(w.end)).fold(f64::NEG_INFINITY, f64::max))
                    })
                } else {
                    None
                };
                let opens = opens_phrase(w, prev.map(|w| w.source_end.unwrap_or(w.end)).or(after_line));
                let rhythm = delivery.get(key).copied().unwrap_or_else(Delivery::default);
                prepared.push(PreparedUnit {
                    concat_word_index: *concat_word_index,
                    group_id: *group_id,
                    unit: unit.clone(),
                    w: w.clone(),
                    boxes,
                    em,
                    target_chars,
                    sounded,
                    sweeps,
                    opens,
                    rhythm,
                    joined_left,
                    joined_right,
                    unified: None,
                });
            }

            // Pass 2: Unify sustained swells across Apple Music syllable-split words (e.g.
            // `Cheer` + `lea` + `der` where `der` holds for 3s). Without this, ONLY `der` rises
            // and scales while `Cheerlea` stays flat, tearing the word in half at the seam.
            if !options.reduced_motion {
                let mut g_start = 0usize;
                while g_start < prepared.len() {
                    let gid = prepared[g_start].group_id;
                    let mut g_end = g_start + 1;
                    while g_end < prepared.len() && prepared[g_end].group_id == gid {
                        g_end += 1;
                    }
                    if g_end - g_start >= 2 {
                        let same_row = prepared[g_start..g_end].windows(2).all(|pair| {
                            let a_end = pair[0].boxes.last().map_or(0.0, |b| b.x + b.width);
                            let b_start = pair[1].boxes.first().map_or(0.0, |b| b.x);
                            !pair[0].unit.wrap
                                && !pair[1].unit.wrap
                                && !pair[0].unit.joined
                                && !pair[1].unit.joined
                                && pair[0].joined_right
                                && pair[1].joined_left
                                && b_start + 1.0 >= a_end - pair[0].em.max(8.0)
                        });
                        if same_row {
                            let last = &prepared[g_end - 1];
                            let tail_sustain = last.sweeps.iter().filter_map(|s| s.sustain).next().or_else(|| {
                                (last.target_chars.len() == 1
                                    && last.sounded.first().copied().unwrap_or(false)
                                    && last.w.text.chars().any(|c| c.is_alphabetic()))
                                .then(|| {
                                    let amount = hold_weight(last.w.end - last.w.start);
                                    (amount > 0.0).then_some(Sustain { start: last.w.start, end: last.w.end, amount })
                                })
                                .flatten()
                            });
                            if let Some(sustain) = tail_sustain {
                                let first_box = prepared[g_start].boxes[0];
                                let last_box = *prepared[g_end - 1].boxes.last().unwrap_or(&first_box);
                                let span = (last_box.x + last_box.width - first_box.x).max(0.0);
                                let anchor_x_abs = first_box.x + span * 0.5;
                                let outer_boxes = [first_box, last_box];
                                let room = swell_room(&outer_boxes, Some(span * 0.5), true);
                                let info = UnifiedSustain { sustain, anchor_x_abs, room, opens: prepared[g_start].opens };
                                for item in &mut prepared[g_start..g_end] {
                                    item.unified = Some(info);
                                }
                            }
                        }
                    }
                    g_start = g_end;
                }
            }

            // Pass 3: Build per-target animations.
            let mut target_plans = Vec::new();
            let mut texts = Vec::new();
            let mut boxes_out = Vec::new();
            for item in &prepared {
                let concat_word_index = item.concat_word_index;
                let unit = &item.unit;
                let w = &item.w;
                let boxes = &item.boxes;
                let em = item.em;
                let target_chars = &item.target_chars;
                let target_count = target_chars.len();
                let sweeps = &item.sweeps;
                let sounded = &item.sounded;
                let opens = item.opens;
                let rhythm = item.rhythm;
                let joined = unit.joined;
                let anchor = |j: usize| {
                    for k in (0..=j).rev() {
                        if sounded.get(k).copied().unwrap_or(false) {
                            return k;
                        }
                    }
                    for k in j..target_chars.len() {
                        if sounded.get(k).copied().unwrap_or(false) {
                            return k;
                        }
                    }
                    j
                };
                let sustain_start_idx = sweeps.iter().position(|s| s.sustain.is_some());
                let sustain_end_idx = sweeps.iter().rposition(|s| s.sustain.is_some());
                let last_sound_idx = sounded.iter().rposition(|x| *x).unwrap_or(target_count.saturating_sub(1));
                let sustain_reaches_end = sustain_end_idx.is_some_and(|end_i| end_i >= last_sound_idx);
                let x0 = boxes.first().map_or(0.0, |b| b.x);
                let mut x_anchor = None;
                let mut centered = true;
                if let (Some(sustain_start), Some(sustain_end)) = (sustain_start_idx, sustain_end_idx)
                    && sustain_reaches_end
                    && target_count > 1
                    && em > 0.0
                {
                    let first_sound_idx = sounded.iter().position(|x| *x).unwrap_or(0);
                    let first_box = boxes[sustain_start];
                    let last_box = boxes[sustain_end.max(last_sound_idx)];
                    centered = sustain_start <= first_sound_idx;
                    // A tight stem pair needs a little air where the lifted
                    // suffix separates from the prefix. Pivot half an em to
                    // the left for up to 0.0225em of clearance at the crest.
                    // Include that travel in the following space's budget.
                    x_anchor = Some(if centered {
                        (first_box.x + last_box.x + last_box.width) / 2.0 - x0
                    } else if boxes.last().is_some_and(|b| b.gaps[1].is_some()) {
                        first_box.x - x0 - 0.5 * em
                    } else {
                        first_box.x - x0
                    });
                }

                let room = swell_room(boxes, x_anchor, centered);
                for j in 0..target_count {
                    let own_sweep = &sweeps[j];
                    let anchored = &sweeps[anchor(j)];
                    let fill = make_fill(w, own_sweep, options.reduced_motion);
                    let mut lift_anim = None;
                    let mut additive_transform = None;
                    let mut glow_anim = None;
                    let mut additive_glow = None;
                    if !options.reduced_motion {
                        let motion = anchored;
                        let done = motion.done;
                        let mut reach = motion.reach;
                        let whole = target_count == 1;
                        let (per, min, max) = if whole {
                            (WHOLE_LIFT_PER_WINDOW, WHOLE_LIFT_MIN_MS, WHOLE_LIFT_MAX_MS)
                        } else if opens {
                            (OPENER_LIFT_PER_WINDOW, OPENER_LIFT_MIN_MS, LIFT_MAX_MS)
                        } else {
                            (LIFT_PER_WINDOW, LIFT_MIN_MS, LIFT_MAX_MS)
                        };
                        let normal = if joined { LIFT_MIN_MS } else { ((done - reach) * per).clamp(min, max) };
                        let floor: f64 = if whole { 180.0 } else { 240.0 };
                        let lift = floor.max(normal * (1.0 - 0.22 * rhythm.speed));
                        let start = if joined { done } else { reach };
                        lift_anim = Some(transform_animation(
                            start,
                            lift,
                            vec![
                                TransformKey { offset: 0.0, translate_y_em: 0.0, translate_x_em: 0.0, scale: 1.0, easing: None },
                                TransformKey { offset: 1.0, translate_y_em: REST_Y_EM, translate_x_em: 0.0, scale: 1.0, easing: None },
                            ],
                            Easing::Spring,
                        ));
                        let afterglow = AFTERGLOW_MS - rhythm.speed * 240.0;
                        let effective_sustain_amt =
                            item.unified.map_or_else(|| motion.sustain.map_or(0.0, |s| s.amount), |u| u.sustain.amount);
                        let glow_level = GLOW + 0.1 * rhythm.accent * (1.0 - effective_sustain_amt);
                        reach = own_sweep.reach;
                        let lit = own_sweep.done.max(reach + 30.0);
                        let settled = lit.max(w.end);
                        let opener = opens && w.end - reach >= OPENER_TAIL_MS + OPENER_RISE_MIN_MS;
                        let (peak, eased, settled_final) = if opener {
                            let peak = (reach + OPENER_RISE_MIN_MS.min((lit - reach) / 2.0)).max(lit.min(w.end - OPENER_TAIL_MS));
                            let eased = (peak + OPENER_RISE_MIN_MS).max((peak + OPENER_EASE_MS).min(w.end));
                            let settled = eased.max(lit).max(w.end);
                            (peak, eased, settled)
                        } else {
                            (lit, settled, settled)
                        };
                        glow_anim = Some(glow_animation(GlowTiming {
                            reach,
                            lit,
                            settled: settled_final,
                            afterglow,
                            opener,
                            peak,
                            eased,
                            glow_level,
                            accent: rhythm.accent,
                        }));

                        if !joined {
                            if let Some(unified) = item.unified {
                                // Unified whole-word swell across joined syllables (`Cheer`+`lea`+`der`).
                                // Every letter shares the exact same `begin = sustain.start` and `peak`
                                // so scale, vertical lift, and kerning-preserving `translate_x` move in
                                // lockstep across syllable seams with zero squeezing or vertical tear.
                                let sustain = unified.sustain;
                                let mut shift = 0.0;
                                if em > 0.0 {
                                    let b = boxes[j];
                                    let edge_abs = if sounded[j] {
                                        b.x + b.width / 2.0
                                    } else if b.x >= unified.anchor_x_abs {
                                        b.x
                                    } else {
                                        b.x + b.width
                                    };
                                    shift = (edge_abs - unified.anchor_x_abs) / em;
                                }
                                let grow = sounded[j];
                                let poses = swell_poses(sustain.start, sustain.end, grow, sustain.amount, shift, sustain.start);
                                let (keys, span) = timed_transform(poses.begin, &poses.frames, unified.room);
                                additive_transform = Some(transform_animation(poses.begin, span, keys, Easing::Linear));
                                let bloom = ((if unified.opens { OPENER_SWELL_GLOW } else { SWELL_GLOW }) - GLOW) * sustain.amount;
                                let glow_frames = [
                                    (poses.begin, 0.0, Some(Easing::Sway)),
                                    (poses.peak, bloom, Some(Easing::Sway)),
                                    (sustain.end.max(poses.peak + 1.0), 0.0, None),
                                ];
                                let (glow_keys, glow_span) = timed_scalar(poses.begin, &glow_frames);
                                additive_glow = Some(scalar_animation(poses.begin, glow_span, glow_keys, Easing::Linear));
                            } else if let Some(sustain) = motion.sustain {
                                let mut shift = 0.0;
                                if let Some(anchor_x) = x_anchor
                                    && em > 0.0
                                {
                                    let b = boxes[j];
                                    let edge = if sounded[j] {
                                        b.x - x0 + b.width / 2.0
                                    } else if b.x - x0 >= anchor_x {
                                        b.x - x0
                                    } else {
                                        b.x - x0 + b.width
                                    };
                                    shift = (edge - anchor_x) / em;
                                }
                                let gap = (sustain.start - motion.reach).max(0.0);
                                let entry = sustain.start - 220.0 * (1.0 - (-gap / 240.0).exp());
                                // Only scale horizontally when the sustained span reaches the end of the
                                // word (and is not an interior syllable before a joined suffix).
                                let interior_joined = item.joined_right;
                                let grow = sounded[j] && sustain_reaches_end && !interior_joined;
                                let amt = if interior_joined { sustain.amount * 0.55 } else { sustain.amount };
                                let poses = swell_poses(sustain.start, sustain.end, grow, amt, shift, entry);
                                let (keys, span) = timed_transform(poses.begin, &poses.frames, room);
                                additive_transform = Some(transform_animation(poses.begin, span, keys, Easing::Linear));
                                let bloom = ((if opens { OPENER_SWELL_GLOW } else { SWELL_GLOW }) - GLOW) * amt;
                                let glow_frames = [
                                    (poses.begin, 0.0, Some(Easing::Sway)),
                                    (poses.peak, bloom, Some(Easing::Sway)),
                                    (sustain.end.max(poses.peak + 1.0), 0.0, None),
                                ];
                                let (glow_keys, glow_span) = timed_scalar(poses.begin, &glow_frames);
                                additive_glow = Some(scalar_animation(poses.begin, glow_span, glow_keys, Easing::Linear));
                            } else if whole && sounded[j] && w.text.chars().any(|c| c.is_alphabetic()) && hold_weight(w.end - w.start) > 0.0
                            {
                                let amount = hold_weight(w.end - w.start) * if item.joined_right { 0.55 } else { 1.0 };
                                let poses = swell_poses(w.start, w.end, !item.joined_right, amount, 0.0, w.start);
                                let (keys, span) = timed_transform(poses.begin, &poses.frames, room);
                                additive_transform = Some(transform_animation(poses.begin, span, keys, Easing::Linear));
                                let bloom = ((if opens { OPENER_SWELL_GLOW } else { SWELL_GLOW }) - GLOW) * amount;
                                let glow_frames = [
                                    (poses.begin, 0.0, Some(Easing::Sway)),
                                    (poses.peak, bloom, Some(Easing::Sway)),
                                    (w.end.max(poses.peak + 1.0), 0.0, None),
                                ];
                                let (glow_keys, glow_span) = timed_scalar(poses.begin, &glow_frames);
                                additive_glow = Some(scalar_animation(poses.begin, glow_span, glow_keys, Easing::Linear));
                            } else {
                                let pulse = ((rhythm.accent - 0.15) / 0.85).max(0.0);
                                if pulse > 0.0 {
                                    let lift_amount = 0.025 * pulse;
                                    let crest = (w.end + 40.0).min(motion.reach + 90.0_f64.max((w.end - motion.reach) * 0.5));
                                    let end_at = (crest + 120.0).max(w.end + 180.0);
                                    let frames = [
                                        (motion.reach, 0.0, Some(Easing::Sway)),
                                        (crest, -lift_amount, Some(Easing::Spring)),
                                        (end_at, 0.0, None),
                                    ];
                                    let (keys, span) = timed_scalar(motion.reach, &frames);
                                    let transform_keys = keys
                                        .iter()
                                        .map(|k| TransformKey {
                                            offset: k.offset,
                                            translate_y_em: k.value,
                                            translate_x_em: 0.0,
                                            scale: 1.0,
                                            easing: k.easing,
                                        })
                                        .collect();
                                    additive_transform = Some(transform_animation(motion.reach, span, transform_keys, Easing::Linear));
                                }
                            }
                        }
                    }
                    target_plans.push(TargetPlan {
                        word_index: concat_word_index,
                        target_index: j,
                        sound: own_sweep.sound,
                        rtl: unit.rtl,
                        fill,
                        lift: lift_anim,
                        additive_transform,
                        glow: glow_anim,
                        additive_glow,
                    });
                    texts.push(target_chars[j].clone());
                    boxes_out.push(boxes[j]);
                }
            }
            total_targets += target_plans.len();
            let end = word_entries.iter().map(|(_, w, _)| w.end).fold(f64::NEG_INFINITY, f64::max);
            let span = target_plans
                .iter()
                .flat_map(TargetPlan::spans)
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(from, to), (start, end)| (from.min(start), to.max(end)));
            planned.push(TimelineLine { time: line.time, end, release_start: None, span, targets: target_plans });
            target_texts.push(texts);
            target_boxes.push(boxes_out);
        }

        for i in 0..planned.len() {
            if planned[i].end.is_finite() {
                let next = planned.get(i + 1).map(|line| line.time);
                planned[i].release_start = next.map(|next| planned[i].end.max(next));
            }
        }
        Self {
            lines: planned,
            target_texts,
            target_boxes,
            total_targets,
            release_ms: RELEASE_MS,
            fade_ms: options.lyric_duration_ms.max(1.0),
        }
    }

    /// Total lyric lines in the immutable plan, including lines outside the visible window.
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Total glyph/word targets in the immutable plan. This is the capacity reserved in a full buffer.
    pub fn target_count(&self) -> usize {
        self.total_targets
    }

    /// Text of a target as the renderer split it. `target` is the flat target index within a line.
    pub fn target_text(&self, line: usize, target: usize) -> Option<&str> {
        self.target_texts.get(line)?.get(target).map(String::as_str)
    }

    /// Measured pixel box of a target as supplied at build time.
    pub fn target_box(&self, line: usize, target: usize) -> Option<LetterBox> {
        self.target_boxes.get(line)?.get(target).copied()
    }

    /// Move the buffer's active line to the one at `position_ms` and return it, without sampling.
    /// A renderer that only draws word motion for the lines being sung steps first, so it knows
    /// which those are, then calls [`Self::sample_range`] for them. `-1` is before the first line.
    pub fn step(&self, position_ms: f64, playing: bool, jumped: bool, buffer: &mut LyricSampleBuffer) -> isize {
        let target_line = line_at_times(&self.lines, position_ms, buffer.active_line);
        buffer.active_line = step_line(target_line, buffer.active_line, playing, jumped);
        buffer.active_line
    }

    /// Latest time after the release cue at which an individual letter
    /// can still be in motion. The line's colour may take longer to settle.
    pub fn release_motion_ms(&self) -> f64 {
        self.release_ms
    }

    /// When a line's words start to fade back, and when they have: after its last word ends, or
    /// when the next line begins if that is later. `None` for the last line, which nothing ends.
    pub fn release_of(&self, line: usize) -> Option<(f64, f64)> {
        let start = self.lines.get(line)?.release_start?;
        Some((start, start + self.fade_ms.max(self.release_ms)))
    }

    /// Sample the visible line range into `buffer`. The buffer must have been created for this
    /// timeline with [`LyricSampleBuffer::new`]; then this method performs no heap allocation.
    /// It updates the buffer's active-line hint, reproducing `stepLine`'s one-line-per-frame
    /// behaviour during continuous playback.
    pub fn sample(&self, params: SampleParams, buffer: &mut LyricSampleBuffer) -> LyricFrame {
        self.step(params.position_ms, params.playing, params.jumped, buffer);
        self.sample_range(params.position_ms, params.first_line, params.line_count, buffer)
    }

    /// [`Self::sample`] against the active line the last [`Self::step`] left.
    pub fn sample_range(&self, position_ms: f64, first_line: usize, line_count: usize, buffer: &mut LyricSampleBuffer) -> LyricFrame {
        let active = buffer.active_line;
        buffer.lines.clear();
        buffer.targets.clear();
        let first = first_line.min(self.lines.len());
        let count = line_count.min(self.lines.len() - first);
        for line_index in first..first + count {
            let line = &self.lines[line_index];
            let target_start = buffer.targets.len();
            for plan in &line.targets {
                let visual = self.eval_target(line, plan, position_ms);
                buffer.targets.push(LyricTargetSample {
                    line_index,
                    word_index: plan.word_index,
                    target_index: plan.target_index,
                    sound: plan.sound,
                    rtl: plan.rtl,
                    visual,
                });
            }
            let target_len = buffer.targets.len() - target_start;
            let dist = line_index as isize - active;
            let relation = if dist == 0 {
                LineRelation::Active
            } else if (line_index as isize) < active {
                if dist == -1 { LineRelation::Previous1 } else { LineRelation::Past }
            } else if dist == 1 {
                LineRelation::Next1
            } else if dist == 2 {
                LineRelation::Next2
            } else if dist >= 3 {
                LineRelation::Next3OrMore
            } else {
                LineRelation::Other
            };
            buffer.lines.push(LyricLineSample { line_index, relation, target_start, target_len });
        }
        LyricFrame { active_line: active, line_count: buffer.lines.len(), target_count: buffer.targets.len() }
    }

    /// The next time at which a discrete motion phase starts or ends. If time is already inside a
    /// moving interval this returns `Some(t)`, telling the renderer not to sleep. This is a
    /// scheduling hint, not a guarantee that every continuous curve changes at every instant.
    pub fn next_change_after(&self, t: f64) -> Option<f64> {
        let mut next = f64::INFINITY;
        let mut moving = false;
        for line in &self.lines {
            if line.time > t {
                next = next.min(line.time);
            }
            if let Some(release) = line.release_start {
                if release > t {
                    next = next.min(release);
                } else if t < release + self.fade_ms.max(self.release_ms) {
                    moving = true;
                }
            }
            // Only the lines being sung have phases to look through.
            let (from, to) = line.span;
            if from > t {
                next = next.min(from);
                continue;
            }
            if to <= t {
                continue;
            }
            for target in &line.targets {
                for (start, end) in target.spans() {
                    if start.is_finite() && end.is_finite() {
                        if t >= start && t < end {
                            moving = true;
                        } else if start > t {
                            next = next.min(start);
                        }
                        if end > t {
                            next = next.min(end);
                        }
                    }
                }
            }
        }
        if moving {
            Some(t)
        } else if next.is_finite() {
            Some(next)
        } else {
            None
        }
    }

    fn eval_raw(&self, plan: &TargetPlan, position: f64) -> (TransformValue, f64, f64) {
        let mut transform = TransformValue { scale: 1.0, ..TransformValue::default() };
        if let Some(lift) = &plan.lift {
            transform.add(eval_transform_anim(lift, position));
        }
        if let Some(additive) = &plan.additive_transform {
            transform.add(eval_transform_anim(additive, position));
        }
        let mut glow = plan.glow.as_ref().map_or(0.0, |a| a.eval(position));
        if let Some(additive) = &plan.additive_glow {
            glow += additive.eval(position);
        }
        let fill = eval_fill_anim(&plan.fill, position);
        (transform, glow.clamp(0.0, 1.0), fill)
    }

    fn eval_target(&self, line: &TimelineLine, plan: &TargetPlan, position: f64) -> TargetVisual {
        let (mut transform, mut glow, mask_position) = self.eval_raw(plan, position);
        let mut fill_visibility = 1.0;
        if let Some(release_at) = line.release_start
            && position >= release_at
        {
            let fade_progress = ((position - release_at) / self.fade_ms).clamp(0.0, 1.0);
            fill_visibility = 1.0 - spring(fade_progress);

            let move_ends_fit = plan.lift.as_ref().is_none_or(|a| fits_animation(a.end(), release_at))
                && plan.additive_transform.as_ref().is_none_or(|a| fits_animation(a.end(), release_at));
            if !move_ends_fit {
                let (captured, _, _) = self.eval_raw(plan, release_at);
                let p = spring(((position - release_at) / self.release_ms).clamp(0.0, 1.0));
                transform.translate_y_em = captured.translate_y_em + (REST_Y_EM - captured.translate_y_em) * p;
                transform.translate_x_em = captured.translate_x_em * (1.0 - p);
                transform.scale = captured.scale + (1.0 - captured.scale) * p;
            }

            let glow_ends_fit = plan.glow.as_ref().is_none_or(|a| fits_animation(a.end(), release_at))
                && plan.additive_glow.as_ref().is_none_or(|a| fits_animation(a.end(), release_at));
            if !glow_ends_fit {
                let (_, captured, _) = self.eval_raw(plan, release_at);
                let p = spring(((position - release_at) / self.release_ms).clamp(0.0, 1.0));
                glow = captured * (1.0 - p);
            }
        }
        let fill_progress = if plan.rtl { mask_position / 100.0 } else { 1.0 - mask_position / 100.0 };
        TargetVisual {
            fill_progress: fill_progress.clamp(0.0, 1.0),
            mask_position_percent: mask_position,
            translate_y_em: transform.translate_y_em,
            translate_x_em: transform.translate_x_em,
            scale: transform.scale,
            glow,
            fill_visibility,
        }
    }
}

fn line_at_times(lines: &[TimelineLine], position: f64, hint: isize) -> isize {
    // Reuse the exact public stepping rule against a temporary view: this is the same binary-search
    // logic, without exposing timeline internals as public lyric lines.
    let valid_hint = hint >= -1
        && (hint < 0 || usize::try_from(hint).ok().and_then(|h| lines.get(h)).is_some_and(|line| line.time <= position))
        && (hint + 1 >= lines.len() as isize
            || usize::try_from(hint + 1).ok().and_then(|h| lines.get(h)).is_some_and(|line| line.time > position));
    if valid_hint {
        return hint;
    }
    let mut lo = 0usize;
    let mut hi = lines.len();
    while lo < hi {
        let mid = (lo + hi) >> 1;
        if lines[mid].time <= position { lo = mid + 1 } else { hi = mid }
    }
    lo as isize - 1
}

/// Reusable caller-owned sample storage. Constructing it allocates enough capacity for every line
/// and target in the timeline; `sample` then only rewrites existing capacity.
pub struct LyricSampleBuffer {
    lines: Vec<LyricLineSample>,
    targets: Vec<LyricTargetSample>,
    active_line: isize,
}

impl LyricSampleBuffer {
    pub fn new(timeline: &LyricTimeline) -> Self {
        Self { lines: Vec::with_capacity(timeline.line_count()), targets: Vec::with_capacity(timeline.target_count()), active_line: -2 }
    }

    /// Reset line stepping, as when attaching the buffer to another position stream. This does not
    /// allocate or change capacity.
    pub fn reset_line_state(&mut self) {
        self.active_line = -2;
    }

    /// Line rows written by the most recent sample call, in ascending line order.
    pub fn lines(&self) -> &[LyricLineSample] {
        &self.lines
    }

    /// Target rows written by the most recent sample call. Use each line row's
    /// `target_start..target_start+target_len` slice rather than assuming one target per word.
    pub fn targets(&self) -> &[LyricTargetSample] {
        &self.targets
    }

    /// Capacity in lines/targets reserved outside the frame loop.
    pub fn capacity(&self) -> (usize, usize) {
        (self.lines.capacity(), self.targets.capacity())
    }
}
