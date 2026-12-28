//! Where every word and letter of a lyric line sits.
//!
//! A line is drawn two ways: as one text per row while it waits or has been sung, and as a box per
//! letter while it is sung. Both come from the same shaped rows, so switching between them moves
//! nothing. Text is measured once per track, width and size, here.

use std::ops::Range;
use std::rc::Rc;

use cadence_lyrics::timing::{LetterBox, Line, SungUnit, UnitMeasure, Word, is_rtl, sung_groups};
use cadence_ui::tokens::{FW_BOLD, FW_SEMIBOLD, font};
use rune::TextStyle;
use rune::text::{RichLayoutOptions, measure_byte_x_with};

pub const TEXT_UNITS: f32 = 1.25;
pub fn text_style(mut font: TextStyle) -> TextStyle {
    font.size *= TEXT_UNITS;
    font.line_height *= TEXT_UNITS;
    font.tracking *= TEXT_UNITS;
    font
}
const LINE_HEIGHT: f32 = 1.2;
const TRACKING_EM: f32 = -0.01;
/// Backing vocals: a smaller row under the lead.
const BACKING_SIZE: f32 = 0.66;
const BACKING_GAP_EM: f32 = 0.2;

/// Blink stores nonnegative CSS lengths in 1/64 px layout units. Quantise
/// each box before stacking rows so fractional leading cannot accumulate.
pub fn css_px(value: f32) -> f32 {
    (value * 64.0).floor() / 64.0
}

/// The type of a line, or of its backing vocals.
pub fn style(size: f32, backing: bool) -> TextStyle {
    let (px, weight) = if backing { (size * BACKING_SIZE, FW_SEMIBOLD) } else { (size, FW_BOLD) };
    TextStyle {
        family: font::LYRICS,
        line_height: css_px(px * LINE_HEIGHT),
        // Backing vocals inherit the line's computed spacing.
        tracking: size * TRACKING_EM,
        ..TextStyle::new(px, weight)
    }
}

/// One visual row of a line.
#[derive(Clone, Debug)]
pub struct Row {
    pub text: Rc<str>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub backing: bool,
}

/// One letter, or a whole word its script cannot split, in the line's own points.
#[derive(Clone, Debug)]
pub struct Glyph {
    pub text: Rc<str>,
    pub row: usize,
    pub x: f32,
    pub w: f32,
    /// One letter of a word, which musical accents may lift; not a whole word or phrase.
    pub split: bool,
    /// Reading direction of this glyph's word unit (may differ from line direction on mixed lines).
    pub rtl: bool,
}

#[derive(Clone, Debug, Default)]
pub struct LineLayout {
    pub rows: Vec<Row>,
    /// In the order the timeline numbers its targets. Empty for a line without word timing.
    pub glyphs: Vec<Glyph>,
    /// The glyphs of each word unit, in the timeline's order.
    units: Vec<Range<usize>>,
    /// Of the text alone, without the line's padding.
    pub height: f32,
    pub rtl: bool,
}

impl LineLayout {
    pub fn new(line: &Line, width: f32, size: f32) -> Self {
        let mut out = Self { rtl: is_rtl(&line.text), ..Self::default() };
        match &line.words {
            Some(words) => out.push_words(words, width, size, false),
            None => out.push_text(&line.text, width, size),
        }
        if let Some(backing) = line.bg.as_deref().filter(|bg| !bg.is_empty()) {
            out.height += size * BACKING_SIZE * BACKING_GAP_EM;
            out.push_words(backing, width, size, true);
        }
        out
    }

    /// Move every row, with its letters, to the middle of `width`.
    pub fn centre(&mut self, width: f32) {
        let shifts: Vec<f32> = self.rows.iter().map(|row| (width - row.w) / 2.0 - row.x).collect();
        for (row, shift) in self.rows.iter_mut().zip(&shifts) {
            row.x += shift;
        }
        for glyph in &mut self.glyphs {
            glyph.x += shifts[glyph.row];
        }
    }

    /// Which word unit a glyph belongs to, in the timeline's order.
    pub fn word_of_glyph(&self, glyph: usize) -> usize {
        self.units.iter().position(|unit| unit.contains(&glyph)).unwrap_or(0)
    }

