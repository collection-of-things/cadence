//! One track's lyrics laid out for one column, and their motion.
//!
//! [`Stage::advance`] runs once per frame and writes [`Live`] values the drawn lines are bound to,
//! so singing a line neither rebuilds the view nor lays anything out. Only the lines being sung are
//! sampled. Between changes it says when to look again instead of asking for every frame.

use cadence_lyrics::timing::{
    LineRelation, LyricSampleBuffer, LyricTargetSample, LyricTimeline, LyricsClock, PlaybackClock, TimelineOptions, Word,
    advance_lyrics_clock, spring, sung_groups,
};
use cadence_ui::player::Clock;
use rune::{Color, Live};

use crate::layout::{LineLayout, style};
use crate::load::TrackLyrics;

/// `--t-lyric`: how long a line takes to brighten, grow, sharpen or fall back.
pub const LINE_S: f64 = 0.81;
/// The clip has its own scale so Rune glides its edges independently from the ink.
pub const MASK_UNITS: f32 = 2.0;
/// The fill's soft edge, and how far the lit copy reaches past a letter's box.
pub const EDGE_EM: f32 = 0.45;
pub const BLEED_EM: f32 = 0.1;
/// Sung letters stay lifted once their line is over.
pub const REST_EM: f32 = -0.12;
/// How much higher a musical accent carries the word being sung.
const ACCENT_EM: f64 = -0.045;
/// The sung line's size where it leads. Lines wrap 6% early, which is the room it grows into.
const LEAD_SCALE: f32 = 1.06;
/// How much of their light the other lines keep there. The next one keeps all, to be read ahead.
const LEAD_REST: f32 = 0.84;
/// Backing vocals dim once their line is done.
const BACKING_IDLE: f32 = 0.8;
/// How long to sleep at most while the song plays, so the clock never thinks it stalled and the
/// provider's corrections still land. Kept well below `STALL_MS` (250 ms).
const NAP_S: f64 = 0.12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skin {
    /// The side panel: quiet, even type.
    Panel,
    /// Beside the artwork: big type with a depth of field.
    NowPlaying,
}

/// How a line looks at rest in one place relative to the sung line.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    ink: Color,
    /// Gaussian blur sigma in points (CSS `filter: blur()`), 0 sharp.
    blur: f32,
    scale: f32,
    backing: f32,
    /// Progress of the Now Playing active line's drop shadow (CSS `filter: drop-shadow`).
    drop: f32,
    /// Opacity of the whole line, 0 where a sung one makes way.
    shown: f32,
    /// How far right of the column's edge it stands, along the curve.
    shift: f32,
}

impl Look {
    fn mix(self, to: Self, t: f32) -> Self {
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        Self {
            ink: cadence_ui::color::mix(self.ink, to.ink, t),
            blur: lerp(self.blur, to.blur),
            scale: lerp(self.scale, to.scale),
            backing: lerp(self.backing, to.backing),
            drop: lerp(self.drop, to.drop),
            shown: lerp(self.shown, to.shown),
            shift: lerp(self.shift, to.shift),
        }
    }
}

impl Skin {
    /// Space above and below each line.
    pub fn pad(self, size: f32) -> f32 {
        match self {
            Self::Panel => 12.0,
            Self::NowPlaying => crate::layout::css_px(size * 0.42),
        }
    }

    /// A sung word's colour.
    pub fn sung(self, accent: Color) -> Color {
        match self {
            Self::Panel => Color::WHITE,
            Self::NowPlaying => cadence_ui::color::mix(Color::WHITE, accent, 0.1),
        }
    }

    fn unsung(self) -> Color {
        Color::WHITE.alpha(if self == Self::Panel { 0.68 } else { 0.69 })
    }

