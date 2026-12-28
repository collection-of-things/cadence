//! Lyric line parsing and source-specific word-time repair.

use cadence_protocol::{LyricLine, LyricWord, LyricsSource};
use regex::Regex;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::OnceLock;

/// A sung word or syllable, in milliseconds on the song timeline. Its text carries its own
/// trailing space. `source_end` is the original end when an inferred sweep was shortened; an
/// inferred rest is not a known breath.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub start: f64,
    pub end: f64,
    pub text: String,
    pub source_end: Option<f64>,
}

impl Word {
    pub fn new(text: impl Into<String>, start: f64, end: f64) -> Self {
        Self { start, end, text: text.into(), source_end: None }
    }
}

/// A lyric line. `words` is lead word timing and `bg` backing-vocal timing when they exist.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub time: f64,
    pub text: String,
    pub words: Option<Vec<Word>>,
    pub bg: Option<Vec<Word>>,
}

fn line_stamp() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[(\d+):(\d{2})(?:[.:](\d+))?\]").expect("static LRC line stamp regex is valid"))
}

fn word_stamp() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<(\d+):(\d{2})(?:[.:](\d+))?>").expect("static enhanced LRC word stamp regex is valid"))
}

fn stamp_ms(m: &regex::Captures<'_>) -> f64 {
    let minutes: f64 = m.get(1).map_or(0.0, |x| x.as_str().parse().unwrap_or(0.0));
    let seconds: f64 = m.get(2).map_or(0.0, |x| x.as_str().parse().unwrap_or(0.0));
    let fraction = m.get(3).map_or("", |x| x.as_str());
    let frac_s = if fraction.is_empty() {
        0.0
    } else {
        let trimmed: String = fraction.chars().take(6).collect();
        trimmed.parse::<f64>().unwrap_or(0.0) / 10_f64.powi(trimmed.len() as i32)
    };
    minutes * 60000.0 + (seconds + frac_s) * 1000.0
}

/// Words from an enhanced-LRC row body: `<00:12.00>Some<00:12.40>thing <00:12.90>`. A stamp with
/// no text after it marks where the word before it ends.
fn enhanced_words(body: &str, shift: f64) -> Option<Vec<Word>> {
    let stamps: Vec<_> = word_stamp().captures_iter(body).collect();
    if stamps.is_empty() || !body[..stamps[0].get(0).map_or(0, |m| m.start())].trim().is_empty() {
        return None;
    }
    let mut words: Vec<Word> = Vec::new();
    for (index, stamp) in stamps.iter().enumerate() {
        let whole = stamp.get(0)?;
        let next = stamps.get(index + 1).and_then(|m| m.get(0));
        let from = whole.end();
        let to = next.map_or(body.len(), |m| m.start());
        let text = &body[from..to];
        let start = (stamp_ms(stamp) - shift).max(0.0);
        if let Some(prev) = words.last_mut()
            && !prev.end.is_finite()
        {
            prev.end = start;
        }
        if !text.trim().is_empty() {
            words.push(Word {
                start,
                end: if next.is_some() { f64::NAN } else { f64::INFINITY },
                text: text.to_string(),
                source_end: None,
            });
        } else if !text.is_empty()
            && let Some(prev) = words.last_mut()
            && !prev.text.ends_with(char::is_whitespace)
        {
            prev.text.push(' ');
        }
    }
    // Out-of-order stamps: time the row as a whole line instead.
    if words.iter().any(|w| w.end.partial_cmp(&w.start).is_none_or(|order| order != Ordering::Greater && order != Ordering::Equal)) {
        return None;
    }
    (!words.is_empty()).then_some(words)
}