    /// What the timeline needs to time a unit's fill.
    pub fn measure(&self, unit_index: usize, size: f32) -> UnitMeasure {
        let Some(range) = self.units.get(unit_index) else { return UnitMeasure::default() };
        let glyphs = &self.glyphs[range.clone()];
        let backing = glyphs.first().is_some_and(|g| self.rows[g.row].backing);
        let mut boxes: Vec<_> = glyphs.iter().map(|g| LetterBox::new(f64::from(g.x), f64::from(g.w))).collect();
        // Adjacent units may be on different wrapped rows or in another voice.
        let gap = |a: &Glyph, b: &Glyph| (a.row == b.row).then(|| f64::from((a.x - b.x - b.w).max(b.x - a.x - a.w).max(0.0)));
        if let Some(first) = boxes.first_mut() {
            first.gaps[0] = range.start.checked_sub(1).and_then(|i| gap(&self.glyphs[i], &glyphs[0]));
        }
        if let Some(last) = boxes.last_mut() {
            last.gaps[1] = self.glyphs.get(range.end).and_then(|next| gap(&glyphs[glyphs.len() - 1], next));
        }
        UnitMeasure { font_px: f64::from(style(size, backing).size), boxes }
    }

    fn push_row(&mut self, text: String, width: f32, style: TextStyle, backing: bool) -> usize {
        let w = x_at(&text, text.len(), style).max(x_at(&text, 0, style));
        let x = if self.rtl { (width - w).max(0.0) } else { 0.0 };
        self.rows.push(Row { text: text.into(), x, y: self.height, w, backing });
        self.height += style.line_height;
        self.rows.len() - 1
    }

    fn push_text(&mut self, text: &str, width: f32, size: f32) {
        let style = style(size, false);
        let text = text.trim();
        let atoms = atoms_of_text(text);
        for row in break_rows(text, &atoms, width, style) {
            let bytes = atoms[row.start].start..atoms[row.end - 1].end;
            self.push_row(text[bytes].to_owned(), width, style, false);
        }
        if text.is_empty() {
            self.height += style.line_height;
        }
    }

    fn push_words(&mut self, words: &[Word], width: f32, size: f32, backing: bool) {
        let style = style(size, backing);
        let groups = sung_groups(words);
        // Where each piece that must stay whole sits in the line's text, and the units in it.
        let mut text = String::new();
        let mut atoms: Vec<Range<usize>> = Vec::new();
        let mut units: Vec<(SungUnit, Range<usize>)> = Vec::new();
        for group in groups {
            let start = text.len();
            let mut end = start;
            let mut wraps = false;
            for unit in group {
                let at = text.len();
                text.push_str(&unit.body);
                end = text.len();
                text.push_str(&unit.space);
                wraps |= unit.wrap;
                units.push((unit, at..end));
            }
            if wraps {
                // A whole unspaced phrase under one timestamp breaks between any two characters.
                let body = &text[start..end];
                atoms.extend(graphemes(body).map(|r| start + r.start..start + r.end));
            } else {
                atoms.push(start..end);
            }
        }
        let first_row = self.rows.len();
        let mut spans: Vec<Range<usize>> = Vec::new();
        let long = split_long(&text, atoms, width, style);
        for row in break_rows(&text, &long, width, style) {
            let bytes = long[row.start].start..long[row.end - 1].end;
            self.push_row(text[bytes.clone()].to_owned(), width, style, backing);
            spans.push(bytes);
        }
        for (unit, bytes) in units {
            let start = self.glyphs.len();
            let mut at = bytes.start;
            let whole = [unit.body.clone()];
            let split = unit.letters.is_some() && !unit.wrap;
            for letter in unit.letters.as_deref().unwrap_or(&whole) {
                let end = at + letter.len();
                let index = spans.iter().rposition(|span| span.start <= at).unwrap_or(0);
                let (row, base) = (first_row + index, spans[index].start);
                let shaped = self.rows[row].text.clone();
                let from = at.saturating_sub(base).min(shaped.len());
                let to = end.saturating_sub(base).min(shaped.len());
                let (a, b) = (x_at(&shaped, from, style), x_at(&shaped, to, style));
                self.glyphs.push(Glyph {
                    text: letter.as_str().into(),
                    row,
                    x: self.rows[row].x + a.min(b),
                    w: (b - a).abs(),
                    split,
                    rtl: unit.rtl,
                });
                at = end;
            }
            self.units.push(start..self.glyphs.len());
        }
    }
}

/// Chromium suppresses letter spacing within cursively joined Arabic words.
/// Keep tracking on spaces between those words and on non-cursive runs.
pub fn for_script(text: &str, mut style: TextStyle) -> TextStyle {
    if text
        .chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(|c| matches!(c, '\u{0600}'..='\u{06ff}' | '\u{0750}'..='\u{077f}' | '\u{08a0}'..='\u{08ff}'))
    {
        style.tracking = 0.0;
    }
    style
}

