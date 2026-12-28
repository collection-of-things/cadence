//! Local vocal rhythm: rapid passages and accented words, read once per track.

use super::lines::{Line, word_weight};
use std::collections::HashMap;

/// How a word is delivered.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Delivery {
    /// 0 for spacious passages, 1 for rapid ones.
    pub speed: f64,
    /// A word held longer than its neighbours, independent of absolute tempo.
    pub accent: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Voice {
    Lead,
    Background,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WordKey {
    pub line: usize,
    pub voice: Voice,
    pub word: usize,
}

pub type DeliveryMap = HashMap<WordKey, Delivery>;

fn unit(n: f64) -> f64 {
    n.clamp(0.0, 1.0)
}

fn median(samples: &mut [f64]) -> f64 {
    samples.sort_by(f64::total_cmp);
    let i = samples.len() >> 1;
    (samples[i] + samples[samples.len() - 1 - i]) / 2.0
}

/// Read the local vocal rhythm once, including across line breaks. A seek into a phrase gets the
/// same accents as playing through from the start. Lead and backing parts are measured separately.
pub fn lyric_delivery(lines: &[Line]) -> DeliveryMap {
    let mut out = DeliveryMap::new();
    for voice in [Voice::Lead, Voice::Background] {
        let indexed: Vec<(WordKey, super::lines::Word)> = lines
            .iter()
            .enumerate()
            .flat_map(|(line_index, line)| {
                let words = match voice {
                    Voice::Lead => line.words.as_ref(),
                    Voice::Background => line.bg.as_ref(),
                };
                words.into_iter().flat_map(move |words| {
                    words
                        .iter()
                        .cloned()
                        .enumerate()
                        .map(move |(word_index, word)| (WordKey { line: line_index, voice, word: word_index }, word))
                })
            })
            .collect();
        // Group syllable-split Apple Music tokens (`beau` + `ti` + `ful`) back into whole words
        // when measuring local pace & relative length, so syllable tracks aren't misread as rap.
        struct WholeWord {
            keys: Vec<WordKey>,
            start: f64,
            end: f64,
            letters: usize,
        }
        let mut grouped: Vec<WholeWord> = Vec::new();
        for (key, w) in indexed {
            let letters = w.text.chars().filter(|c| c.is_alphanumeric()).count();
            let continues_prev = grouped.last().is_some_and(|prev: &WholeWord| {
                // Same line, previous token had no trailing whitespace, and timestamps abut.
                prev.keys.last().is_some_and(|pk| pk.line == key.line) && (w.start - prev.end).abs() <= 60.0
            });
            let prev_ended_space = grouped.last().is_some()
                && lines
                    .get(key.line)
                    .and_then(|l| match voice {
                        Voice::Lead => l.words.as_ref(),
                        Voice::Background => l.bg.as_ref(),
                    })
                    .and_then(|ws| key.word.checked_sub(1).and_then(|pi| ws.get(pi)))
                    .is_some_and(|pw| pw.text.ends_with(char::is_whitespace));
            if continues_prev
                && !prev_ended_space
                && let Some(prev) = grouped.last_mut()
            {
                prev.keys.push(key);
                prev.end = prev.end.max(w.end);
                prev.letters += letters;
                continue;
            }
            grouped.push(WholeWord { keys: vec![key], start: w.start, end: w.end, letters });
        }

        let samples: Vec<f64> = grouped
            .iter()
            .map(|w| {
                let duration = w.end - w.start;
                if w.letters > 0 && duration >= 60.0 { duration / word_weight(w.letters) } else { 0.0 }
            })
            .collect();
        let mut last_accent = f64::NEG_INFINITY;
        for (i, w) in grouped.iter().enumerate() {
            let mut nearby = Vec::new();
            let mut intervals = Vec::new();
            let start = i.saturating_sub(4);
            let end = (i + 4).min(grouped.len().saturating_sub(1));
            for j in start..=end {
                if (grouped[j].start - w.start).abs() <= 2600.0 {
                    if j != i && samples[j] != 0.0 {
                        nearby.push(samples[j]);
                    }
                    if let Some(next) = grouped.get(j + 1) {
                        let interval = next.start - grouped[j].start;
                        if interval > 0.0 && interval < 1200.0 {
                            intervals.push(interval);
                        }
                    }
                }
            }
            let pace = if intervals.is_empty() { (w.end - w.start).max(380.0) } else { median(&mut intervals) };
            let speed = unit((380.0 - pace) / 220.0);
            let contrast = if nearby.len() >= 3 { samples[i] / median(&mut nearby) } else { 0.0 };
            let accent = if w.start >= last_accent && w.start - last_accent < 450.0 {
                0.0
            } else {
                unit((contrast - 1.35) / 0.95) * unit((w.end - w.start - 260.0) / 160.0)
            };
            if accent > 0.2 {
                last_accent = w.start;
            }
            for &key in &w.keys {
                out.insert(key, Delivery { speed, accent });
            }
        }
    }
    out
}