/// Parse LRC text into timed lines. An `[offset:]` tag follows the LRC convention: positive shows
/// lines sooner. Enhanced LRC's `<mm:ss.xx>` word stamps become word timing.
pub fn parse_lyrics(raw: &str) -> Vec<Line> {
    static OFFSET: OnceLock<Regex> = OnceLock::new();
    static WHITESPACE: OnceLock<Regex> = OnceLock::new();
    let offset_re = OFFSET.get_or_init(|| Regex::new(r"(?i)^\[offset:\s*([+-]?\d+)\s*\]$").expect("static LRC offset regex is valid"));
    let whitespace = WHITESPACE.get_or_init(|| Regex::new(r"\s+").expect("static whitespace regex is valid"));
    let mut lines = Vec::new();
    let mut offset_ms = 0.0;
    for row in raw.split('\n').map(|row| row.strip_suffix('\r').unwrap_or(row)) {
        if let Some(off) = offset_re.captures(row) {
            offset_ms = off.get(1).and_then(|x| x.as_str().parse().ok()).unwrap_or(0.0);
            continue;
        }
        let stamps: Vec<_> = line_stamp().captures_iter(row).collect();
        let body = line_stamp().replace_all(row, "");
        let without_words = word_stamp().replace_all(&body, "");
        let text = whitespace.replace_all(&without_words, " ").trim().to_string();
        if text.is_empty() {
            continue;
        }
        // Word stamps are absolute, so a row sung at several times keeps line timing only.
        let words = if stamps.len() == 1 { enhanced_words(body.trim_start(), offset_ms) } else { None };
        for stamp in &stamps {
            lines.push(Line { time: (stamp_ms(stamp) - offset_ms).max(0.0), text: text.clone(), words: words.clone(), bg: None });
        }
    }
    lines.sort_by(|a, b| a.time.total_cmp(&b.time));
    // A last word with no closing stamp runs until the next line starts.
    for index in 0..lines.len() {
        let next_time = lines.get(index + 1).map(|line| line.time);
        if let Some(last) = lines[index].words.as_mut().and_then(|words| words.last_mut())
            && !last.end.is_finite()
        {
            last.end = last.start.max(next_time.unwrap_or(last.start + 1000.0).min(last.start + 3000.0));
        }
    }
    // Every line must be word-timed, or none: a half word-timed song would switch styles mid-way.
    if !lines.iter().all(|line| line.words.is_some()) {
        for line in &mut lines {
            line.words = None;
        }
    }
    lines
}

fn to_words(words: &[LyricWord]) -> Vec<Word> {
    words.iter().map(|w| Word::new(w.text.clone(), w.start_ms, w.end_ms)).collect()
}

/// Letter count matters less than delivery speed. Give a long word a little more time without
/// assuming twice as many letters take twice as long.
pub fn word_weight(length: usize) -> f64 {
    0.7 + 0.075 * length.min(10) as f64
}

/// A conservative lower bound for how many sounds a longer word needs. Supports accented Latin
/// (via NFD) as well as CJK/Hangul syllables.
fn vowel_groups(label: &str) -> usize {
    use unicode_normalization::UnicodeNormalization;
    let cjk = label
        .chars()
        .filter(|c| {
            matches!(
                c,
                '\u{AC00}'..='\u{D7A3}'
                    | '\u{3040}'..='\u{30FF}'
                    | '\u{3400}'..='\u{4DBF}'
                    | '\u{4E00}'..='\u{9FFF}'
            )
        })
        .count();
    if cjk > 0 {
        return cjk;
    }
    let folded: String = label.nfd().filter(|c| c.is_ascii_alphabetic()).map(|c| c.to_ascii_lowercase()).collect();
    if folded.is_empty() || folded.len() != label.chars().filter(|c| c.is_alphabetic()).count() {
        return 0;
    }
    static TRAILING_E: OnceLock<Regex> = OnceLock::new();
    static VOWELS: OnceLock<Regex> = OnceLock::new();
    let trailing_e = TRAILING_E.get_or_init(|| Regex::new(r"[^aeiouy]e$").expect("static trailing-e regex is valid"));
    let vowels = VOWELS.get_or_init(|| Regex::new(r"[aeiouy]+").expect("static vowel regex is valid"));
    let stripped = trailing_e.replace(&folded, "");
    vowels.find_iter(&stripped).count().max(1)
}