/// The caret's x before byte `at`, as the row is drawn.
fn x_at(text: &str, at: usize, style: TextStyle) -> f32 {
    let at = at.min(text.len());
    let shaped = for_script(text, style);
    let spacing = if shaped.tracking != style.tracking { text[at..].matches(' ').count() as f32 * style.tracking } else { 0.0 };
    measure_byte_x_with(text, at, text_style(shaped), RichLayoutOptions::default()) / TEXT_UNITS + spacing
}

fn graphemes(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    use unicode_segmentation::UnicodeSegmentation;
    text.grapheme_indices(true).map(|(at, g)| at..at + g.len())
}

fn unspaced(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}')
}

/// Closing punctuation never starts a row.
fn holds_on(c: char) -> bool {
    matches!(c, '、' | '。' | '，' | '．' | '！' | '？' | '」' | '』' | '）' | 'ー' | '…' | ',' | '.' | '!' | '?' | ')')
}

/// The pieces of a plain line that stay whole: its words, and each character of Chinese or
/// Japanese text.
fn atoms_of_text(text: &str) -> Vec<Range<usize>> {
    let mut atoms: Vec<Range<usize>> = Vec::new();
    let mut open = false;
    for piece in graphemes(text) {
        let first = text[piece.clone()].chars().next().unwrap_or(' ');
        if first.is_whitespace() {
            open = false;
            continue;
        }
        let alone = unspaced(first);
        let after_letter = text[..piece.start].ends_with(char::is_alphanumeric);
        match atoms.last_mut() {
            Some(last) if last.end == piece.start && (holds_on(first) || (open && !alone)) => last.end = piece.end,
            _ => atoms.push(piece),
        }
        // A row may end after a Chinese or Japanese character, or a hyphen inside a word.
        open = !alone && !(first == '-' && after_letter);
    }
    atoms
}

/// A piece too wide for the column breaks anywhere.
fn split_long(text: &str, atoms: Vec<Range<usize>>, width: f32, style: TextStyle) -> Vec<Range<usize>> {
    let mut out = Vec::with_capacity(atoms.len());
    for atom in atoms {
        if (x_at(text, atom.end, style) - x_at(text, atom.start, style)).abs() <= width {
            out.push(atom);
        } else {
            out.extend(graphemes(&text[atom.clone()]).map(|r| atom.start + r.start..atom.start + r.end));
        }
    }
    out
}

/// `text` in as few as `most` rows at the largest size, no larger than `largest`, that keeps every
/// word whole and the rows within `width` and `height`. A text too long for even the smallest size
/// has the rest of its words in its last row.
pub fn rows_that_fit(text: &str, width: f32, height: f32, largest: f32, most: usize) -> (f32, Vec<String>) {
    const SMALLEST: f32 = 26.0;
    let text = text.trim();
    let atoms = atoms_of_text(text);
    let mut size = largest.max(SMALLEST);
    loop {
        let style = style(size, false);
        let whole = atoms.iter().all(|atom| (x_at(text, atom.end, style) - x_at(text, atom.start, style)).abs() <= width);
        let rows = break_rows(text, &atoms, width, style);
        let fits = whole && rows.len() <= most && rows.len() as f32 * size <= height;
        if fits || size <= SMALLEST {
            let last = rows.len().min(most);
            let words = rows.iter().take(last).enumerate().map(|(index, row)| {
                let end = if index + 1 == last { text.len() } else { atoms[row.end - 1].end };
                text[atoms[row.start].start..end].to_owned()
            });
            return (size, words.collect());
        }
        size = (size * 0.93).max(SMALLEST);
    }
}

/// Rows as ranges of `atoms`, no wider than `width` and as even as `text-wrap: balance` makes them.
fn break_rows(text: &str, atoms: &[Range<usize>], width: f32, style: TextStyle) -> Vec<Range<usize>> {
    if atoms.is_empty() {
        return Vec::new();
    }
    let edges: Vec<(f32, f32)> = atoms
        .iter()
        .map(|atom| {
            let (a, b) = (x_at(text, atom.start, style), x_at(text, atom.end, style));
            (a, b)
        })
        .collect();
    let greedy = |limit: f32| {
        let mut rows: Vec<Range<usize>> = Vec::new();
        let mut start = 0;
        for i in 1..=edges.len() {
            if i == edges.len() || ((edges[i].1 - edges[start].0).abs() > limit && i > start) {
                rows.push(start..i);
                start = i;
            }
        }
        rows
    };
    let rows = greedy(width);
    if rows.len() < 2 {
        return rows;
    }
    let count = rows.len();
    let (mut low, mut high) = (0.0, width);
    while high - low > 1.0 {
        let middle = (low + high) / 2.0;
        // A row that is one piece can be wider than the limit, which would hide an overflow here.
        let fits = |row: &Range<usize>| (edges[row.end - 1].1 - edges[row.start].0).abs() <= middle;
        let tried = greedy(middle);
        if tried.len() == count && tried.iter().all(fits) { high = middle } else { low = middle }
    }
    greedy(high)
}

