//! LRCLIB's `lyricsfile`: a small YAML document with each line's words and their times. Only the
//! `lines` list is read, so this handles the subset LRCLIB writes (block lists, maps, plain and
//! quoted scalars) rather than pulling in a YAML library.

use cadence_protocol::{LyricLine, LyricWord};
use regex::Regex;
use std::sync::OnceLock;

fn double_escape(c: char) -> Option<char> {
    Some(match c {
        '0' => '\0',
        'a' => '\x07',
        'b' => '\x08',
        't' | '\t' => '\t',
        'n' => '\n',
        'v' => '\x0b',
        'f' => '\x0c',
        'r' => '\r',
        'e' => '\x1b',
        ' ' => ' ',
        '"' => '"',
        '/' => '/',
        '\\' => '\\',
        'N' => '\u{85}',
        '_' => '\u{a0}',
        'L' => '\u{2028}',
        'P' => '\u{2029}',
        _ => return None,
    })
}

/// Read the scalar that starts at `rows[at]` after the key. Quoted scalars may run onto later rows;
/// returns the value and the last row it used.
fn read_scalar(first: &str, rows: &[&str], at: usize) -> (String, usize) {
    let v = first.trim();
    let quote = v.chars().next();
    if quote != Some('\'') && quote != Some('"') {
        static COMMENT: OnceLock<Regex> = OnceLock::new();
        let comment = COMMENT.get_or_init(|| Regex::new(r"\s+#.*$").expect("static YAML comment regex is valid"));
        return (comment.replace(v, "").to_string(), at);
    }
    let quote = quote.unwrap_or('"');
    let mut out = String::new();
    let mut src = v.chars().skip(1).collect::<String>();
    let mut row = at;
    loop {
        let mut tight = false;
        let chars: Vec<char> = src.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if quote == '\'' && c == '\'' {
                if chars.get(i + 1) == Some(&'\'') {
                    out.push('\'');
                    i += 1;
                    i += 1;
                    continue;
                }
                return (out, row);
            }
            if quote == '"' && c == '"' {
                return (out, row);
            }
            if quote == '"' && c == '\\' {
                let Some(&e) = chars.get(i + 1) else {
                    // An escaped line break joins the rows with nothing between.
                    tight = true;
                    break;
                };
                let hex = match e {
                    'x' => 2,
                    'u' => 4,
                    'U' => 8,
                    _ => 0,
                };
                if hex > 0 {
                    let digits: String = chars.iter().skip(i + 2).take(hex).collect();
                    if digits.chars().count() == hex
                        && let Ok(cp) = u32::from_str_radix(&digits, 16)
                        && let Some(ch) = char::from_u32(cp)
                    {
                        out.push(ch);
                    }
                    i += 1 + hex;
                } else {
                    out.push(double_escape(e).unwrap_or(e));
                    i += 1;
                }
                i += 1;
                continue;
            }
            out.push(c);
            i += 1;
        }
        // Unclosed: the scalar folds onto the next row.
        row += 1;
        if row >= rows.len() {
            return (out, row - 1);
        }
        let next = rows[row].trim();
        if next.is_empty() {
            out.push('\n');
            src.clear();
            continue;
        }
        if !tight {
            while out.ends_with([' ', '\t']) {
                out.pop();
            }
            out.push(' ');
        }
        src = next.to_string();
    }
}

#[derive(Default)]
struct Partial {
    text: Option<String>,
    start_ms: Option<f64>,
    end_ms: Option<f64>,
}

fn ms(v: &str) -> Option<f64> {
    let n: f64 = v.parse().ok()?;
    (n.is_finite() && n >= 0.0).then(|| n.round())
}

fn set_field(target: &mut Partial, key: &str, value: String) {
    if key == "text" {
        target.text = Some(value);
    } else if key == "start_ms" {
        if let Some(n) = ms(&value) {
            target.start_ms = Some(n);
        }
    } else if key == "end_ms"
        && let Some(n) = ms(&value)
    {
        target.end_ms = Some(n);
    }
}

struct PartialLine {
    partial: Partial,
    words: Vec<Partial>,
}