/// A run of short phrases can alternate quick attacks with much longer intervals that include the
/// rest. Require another similar pair nearby so an isolated sustained vowel doesn't get mistaken
/// for a pause.
fn phrase_endings(row: &[Word], next_line: Option<f64>) -> HashMap<usize, f64> {
    let mut endings = HashMap::new();
    let mut previous: Option<(usize, f64, f64)> = None;
    for i in 1..row.len() {
        let before = &row[i - 1];
        let word = &row[i];
        if before.end != word.start {
            previous = None;
            continue;
        }
        let attack = before.end - before.start;
        let duration = word.end - word.start;
        if attack < 80.0 || attack > 400.0 || duration < (480.0_f64).max(attack * 1.6) || duration > 1200.0 {
            continue;
        }
        // Interior ends must be inferred from the next onset. Allow only a small timestamp rounding
        // gap at a line break.
        let next = row.get(i + 1);
        let continuous =
            if let Some(next) = next { word.end == next.start } else { next_line.is_some_and(|time| (time - word.end).abs() <= 80.0) };
        if !continuous {
            continue;
        }
        if let Some((previous_index, previous_duration, previous_attack)) = previous
            && i - previous_index <= 4
            && (previous_duration - duration).abs() <= 200.0
        {
            let pace = (previous_attack.min(attack) * 1.15).clamp(175.0, 250.0);
            endings.insert(previous_index, pace);
            endings.insert(i, pace);
        }
        previous = Some((i, duration, attack));
    }
    endings
}

fn ending_pace(row: &[Word]) -> Option<f64> {
    let mut samples = Vec::new();
    for i in (0..row.len().saturating_sub(1)).rev() {
        if samples.len() >= 6 {
            break;
        }
        let w = &row[i];
        if w.end != row[i + 1].start {
            break;
        }
        let length = label_of(&w.text).chars().count();
        if length > 0 && w.end > w.start {
            samples.push((w.end - w.start) / word_weight(length));
        }
    }
    if samples.len() < 3 {
        return None;
    }
    samples.sort_by(f64::total_cmp);
    let middle = samples.len() / 2;
    Some((samples[middle] + samples[samples.len() - 1 - middle]) / 2.0)
}

fn label_of(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).filter(|c| c.is_alphanumeric()).collect()
}

enum EndAction {
    Replace { end: f64, source: bool },
}

/// Physical minimum duration below which an LRCLIB word is a collapsed alignment artifact rather
/// than genuine fast singing (e.g. `I(22) wear(16) a(11) big(33)` before `smile,(1031)`).
fn collapsed_threshold_ms(label: &str) -> f64 {
    let chars = label.chars().count();
    let syls = vowel_groups(label).max(1);
    (48.0 + 10.0 * syls as f64 + 4.0 * chars.min(6) as f64).min(85.0)
}

fn burst_weight(label: &str) -> f64 {
    let chars = label.chars().count();
    let syls = vowel_groups(label).max(1);
    word_weight(chars) * (0.72 + 0.28 * syls as f64)
}

