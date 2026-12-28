//! Word-by-word lyric motion math: script-aware splitting, fill sweeps, spring and swell curves.
//! Everything here is pure; positions are milliseconds and glyph geometry is caller-supplied in
//! pixels.

use super::lines::Word;
use regex::Regex;
use std::cmp::Ordering;
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

/// A critically damped spring (no bounce), sampled from the Electron app's CSS `linear()` curve.
/// Input and output are both progress in `0..=1`.
pub fn spring(progress: f64) -> f64 {
    const VALUES: [f64; 33] = [
        0.0, 0.03, 0.1, 0.19, 0.287, 0.383, 0.473, 0.555, 0.627, 0.69, 0.743, 0.789, 0.827, 0.859, 0.886, 0.907, 0.925, 0.94, 0.952, 0.961,
        0.969, 0.975, 0.98, 0.984, 0.987, 0.99, 0.992, 0.994, 0.995, 0.996, 0.997, 0.998, 1.0,
    ];
    if progress.partial_cmp(&0.0).is_none_or(|order| order != Ordering::Greater) {
        return 0.0;
    }
    if progress >= 1.0 {
        return 1.0;
    }
    let at = progress * (VALUES.len() - 1) as f64;
    let index = at.floor() as usize;
    let part = at - index as f64;
    VALUES[index] + (VALUES[index + 1] - VALUES[index]) * part
}

fn cubic_bezier(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let curve = |t: f64, a: f64, b: f64| {
        let inv = 1.0 - t;
        3.0 * inv * inv * t * a + 3.0 * inv * t * t * b + t * t * t
    };
    let derivative = |t: f64, a: f64, b: f64| {
        let inv = 1.0 - t;
        3.0 * inv * inv * a + 6.0 * inv * t * (b - a) + 3.0 * t * t * (1.0 - b)
    };
    let mut t = x;
    for _ in 0..8 {
        let error = curve(t, x1, x2) - x;
        if error.abs() < 1e-7 {
            return curve(t, y1, y2);
        }
        let slope = derivative(t, x1, x2);
        if slope.abs() < 1e-7 {
            break;
        }
        t = (t - error / slope).clamp(0.0, 1.0);
    }
    let mut lo = 0.0;
    let mut hi = 1.0;
    for _ in 0..40 {
        t = (lo + hi) / 2.0;
        if curve(t, x1, x2) < x { lo = t } else { hi = t }
    }
    curve(t, y1, y2)
}

/// The light coming up, and the swell breathing between its peak and its hold: a gentle sine-like
/// `cubic-bezier(0.37, 0, 0.63, 1)`.
pub fn sway(progress: f64) -> f64 {
    cubic_bezier(0.37, 0.0, 0.63, 1.0, progress)
}

/// The easing a keyframe segment uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Easing {
    Linear,
    Spring,
    Sway,
    StepsOneJumpStart,
}

impl Easing {
    pub fn apply(self, progress: f64) -> f64 {
        match self {
            Self::Linear => progress,
            Self::Spring => spring(progress),
            Self::Sway => sway(progress),
            // jump-start completes the one step as the interval begins.
            Self::StepsOneJumpStart => {
                if progress <= 0.0 {
                    0.0
                } else {
                    1.0
                }
            }
        }
    }
}

fn graphemes(text: &str) -> Vec<String> {
    UnicodeSegmentation::graphemes(text, true).map(str::to_string).collect()
}

/// One sung word as rendered: its text, the space after it, and its letters when they can move one
/// by one.
#[derive(Clone, Debug, PartialEq)]
pub struct SungUnit {
    /// Index into the line's words, in render order.
    pub index: usize,
    pub body: String,
    pub space: String,
    pub letters: Option<Vec<String>>,
    /// An entire unspaced phrase may share one timestamp.
    pub wrap: bool,
    /// A right-to-left word (never split): its fill sweeps from the right.
    pub rtl: bool,
    /// A word of several letters in a script that can't split: it rises once it has all been sung.
    pub joined: bool,
}

fn unspaced_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}]").expect("static unspaced-script regex is valid"))
}

fn separable_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^[\p{Script=Latin}\p{Script=Greek}\p{Script=Cyrillic}\p{Script=Armenian}\p{Script=Georgian}\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}\p{Script=Common}\p{Script=Inherited}]+$")
            .expect("static separable-script regex is valid")
    })
}

fn rtl_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"[\p{Script=Arabic}\p{Script=Hebrew}\p{Script=Syriac}\p{Script=Thaana}\p{Script=Nko}]")
            .expect("static RTL-script regex is valid")
    })
}