#[cfg(test)]
mod tests {
    use std::sync::Once;

    use super::*;

    const SIZE: f32 = 20.0;

    fn load_fonts() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let spec = rune::AppSpec {
                fonts: cadence_ui::tokens::FONTS,
                families: cadence_ui::tokens::FAMILIES,
                ..rune::AppSpec::without_init("layout-test", (100.0, 100.0), |_: &(), _| rune::el())
            };
            let _ = spec.with_state(()).headless_runtime((100.0, 100.0), rune::Env::new(true, 1.0));
        });
    }

    fn rows(layout: &LineLayout) -> Vec<&str> {
        layout.rows.iter().map(|r| &*r.text).collect()
    }

    fn plain(text: &str, width: f32) -> LineLayout {
        load_fonts();
        LineLayout::new(&Line { time: 0.0, text: text.into(), words: None, bg: None }, width, SIZE)
    }

    fn timed(words: &[&str], backing: &[&str], width: f32) -> LineLayout {
        load_fonts();
        let list = |words: &[&str]| {
            words.iter().enumerate().map(|(i, w)| Word::new(*w, i as f64 * 100.0, i as f64 * 100.0 + 90.0)).collect::<Vec<_>>()
        };
        let bg = (!backing.is_empty()).then(|| list(backing));
        LineLayout::new(&Line { time: 0.0, text: words.concat(), words: Some(list(words)), bg }, width, SIZE)
    }

    #[test]
    fn rows_come_out_even() {
        assert_eq!(rows(&plain("Press L", 240.0)), ["Press L"]);
        let two = plain("Lyrics scroll with the song, line by line", 240.0);
        assert_eq!(rows(&two), ["Lyrics scroll with", "the song, line by line"]);
        assert_eq!(two.height, 48.0);
        assert!(two.rows.iter().all(|r| r.w <= 240.0));
    }

    #[test]
    fn a_word_wider_than_the_column_breaks() {
        let layout = timed(&["Supercalifragilisticexpialidociousandthensome"], &[], 120.0);
        assert!(layout.rows.len() > 2);
        assert!(layout.rows.iter().all(|r| r.w <= 121.0), "{:?}", layout.rows);
        assert_eq!(rows(&layout).concat(), "Supercalifragilisticexpialidociousandthensome");
    }

    #[test]
    fn unspaced_text_breaks_between_characters_but_not_before_a_full_stop() {
        let layout = plain("夜に駆ける月の光の中で踊る長い長いタイトル。", 120.0);
        assert!(layout.rows.len() > 1);
        assert!(layout.rows.iter().all(|r| !r.text.starts_with('。')));
    }

    #[test]
    fn letters_sit_where_the_row_draws_them() {
        let layout = timed(&["Numbers ", "in ", "the ", "rain"], &["(the ", "rain)"], 300.0);
        assert_eq!(layout.glyphs.len(), "Numbersintherain(therain)".len());
        let lead: Vec<_> = layout.glyphs.iter().filter(|g| g.row == 0).collect();
        for pair in lead.windows(2) {
            assert!(pair[1].x >= pair[0].x + pair[0].w - 1.5, "{pair:?}");
        }
        let last = lead.last().expect("letters");
        assert!((last.x + last.w - layout.rows[0].w).abs() < 0.1);
        assert!(layout.rows[1].backing && layout.rows[1].y > 24.0);
        assert_eq!(layout.measure(0, SIZE).boxes.len(), 7);
        assert!((layout.measure(4, SIZE).font_px - 13.2).abs() < 0.01);
    }

    #[test]
    fn right_to_left_lines_hang_from_the_right() {
        let layout = timed(&["שלום ", "עולם"], &[], 300.0);
        assert!(layout.rtl);
        let row = &layout.rows[0];
        assert!((row.x + row.w - 300.0).abs() < 0.1);
        assert_eq!(layout.glyphs.len(), 2, "words of this script stay whole");
        assert!(layout.glyphs[0].x > layout.glyphs[1].x, "the first word is on the right");
    }
}