/// Repair LRCLIB force-alignment collapses where one or more consecutive words are crushed to
/// 0..55 ms (1-3 frames, visibly skipped over) right before an abnormally bloated word that
/// absorbed the phrase's time (e.g. `I(22) wear(16) a(11) big(33) smile,(1031)` or
/// `hold(48) on,(42) I'll(41) tell(648)`). Also repairs isolated 1-frame `< 50 ms` flashes by
/// borrowing a small amount of slack from an adjacent word, keeping the outer window fixed.
fn repair_collapsed_bursts(lines: &mut [Line]) {
    for line_index in 0..lines.len() {
        let next_line_start = lines.get(line_index + 1).map(|l| l.time).unwrap_or(f64::INFINITY);
        let Some(row) = lines[line_index].words.as_mut() else { continue };
        let len = row.len();
        if len == 0 {
            continue;
        }
        let labels: Vec<String> = row.iter().map(|w| label_of(&w.text)).collect();
        let line_pace = ending_pace(row).unwrap_or(230.0).clamp(150.0, 320.0);

        let mut i = 0usize;
        while i < len {
            let label = &labels[i];
            let dur = row[i].end - row[i].start;
            if label.is_empty() || dur >= collapsed_threshold_ms(label) {
                i += 1;
                continue;
            }
            // Scan a contiguous collapsed run (words separated by <= 15 ms).
            let mut j = i + 1;
            let mut has_severe = dur < 55.0;
            while j < len
                && !labels[j].is_empty()
                && (row[j].start - row[j - 1].end).abs() <= 15.0
                && (row[j].end - row[j].start) < collapsed_threshold_ms(&labels[j])
            {
                if row[j].end - row[j].start < 55.0 {
                    has_severe = true;
                }
                j += 1;
            }
            if !has_severe {
                i = j;
                continue;
            }

            // Case 1: Collapsed run immediately followed by an abutting word that absorbed the
            // stolen time (e.g. `I(22) wear(16) a(11) big(33) smile,(1031)`).
            if j < len && !labels[j].is_empty() && (row[j].start - row[j - 1].end).abs() <= 15.0 {
                let abs_dur = row[j].end - row[j].start;
                let abs_est = line_pace * burst_weight(&labels[j]);
                let run_len = j - i;
                if abs_dur >= 210.0 && (run_len >= 2 || abs_dur > abs_est * 1.35) {
                    let win_start = row[i].start;
                    let win_end = row[j].end;
                    let total = win_end - win_start;
                    let run_weights: Vec<f64> = (i..j).map(|k| burst_weight(&labels[k])).collect();
                    let run_w_sum: f64 = run_weights.iter().sum::<f64>().max(1e-6);
                    // Keep the absorber comfortably natural (and held if the window is long,
                    // e.g. "smile," keeps ~500ms out of 1,113ms) while giving every collapsed
                    // word real singing duration.
                    let desired_run = (run_w_sum * (line_pace * 0.85)).min(total * 0.62);
                    let min_abs = (abs_est * 0.95).min(total * 0.42).max(130.0).min(total);
                    let run_budget = desired_run.min((total - min_abs).max(0.0));
                    if run_budget > (row[j].start - win_start) + 25.0 {
                        let mut cursor = win_start;
                        for (offset, &wt) in run_weights.iter().enumerate() {
                            let step = (run_budget * wt / run_w_sum).round();
                            let k = i + offset;
                            row[k].start = cursor;
                            cursor += step;
                            row[k].end = cursor;
                        }
                        row[j].start = cursor;
                        row[j].end = win_end;
                        i = j + 1;
                        continue;
                    }
                }
                // Isolated 1-frame flash (`I(20) can(150)`, `I(30) gave(240)`): borrow a small
                // imperceptible slice (<= 35 ms) from the next word so it isn't skipped in 1 frame.
                if run_len == 1 && dur < 50.0 && abs_dur >= 120.0 {
                    let need = (60.0 - dur).min(35.0).min((abs_dur - 100.0) * 0.45);
                    if need >= 10.0 {
                        let shift = need.round();
                        row[i].end += shift;
                        row[j].start += shift;
                    }
                } else if run_len >= 2 {
                    // Multi-word collapsed burst before a modest neighbour (`I(17) got(65) a(85)`):
                    // smooth the burst + neighbour window by phonetic weight so no word flashes in
                    // 1 frame while keeping both outer endpoints fixed.
                    let win_start = row[i].start;
                    let win_end = row[j].end;
                    let total = win_end - win_start;
                    let count = (j - i + 1) as f64;
                    if total >= count * 48.0 {
                        let weights: Vec<f64> = (i..=j).map(|k| burst_weight(&labels[k])).collect();
                        let w_sum: f64 = weights.iter().sum::<f64>().max(1e-6);
                        let mut cursor = win_start;
                        for (offset, &wt) in weights.iter().enumerate() {
                            let k = i + offset;
                            row[k].start = cursor;
                            if k == j {
                                row[k].end = win_end;
                            } else {
                                cursor += (total * wt / w_sum).round();
                                row[k].end = cursor;
                            }
                        }
                    }
                }
                i = j;
                continue;
            }

            // Case 2: Collapsed run at the end of a line followed by trailing silence (e.g.
            // `it(35) again(50) [gap=996ms]` or `my(65) hand(51) [gap=380ms]`).
            if j == len {
                let win_start = row[i].start;
                let ceiling = (next_line_start - 120.0).max(row[len - 1].end);
                let available = ceiling - win_start;
                let run_weights: Vec<f64> = (i..len).map(|k| burst_weight(&labels[k])).collect();
                let run_w_sum: f64 = run_weights.iter().sum::<f64>().max(1e-6);
                let desired = (run_w_sum * line_pace).min(available).min(len.saturating_sub(i) as f64 * 360.0);
                if desired > (row[len - 1].end - win_start) + 25.0 {
                    let mut cursor = win_start;
                    for (offset, &wt) in run_weights.iter().enumerate() {
                        let k = i + offset;
                        let step = (desired * wt / run_w_sum).round();
                        row[k].start = cursor;
                        cursor += step;
                        row[k].end = cursor;
                    }
                }
            }
            i = j;
        }
    }
}