/// A line's words, grouped so syllables of one word stay on one visual line: each group runs up to
/// a word that ends in a space, or to a boundary next to Chinese or Japanese text, which has no
/// spaces. Words are split into letters wherever their script allows.
pub fn sung_groups(words: &[Word]) -> Vec<Vec<SungUnit>> {
    let mut groups = Vec::new();
    let mut group: Vec<SungUnit> = Vec::new();
    for (index, w) in words.iter().enumerate() {
        let trimmed_start = w.text.trim_start();
        let had_leading_space = trimmed_start.len() < w.text.len();
        if had_leading_space {
            if let Some(prev) = group.last_mut() {
                if prev.space.is_empty() {
                    prev.space = " ".to_string();
                }
                groups.push(std::mem::take(&mut group));
            } else if let Some(prev_group) = groups.last_mut()
                && let Some(prev) = prev_group.last_mut()
                && prev.space.is_empty()
            {
                prev.space = " ".to_string();
            }
        }
        let body = trimmed_start.trim_end().to_string();
        let space = trimmed_start[body.len()..].to_string();
        if body.is_empty() {
            if !space.is_empty() {
                if let Some(prev) = group.last_mut() {
                    if prev.space.is_empty() {
                        prev.space = space;
                    }
                    groups.push(std::mem::take(&mut group));
                } else if let Some(prev_group) = groups.last_mut()
                    && let Some(prev) = prev_group.last_mut()
                    && prev.space.is_empty()
                {
                    prev.space = space;
                }
            }
            continue;
        }
        let letters_vec = graphemes(&body);
        let letters = letters_vec.len() > 1 && separable_regex().is_match(&body);
        let wrap = letters_vec.len() > 1 && unspaced_regex().is_match(&body);
        let rtl = is_rtl(&body);
        let joined = letters_vec.len() > 1 && !separable_regex().is_match(&body);
        group.push(SungUnit {
            index,
            body: body.clone(),
            space: space.clone(),
            letters: letters.then_some(letters_vec),
            wrap,
            rtl,
            joined,
        });
        let next = words.get(index + 1).map_or("", |w| w.text.as_str());
        let body_last = body.chars().last().unwrap_or('\0').to_string();
        let next_first = next.trim_start().chars().next().unwrap_or('\0').to_string();
        if !space.is_empty() || unspaced_regex().is_match(&body_last) || unspaced_regex().is_match(&next_first) {
            groups.push(std::mem::take(&mut group));
        }
    }
    if !group.is_empty() {
        groups.push(group);
    }
    groups
}

/// Right-to-left scripts: their words fill from the right.
pub fn is_rtl(text: &str) -> bool {
    rtl_regex().is_match(text)
}

/// Sung consonants are quick and vowels carry the note.
pub const CONSONANT_MS: f64 = 70.0;
/// In a held word, each run of vowels before the held one is passed in at most this long.
const HELD_LEAD_VOWEL_MS: f64 = 160.0;
/// A word is treated as held on its last vowel gradually, from this long to this long.
const HOLD_FROM_MS: f64 = 700.0;
const HOLD_TO_MS: f64 = 1300.0;
/// How held a word of this length is, 0 to 1: its pacing and its swell grow with it, never
/// switching on at once.
pub fn hold_weight(duration: f64) -> f64 {
    ((duration - HOLD_FROM_MS) / (HOLD_TO_MS - HOLD_FROM_MS)).clamp(0.0, 1.0)
}
/// A mark inside a word ("don't", "co-op") is crossed in this long.
const MARK_MS: f64 = 30.0;

/// Whether a letter is sung as a vowel (or a voiced CJK/Korean syllable block). A leading "y" is a consonant.
pub fn is_vowel(letter: &str, first: bool) -> bool {
    let nfc = letter.nfc().collect::<String>();
    if nfc.starts_with('й') || nfc.starts_with('Й') {
        return false;
    }
    if let Some(ch) = nfc.chars().next() {
        if matches!(ch, 'っ' | 'ッ') {
            return false;
        }
        if matches!(
            ch,
            '\u{AC00}'..='\u{D7A3}'
                | '\u{3040}'..='\u{30FF}'
                | '\u{3400}'..='\u{4DBF}'
                | '\u{4E00}'..='\u{9FFF}'
                | '\u{F900}'..='\u{FAFF}'
                | '\u{20000}'..='\u{3FFFF}'
        ) {
            return true;
        }
    }
    let base = letter.nfd().next().map(|c| c.to_ascii_lowercase());
    let Some(base) = base else { return false };
    let vowel = matches!(
        base,
        'a' | 'e'
            | 'i'
            | 'o'
            | 'u'
            | 'y'
            | 'æ'
            | 'ø'
            | 'œ'
            | 'α'
            | 'ε'
            | 'η'
            | 'ι'
            | 'ο'
            | 'υ'
            | 'ω'
            | 'а'
            | 'е'
            | 'ё'
            | 'и'
            | 'о'
            | 'у'
            | 'ы'
            | 'э'
            | 'ю'
            | 'я'
            | 'і'
            | 'ї'
            | 'є'
    );
    vowel && !(first && base == 'y')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Vowel,
    Consonant,
    Silent,
}

fn mark_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[\p{P}\p{S}]+$").expect("static punctuation regex is valid"))
}

/// How a letter is sung: punctuation, symbols, and whitespace aren't, so they take none of the word's time.
pub fn sound_of(letter: &str, first: bool) -> Sound {
    if letter.trim().is_empty() || mark_regex().is_match(letter) {
        Sound::Silent
    } else if is_vowel(letter, first) {
        Sound::Vowel
    } else {
        Sound::Consonant
    }
}

/// A shared accent, timed independently of the fill's last few letters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sustain {
    pub start: f64,
    pub end: f64,
    pub amount: f64,
}

/// One keyframe of the fill mask. `mask_position` is the x percentage written to CSS
/// `mask-position` (100 is dark at the start, 0 fully lit for a left-to-right fill; reversed for
/// RTL). `offset` is the WAAPI keyframe offset in `0..=1`; `None` means evenly distributed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaskKeyframe {
    pub offset: Option<f64>,
    pub mask_position: f64,
}

/// One letter's part of the fill. Times are milliseconds on the song timeline. The mask runs from
/// `from` (the edge's leading side meets the letter's lit copy) to `to` (its trailing side has
/// left). The middle of the edge crosses its ink from `reach` to `done`. `own` includes time
/// sustained after the sweep.
#[derive(Clone, Debug, PartialEq)]
pub struct LetterSweep {
    pub from: f64,
    pub to: f64,
    pub reach: f64,
    pub done: f64,
    pub own: f64,
    pub frames: Vec<MaskKeyframe>,
    pub sound: Sound,
    pub sustain: Option<Sustain>,
}

