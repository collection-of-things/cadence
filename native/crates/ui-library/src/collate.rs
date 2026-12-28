//! String ordering that follows JavaScript's `localeCompare` in the Latin English collation the
//! React app sorts with: base letters first (`a` < `á` only because the accent breaks the tie),
//! punctuation ignored unless the words are otherwise equal, lowercase before uppercase, digits
//! compared as characters (`a10` before `a2` because `1` < `2`).

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Ligatures and letters NFD does not decompose, expanded to their base letters.
fn base(c: char) -> &'static str {
    match c {
        'æ' | 'Æ' => "ae",
        'œ' | 'Œ' => "oe",
        'ß' => "ss",
        'ø' | 'Ø' => "o",
        'å' | 'Å' => "a",
        'ð' | 'Ð' => "d",
        'þ' | 'Þ' => "th",
        'ł' | 'Ł' => "l",
        'đ' | 'Đ' => "d",
        _ => "",
    }
}

fn significant(c: char) -> bool {
    c.is_alphanumeric()
}

/// Decompose into the three comparison levels of the Unicode collation order the V8 English
/// locale applies: primary base letters, secondary accents, tertiary case. Punctuation and
/// spaces fall out of all three and only break otherwise-exact ties, as they do in practice.
fn levels(text: &str) -> (Vec<char>, Vec<char>, Vec<bool>) {
    let mut primary = Vec::new();
    let mut secondary = Vec::new();
    let mut lowercase = Vec::new();
    for c in text.nfd() {
        if is_combining_mark(c) {
            secondary.push(c);
            continue;
        }
        if !significant(c) {
            continue;
        }
        let expanded = base(c);
        let chars: Vec<char> = if expanded.is_empty() { c.to_lowercase().collect() } else { expanded.chars().collect() };
        // A letter the expansion covers keeps its accent as a secondary mark when it had one
        // in the source; NFD strips it before we see it here, so `ø` adds a synthetic mark.
        if matches!(c, 'ø' | 'Ø') {
            secondary.push('\u{338}');
        }
        for lower in chars {
            primary.push(lower);
            lowercase.push(c.is_lowercase());
        }
    }
    (primary, secondary, lowercase)
}

fn compare_levels(a: &str, b: &str) -> std::cmp::Ordering {
    let (ap, asc, al) = levels(a);
    let (bp, bsc, bl) = levels(b);
    ap.cmp(&bp)
        .then_with(|| asc.cmp(&bsc))
        // Lowercase sorts before uppercase at the tertiary level.
        .then_with(|| al.iter().map(|l| !l).cmp(bl.iter().map(|l| !l)))
}

/// Compare as `a.localeCompare(b)` does in the React app's lists.
pub fn locale_compare(a: &str, b: &str) -> std::cmp::Ordering {
    compare_levels(a, b).then_with(|| {
        // With the letters equal, the punctuation and spacing that levels ignore decide, read
        // off the original text. Byte order matches code point order for what remains.
        let strip = |s: &str| s.chars().filter(|c| !is_combining_mark(*c)).collect::<String>();
        strip(a).cmp(&strip(b)).then_with(|| a.cmp(b))
    })
}

/// Case-insensitive substring match, as the album filter's `toLowerCase().includes` does.
pub fn contains_caseless(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack.to_lowercase().contains(&needle.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(mut items: Vec<&str>) -> Vec<&str> {
        items.sort_by(|a, b| locale_compare(a, b));
        items
    }

    #[test]
    fn base_letters_before_accents() {
        assert_eq!(locale_compare("e", "é"), std::cmp::Ordering::Less);
        assert_eq!(locale_compare("z", "ä"), std::cmp::Ordering::Greater);
        // An accent is a secondary difference: a primary letter further in still decides first,
        // so "échelle" orders before "echo" exactly as `localeCompare` sorts it in V8.
        assert_eq!(sorted(vec!["egg", "echo", "échelle"]), vec!["échelle", "echo", "egg"]);
    }

    #[test]
    fn ligatures_expand() {
        assert_eq!(locale_compare("æon", "af"), std::cmp::Ordering::Less);
        assert_eq!(locale_compare("æon", "ad"), std::cmp::Ordering::Greater);
    }

    #[test]
    fn punctuation_decides_only_ties() {
        assert_eq!(locale_compare("a-a", "aa"), std::cmp::Ordering::Less);
        assert_eq!(locale_compare("ab", "a-b"), std::cmp::Ordering::Greater);
        assert_eq!(locale_compare("a", "a-"), std::cmp::Ordering::Less);
        assert_eq!(locale_compare("a a", "aa"), std::cmp::Ordering::Less);
        // Words that differ in a letter never consult punctuation.
        assert_eq!(locale_compare("a-z", "ab"), std::cmp::Ordering::Greater);
    }

    #[test]
    fn digits_compare_as_characters() {
        assert_eq!(locale_compare("a10", "a2"), std::cmp::Ordering::Less);
        assert_eq!(locale_compare("a1", "aa"), std::cmp::Ordering::Less);
        assert_eq!(sorted(vec!["track10", "track2", "track1"]), vec!["track1", "track10", "track2"]);
    }

    #[test]
    fn case_is_a_tiebreak() {
        assert_eq!(locale_compare("apple", "Apple"), std::cmp::Ordering::Less);
        assert_eq!(sorted(vec!["Banana", "apple", "Apricot"]), vec!["apple", "Apricot", "Banana"]);
    }

    #[test]
    fn caseless_contains() {
        assert!(contains_caseless("Björk Greatest", "GREATEST"));
        assert!(contains_caseless("abc", ""));
        assert!(!contains_caseless("abc", "abcd"));
    }
}