/// Some LRCLIB files use the next onset for every word end, including pauses. Only infer a shorter
/// sweep for those continuous transcriptions. Keep every onset and leave independently timed endings
/// alone.
fn trim_padding(lines: &mut [Line]) {
    repair_collapsed_bursts(lines);
    let flat: Vec<Word> = lines.iter().flat_map(|line| line.words.clone().unwrap_or_default()).collect();
    let transitions = flat.windows(2).filter(|pair| pair[1].start == pair[0].end).count();
    let continuous = flat.len() >= 4 && transitions as f64 >= (flat.len() - 1) as f64 * 0.85;
    let labels: Vec<String> = flat.iter().map(|w| label_of(&w.text)).collect();
    let mut actions: Vec<(usize, usize, EndAction)> = Vec::new();
    let mut index = 0usize;
    for line_index in 0..lines.len() {
        let row = lines[line_index].words.clone().unwrap_or_default();
        let pace = ending_pace(&row);
        let next_line = lines.get(line_index + 1).map(|line| line.time);
        let phrases = phrase_endings(&row, next_line);
        for word_index in 0..row.len() {
            let flat_index = index;
            index += 1;
            let w = &flat[flat_index];
            let next = flat.get(flat_index + 1);
            let label = &labels[flat_index];
            if label.is_empty() || next.is_some_and(|next| next.start < w.end) {
                continue;
            }
            let repeated =
                flat_index > 0 && labels[flat_index - 1] == *label || flat_index + 1 < labels.len() && labels[flat_index + 1] == *label;
            let last = word_index == row.len() - 1;
            let gap = next.map_or(f64::INFINITY, |next| next.start - w.end);
            let length = label.chars().count();
            let phrase = phrases.get(&word_index).copied();
            let duration = w.end - w.start;
            // Rescue crushed LRCLIB line-final words (including 0ms `man(0)` or 68ms `call` /
            // 138ms `enough` right before a rest to the next line) using the line's own singing
            // pace so the last word doesn't flash past abruptly.
            if last
                && !repeated
                && let Some(next_word) = next
                && gap >= 250.0
            {
                let eff_pace = pace.unwrap_or(230.0);
                let weight = word_weight(length).max(vowel_groups(label) as f64 * 0.85);
                let estimate = eff_pace * weight;
                if duration < estimate * 0.60 {
                    let desired = (estimate * 1.15).clamp(180.0, 650.0);
                    let ceiling = next_word.start - 120.0;
                    let extended = (w.start + desired.round()).min(ceiling);
                    if extended > w.end {
                        actions.push((line_index, word_index, EndAction::Replace { end: extended, source: false }));
                        continue;
                    }
                }
            }
            if duration < 60.0 && next.is_some_and(|next| next.start - w.start >= 90.0) {
                actions.push((line_index, word_index, EndAction::Replace { end: w.start + 90.0, source: false }));
                continue;
            }
            if let Some(phrase) = phrase
                && !repeated
            {
                let beats = vowel_groups(label);
                if beats == 1 {
                    let end = (w.start + (phrase * word_weight(length)).round()).min(w.end);
                    actions.push((line_index, word_index, EndAction::Replace { end, source: true }));
                } else if beats == 2 && duration >= phrase * 2.5 {
                    let end = (w.start + (phrase * 2.0).round()).min(w.end);
                    actions.push((line_index, word_index, EndAction::Replace { end, source: true }));
                }
                continue;
            }
            if last && pace.is_some() && !repeated && (!next.is_some() || gap <= 250.0) {
                let pace = pace.unwrap_or(0.0);
                // Leave room for real holds in slow passages. In faster ones, ease toward the
                // estimate instead of jumping at a cutoff.
                if pace >= 320.0 {
                    continue;
                }
                let weight = word_weight(length).max(vowel_groups(label) as f64 * 0.85);
                let estimate = 160.0_f64.max(pace * weight);
                let excess = duration - estimate;
                if excess > 0.0 {
                    let knee = estimate * 0.42;
                    let limit = estimate + knee * (1.0 - (-excess / knee).exp());
                    let blend = ((320.0 - pace) / 65.0).min(1.0);
                    let shortened = duration + (limit - duration) * blend;
                    let end = (w.start + shortened.round()).min(w.end);
                    actions.push((line_index, word_index, EndAction::Replace { end, source: true }));
                }
                continue;
            }
            if !continuous || gap > 80.0 || (!repeated && !last) {
                continue;
            }
            let budget = 1350.0_f64.min((if repeated { 180.0 } else { 360.0 }) + 70.0 * length as f64);
            let excess = w.end - w.start - budget;
            if excess > 0.0 {
                let shortened = budget + 120.0 * (1.0 - (-excess / 120.0).exp());
                let end = (w.start + shortened.round()).min(w.end);
                actions.push((line_index, word_index, EndAction::Replace { end, source: true }));
            }
        }
    }

    for (line_index, word_index, action) in actions {
        let EndAction::Replace { end, source } = action;
        if let Some(word) = lines[line_index].words.as_mut().and_then(|words| words.get_mut(word_index)) {
            if !source {
                if end > word.end {
                    word.end = end;
                }
            } else if end < word.end {
                word.source_end = Some(word.end);
                word.end = end;
            }
        }
    }
}