    fn look(self, relation: LineRelation, timed: bool, hover: LineHover, accent: Color) -> Look {
        let active = relation == LineRelation::Active;
        let (mut alpha, mut blur) = match (self, relation) {
            (Self::Panel, LineRelation::Past | LineRelation::Previous1) => (0.44, 0.0),
            (Self::Panel, LineRelation::Next1) => (0.6, 0.0),
            (Self::Panel, _) => (0.52, 0.0),
            (Self::NowPlaying, LineRelation::Past) => (0.4, 1.2),
            (Self::NowPlaying, LineRelation::Previous1) => (0.48, 0.0),
            (Self::NowPlaying, LineRelation::Next1) => (0.58, 0.0),
            (Self::NowPlaying, LineRelation::Next2) => (0.51, 0.45),
            (Self::NowPlaying, _) => (0.46, 1.0),
        };
        if hover != LineHover::Away {
            blur = 0.0;
        }
        if hover == LineHover::Here {
            alpha = if self == Self::Panel { 0.7 } else { 0.72 };
        }
        let ink = match (active, timed) {
            (true, true) => self.unsung(),
            (true, false) => self.sung(accent),
            _ => Color::WHITE.alpha(alpha),
        };
        Look {
            ink,
            blur: if active { 0.0 } else { blur },
            scale: if active && self == Self::NowPlaying { 1.04 } else { 1.0 },
            backing: ink.a * if active { 1.0 } else { BACKING_IDLE },
            drop: if active && self == Self::NowPlaying && timed { 1.0 } else { 0.0 },
            shown: 1.0,
            shift: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LineHover {
    Away,
    /// The pointer is over the lyrics: every line comes into focus.
    Near,
    Here,
}

/// A line easing from one look to another.
struct Tone {
    from: Look,
    to: Look,
    /// When it started, in window seconds.
    at: f64,
    moving: bool,
}

/// What one line's elements are bound to.
pub struct LineLive {
    pub ink: Live<Color>,
    pub backing: Live<Color>,
    pub blur: Live<f32>,
    pub scale: Live<f32>,
    pub shadow: Live<Color>,
    pub halo: Live<f32>,
    pub shown: Live<f32>,
    pub shift: Live<[f32; 2]>,
    tone: Tone,
}

impl LineLive {
    fn new(look: Look) -> Self {
        let line = Self {
            ink: Live::new(look.ink),
            backing: Live::new(look.ink),
            blur: Live::new(0.0),
            scale: Live::new(1.0),
            shadow: Live::new(Color::TRANSPARENT),
            halo: Live::new(1.0),
            shown: Live::new(1.0),
            shift: Live::new([0.0, 0.0]),
            tone: Tone { from: look, to: look, at: 0.0, moving: false },
        };
        line.write(look);
        line
    }

    fn write(&self, look: Look) {
        self.ink.snap(look.ink);
        self.backing.snap(look.ink.alpha(look.backing));
        self.blur.snap(look.blur);
        self.scale.snap(look.scale);
        self.shadow.snap(Color::BLACK.alpha(0.4 * look.drop));
        self.halo.snap(1.0 - look.drop);
        self.shown.snap(look.shown);
        self.shift.snap([look.shift, 0.0]);
    }

    fn at(&self, now: f64) -> Look {
        if !self.tone.moving {
            return self.tone.to;
        }
        self.tone.from.mix(self.tone.to, spring(((now - self.tone.at) / LINE_S).clamp(0.0, 1.0)) as f32)
    }

    fn turn(&mut self, to: Look, now: f64, instant: bool) {
        if instant {
            self.tone = Tone { from: to, to, at: now, moving: false };
            self.write(to);
        } else if self.tone.to != to {
            self.tone = Tone { from: self.at(now), to, at: now, moving: true };
        }
    }

    /// Move on, and return whether there is further to go.
    fn run(&mut self, now: f64) -> bool {
        if !self.tone.moving {
            return false;
        }
        if now - self.tone.at >= LINE_S {
            self.tone.moving = false;
        }
        self.write(self.at(now));
        self.tone.moving
    }
}

/// What one letter's elements are bound to while its line is sung.
pub struct GlyphLive {
    /// Lift and swell, in points.
    pub offset: Live<[f32; 2]>,
    pub scale: Live<f32>,
    /// Share of the letter the light has reached.
    pub lit: f32,
    pub mask_offset: Live<[f32; 2]>,
    pub ink_offset: Live<[f32; 2]>,
    pub lit_opacity: Live<f32>,
    pub glow: Live<f32>,
    /// Drawn with its light. A letter's light is five of its nine elements, and every one is painted
    /// in every frame, seen or not. So only the words that glow have it.
    pub light: bool,
    /// Quantised vocal energy, 0..1, for the glow's outer layers.
    pub energy: f32,
    glow_from: f32,
    glow_at: f64,
    glow_energy: f32,
    /// Only the three outer shadows depend on vocal energy.
    pub shadow: [Live<f32>; 3],
    /// Musical accents lift words that are split into letters.
    accents: bool,
    accent: f32,
    accent_from: f32,
    accent_to: f32,
    accent_at: f64,
    accent_moving: bool,
}

/// A line drawn letter by letter: the one being sung, or one still ringing or fading behind it.
pub struct Sung {
    pub line: usize,
    pub glyphs: Vec<GlyphLive>,
    /// The halo's shaped row takes over the waiting ink as scale settles.
    pub row_ink: [Live<Color>; 2],
    pub letter_ink: [Live<Color>; 2],
    /// A release is a visual transition. Once the song reaches its cue it runs to
    /// completion on the same window clock as the line tone, even on pause.
    release: Option<Release>,
}

struct Release {
    at: f64,
    cue_ms: f64,
    duration: f64,
    // The initial difference from fully lit ink, for lead and backing.
    missing: [f32; 2],
}

impl Release {
    /// Both underlays follow the current tone (including hover retargets).
    /// Adding the decaying initial difference to each live alpha gives the
    /// underlay that would have faded from solid ink to the same target.
    /// Solve source-over for the bright copy, converging to zero on both rows.
    fn opacity(&self, visible: f32, line: &LineLive) -> [f32; 2] {
        let base = [line.ink.get().a, line.backing.get().a];
        std::array::from_fn(|i| {
            let correction = self.missing[i] * visible * (1.0 - visible);
            (visible + correction / (1.0 - base[i]).max(f32::EPSILON)).min(1.0)
        })
    }
}

/// What a frame asks of the view.
#[derive(Debug, Default, PartialEq)]
pub struct Step {
    /// Lines changed between their two ways of being drawn.
    pub redraw: bool,
    /// A word began to glow that was drawn without its light.
    pub relight: bool,
    /// The sung line changed: bring it to the reading position, gliding or at once.
    pub scroll: Option<Scroll>,
    /// Seconds until there is something to do; `None` at rest.
    pub wake: Option<f64>,
    /// A seek or timing jump crossed the playhead: vocal energy starts over.
    pub seeked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scroll {
    Glide,
    Jump,
}

/// What a layout depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StageKey {
    pub revision: u64,
    pub width: f32,
    pub size: f32,
    /// Every row stands in the middle of the column, as captions do. A sung line leaves instead of
    /// staying above the next, under whatever the captions are for.
    pub centred: bool,
    /// Beside a large cover the sung line has to hold the eye by itself: it is larger still, and the
    /// others stand further back.
    pub lead: bool,
    /// The radius of the curve the lines stand along, 0 for a straight column.
    pub arc: f32,
    pub reduced: bool,
}

/// The furthest a line stands from a curved column's edge.
fn most_shift(width: f32) -> f32 {
    30.0 + width * 0.05
}

pub struct Stage {
    pub key: StageKey,
    pub skin: Skin,
    pub pad: f32,
    pub layouts: Vec<LineLayout>,
    /// Each line's top edge, padding included, below the first; one more for the end.
    pub tops: Vec<f32>,
    pub lives: Vec<LineLive>,
    pub sung: Vec<Sung>,
    /// `-1` before the first line is sung, `-2` before the first frame.
    pub active: isize,
    /// Start and end of each line's words, lead first, as the timeline numbers them.
    words: Vec<Vec<(f64, f64)>>,
    timeline: LyricTimeline,
    samples: LyricSampleBuffer,
    clock: Option<LyricsClock>,
    offset_ms: f64,
    hover: Option<usize>,
    near: bool,
    /// The listener scrolled away from the sung line.
    browsing: bool,
}

impl Stage {
    fn measure(lyrics: &TrackLyrics, skin: Skin, key: StageKey) -> (Vec<LineLayout>, Vec<f32>, LyricTimeline) {
        // The paragraph keeps its full transform box. Only its content wraps inside
        // padding-inline-end: 6%, which is on the left for RTL paragraphs.
        let inset = if skin == Skin::NowPlaying { key.width * 0.06 + if key.arc > 0.0 { most_shift(key.width) } else { 0.0 } } else { 0.0 };
        let layouts: Vec<LineLayout> = lyrics
            .lines
            .iter()
            .map(|line| {
                let mut layout = LineLayout::new(line, key.width - inset, key.size);
                if key.centred {
                    layout.centre(key.width);
                } else if layout.rtl {
                    for row in &mut layout.rows {
                        row.x += inset;
                    }
                    for glyph in &mut layout.glyphs {
                        glyph.x += inset;
                    }
                }
                layout
            })
            .collect();
        let options = TimelineOptions {
            reduced_motion: key.reduced,
            edge_em: f64::from(EDGE_EM),
            bleed_em: f64::from(BLEED_EM),
            lyric_duration_ms: LINE_S * 1000.0,
            ..TimelineOptions::default()
        };
        let timeline =
            LyricTimeline::from_lines(&lyrics.lines, |line: usize, unit: usize, _: &_| layouts[line].measure(unit, key.size), options);
        let pad = skin.pad(key.size);
        let mut tops = Vec::with_capacity(layouts.len() + 1);
        let mut top = 0.0;
        for layout in &layouts {
            tops.push(top);
            top += layout.height + 2.0 * pad;
        }
        tops.push(top);
        (layouts, tops, timeline)
    }

    /// Wrapping changes the measured sweep but never the order of its targets.
    /// Keep the playhead, buffer hint, live bindings and in-flight transitions.
    pub fn reflow(&mut self, lyrics: &TrackLyrics, key: StageKey) {
        if self.key == key {
            return;
        }
        (self.layouts, self.tops, self.timeline) = Self::measure(lyrics, self.skin, key);
        let ratio = key.size / self.key.size;
        self.pad = self.skin.pad(key.size);
        for sung in &mut self.sung {
            let layout = &self.layouts[sung.line];
            for (glyph, live) in layout.glyphs.iter().zip(&mut sung.glyphs) {
                let em = style(key.size, layout.rows[glyph.row].backing).size;
                live.offset.snap(live.offset.get().map(|x| x * ratio));
                live.fill(glyph.w, em, layout.rtl, live.lit);
            }
        }
        self.key = key;
        for line in 0..self.lives.len() {
            let shift = self.shift_of(line);
            let live = &mut self.lives[line];
            live.tone.to.shift = shift;
            if !live.tone.moving {
                live.write(live.tone.to);
            }
        }
    }

    /// The sung line stands nearest, and the others further away the further they are above or
    /// below it. While the listener reads elsewhere the column is straight.
    fn shift_of(&self, line: usize) -> f32 {
        let radius = self.key.arc;
        if radius <= 0.0 || self.key.reduced || self.browsing || self.layouts[line].rtl {
            return 0.0;
        }
        let away = (self.centre_of(line).0 - self.centre_of(self.active.max(0) as usize).0).abs().min(radius * 0.7);
        (radius - (radius * radius - away * away).sqrt()).min(most_shift(self.key.width))
    }

    /// Lay out and time every line. Measures text, so only from a view.
    pub fn new(lyrics: &TrackLyrics, skin: Skin, key: StageKey) -> Self {
        let (layouts, tops, timeline) = Self::measure(lyrics, skin, key);
        let pad = skin.pad(key.size);
        let idle = skin.look(LineRelation::Next3OrMore, false, LineHover::Away, Color::WHITE);
        Self {
            key,
            skin,
            pad,
            tops,
            lives: layouts.iter().map(|_| LineLive::new(idle)).collect(),
            layouts,
            sung: Vec::new(),
            active: -2,
            words: lyrics
                .lines
                .iter()
                .map(|line| {
                    let mut spans = Vec::new();
                    let push_voice = |spans: &mut Vec<(f64, f64)>, voice: &[Word]| {
                        let base = spans.len();
                        spans.extend(voice.iter().map(|w| (w.start, w.end)));
                        // Joined syllables of one word (`Cheer` + `lea` + `der`) keep sharing
                        // vocal-energy lift through the word's final syllable end so earlier
                        // syllables don't drop down while the final syllable is still held.
                        for group in sung_groups(voice) {
                            if group.len() < 2 || group.iter().any(|u| u.wrap) {
                                continue;
                            }
                            let abutting = group.windows(2).all(|pair| {
                                let a = &voice[pair[0].index];
                                let b = &voice[pair[1].index];
                                pair[0].space.is_empty() && (b.start - a.end).abs() <= 45.0
                            });
                            if abutting {
                                let group_end = group.iter().map(|u| voice[u.index].end).fold(f64::NEG_INFINITY, f64::max);
                                for u in &group {
                                    spans[base + u.index].1 = group_end;
                                }
                            }
                        }
                    };
                    if let Some(words) = &line.words {
                        push_voice(&mut spans, words);
                    }
                    if let Some(bg) = &line.bg {
                        push_voice(&mut spans, bg);
                    }
                    spans
                })
                .collect(),
            samples: LyricSampleBuffer::new(&timeline),
            timeline,
            clock: None,
            offset_ms: 0.0,
            hover: None,
            near: false,
            browsing: false,
        }
    }

    /// Start over, as when the view opens again: the next frame finds the line and jumps to it.
    pub fn restart(&mut self) {
        self.active = -2;
        self.samples.reset_line_state();
        self.clock = None;
        self.sung.clear();
        self.hover = None;
        self.near = false;
        self.browsing = false;
    }

    /// The lyric playhead (song ms, after the user's offset), for the parity harness.
    pub fn position(&self) -> Option<f64> {
        self.clock.map(|clock| clock.position - self.offset_ms)
    }

    pub fn seek_revision(&self) -> u64 {
        self.clock.map_or(0, |clock| clock.revision as u64)
    }

    pub fn line_count(&self) -> usize {
        self.layouts.len()
    }

    /// Middle of a line, below the first line's top, and its height.
    pub fn centre_of(&self, line: usize) -> (f32, f32) {
        let (top, end) = (self.tops[line], self.tops[line + 1]);
        ((top + end) / 2.0, end - top)
    }

    /// The line to keep in view: the sung one, or the first before it starts.
    pub fn reading_line(&self) -> Option<usize> {
        (self.active >= -1 && !self.layouts.is_empty()).then(|| self.active.max(0) as usize)
    }

    pub fn sung_line(&self, line: usize) -> Option<&Sung> {
        self.sung.iter().find(|sung| sung.line == line)
    }

    /// Sung already, and drawn as plain rows again with their letters where they floated to.
    pub fn rests_lifted(&self, line: usize) -> bool {
        (line as isize) < self.active && !self.key.reduced && !self.layouts[line].glyphs.is_empty()
    }

    fn relation(&self, line: usize) -> LineRelation {
        match line as isize - self.active.max(-1) {
            0 => LineRelation::Active,
            -1 => LineRelation::Previous1,
            1 => LineRelation::Next1,
            2 => LineRelation::Next2,
            d if d < 0 => LineRelation::Past,
            _ => LineRelation::Next3OrMore,
        }
    }

    fn look_of(&self, line: usize, accent: Color) -> Look {
        let hover = match (self.hover == Some(line), self.near) {
            (true, _) => LineHover::Here,
            (false, true) => LineHover::Near,
            (false, false) => LineHover::Away,
        };
        let mut look = self.skin.look(self.relation(line), !self.layouts[line].glyphs.is_empty(), hover, accent);
        let sung = (line as isize) < self.active;
        if self.key.centred && sung && hover == LineHover::Away && !self.browsing {
            look.shown = 0.0;
        }
        if self.key.lead {
            let relation = self.relation(line);
            if relation == LineRelation::Active {
                look.scale = LEAD_SCALE;
            } else if relation != LineRelation::Next1 && hover != LineHover::Here {
                look.ink = look.ink.alpha(look.ink.a * LEAD_REST);
                look.backing *= LEAD_REST;
            }
        }
        look.shift = self.shift_of(line);
        if self.key.reduced { Look { blur: 0.0, scale: 1.0, drop: 0.0, ..look } } else { look }
    }

    fn retone(&mut self, now: f64, accent: Color, instant: bool) {
        for line in 0..self.lives.len() {
            // A line still ringing keeps its unsung words bright until it is released.
            if self.sung.iter().any(|s| s.line == line && s.line as isize != self.active && s.release.is_none()) {
                continue;
            }
            let look = self.look_of(line, accent);
            self.lives[line].turn(look, now, instant);
        }
    }

    /// The pointer moved onto a line, or off the lyrics altogether.
    pub fn point_at(&mut self, line: Option<usize>, near: bool, now: f64, accent: Color) {
        if (self.hover, self.near) != (line, near) {
            (self.hover, self.near) = (line, near);
            self.retone(now, accent, false);
        }
    }

    /// Row exits may arrive after the region exit or the next row entry.
    pub fn hover_row(&mut self, line: usize, over: bool, now: f64, accent: Color) {
        if over {
            self.point_at(Some(line), true, now, accent);
        } else if self.hover == Some(line) {
            self.point_at(None, self.near, now, accent);
        }
    }

    /// The pointer entered the lyrics area, between lines or not: every line comes into focus.
    pub fn set_near(&mut self, near: bool, now: f64, accent: Color) {
        if self.near != near {
            self.near = near;
            self.retone(now, accent, false);
        }
    }

    /// The listener scrolled away from the sung line, or it is followed again.
    pub fn set_browsing(&mut self, browsing: bool, now: f64, accent: Color) {
        if std::mem::replace(&mut self.browsing, browsing) != browsing && (self.key.centred || self.key.arc > 0.0) {
            self.retone(now, accent, false);
        }
    }

    fn glyph_lives(&self, line: usize) -> Vec<GlyphLive> {
        let layout = &self.layouts[line];
        layout
            .glyphs
            .iter()
            .map(|glyph| GlyphLive {
                offset: Live::new([0.0, 0.0]),
                scale: Live::new(1.0),
                lit: 0.0,
                mask_offset: Live::new([0.0; 2]),
                ink_offset: Live::new([0.0; 2]),
                lit_opacity: Live::new(1.0),
                glow: Live::new(0.0),
                light: false,
                energy: 0.0,
                glow_from: 0.0,
                glow_at: 0.0,
                glow_energy: 0.0,
                shadow: [Live::new(0.70), Live::new(0.36), Live::new(0.14)],
                accents: glyph.split && !self.key.reduced,
                accent: 0.0,
                accent_from: 0.0,
                accent_to: 0.0,
                accent_at: 0.0,
                accent_moving: false,
            })
            .collect()
    }

    /// Move everything to window time `now` seconds. `wall_ms` is the same moment on the clock the
    /// player samples carry; `energy` is how loud the voice is, 0 to 1.
    pub fn advance(&mut self, now: f64, wall_ms: f64, playback: &Clock, offset_ms: f64, energy: f64, accent: Color) -> Step {
        let nudged = self.clock.is_some() && self.offset_ms != offset_ms;
        self.offset_ms = offset_ms;
        let sample = PlaybackClock {
            playing: playback.playing,
            position_ms: playback.position_ms,
            at_ms: playback.at_ms,
            duration_ms: playback.duration_ms,
            seek_revision: playback.seek_revision as i64,
        };
        let explicit_seek = self.clock.is_some_and(|prev| prev.revision != sample.seek_revision);
        let clock = advance_lyrics_clock(self.clock, sample, now * 1000.0, wall_ms);
        self.clock = Some(clock);
        // Window seconds can land a fraction of a nanosecond before an exact
        // millisecond cue (e.g. 499.9999999999991). Compare at nanosecond precision.
        let position = ((clock.position - offset_ms) * 1_000_000.0).round() / 1_000_000.0;

        let mut step = Step::default();
        let previous = self.active;
        let active = self.timeline.step(position, clock.playing, clock.jumped || nudged, &mut self.samples);
        step.seeked = clock.jumped || (nudged && active != previous);
        if active != previous {
            self.active = active;
            let first = previous == -2;
            // A seek or a skip cuts lines still finishing; only playing through lets them ring.
            let cut = first || clock.jumped || nudged || active != previous + 1;
            if cut {
                self.sung.clear();
            }
            if let Ok(line) = usize::try_from(active)
                && !self.layouts[line].glyphs.is_empty()
            {
                self.sung.retain(|s| s.line != line);
                self.sung.push(Sung {
                    line,
                    glyphs: self.glyph_lives(line),
                    release: None,
                    row_ink: std::array::from_fn(|_| Live::new(Color::TRANSPARENT)),
                    letter_ink: std::array::from_fn(|_| Live::new(Color::TRANSPARENT)),
                });
            }
            self.retone(now, accent, first);
            step.redraw = true;
            step.scroll = Some(if cut || self.key.reduced { Scroll::Jump } else { Scroll::Glide });
        } else if explicit_seek && self.sung.len() > 1 {
            self.sung.retain(|s| s.line as isize == active);
            self.retone(now, accent, false);
            step.redraw = true;
        }

        step.redraw |= self.release(now, position, accent);
        let mut easing = self.sung.iter().any(|s| s.release.is_some());
        for line in &mut self.lives {
            if !line.tone.moving {
                continue;
            }
            let casting = line.shadow.get().a > 0.0;
            easing |= line.run(now);
            // A seek can discard the sung glyphs before the shadow has
            // faded. Rejoin the resting row's single-pass halo once.
            step.redraw |= casting && line.shadow.get().a == 0.0;
        }
        step.relight = self.sing(position, energy, now);
        let accent_moving = self.sung.iter().any(|sung| sung.glyphs.iter().any(|g| g.accent_moving || g.glow_energy != g.energy));
        step.wake = if easing || accent_moving {
            Some(0.0)
        } else if !clock.playing {
            None
        } else if energy > 0.0 && !self.sung.is_empty() {
            Some(0.0)
        } else {
            self.timeline.next_change_after(position).map(|next| ((next - position) / 1000.0).clamp(0.0, NAP_S))
        };
        step
    }

    /// Let go of lines whose words have ended. Returns whether one is drawn as plain rows again.
    fn release(&mut self, now: f64, position: f64, accent: Color) -> bool {
        let before = self.sung.len();
        self.sung.retain(|s| s.release.as_ref().is_none_or(|r| now - r.at < r.duration));
        for i in 0..self.sung.len() {
            let sung = &self.sung[i];
            let line = sung.line;
            if line as isize == self.active || sung.release.is_some() {
                continue;
            }
            if let Some((cue_ms, end_ms)) = self.timeline.release_of(line)
                && position >= cue_ms
            {
                let to = self.look_of(line, accent);
                let from = self.lives[line].at(now);
                self.sung[i].release = Some(Release {
                    at: now,
                    cue_ms,
                    duration: (end_ms - cue_ms) / 1000.0,
                    missing: [1.0 - from.ink.a, 1.0 - from.backing],
                });
                self.lives[line].turn(to, now, false);
            }
        }
        self.sung.len() != before
    }

    /// Place the light, lift and glow of every letter in the lines being sung. Returns whether one
    /// glows that is drawn without its light.
    fn sing(&mut self, position: f64, energy: f64, now: f64) -> bool {
        let mut relight = false;
        // `--lyric-energy` is written in 1/32 steps by `light()` in Lyrics.tsx.
        let energy = if energy > 0.0 { (energy.min(1.0) * 32.0).round() / 32.0 } else { 0.0 };
        for sung in &mut self.sung {
            let time = sung.release.as_ref().map_or(position, |r| r.cue_ms + (now - r.at) * 1000.0);
            self.timeline.sample_range(time, sung.line, 1, &mut self.samples);
            let targets = self.samples.targets();
            let layout = &self.layouts[sung.line];
            let words = &self.words[sung.line];
            let visible = targets.first().map_or(1.0, |t| t.visual.fill_visibility as f32);
            let opacity = sung.release.as_ref().map_or([visible; 2], |r| r.opacity(visible, &self.lives[sung.line]));
            // Live scale uses a different raster phase from a settled row.
            // Once every lift has finished, transfer ink to the existing halo
            // row over the last part of the spring, preserving source-over.
            let line = &self.lives[sung.line];
            let mix = sung.release.as_ref().filter(|_| self.skin == Skin::NowPlaying).map_or(0.0, |r| {
                let lift_end = self.timeline.release_motion_ms() / 1000.0;
                let remaining = r.duration - lift_end;
                if remaining > 0.0 { spring((now - r.at - lift_end) / remaining) as f32 } else { 0.0 }
            });
            for (i, ink) in [line.ink.get(), line.backing.get()].into_iter().enumerate() {
                let row = ink.a * mix;
                sung.row_ink[i].snap(ink.alpha(row));
                let alpha = row * line.halo.get();
                sung.letter_ink[i].snap(ink.alpha((ink.a - alpha).max(0.0) / (1.0 - alpha).max(f32::EPSILON)));
            }
            // Lead and backing cues can overlap, even within one voice.
            let active = energy > 0.0 && sung.line as isize == self.active;
            for ((glyph, live), target) in layout.glyphs.iter().zip(&mut sung.glyphs).zip(targets) {
                let em = style(self.key.size, layout.rows[glyph.row].backing).size;
                let voiced = active && words.get(target.word_index).is_some_and(|&(start, end)| start <= position && position < end);
                let word_energy = if voiced { energy } else { 0.0 };
                live.lit_opacity.snap(opacity[usize::from(layout.rows[glyph.row].backing)]);
                live.write(target, em, word_energy, now);
                live.fill(glyph.w, em, glyph.rtl, target.visual.fill_progress as f32);
            }
            if sung.glyphs.iter().any(|glyph| glyph.glows() && !glyph.light) {
                relight = true;
                // By the word, as its letters light up one after the other.
                let mut glyphs = sung.glyphs.iter_mut();
                for word in targets.chunk_by(|a, b| a.word_index == b.word_index) {
                    let letters: Vec<_> = glyphs.by_ref().take(word.len()).collect();
                    let light = letters.iter().any(|glyph| glyph.glows());
                    letters.into_iter().for_each(|glyph| glyph.light = light);
                }
            }
        }
        relight
    }
}

impl GlyphLive {
    fn glows(&self) -> bool {
        self.glow.get() > 0.0
    }

    pub fn fill(&mut self, w: f32, em: f32, rtl: bool, lit: f32) {
        self.lit = lit;
        let width = w + (2.0 * BLEED_EM + EDGE_EM) * em;
        let dx = (1.0 - lit) * if rtl { width } else { -width };
        self.mask_offset.snap([dx, 0.0]);
        self.ink_offset.snap([-dx * MASK_UNITS, 0.0]);
    }

    fn write(&mut self, target: &LyricTargetSample, em: f32, energy: f64, now: f64) {
        let v = &target.visual;
        let target_accent = if self.accents { (ACCENT_EM * energy) as f32 } else { 0.0 };
        // Sample the old ramp before retargeting. A spectrum changing every frame
        // would otherwise keep resetting the spring at progress zero.
        if self.accent_moving {
            let progress = (now - self.accent_at) / 0.4;
            if progress >= 1.0 {
                self.accent = self.accent_to;
                self.accent_moving = false;
            } else {
                let eased = spring(progress.clamp(0.0, 1.0)) as f32;
                self.accent = self.accent_from + (self.accent_to - self.accent_from) * eased;
            }
        }
        if self.accent_to != target_accent {
            self.accent_from = self.accent;
            self.accent_to = target_accent;
            self.accent_at = now;
            self.accent_moving = true;
        }
        self.offset.snap([v.translate_x_em as f32 * em, v.translate_y_em as f32 * em + self.accent * em]);
        self.scale.snap(v.scale as f32);
        self.glow.snap(v.glow as f32);
        // Start each change from the brightness actually reached. The voice
        // strikes quickly, but continues to light the word through its afterglow.
        if self.glow_energy != self.energy {
            let duration = if self.energy > self.glow_from { 0.075 } else { 0.27 };
            let progress = (now - self.glow_at) / duration;
            let e = if progress >= 1.0 { self.energy } else { self.glow_from + (self.energy - self.glow_from) * spring(progress) as f32 };
            self.glow_energy = e;
            self.shadow[0].snap(0.70 + 0.28 * e);
            self.shadow[1].snap(0.36 + 0.34 * e);
            self.shadow[2].snap(0.14 + 0.20 * e);
        }
        if self.energy != energy as f32 {
            self.glow_from = self.glow_energy;
            self.glow_at = now;
            self.energy = energy as f32;
        }
    }
}