/// Offsets as WAAPI requires them: within `0..=1` and never going back, whatever floating point did
/// to them.
pub fn ordered(frames: &mut [MaskKeyframe]) {
    let mut floor = 0.0;
    for keyframe in frames {
        if let Some(offset) = keyframe.offset {
            let clamped = offset.max(floor).min(1.0);
            keyframe.offset = Some(clamped);
            floor = clamped;
        }
    }
}

fn sweep_frames() -> Vec<MaskKeyframe> {
    vec![MaskKeyframe { offset: None, mask_position: 100.0 }, MaskKeyframe { offset: None, mask_position: 0.0 }]
}

fn sweep_rtl_frames() -> Vec<MaskKeyframe> {
    vec![MaskKeyframe { offset: None, mask_position: 0.0 }, MaskKeyframe { offset: None, mask_position: 100.0 }]
}

/// The soft edge's way in before the voice, and out after it, at the pace of the letter beside it,
/// but no longer than this.
const APPROACH_MS: f64 = 80.0;
/// How long before the voice reaches a letter, or after it leaves, its soft edge may show.
const FEATHER_MS: f64 = 90.0;
/// Softer feather across internal syllable boundaries (`beau` + `ti` + `ful`) so adjacent
/// syllables flow as one soft wave without a harsh cut or wide double-edge collision.
const JOINED_SEAM_MS: f64 = 40.0;

/// A glyph or whole-word target box in pixels. `x` only needs to be consistent within one word;
/// sweeps subtract the first box's x. `sound`, `silent_e` and `y` are the metadata the DOM port
/// reads from split letters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LetterBox {
    pub x: f64,
    /// Neighbouring word gaps on this row, in reading order. None at an
    /// open edge or when the renderer only supplies word-local geometry.
    pub gaps: [Option<f64>; 2],
    pub width: f64,
    pub sound: Option<Sound>,
    pub silent_e: bool,
    pub y: bool,
}