/// LRCLIB sometimes has one LRC timestamp per call but groups or skips calls in the word file. Use
/// the finer transcript only for a matching refrain.
fn align_repeats(lines: &[Line], raw: &str) -> Vec<Line> {
    fn refrain(line: Option<&Line>) -> Option<String> {
        let line = line?;
        let words = line.words.as_ref()?;
        if words.len() < 3 || line.bg.is_some() {
            return None;
        }
        let label = label_of(&words[0].text);
        if !label.is_empty() && words.iter().all(|w| label_of(&w.text) == label) { Some(label) } else { None }
    }

    let cues = parse_lyrics(raw);
    let mut result = Vec::new();
    let mut i = 0usize;
    while i < lines.len() {
        let line = &lines[i];
        let label = refrain(Some(line));
        // A second voice can continue the refrain during a different lead line.
        let backing = if label.is_none() && line.bg.is_none() { i.checked_sub(1).and_then(|p| refrain(lines.get(p))) } else { None };
        let target = label
            .clone()
            .or_else(|| backing.filter(|backing| Some(backing.clone()) == i.checked_add(1).and_then(|n| refrain(lines.get(n)))));
        let Some(target) = target else {
            result.push(line.clone());
            i += 1;
            continue;
        };
        let first = i;
        while label.is_some() && refrain(lines.get(i + 1)) == label {
            i += 1;
        }
        let block = &lines[first..=i];
        let original: Vec<Word> = block.iter().flat_map(|line| line.words.clone().unwrap_or_default()).collect();
        let end = original.last().map_or(f64::INFINITY, |w| w.end).min(lines.get(i + 1).map_or(f64::INFINITY, |line| line.time));
        let mut calls: Vec<(f64, Vec<String>)> = Vec::new();
        let lower =
            (line.time - 200.0).max(first.checked_sub(1).and_then(|p| lines.get(p)).map_or(f64::NEG_INFINITY, |line| line.time) + 1.0);
        // Adjacent blocks share the same boundary so no call is used twice.
        let upper = if let Some(next) = lines.get(i + 1) { end.min(next.time - 200.0) } else { end };
        for cue in &cues {
            if cue.time < lower || cue.time >= upper {
                continue;
            }
            let parts: Vec<String> = cue.text.split_whitespace().map(str::to_string).collect();
            if !parts.iter().all(|part| label_of(part) == target) {
                continue;
            }
            if calls.last().is_none_or(|(time, _)| *time != cue.time) {
                calls.push((cue.time, parts));
            }
        }
        let count: usize = calls.iter().map(|(_, parts)| parts.len()).sum();
        let valid = calls.last().is_some()
            && calls.len() >= 3
            && (calls[0].0 - line.time).abs() <= 200.0
            && end - calls.last().map_or(end, |(time, _)| *time) <= 1500.0
            && if label.is_some() { count > original.len() } else { calls.first().is_some_and(|(time, _)| *time == line.time) };
        if !valid {
            result.extend(block.iter().cloned());
            i += 1;
            continue;
        }
        let mut words = Vec::new();
        for (j, (time, parts)) in calls.iter().enumerate() {
            // When a single cue contains two calls, only the first onset is known.
            let span = calls.get(j + 1).map_or(end, |(time, _)| *time) - time;
            let at = |k: usize| time + (span * k as f64 / parts.len() as f64).round();
            for (k, part) in parts.iter().enumerate() {
                words.push(Word::new(format!("{part} "), at(k), at(k + 1)));
            }
        }
        if label.is_none() {
            let mut with_bg = line.clone();
            with_bg.bg = Some(words);
            result.push(with_bg);
            i += 1;
            continue;
        }
        let size = (words.len() as f64 / (words.len() as f64 / 8.0).ceil()).ceil() as usize;
        for row_words in words.chunks(size.max(1)) {
            let text = row_words.iter().map(|w| w.text.as_str()).collect::<String>().trim().to_string();
            result.push(Line { time: row_words[0].start, text, words: Some(row_words.to_vec()), bg: None });
        }
        i += 1;
    }
    result
}