/// Word-timed lines from a lyricsfile, or `None` unless every sung line has word timing (a half
/// word-timed song would switch styles mid-way).
pub fn parse_lyricsfile(src: &str) -> Option<Vec<LyricLine>> {
    let rows: Vec<&str> = src.split('\n').map(|row| row.strip_suffix('\r').unwrap_or(row)).collect();
    let mut lines: Vec<PartialLine> = Vec::new();
    let mut in_lines = false;
    let mut line_indent: isize = -1;
    let mut in_words = false;
    let mut current_line: Option<usize> = None;
    let mut current_word: Option<usize> = None;
    let mut i = 0;
    while i < rows.len() {
        let row = rows[i];
        if row.trim().is_empty() || row.trim_start().starts_with('#') {
            i += 1;
            continue;
        }
        if !row.starts_with(char::is_whitespace) && !row.starts_with("- ") {
            let trimmed = row.split('#').next().unwrap_or(row).trim_end();
            in_lines = trimmed == "lines:";
            current_line = None;
            current_word = None;
            i += 1;
            continue;
        }
        if !in_lines {
            i += 1;
            continue;
        }
        static FIELD: OnceLock<Regex> = OnceLock::new();
        let field = FIELD.get_or_init(|| Regex::new(r"^(\s*)(- +)?([A-Za-z_]+):(?:\s+(.*))?$").expect("static YAML field regex is valid"));
        let Some(m) = field.captures(row) else {
            i += 1;
            continue;
        };
        let indent = m.get(1).map_or(0, |x| x.as_str().len()) as isize;
        let dash = m.get(2).is_some();
        let key = m.get(3).map_or("", |x| x.as_str()).to_string();
        let first = m.get(4).map_or("", |x| x.as_str());
        let (value, last) = read_scalar(first, &rows, i);
        i = last;

        if dash && (line_indent < 0 || indent <= line_indent) {
            line_indent = indent;
            lines.push(PartialLine { partial: Partial::default(), words: Vec::new() });
            current_line = Some(lines.len() - 1);
            in_words = false;
            current_word = None;
        } else if dash && let Some(line_index) = current_line.filter(|_| in_words) {
            lines[line_index].words.push(Partial::default());
            current_word = Some(lines[line_index].words.len() - 1);
        }
        let Some(line_index) = current_line else {
            i += 1;
            continue;
        };
        // A line's own keys sit two past its dash; a word's sit deeper.
        let for_word = if dash { indent > line_indent } else { indent > line_indent + 2 };
        if for_word {
            if let Some(word_index) = current_word {
                set_field(&mut lines[line_index].words[word_index], &key, value);
            }
        } else {
            in_words = key == "words";
            if !in_words {
                current_word = None;
            }
            set_field(&mut lines[line_index].partial, &key, value);
        }
        i += 1;
    }

    let mut out = Vec::new();
    for (line_idx, line) in lines.iter().enumerate() {
        let next_line_start =
            lines.get(line_idx + 1).and_then(|next| next.partial.start_ms.or_else(|| next.words.first().and_then(|w| w.start_ms)));
        let mut words: Vec<LyricWord> = Vec::new();
        for (index, word) in line.words.iter().enumerate() {
            let raw_text = word.text.clone()?;
            let start_ms = word.start_ms?;
            let end_ms = word
                .end_ms
                .or_else(|| line.words.get(index + 1).and_then(|next| next.start_ms))
                .or(line.partial.end_ms)
                .or(next_line_start)
                .unwrap_or(start_ms);
            if raw_text.trim().is_empty() {
                if let Some(prev) = words.last_mut()
                    && !prev.text.ends_with(char::is_whitespace)
                {
                    prev.text.push(' ');
                }
                continue;
            }
            let text = if raw_text.starts_with(char::is_whitespace) {
                if let Some(prev) = words.last_mut()
                    && !prev.text.ends_with(char::is_whitespace)
                {
                    prev.text.push(' ');
                }
                raw_text.trim_start().to_string()
            } else {
                raw_text
            };
            words.push(LyricWord { text, start_ms, end_ms: end_ms.max(start_ms) });
        }
        let has_line_text = line.partial.text.as_deref().is_some_and(|text| !text.trim().is_empty());
        if !has_line_text && words.is_empty() {
            continue;
        }
        if words.is_empty() {
            return None;
        }
        out.push(LyricLine {
            start_ms: line.partial.start_ms.unwrap_or(words[0].start_ms),
            end_ms: line.partial.end_ms.unwrap_or(words.last().map_or(0.0, |w| w.end_ms)),
            words,
            background: None,
        });
    }
    (!out.is_empty()).then_some(out)
}