impl LetterBox {
    pub fn new(x: f64, width: f64) -> Self {
        Self { x, width, gaps: [None; 2], sound: None, silent_e: false, y: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SweepOptions {
    pub rtl: bool,
    pub bleed: f64,
    pub english: bool,
    pub word: &'static str,
}

impl Default for SweepOptions {
    fn default() -> Self {
        Self { rtl: false, bleed: 0.0, english: true, word: "" }
    }
}

/// Options for [`letter_sweeps`] without a lifetime in `word`.
#[derive(Clone, Debug, PartialEq)]
pub struct SweepInput {
    pub rtl: bool,
    pub bleed: f64,
    pub english: bool,
    pub word: String,
    /// Optional grapheme sequence matching `boxes`, enabling phonetic syllable, digraph, and
    /// silent-letter pacing. When empty, falls back to `word` / `LetterBox` sound flags.
    pub letters: Vec<String>,
    /// True when this unit is a continuation syllable of the previous unit (abutting timestamps).
    pub joined_left: bool,
    /// True when the next unit continues this word as another syllable (abutting timestamps).
    pub joined_right: bool,
}

impl Default for SweepInput {
    fn default() -> Self {
        Self { rtl: false, bleed: 0.0, english: true, word: String::new(), letters: Vec::new(), joined_left: false, joined_right: false }
    }
}

fn sung_e_words() -> &'static [&'static str] {
    &[
        "karaoke",
        "recipe",
        "cafe",
        "coyote",
        "finale",
        "sesame",
        "apostrophe",
        "catastrophe",
        "epitome",
        "anemone",
        "ukulele",
        "guacamole",
        "tamale",
        "hyperbole",
        "macrame",
        "kamikaze",
        "karate",
    ]
}

/// The fill is one soft edge, `edge` pixels wide, crossing the whole word. See the TypeScript
/// implementation for the visual model; this is a direct numerical port.
pub fn letter_sweeps(start: f64, end: f64, boxes: &[LetterBox], edge: f64, options: &SweepInput) -> Vec<LetterSweep> {
    let n = boxes.len();
    let x0 = boxes.first().map_or(0.0, |b| b.x);
    // The furthest any box reaches: tight kerning can pull a last narrow glyph in under its neighbour.
    let span = boxes.iter().map(|b| b.x + b.width).fold(0.0_f64, f64::max) - x0;
    let duration = end - start;
    if span.partial_cmp(&0.0).is_none_or(|order| order != Ordering::Greater) || options.rtl {
        // Not laid out, or a right-to-left word (never split): even slices.
        let step = duration / n.max(1) as f64;
        return boxes
            .iter()
            .enumerate()
            .map(|(i, b)| LetterSweep {
                from: start + step * i as f64,
                to: start + step * (i + 1) as f64,
                reach: start + step * i as f64,
                done: start + step * (i + 1) as f64,
                own: step,
                frames: if options.rtl { sweep_rtl_frames() } else { sweep_frames() },
                sound: b.sound.unwrap_or(Sound::Consonant),
                sustain: None,
            })
            .collect();
    }
    let pad = edge / 2.0 + options.bleed;
    let mut edge_at: f64 = 0.0;
    let mut cuts: Vec<f64> = boxes
        .iter()
        .enumerate()
        .map(|(i, b)| {
            if i == 0 {
                0.0
            } else {
                edge_at = edge_at.max(b.x - x0);
                edge_at
            }
        })
        .collect();
    cuts.push(span);
    let lengths: Vec<f64> = (0..n).map(|i| (cuts[i + 1] - cuts[i]).max(0.0)).collect();
    let length: f64 = lengths.iter().sum();

    // Resolve letter strings if available (explicitly passed or reconstructed from `options.word`).
    let reconstructed: Vec<String> = if options.letters.len() == n {
        options.letters.clone()
    } else if !options.word.is_empty() {
        let word_g = graphemes(&options.word);
        if word_g.len() == n { word_g } else { Vec::new() }
    } else {
        Vec::new()
    };

    let holding = hold_weight(duration);
    let mut sound: Vec<Sound> = boxes.iter().map(|b| b.sound.unwrap_or(Sound::Consonant)).collect();
    let mut own: Vec<f64>;
    let mut travel: Vec<f64>;
    let mut sustain: Option<Sustain> = None;
    let mut sustain_range: Option<(usize, usize)> = None;

    if reconstructed.len() == n && n > 1 {
        let letter_refs: Vec<&str> = reconstructed.iter().map(String::as_str).collect();
        let word_lower = if options.word.is_empty() {
            reconstructed.iter().flat_map(|g| g.chars()).filter(|c| c.is_alphabetic()).flat_map(char::to_lowercase).collect::<String>()
        } else {
            options.word.clone()
        };
        let phon = super::phonetics::analyze_word(&letter_refs, &word_lower, options.english);
        for (i, plan) in phon.letters.iter().enumerate() {
            sound[i] = plan.sound;
        }
        let voiced = phon.syllable_count > 0;
        if voiced {
            // Allocate non-vowel phonetic durations (consonants with digraph/cluster compression,
            // silent orthographic letters as crisp ~15ms glides, inner marks as ~22ms glides).
            // Cap total non-vowel share at 45% of word duration so rapid words keep vowels dominant.
            let raw_non_vowel: f64 = phon.letters.iter().filter(|p| p.syllable.is_none()).map(|p| p.base_ms).sum();
            let non_vowel_scale =
                if raw_non_vowel > duration * 0.45 && raw_non_vowel > 0.0 { (duration * 0.45) / raw_non_vowel } else { 1.0 };
            own = vec![0.0; n];
            let mut non_vowel_used = 0.0;
            for (i, plan) in phon.letters.iter().enumerate() {
                if plan.syllable.is_none() {
                    let ms = plan.base_ms * non_vowel_scale;
                    own[i] = ms;
                    non_vowel_used += ms;
                }
            }
            let vowel_budget = (duration - non_vowel_used).max(0.0);
            let speech_sum: f64 = phon.speech_weights.iter().sum::<f64>().max(1e-9);
            let hold_sum: f64 = phon.hold_weights.iter().sum::<f64>().max(1e-9);
            let mut syl_ms = vec![0.0; phon.syllable_count];
            for s in 0..phon.syllable_count {
                let speech_share = phon.speech_weights[s] / speech_sum;
                let hold_share = phon.hold_weights[s] / hold_sum;
                let blended = speech_share + (hold_share - speech_share) * holding;
                syl_ms[s] = vowel_budget * blended;
            }
            // Distribute each syllable's vowel time across its letters by phonetic vowel weight
            // (with a tiny 15% visual-width blend so adjacent digraph vowels feel smooth).
            for (s, &syl_budget) in syl_ms.iter().enumerate() {
                let idxs: Vec<usize> = phon.letters.iter().enumerate().filter(|(_, p)| p.syllable == Some(s)).map(|(i, _)| i).collect();
                let vw_sum: f64 = idxs.iter().map(|&i| phon.letters[i].vowel_weight).sum::<f64>().max(1e-9);
                let px_sum: f64 = idxs.iter().map(|&i| lengths[i]).sum::<f64>().max(1e-9);
                for &i in &idxs {
                    let w_share = phon.letters[i].vowel_weight / vw_sum;
                    let p_share = lengths[i] / px_sum;
                    own[i] = syl_budget * (0.85 * w_share + 0.15 * p_share);
                }
            }

            // Gather genuinely held words into a calm, unhurried sweep (`reveal`) and bound the
            // visual sweep velocity (`ms/px`) across sounded letters so the light glides smoothly
            // like liquid instead of stalling dead on one narrow letter then snapping across the
            // rest. Unheld words keep their exact full duration.
            travel = own.clone();
            let first_sound_u = phon.letters.iter().position(|p| p.sound != Sound::Silent).unwrap_or(0);
            let last_sound_u = phon.letters.iter().rposition(|p| p.sound != Sound::Silent).unwrap_or(n - 1);
            let smooth_span = |travel: &mut [f64], lo: usize, hi: usize, target_total: f64, extra_mix: f64| {
                let width = cuts[hi + 1] - cuts[lo];
                if target_total <= 0.0 || width <= 0.0 {
                    return;
                }
                let span_own: f64 = own[lo..=hi].iter().sum();
                if span_own <= 0.0 {
                    return;
                }
                let pace: Vec<f64> = (lo..=hi)
                    .filter_map(|i| {
                        let w = lengths[i];
                        (w > 0.0 && own[i] > 0.0).then_some(own[i] / w)
                    })
                    .collect();
                let excess = if pace.is_empty() {
                    0.0
                } else {
                    0.0_f64.max(
                        pace.iter().copied().fold(f64::NEG_INFINITY, f64::max) - 2.0 * pace.iter().copied().fold(f64::INFINITY, f64::min),
                    )
                };
                let mix = extra_mix.max(excess / (excess + span_own / width));
                for j in lo..=hi {
                    let share = lengths[j] / width;
                    travel[j] = target_total * ((1.0 - mix) * own[j] / span_own + mix * share);
                }
            };

            if let Some((span_start, span_end)) = phon.sustain_span {
                // Keep unstressed syllables before a held stem flowing smoothly without stalling or
                // rushing into the stressed stem.
                if span_start > first_sound_u {
                    let prefix_raw: f64 = own[first_sound_u..span_start].iter().sum();
                    let prefix_cap = (span_start - first_sound_u) as f64 * 130.0;
                    let prefix_ms = prefix_raw + (prefix_raw.min(prefix_cap) - prefix_raw) * holding;
                    smooth_span(&mut travel, first_sound_u, span_start - 1, prefix_ms, 0.0);
                }
                let lead: f64 = travel[..span_start].iter().sum();
                let span_ms = (duration - lead).max(0.0);
                let count = last_sound_u.saturating_sub(span_start) + 1;
                // Count how many distinct phonetic syllables live inside the held span.
                // Multi-syllable dragged-out words (e.g. 4.1s "Cheerleader", 4.5s "history",
                // 3.4s "hurting") must glide steadily across most of their sung duration instead
                // of hitting a hard ~740ms ceiling and finishing 3 seconds early.
                let mut syls_in_span = 0usize;
                let mut last_syl: Option<usize> = None;
                for plan in &phon.letters[span_start..=last_sound_u] {
                    if let Some(s) = plan.syllable
                        && last_syl != Some(s)
                    {
                        syls_in_span += 1;
                        last_syl = Some(s);
                    }
                }
                let syls_in_span = syls_in_span.max(1);
                let base_limit = (280.0 + 45.0 * count as f64).min(760.0) + (syls_in_span.saturating_sub(1) as f64) * 260.0;
                let excess = (span_ms - base_limit).max(0.0);
                let tail = if syls_in_span >= 3 {
                    excess * 0.76
                } else if syls_in_span == 2 {
                    excess * 0.64
                } else {
                    excess * 0.48 / (1.0 + excess / 4500.0)
                };
                let target_reveal = (base_limit + tail).min(span_ms);
                let raw_mix = 1.0 - (-excess / 280.0).exp();
                let reveal = span_ms + (target_reveal - span_ms).min(0.0) * holding;
                smooth_span(&mut travel, span_start, last_sound_u, reveal, raw_mix * holding * 0.65);

                // Wait for the last sounded letter to start rising so the shared crest never
                // anticipates unlit letters.
                let attack = start + travel[..last_sound_u].iter().sum::<f64>();
                let amount = holding * ((end - attack - 120.0) / 160.0).clamp(0.0, 1.0);
                if amount > 0.0 {
                    sustain = Some(Sustain { start: attack, end, amount });
                    sustain_range = Some((span_start, span_end));
                }
            } else {
                smooth_span(&mut travel, first_sound_u, last_sound_u, duration, 0.0);
            }
        } else {
            // Punctuation-only or vowelless token: even proportion by visual width.
            let heard_length = length.max(1.0);
            own = lengths.iter().map(|l| duration * l / heard_length).collect();
            travel = own.clone();
        }
    } else {
        // Fallback when caller supplied only `LetterBox` sound flags without letter strings.
        let mut last = sound.len() as isize - 1;
        while last >= 0 && sound[last as usize] == Sound::Silent {
            last -= 1;
        }
        if last >= 0 {
            let last_u = last as usize;
            let y_glide = last > 2 && sound[last_u - 2] == Sound::Vowel && sound[last_u - 3] == Sound::Vowel && boxes[last_u - 2].y;
            if options.english
                && !sung_e_words().contains(&options.word.as_str())
                && last > 1
                && boxes[last_u].silent_e
                && sound[last_u - 1] == Sound::Consonant
                && sound[..last_u - 1].contains(&Sound::Vowel)
                && !y_glide
            {
                sound[last_u] = Sound::Consonant;
            }
            static ED: OnceLock<Regex> = OnceLock::new();
            static ES: OnceLock<Regex> = OnceLock::new();
            static SIBILANT_ES: OnceLock<Regex> = OnceLock::new();
            let ed = ED.get_or_init(|| Regex::new(r"[^td]ed$").expect("static -ed regex is valid"));
            let es = ES.get_or_init(|| Regex::new(r"es$").expect("static -es regex is valid"));
            let sibilant_es = SIBILANT_ES.get_or_init(|| Regex::new(r"(?:[sxzcg]|ch|sh)es$").expect("static sibilant-es regex is valid"));
            if options.english
                && last >= 3
                && boxes[last_u - 1].silent_e
                && sound[last_u - 2] == Sound::Consonant
                && sound[..last_u - 2].contains(&Sound::Vowel)
                && (ed.is_match(&options.word) || (es.is_match(&options.word) && !sibilant_es.is_match(&options.word)))
            {
                sound[last_u - 1] = Sound::Consonant;
            }
        }
        let voiced = sound.iter().any(|s| *s != Sound::Silent);
        let first_sound = sound.iter().position(|x| *x != Sound::Silent).map_or(-1, |i| i as isize);
        let mut last_sound = sound.len() as isize - 1;
        while last_sound >= 0 && sound[last_sound as usize] == Sound::Silent {
            last_sound -= 1;
        }
        let inner: Vec<bool> =
            sound.iter().enumerate().map(|(i, x)| *x == Sound::Silent && (i as isize) > first_sound && (i as isize) < last_sound).collect();
        let heard: Vec<bool> = sound.iter().enumerate().map(|(i, x)| !voiced || *x != Sound::Silent || inner[i]).collect();
        let heard_length = lengths.iter().enumerate().fold(0.0, |a, (i, l)| a + if heard[i] { *l } else { 0.0 });
        let heard_length = if heard_length == 0.0 { length } else { heard_length };
        own = lengths.iter().enumerate().map(|(i, l)| if heard[i] { duration * l / heard_length } else { 0.0 }).collect();
        let vowel_length = lengths.iter().enumerate().fold(0.0, |a, (i, l)| a + if sound[i] == Sound::Vowel { *l } else { 0.0 });
        if vowel_length > 0.0 && sound.contains(&Sound::Consonant) {
            let mut left = duration;
            for i in 0..n {
                if sound[i] == Sound::Consonant {
                    own[i] = own[i].min(CONSONANT_MS);
                    left -= own[i];
                } else if inner[i] {
                    own[i] = own[i].min(MARK_MS);
                    left -= own[i];
                }
            }
            let mut runs: Vec<Vec<usize>> = Vec::new();
            for (i, x) in sound.iter().enumerate() {
                if *x != Sound::Vowel {
                    continue;
                }
                if let Some(run) = runs.last_mut()
                    && run.last() == Some(&(i.wrapping_sub(1)))
                {
                    run.push(i);
                    continue;
                }
                runs.push(vec![i]);
            }
            let length_of = |run: &[usize]| run.iter().fold(0.0, |a, i| a + lengths[*i]);
            let mut rest = left;
            for (r, run) in runs.iter().enumerate() {
                let share = left * length_of(run) / vowel_length;
                let time = if r < runs.len() - 1 { share + (share.min(HELD_LEAD_VOWEL_MS) - share) * holding } else { share };
                if r < runs.len() - 1 {
                    rest -= time;
                }
                let total = if r < runs.len() - 1 { time } else { 0.0 };
                for i in run {
                    own[*i] = total * lengths[*i] / length_of(run).max(1.0);
                }
            }
            if let Some(held) = runs.last() {
                for i in held {
                    own[*i] = rest * lengths[*i] / length_of(held).max(1.0);
                }
            }
        }
        travel = own.clone();
        let mut nucleus = sound.iter().rposition(|s| *s == Sound::Vowel).map_or(-1, |i| i as isize);
        while nucleus > 0 && sound[(nucleus - 1) as usize] == Sound::Vowel {
            nucleus -= 1;
        }
        if nucleus >= 0 && n > 1 {
            let nucleus_u = nucleus as usize;
            let last_sound_u = last_sound.max(0) as usize;
            let lead: f64 = own[..nucleus_u].iter().sum();
            let span_ms = duration - lead;
            let count = last_sound - nucleus + 1;
            let limit = 260.0 + (200.0_f64).min(count as f64 * 45.0);
            let width = cuts[last_sound_u + 1] - cuts[nucleus_u];
            if span_ms > 0.0 && width > 0.0 {
                let raw_mix = 1.0 - (-((span_ms - limit).max(0.0)) / 220.0).exp();
                let reveal = span_ms + (limit + 140.0 * raw_mix - span_ms).min(0.0) * holding;
                let pace: Vec<f64> = (nucleus_u..=last_sound_u)
                    .filter_map(|i| {
                        let width = lengths[i];
                        (width > 0.0).then_some(own[i] / width)
                    })
                    .collect();
                let excess = if pace.is_empty() {
                    0.0
                } else {
                    0.0_f64.max(
                        pace.iter().copied().fold(f64::NEG_INFINITY, f64::max) - 2.0 * pace.iter().copied().fold(f64::INFINITY, f64::min),
                    )
                };
                let mix = (raw_mix * holding).max(excess / (excess + span_ms / width));
                for j in nucleus_u..=last_sound_u {
                    let share = lengths[j] / width;
                    travel[j] = reveal * ((1.0 - mix) * own[j] / span_ms + mix * share);
                }
            }
            let attack = start + travel[..last_sound_u].iter().sum::<f64>();
            let amount = holding * ((end - attack - 120.0) / 160.0).clamp(0.0, 1.0);
            if amount > 0.0 {
                let tail = if sound[..nucleus_u].contains(&Sound::Vowel) { (nucleus - 1).max(first_sound) } else { first_sound };
                sustain = Some(Sustain { start: attack, end, amount });
                sustain_range = Some((tail.max(0) as usize, n - 1));
            }
        }
    }

    let mut finish = start;
    let mut begins = Vec::with_capacity(n);
    for t in &travel {
        begins.push(finish);
        finish += *t;
    }
    let pace_of = |i: usize| {
        if lengths[i] > 0.0 && travel[i] > 0.0 { travel[i] / lengths[i] } else { duration / span }
    };
    // The voice is heard from the first sung letter to the last: punctuation at either end is part
    // of the edge's way in or out, crossed smoothly before or after the word, never in no time at all.
    let first_heard = own.iter().position(|t| *t > 0.0).unwrap_or(0);
    let mut last_heard = n.saturating_sub(1);
    while last_heard > first_heard && own[last_heard].partial_cmp(&0.0).is_none_or(|order| order != Ordering::Greater) {
        last_heard -= 1;
    }
    let v0 = cuts[first_heard];
    let v1 = cuts[last_heard + 1];
    let approach_cap = if options.joined_left { JOINED_SEAM_MS } else { APPROACH_MS };
    let exit_cap = if options.joined_right { JOINED_SEAM_MS } else { APPROACH_MS };
    let approach = approach_cap.min((v0 + pad) * pace_of(first_heard));
    let exit = exit_cap.min((span + pad - v1) * pace_of(last_heard));
    let at = |c: f64| {
        if c <= v0 {
            return start - if v0 + pad > 0.0 { approach * (v0 - c).min(v0 + pad) / (v0 + pad) } else { 0.0 };
        }
        if c >= v1 {
            return finish + if span + pad - v1 > 0.0 { exit * (c - v1).min(span + pad - v1) / (span + pad - v1) } else { 0.0 };
        }
        let mut i = 0usize;
        while i < n.saturating_sub(1) && c > cuts[i + 1] {
            i += 1;
        }
        let into = (c - cuts[i]).max(0.0).min(lengths[i]);
        begins[i] + if lengths[i] != 0.0 { travel[i] * into / lengths[i] } else { 0.0 }
    };
    boxes
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let lo = b.x - x0 - pad;
            let hi = b.x - x0 + b.width + pad;
            let ink_from = b.x - x0;
            let ink_to = (b.x - x0 + b.width).min(span);
            let reach = at(ink_from);
            let done = at(ink_to);
            let lead_feather = if i == 0 && options.joined_left { JOINED_SEAM_MS } else { FEATHER_MS };
            let tail_feather = if i + 1 == n && options.joined_right { JOINED_SEAM_MS } else { FEATHER_MS };
            // On each letter, the feather shows at most FEATHER_MS before the voice reaches it and
            // after it leaves (tightened across internal syllable seams).
            let when = |c: f64| {
                if c < ink_from {
                    at(c).max(reach - lead_feather * (ink_from - c) / (ink_from - lo))
                } else if c > ink_to {
                    at(c).min(done + tail_feather * (c - ink_to) / (hi - ink_to))
                } else {
                    at(c)
                }
            };
            let from = when(lo);
            let to = when(hi);
            let steps = |a: f64, z: f64| [1.0, 2.0, 3.0].map(|k| a + (z - a) * k / 4.0);
            let mut marks = vec![lo, ink_from, ink_to, hi];
            marks.extend(steps(lo, ink_from));
            marks.extend(cuts.iter().copied().filter(|c| *c > lo && *c < hi));
            marks.extend(steps(ink_to, hi));
            marks.retain(|c| *c >= lo && *c <= hi);
            marks.sort_by(f64::total_cmp);
            marks.dedup();
            // A mark crossed in no time (a second "!") lights at once, and stays lit.
            let mut frames = if to > from {
                marks
                    .iter()
                    .map(|c| {
                        let raw_position = 100.0 * (1.0 - (c - lo) / (hi - lo));
                        MaskKeyframe {
                            offset: Some((when(*c) - from) / (to - from)),
                            mask_position: (raw_position * 1000.0).round() / 1000.0,
                        }
                    })
                    .collect::<Vec<_>>()
            } else {
                sweep_frames()
            };
            ordered(&mut frames);
            // The voice leaves the letter where its own stretch ends: a glyph kerned in under the
            // next one isn't still sung while that one is.
            let left = at(ink_to.min(cuts[i + 1]));
            LetterSweep {
                from,
                to,
                reach,
                done: left,
                own: own[i],
                frames,
                sound: sound[i],
                sustain: sustain.filter(|_| sustain_range.is_some_and(|(lo_i, hi_i)| i >= lo_i && i <= hi_i)),
            }
        })
        .collect()
}