/// Lines from a source's word timing.
pub fn from_timed(timed: &[LyricLine], source: Option<LyricsSource>, raw: Option<&str>) -> Vec<Line> {
    let mut lines: Vec<Line> = timed
        .iter()
        .map(|line| {
            let words = to_words(&line.words);
            let bg = line.background.as_ref().filter(|bg| !bg.is_empty()).map(|bg| to_words(bg));
            let lead_text = words.iter().map(|w| w.text.as_str()).collect::<String>().trim().to_string();
            let text = if !lead_text.is_empty() {
                lead_text
            } else {
                bg.as_ref().map(|b| b.iter().map(|w| w.text.as_str()).collect::<String>().trim().to_string()).unwrap_or_default()
            };
            Line { time: line.start_ms, text, words: Some(words), bg }
        })
        .filter(|line| !line.text.is_empty())
        .collect();
    lines.sort_by(|a, b| a.time.total_cmp(&b.time));
    if source == Some(LyricsSource::Lrclib) {
        let mut aligned = raw.map_or_else(|| lines.clone(), |raw| align_repeats(&lines, raw));
        trim_padding(&mut aligned);
        aligned
    } else {
        lines
    }
}

/// Index of the last line at or before `position` (-1 before the first); `hint` is the previous
/// answer.
pub fn line_at(lines: &[Line], position: f64, hint: isize) -> isize {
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

/// The line to show next. Playing on, lines are taken one a frame, so two that start together are
/// each sung and handed off in turn rather than one being skipped as if seeked past. A seek, or the
/// first line shown, goes straight there.
pub fn step_line(target: isize, active: isize, playing: bool, jumped: bool) -> isize {
    if !playing || jumped || active < -1 || target <= active + 1 { target } else { active + 1 }
}