/// Where a sung letter floats to, and stays.
pub const REST_Y_EM: f64 = -0.12;

// The swell blooms gently into a shared crest, then breathes down over the hold.
const SWELL_MS: f64 = 520.0;
const SWELL_MIN_PEAK_MS: f64 = 220.0;
const SWELL_MAX_PEAK_MS: f64 = 440.0;
const SWELL_LIFT: f64 = 0.055;
pub(super) const SWELL_SCALE: f64 = 0.045;
const SETTLE_MS: f64 = 380.0;
/// How much of the settle happens before the voice leaves the letter.
const SETTLE_LEAD_MS: f64 = 200.0;
/// A hold this long or longer breathes all the way down from its peak before settling.
const BREATHE_MS: f64 = 350.0;

/// One additive transform pose in a held ending's swell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PoseKeyframe {
    /// Milliseconds on the song timeline.
    pub at: f64,
    /// Additional vertical translation in em. Negative is upward.
    pub translate_y_em: f64,
    /// Kerning-preserving horizontal translation in em.
    pub translate_x_em: f64,
    /// Uniform scale multiplier (1 means no growth).
    pub scale: f64,
    /// Easing from this keyframe to the next.
    pub easing: Easing,
}

/// The result of [`swell_poses`]. Times are milliseconds on the song timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct SwellPoses {
    pub frames: Vec<PoseKeyframe>,
    pub peak: f64,
    pub begin: f64,
}

/// A held ending's swell, from when the wave enters through its shared crest to when the voice
/// leaves. `shift` is distance in em from the ending's scale anchor, preserving original kerning as
/// adjacent letters scale uniformly together.
pub fn swell_poses(start: f64, done: f64, grow: bool, amount: f64, shift: f64, entry: f64) -> SwellPoses {
    let sung = (done - start).max(1.0);
    // Shorter holds get a smaller swell.
    let k = (sung / SWELL_MS).min(1.0) * amount;
    let lead = SETTLE_LEAD_MS.min(sung * 0.42);
    let peak = start + 1.0_f64.max((sung - lead).min(SWELL_MIN_PEAK_MS.max(SWELL_MAX_PEAK_MS.min(sung * 0.48))));
    let easing = peak.max(done - lead);
    let b = ((easing - peak) / BREATHE_MS).min(1.0);
    let begin = entry.min(start);
    let pose = |lift: f64, size: f64| {
        let y = -lift * k;
        let x = shift * size * k;
        let scale = 1.0 + if grow { size } else { 0.0 } * k;
        (y, x, scale)
    };
    let mut frames = Vec::new();
    let (y, x, scale) = pose(0.0, 0.0);
    frames.push(PoseKeyframe { at: begin, translate_y_em: y, translate_x_em: x, scale, easing: Easing::Spring });
    let (y, x, scale) = pose(SWELL_LIFT, SWELL_SCALE);
    frames.push(PoseKeyframe {
        at: peak,
        translate_y_em: y,
        translate_x_em: x,
        scale,
        easing: if easing > peak { Easing::Sway } else { Easing::Spring },
    });
    if easing > peak {
        let (y, x, scale) = pose(SWELL_LIFT - 0.02 * b, SWELL_SCALE - 0.015 * b);
        frames.push(PoseKeyframe { at: easing, translate_y_em: y, translate_x_em: x, scale, easing: Easing::Spring });
    }
    let (y, x, scale) = pose(0.0, 0.0);
    frames.push(PoseKeyframe { at: done + SETTLE_MS - lead, translate_y_em: y, translate_x_em: x, scale, easing: Easing::Spring });
    SwellPoses { frames, peak, begin }
}

fn contains_word(haystack: &[&str], word: &str) -> bool {
    haystack.contains(&word)
}

/// English words whose final e is silent, used when a song's language can't be told.
pub fn silent_e_word(text: &str) -> bool {
    const WORDS: &[&str] = &[
        "dance",
        "chance",
        "once",
        "since",
        "change",
        "strange",
        "house",
        "else",
        "sense",
        "edge",
        "time",
        "love",
        "life",
        "home",
        "fire",
        "more",
        "here",
        "mine",
        "alone",
        "gone",
        "come",
        "some",
        "done",
        "one",
        "made",
        "make",
        "take",
        "face",
        "place",
        "gave",
        "hope",
        "stone",
        "shine",
        "smile",
        "while",
        "side",
        "ride",
        "line",
        "name",
        "same",
        "came",
        "save",
        "wave",
        "night-time",
        "sure",
        "care",
        "there",
        "where",
        "whole",
        "before",
        "inside",
        "outside",
        "goodbye",
    ];
    let cleaned: String = text.trim().to_lowercase().chars().filter(|c| c.is_alphabetic() || *c == '-').collect();
    contains_word(WORDS, &cleaned)
}

/// English, not English, or `None` when the song gives no sign either way.
pub fn looks_english(words: &[Word]) -> Option<bool> {
    const ENGLISH: &[&str] = &[
        "the", "you", "your", "you're", "i'm", "it's", "don't", "can't", "and", "my", "we", "love", "baby", "what", "that", "when", "just",
        "with", "never", "yeah", "know", "like", "all", "this", "are", "was", "be", "got", "feel",
    ];
    const OTHER: &[&str] = &[
        "que", "el", "los", "las", "del", "por", "con", "una", "und", "der", "das", "ich", "nicht", "dich", "mich", "che", "non", "il",
        "di", "per", "sono", "je", "est", "les", "et", "pas", "une", "mais", "y", "mi", "tu", "te", "yo", "es", "ist", "du", "ti", "amor",
        "corazón",
    ];
    // Rejoin split syllable tokens (`ba` + `by`, `ne` + `ver`) so syllable-timed Apple Music
    // lyrics are detected as accurately as whole-word lyrics.
    let mut joined_tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    for (idx, word) in words.iter().enumerate() {
        current.push_str(&word.text);
        let ends_space = word.text.ends_with(char::is_whitespace);
        let gap = words.get(idx + 1).map_or(f64::INFINITY, |next| (next.start - word.end).abs());
        if ends_space || gap > 80.0 {
            if !current.trim().is_empty() {
                joined_tokens.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        }
    }
    if !current.trim().is_empty() {
        joined_tokens.push(current);
    }

    let mut seen = std::collections::HashSet::new();
    let mut english = 0usize;
    let mut other = 0usize;
    // Each word once: a hook repeated through every chorus doesn't decide it.
    for raw in &joined_tokens {
        let token: String = raw
            .trim()
            .to_lowercase()
            .chars()
            .map(|c| match c {
                '\u{2018}' | '\u{2019}' | '\u{02bc}' => '\'',
                _ => c,
            })
            .filter(|c| c.is_alphabetic() || *c == '\'')
            .collect();
        if token.is_empty() || !seen.insert(token.clone()) {
            continue;
        }
        if contains_word(ENGLISH, &token) {
            english += 1;
        } else if contains_word(OTHER, &token) {
            other += 1;
        }
    }
    (english != other).then_some(english > other)
}

/// Production CSS can turn 810ms into .81s. Parse either form; invalid or absent values use the
/// stylesheet's default 810ms.
pub fn lyric_duration_ms(value: &str) -> f64 {
    let time = value.trim();
    let amount: f64 = time.trim_end_matches("ms").trim_end_matches('s').parse().unwrap_or(f64::NAN);
    if !amount.is_finite() || amount < 0.0 {
        return 810.0;
    }
    if time.ends_with("ms") {
        amount
    } else if time.ends_with('s') {
        amount * 1000.0
    } else {
        810.0
    }
}

/// A word after a breath (a rest this long, or the start of a line or of the backing vocals) opens a
/// phrase.
const BREATH_MS: f64 = 220.0;
/// A word starting this long before the previous one ends is another voice.
const VOICE_OVERLAP_MS: f64 = 100.0;

/// Whether a word opens a phrase, given when the singing before it ended. `None` at the start or
/// after a seek always opens.
pub fn opens_phrase(w: &Word, before: Option<f64>) -> bool {
    before.is_none_or(|before| w.start - before >= BREATH_MS || w.start < before - VOICE_OVERLAP_MS)
}
