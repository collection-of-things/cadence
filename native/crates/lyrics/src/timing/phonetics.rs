//! Phonetic syllable, digraph, silent-letter, and lexical-stress model for intra-word lyric pacing.
//!
//! Pure, deterministic, zero-allocation-per-frame (computed once per word at timeline build time).
//! Designed from acoustic phonetics (Klatt/Sundberg) across Latin scripts (English, Romance,
//! Germanic), Greek/Cyrillic, Korean Hangul, Japanese Kana, and Chinese Hanzi.

use unicode_normalization::UnicodeNormalization;

use super::word::{Sound, sound_of};

/// Acoustic role of a single grapheme inside a split word.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LetterPlan {
    /// Base sound class exposed on `LetterSweep`.
    pub sound: Sound,
    /// Syllable index for voiced vowel/mora letters; `None` for consonants/silent/marks.
    pub syllable: Option<usize>,
    /// Nominal unstretched duration in milliseconds for non-vowel letters (0 for outer punctuation).
    pub base_ms: f64,
    /// Relative share within its syllable's vowel nucleus (for multi-letter vowel teams / yōon).
    pub vowel_weight: f64,
    /// Whether this letter is a silent orthographic letter (e.g. `gh` in `night`, silent `e`).
    pub silent_letter: bool,
    /// Whether this letter is interior punctuation (`don't`, `co-op`).
    pub inner_mark: bool,
}

/// Planned syllable structure for one word.
#[derive(Clone, Debug)]
pub struct WordPhonetics {
    pub letters: Vec<LetterPlan>,
    pub syllable_count: usize,
    /// Index of the primary stressed syllable (`0..syllable_count`).
    pub primary_syllable: usize,
    /// Speech-rate relative weight per syllable.
    pub speech_weights: Vec<f64>,
    /// Held-note stretch weight per syllable (sums to 1.0 when `syllable_count > 0`).
    pub hold_weights: Vec<f64>,
    /// Inclusive letter index span `(start, end)` of the syllable that carries the hold/sustain.
    pub sustain_span: Option<(usize, usize)>,
}

/// Nominal duration of a single spoken consonant phoneme slot (ms).
const CONSONANT_SLOT_MS: f64 = 56.0;
/// Nominal duration of a silent orthographic letter so the sweep glides seamlessly (ms).
const SILENT_LETTER_MS: f64 = 15.0;
/// Nominal duration of an interior mark (`don't`, `co-op`) (ms).
const INNER_MARK_MS: f64 = 22.0;

fn is_hangul_syllable(ch: char) -> bool {
    ('\u{AC00}'..='\u{D7A3}').contains(&ch)
}

fn is_kana(ch: char) -> bool {
    ('\u{3040}'..='\u{309F}').contains(&ch) || ('\u{30A0}'..='\u{30FF}').contains(&ch)
}

fn is_small_yoon(ch: char) -> bool {
    matches!(
        ch,
        'ゃ' | 'ゅ' | 'ょ' | 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'ゎ' | 'ャ' | 'ュ' | 'ョ' | 'ァ' | 'ィ' | 'ゥ' | 'ェ' | 'ォ' | 'ヮ'
    )
}

fn is_sokuon(ch: char) -> bool {
    matches!(ch, 'っ' | 'ッ')
}

fn is_choonpu(ch: char) -> bool {
    ch == 'ー'
}

fn is_hanzi(ch: char) -> bool {
    matches!(ch, '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{3FFFF}')
}

fn is_cjk_syllabic(ch: char) -> bool {
    is_hangul_syllable(ch) || is_kana(ch) || is_hanzi(ch)
}

fn base_ascii(letter: &str) -> Option<char> {
    let ch = letter.nfd().next()?.to_ascii_lowercase();
    ch.is_ascii_alphabetic().then_some(ch)
}

/// Whether the grapheme carries an explicit stress/quality diacritic (acute, circumflex, grave)
/// common in Spanish, French, Portuguese, and Italian (`música`, `corazón`, `rêve`, `café`).
fn has_stress_accent(letter: &str) -> bool {
    letter.nfd().skip(1).any(|c| matches!(c, '\u{0300}' | '\u{0301}' | '\u{0302}'))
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
        "maybe",
        "acme",
        "adobe",
        "forte",
        "latte",
        "posse",
        "psyche",
        "simile",
        "vigilante",
    ]
}

fn french_word_hint(letters: &[&str], word_lower: &str) -> bool {
    const FRENCH_COMMON: &[&str] = &[
        "reve", "rêve", "ensemble", "aime", "je", "une", "comme", "monde", "encore", "toujours", "jamais", "lumiere", "lumière", "etoile",
        "étoile", "coeur", "cœur", "terre", "vie", "nuit", "jour", "temps", "sans", "avec", "dans", "pour", "mais", "tout", "rien", "plus",
        "etre", "être", "faire", "dire", "voir", "prendre", "donne", "belle", "triste", "seule", "ombre", "flamme", "silence", "danse",
    ];
    if FRENCH_COMMON.contains(&word_lower) {
        return true;
    }
    // Circumflex/grave/cedilla/oe ligature strongly indicate French when not English.
    letters
        .iter()
        .any(|l| l.chars().any(|c| matches!(c, 'ê' | 'è' | 'à' | 'ç' | 'œ' | 'â' | 'î' | 'ô' | 'û' | 'ù' | 'Ê' | 'È' | 'À' | 'Ç' | 'Œ')))
}

fn is_silent_medial_e_english(ascii: &[Option<char>], i: usize) -> bool {
    if ascii.get(i).copied().flatten() != Some('e') || i < 2 || i + 2 >= ascii.len() {
        return false;
    }
    let word: String = ascii.iter().filter_map(|c| *c).collect();
    // Syncopated `ev(e)ry*` (`everything`, `everyone`, `everywhere`, `everybody`, `everyday`).
    if word.starts_with("every") && ascii[..=i].iter().filter(|c| c.is_some()).count() == 3 {
        return true;
    }
    // Compound roots with silent stem-final `e` (`somebody`, `something`, `somewhere`, `someone`,
    // `everything`, `everyone`, `everywhere`, `lonely`, `lovely`, `careful`, `hopeful`, `peaceful`,
    // `graceful`, `timeless`, `nameless`, `movement`, `statement`, `basement`, `pavement`, `safely`,
    // `barely`, `surely`, `purely`, `widely`, `nicely`, `wisely`, `closely`, `entirely`, `completely`).
    const PREFIXES: &[&str] = &[
        "some", "every", "lone", "love", "care", "hope", "peace", "grace", "time", "name", "move", "state", "base", "pave", "safe", "bare",
        "sure", "pure", "wide", "nice", "wise", "close", "entire", "complete", "live", "life", "home", "fire", "make", "take", "wake",
        "shake", "break", "stone", "shine", "smile", "white", "blue", "true", "free", "side", "ride", "hide", "fade", "late", "fine",
        "line", "mine", "nine", "bone", "tone", "zone", "save", "wave", "brave", "grave", "use", "fuse", "taste", "waste", "place",
        "space", "grace", "face", "race", "pace", "change", "strange", "sense", "dance", "chance", "glimpse",
    ];
    const SUFFIXES: &[&str] = &[
        "body", "thing", "where", "one", "ly", "ful", "less", "ness", "ment", "time", "side", "way", "day", "man", "men", "ward", "wise",
        "work", "land", "light", "line", "long", "town", "mate", "ship", "hood", "craft", "scape", "burst", "stone", "born", "bound",
        "beat", "break", "down", "back", "out", "in",
    ];
    let left_len = ascii[..=i].iter().filter(|c| c.is_some()).count();
    if left_len < 3 || left_len >= word.len() {
        return false;
    }
    let (left, right) = word.split_at(left_len);
    PREFIXES.contains(&left) && SUFFIXES.iter().any(|s| right.starts_with(s))
}

fn is_english_digraph(a: char, b: char) -> bool {
    matches!(
        (a, b),
        ('t', 'h') | ('s', 'h') | ('c', 'h') | ('p', 'h') | ('n', 'g') | ('c', 'k') | ('w', 'h') | ('q', 'u') | ('d', 'g') | ('g', 'h')
    ) || a == b
}

/// Whether two adjacent Latin vowels belong to separate syllables (hiatus) rather than one diphthong.
fn is_vowel_hiatus(a: char, b: char, next_after: Option<char>, english: bool) -> bool {
    if !english {
        // In Romance languages, pairs of strong vowels (`a, e, o`) are separate syllables (`po-e-ma`, `ca-er`).
        let strong = |c: char| matches!(c, 'a' | 'e' | 'o');
        return strong(a) && strong(b);
    }
    match (a, b) {
        ('i', 'a') | ('i', 'o') | ('u', 'a') => true,
        // `happier`, `quiet`, `client`, `society` vs `piece`/`field`/`friend`/`believe`/`die`/`tie`.
        ('i', 'e') => matches!(next_after, Some('r') | Some('s') | Some('t') | Some('n')),
        // `going`, `doing`, `poet` vs `point`/`voice`/`join`.
        ('o', 'i') => next_after == Some('n') && false, // handled with word suffix below
        ('o', 'e') => matches!(next_after, Some('t') | Some('m') | Some('r')),
        ('e', 'a') => false,
        ('a', 'o') | ('e', 'o') => next_after != Some('p'), // `people` is 1 syl; `neon`/`leo` is 2
        ('u', 'o') | ('i', 'u') | ('y', 'i') | ('y', 'o') | ('y', 'a') | ('y', 'e') => true,
        _ => false,
    }
}

/// Analyze a split word's letters into phonetic roles, syllable structure, and stress weights.
pub fn analyze_word(letters: &[&str], word_lower: &str, english: bool) -> WordPhonetics {
    let n = letters.len();
    if n == 0 {
        return WordPhonetics {
            letters: Vec::new(),
            syllable_count: 0,
            primary_syllable: 0,
            speech_weights: Vec::new(),
            hold_weights: Vec::new(),
            sustain_span: None,
        };
    }

    // Detect CJK / Korean words (every syllabic char is its own voiced syllable).
    let has_cjk = letters.iter().any(|l| l.chars().next().is_some_and(is_cjk_syllabic));
    if has_cjk {
        return analyze_cjk_word(letters);
    }

    let first_sound = letters.iter().position(|ch| sound_of(ch, false) != Sound::Silent).unwrap_or(0);
    let mut last_sound = n.saturating_sub(1);
    while last_sound > first_sound && sound_of(letters[last_sound], false) == Sound::Silent {
        last_sound -= 1;
    }

    let ascii: Vec<Option<char>> = letters.iter().map(|l| base_ascii(l)).collect();
    let french = !english && french_word_hint(letters, word_lower);
    let silent_e_lang = english || french;

    // 1. Initial sound classification (marks/whitespace vs vowel vs consonant).
    let mut base_sound: Vec<Sound> = letters.iter().enumerate().map(|(i, ch)| sound_of(ch, i == first_sound)).collect();
    let mut silent_flags = vec![false; n];
    let mut inner_marks = vec![false; n];

    for i in 0..n {
        if base_sound[i] == Sound::Silent && i > first_sound && i < last_sound {
            inner_marks[i] = true;
        }
    }

    // 2. Detect silent orthographic letters!
    if silent_e_lang && last_sound > first_sound {
        // Silent final `e` (English & French, unless accented `é/è/ê` or in `sung_e_words`).
        let last_is_plain_e = ascii[last_sound] == Some('e') && !has_stress_accent(letters[last_sound]);
        let y_glide = last_sound > 2
            && base_sound[last_sound - 2] == Sound::Vowel
            && base_sound[last_sound - 3] == Sound::Vowel
            && ascii[last_sound - 2] == Some('y');
        if last_is_plain_e
            && !sung_e_words().contains(&word_lower)
            && last_sound > 1
            && base_sound[last_sound - 1] == Sound::Consonant
            && base_sound[..last_sound - 1].contains(&Sound::Vowel)
            && !y_glide
        {
            // Keep `-le` syllabic in `little`/`table`/`people` only as a weak final syllable?
            // Actually in `ensemble`/`people`/`little`, `-le` IS a light syllable (`l` syllabic),
            // while final `e` itself is silent.
            silent_flags[last_sound] = true;
            base_sound[last_sound] = Sound::Consonant;
        }

        // English silent `-ed` / `-es` vowel (`loved`, `times`, `changes` keeps `-es`).
        if english && last_sound >= 3 && ascii[last_sound - 1] == Some('e') && !has_stress_accent(letters[last_sound - 1]) {
            let tail_c = ascii[last_sound];
            let prev_c = ascii[last_sound - 2];
            let earlier_vowel = base_sound[..last_sound - 2].contains(&Sound::Vowel);
            let silent_ed = tail_c == Some('d') && !matches!(prev_c, Some('t') | Some('d'));
            let prev2 = last_sound.checked_sub(3).and_then(|k| ascii[k]);
            let sibilant = matches!(prev_c, Some('s') | Some('x') | Some('z') | Some('c') | Some('g'))
                || (prev_c == Some('h') && matches!(prev2, Some('c') | Some('s')));
            let silent_es = tail_c == Some('s') && !sibilant;
            if earlier_vowel && base_sound[last_sound - 2] == Sound::Consonant && (silent_ed || silent_es) {
                silent_flags[last_sound - 1] = true;
                base_sound[last_sound - 1] = Sound::Consonant;
            }
        }
    }

    if english {
        // Silent medial `e` in compounds (`somebody`, `everything`, `lonely`, `careful`, `movement`).
        for i in first_sound + 1..last_sound {
            if base_sound[i] == Sound::Vowel && is_silent_medial_e_english(&ascii, i) {
                silent_flags[i] = true;
                base_sound[i] = Sound::Consonant;
            }
        }

        // Silent `gh` after vowel (`night`, `light`, `high`, `through`, `thought`, `right`, `caught`, `sigh`).
        for i in first_sound + 1..last_sound {
            if ascii[i] == Some('g')
                && ascii.get(i + 1).copied().flatten() == Some('h')
                && base_sound[i - 1] == Sound::Vowel
                && !matches!(word_lower, "laugh" | "tough" | "rough" | "enough" | "cough" | "trough")
            {
                silent_flags[i] = true;
                silent_flags[i + 1] = true;
            }
        }

        // Silent onset leads: `kn-` (`know`, `night`/`knight`), `wr-` (`write`, `wrong`), `gn-` (`gnaw`), `ps-`, `rh-`.
        if first_sound < last_sound {
            match (ascii[first_sound], ascii[first_sound + 1]) {
                (Some('k'), Some('n')) | (Some('w'), Some('r')) | (Some('g'), Some('n')) | (Some('p'), Some('s')) => {
                    silent_flags[first_sound] = true;
                }
                (Some('r'), Some('h')) | (Some('w'), Some('h')) => {
                    silent_flags[first_sound + 1] = true;
                }
                _ => {}
            }
            if matches!(word_lower, "hour" | "hours" | "honest" | "honestly" | "honor" | "honour" | "heir") {
                silent_flags[first_sound] = true;
            }
        }

        // Silent final `h` after vowel (`oh`, `ah`, `uh`, `yeah`, `ooh`, `aah`, `woah`, `whoa`, `nah`).
        if last_sound > first_sound && ascii[last_sound] == Some('h') && base_sound[last_sound - 1] == Sound::Vowel {
            silent_flags[last_sound] = true;
        }

        // Silent coda tails: `-mb` (`climb`, `lamb`, `numb`, `thumb`, `dumb`, `bomb`, `comb`), `-mn` (`autumn`, `hymn`),
        // `-bt` (`doubt`, `debt`), `-gn` (`sign`, `design`, `reign`, `align`).
        if last_sound > first_sound + 1 {
            match (ascii[last_sound - 1], ascii[last_sound]) {
                (Some('m'), Some('b')) | (Some('m'), Some('n')) => silent_flags[last_sound] = true,
                (Some('b'), Some('t')) | (Some('g'), Some('n')) if base_sound[last_sound - 2] == Sound::Vowel => {
                    silent_flags[last_sound - 1] = true;
                }
                _ => {}
            }
        }

        // Silent `l` in `would`/`could`/`should`/`walk`/`talk`/`chalk`/`calm`/`palm`/`half`/`calf`/`folk`.
        if matches!(
            word_lower,
            "would"
                | "could"
                | "should"
                | "walk"
                | "walks"
                | "walked"
                | "walking"
                | "talk"
                | "talks"
                | "talked"
                | "talking"
                | "calm"
                | "palm"
                | "half"
                | "calf"
                | "folk"
                | "folks"
                | "chalk"
                | "stalk"
        ) {
            for i in first_sound..=last_sound {
                if ascii[i] == Some('l') {
                    silent_flags[i] = true;
                }
            }
        }
    }

    // 3. Group voiced vowels into phonetic syllables (splitting hiatus pairs).
    let mut syllable_of: Vec<Option<usize>> = vec![None; n];
    let mut syllables: Vec<Vec<usize>> = Vec::new();
    for i in 0..n {
        if base_sound[i] != Sound::Vowel {
            continue;
        }
        let join_prev = if let Some(prev_syl) = syllables.last()
            && prev_syl.last() == Some(&(i.wrapping_sub(1)))
        {
            let prev_c = ascii[i - 1];
            let cur_c = ascii[i];
            let next_c = ascii.get(i + 1).copied().flatten();
            // `going`/`doing` split `o-i` before `ng`.
            let oing = prev_c == Some('o') && cur_c == Some('i') && next_c == Some('n') && ascii.get(i + 2).copied().flatten() == Some('g');
            // Explicit accent on second vowel (`país`, `oído`, `aún`) starts a new syllable.
            let accented_hiatus = has_stress_accent(letters[i]) && !has_stress_accent(letters[i - 1]);
            match (prev_c, cur_c) {
                (Some(a), Some(b)) if !oing && !accented_hiatus => !is_vowel_hiatus(a, b, next_c, english),
                _ => !oing && !accented_hiatus,
            }
        } else {
            false
        };
        if join_prev {
            let idx = syllables.len() - 1;
            syllables[idx].push(i);
            syllable_of[i] = Some(idx);
        } else {
            let idx = syllables.len();
            syllables.push(vec![i]);
            syllable_of[i] = Some(idx);
        }
    }

    // 4. Assign nominal consonant / silent / mark durations (handling digraphs & cluster compression).
    let mut plans: Vec<LetterPlan> = (0..n)
        .map(|i| LetterPlan {
            sound: base_sound[i],
            syllable: syllable_of[i],
            base_ms: 0.0,
            vowel_weight: if syllable_of[i].is_some() { 1.0 } else { 0.0 },
            silent_letter: silent_flags[i],
            inner_mark: inner_marks[i],
        })
        .collect();

    let mut i = 0;
    while i < n {
        if plans[i].syllable.is_some() {
            i += 1;
            continue;
        }
        if plans[i].inner_mark {
            plans[i].base_ms = INNER_MARK_MS;
            i += 1;
            continue;
        }
        if plans[i].sound == Sound::Silent {
            plans[i].base_ms = 0.0;
            i += 1;
            continue;
        }
        if plans[i].silent_letter {
            plans[i].base_ms = SILENT_LETTER_MS;
            i += 1;
            continue;
        }
        // Scan contiguous run of sounded consonants to apply digraph grouping & cluster compression.
        let run_start = i;
        while i < n && plans[i].sound == Sound::Consonant && !plans[i].silent_letter && !plans[i].inner_mark {
            i += 1;
        }
        let run_end = i;
        // Partition the consonant run into phoneme slots (digraphs/geminates share 1 slot).
        let mut slots: Vec<(usize, usize)> = Vec::new();
        let mut k = run_start;
        while k < run_end {
            // `tch` (as in `watch`, `catch`) is one affricate slot.
            if k + 2 < run_end && ascii[k] == Some('t') && ascii[k + 1] == Some('c') && ascii[k + 2] == Some('h') {
                slots.push((k, k + 3));
                k += 3;
            } else if k + 1 < run_end
                && let (Some(a), Some(b)) = (ascii[k], ascii[k + 1])
                && is_english_digraph(a, b)
            {
                slots.push((k, k + 2));
                k += 2;
            } else {
                slots.push((k, k + 1));
                k += 1;
            }
        }
        // Klatt cluster compression: multi-phoneme clusters compress per-phoneme duration.
        let cluster_factor = match slots.len() {
            0 | 1 => 1.0,
            2 => 0.82,
            _ => 0.70,
        };
        let is_coda = run_start > first_sound
            && run_end > last_sound.saturating_sub(2)
            && !syllables.is_empty()
            && syllables.last().is_some_and(|s| *s.last().unwrap_or(&0) < run_start);
        // Coda liquids/nasals (`r, l, n, m`) slightly softer; stops (`t, d, k, p`) crisp.
        for (a, b) in slots {
            let slot_ms = CONSONANT_SLOT_MS * cluster_factor * if is_coda { 1.05 } else { 0.96 };
            let per_letter = slot_ms / (b - a) as f64;
            for p in &mut plans[a..b] {
                p.base_ms = per_letter;
            }
        }
    }

    // 5. Determine lexical stress and syllable weights.
    let syl_count = syllables.len();
    if syl_count == 0 {
        return WordPhonetics {
            letters: plans,
            syllable_count: 0,
            primary_syllable: 0,
            speech_weights: Vec::new(),
            hold_weights: Vec::new(),
            sustain_span: None,
        };
    }

    let (primary, speech_weights, hold_weights) =
        estimate_syllable_weights(letters, &ascii, &syllables, word_lower, english, french, last_sound, &silent_flags);

    // 6. Always sustain the whole sounded word as one cohesive unit (`first_sound..=last`).
    //    Splitting a word so only its trailing syllable lifts and scales tears words like
    //    "Cheerleader", "yourself", or "forever" apart vertically mid-word; keeping the whole
    //    word together lets its letters glide smoothly across all syllables and then bloom as
    //    one unified typographic unit centered between its neighbouring spaces.
    let sustain_span = Some((first_sound, n.saturating_sub(1)));

    WordPhonetics { letters: plans, syllable_count: syl_count, primary_syllable: primary, speech_weights, hold_weights, sustain_span }
}

fn analyze_cjk_word(letters: &[&str]) -> WordPhonetics {
    let n = letters.len();
    let mut plans = Vec::with_capacity(n);
    let mut speech_weights: Vec<f64> = Vec::new();
    let mut syl_spans: Vec<(usize, usize)> = Vec::new();

    for (i, &letter) in letters.iter().enumerate() {
        let ch = letter.chars().next().unwrap_or(' ');
        if sound_of(letter, false) == Sound::Silent && !is_choonpu(ch) {
            plans.push(LetterPlan {
                sound: Sound::Silent,
                syllable: None,
                base_ms: 0.0,
                vowel_weight: 0.0,
                silent_letter: false,
                inner_mark: false,
            });
            continue;
        }
        if is_small_yoon(ch) && !speech_weights.is_empty() {
            // Yōon combines with the preceding kana into one mora.
            let prev_syl = speech_weights.len() - 1;
            syl_spans[prev_syl].1 = i;
            plans.push(LetterPlan {
                sound: Sound::Vowel,
                syllable: Some(prev_syl),
                base_ms: 0.0,
                vowel_weight: 0.25,
                silent_letter: false,
                inner_mark: false,
            });
            continue;
        }
        if is_choonpu(ch) && !speech_weights.is_empty() {
            // Chōonpu (`ー`) prolongs the preceding vowel by ~1 full mora.
            let prev_syl = speech_weights.len() - 1;
            speech_weights[prev_syl] += 1.0;
            syl_spans[prev_syl].1 = i;
            plans.push(LetterPlan {
                sound: Sound::Vowel,
                syllable: Some(prev_syl),
                base_ms: 0.0,
                vowel_weight: 1.0,
                silent_letter: false,
                inner_mark: false,
            });
            continue;
        }
        if is_sokuon(ch) {
            // Sokuon (`っ`/`ッ`) is a brief consonant gemination pause (~0.45 mora).
            plans.push(LetterPlan {
                sound: Sound::Consonant,
                syllable: None,
                base_ms: 42.0,
                vowel_weight: 0.0,
                silent_letter: false,
                inner_mark: false,
            });
            continue;
        }
        let syl_idx = speech_weights.len();
        let mora_weight = if is_hangul_syllable(ch) {
            // Closed batchim syllable gets slightly more acoustic duration than open CV.
            let has_batchim = !(ch as u32 - 0xAC00).is_multiple_of(28);
            if has_batchim { 1.12 } else { 1.0 }
        } else {
            1.0
        };
        speech_weights.push(mora_weight);
        syl_spans.push((i, i));
        plans.push(LetterPlan {
            sound: Sound::Vowel,
            syllable: Some(syl_idx),
            base_ms: 0.0,
            vowel_weight: 1.0,
            silent_letter: false,
            inner_mark: false,
        });
    }

    let syl_count = speech_weights.len();
    if syl_count == 0 {
        return WordPhonetics {
            letters: plans,
            syllable_count: 0,
            primary_syllable: 0,
            speech_weights,
            hold_weights: Vec::new(),
            sustain_span: None,
        };
    }

    // On held CJK/Korean words, the final syllable (or chōonpu-extended syllable) carries the hold.
    let primary = syl_count - 1;
    let mut hold_weights = vec![0.0; syl_count];
    if syl_count == 1 {
        hold_weights[0] = 1.0;
    } else {
        // Keep earlier syllables near speech pace and put the hold on the final syllable.
        let rest_share = 0.20 / (syl_count - 1) as f64;
        for w in &mut hold_weights[..syl_count - 1] {
            *w = rest_share;
        }
        hold_weights[syl_count - 1] = 0.80;
    }
    let sustain_span = if syl_count == 1 {
        let first = plans.iter().position(|p| p.sound != Sound::Silent).unwrap_or(0);
        let last = plans.iter().rposition(|p| p.sound != Sound::Silent).unwrap_or(n.saturating_sub(1));
        Some((first, last))
    } else {
        Some(syl_spans[primary])
    };

    WordPhonetics { letters: plans, syllable_count: syl_count, primary_syllable: primary, speech_weights, hold_weights, sustain_span }
}

#[allow(clippy::too_many_arguments)]
fn estimate_syllable_weights(
    letters: &[&str],
    ascii: &[Option<char>],
    syllables: &[Vec<usize>],
    word_lower: &str,
    english: bool,
    french: bool,
    last_sound: usize,
    silent_flags: &[bool],
) -> (usize, Vec<f64>, Vec<f64>) {
    let count = syllables.len();
    if count == 1 {
        return (0, vec![1.0], vec![1.0]);
    }

    // 1. Explicit stress diacritic (`música`, `corazón`, `café`, `rêve`) wins immediately.
    let accented = syllables.iter().position(|syl| syl.iter().any(|&idx| has_stress_accent(letters[idx])));

    // Determine whether the final syllable is an unstressed closed suffix vs an open vowel.
    let last_nuc = syllables[count - 1].as_slice();
    let last_nuc_end = *last_nuc.last().unwrap_or(&0);
    let last_coda_sounded = (last_nuc_end + 1..=last_sound).any(|k| !silent_flags[k] && sound_of(letters[k], false) == Sound::Consonant);
    let final_is_open = !last_coda_sounded
        || (last_nuc_end + 1 == last_sound && ascii[last_sound] == Some('w'))
        || (last_nuc_end + 1 == last_sound && ascii[last_sound] == Some('y'));

    const ENGLISH_UNSTRESSED_SUFFIXES: &[&str] = &[
        "ful", "less", "ness", "ment", "ing", "er", "or", "ar", "ly", "ble", "ple", "tle", "dle", "gle", "kle", "zle", "al", "el", "il",
        "ol", "ul", "ous", "ive", "ish", "ist", "ism", "en", "an", "in", "on", "ty", "ry", "dy", "by", "py", "ny", "my", "vy", "zy", "ow",
        "ier", "iest", "ers", "ings", "ments",
    ];
    const ENGLISH_UNSTRESSED_PREFIXES: &[&str] = &[
        "re", "be", "de", "for", "to", "a", "con", "com", "pre", "pro", "un", "in", "im", "en", "em", "ex", "dis", "mis", "sub", "sus",
        "per", "sur", "sup",
    ];
    const ENGLISH_FINAL_STRESS_SUFFIXES: &[&str] = &[
        "ee", "oo", "oon", "eer", "ese", "ique", "aire", "self", "selves", "ight", "ound", "ain", "ained", "ains", "eam", "eal", "ear",
        "eak", "eep", "eet", "eel", "een", "ove", "oved", "ose", "ote", "one", "ore", "orn", "own", "ake", "ame", "ane", "ate", "ave",
        "ide", "ine", "ire", "ise", "ite", "ieve", "ieved", "eave", "ay", "oy", "ow", "ew", "ue", "oe", "trol", "sire", "side", "fore",
        "way", "day", "night", "long", "lone", "gain", "round", "bout", "bove", "cross", "mong", "part", "wake", "ware", "live", "head",
        "heart", "lo",
    ];
    const ENGLISH_TROCHEE_EXCEPTIONS: &[&str] = &[
        "always",
        "maybe",
        "someone",
        "something",
        "somebody",
        "everyone",
        "everything",
        "nothing",
        "nobody",
        "anybody",
        "anything",
        "anyone",
        "shadow",
        "window",
        "follow",
        "hollow",
        "yellow",
        "pillow",
        "borrow",
        "sorrow",
        "meadow",
        "rainbow",
        "arrow",
        "narrow",
        "tomorrow",
        "forever",
        "remember",
        "together",
        "cheerleader",
        "beautiful",
        "wonderful",
        "happier",
        "happiest",
        "memory",
        "energy",
        "melody",
        "destiny",
        "heaven",
        "broken",
        "open",
        "frozen",
        "golden",
        "silence",
        "moment",
        "ocean",
        "promise",
        "people",
        "little",
        "never",
        "ever",
        "better",
        "letter",
        "water",
        "winter",
        "summer",
        "morning",
        "evening",
        "feeling",
        "falling",
        "calling",
        "running",
        "waiting",
        "dreaming",
        "shining",
        "crying",
        "trying",
        "flying",
        "dying",
        "lying",
        "holding",
        "folding",
        "loving",
        "moving",
        "coming",
        "going",
        "knowing",
        "showing",
        "growing",
        "flowing",
        "glowing",
        "burning",
        "turning",
        "learning",
        "dancing",
        "standing",
    ];

    let sounded_ed_es = english
        && last_sound >= 2
        && !silent_flags[last_sound - 1]
        && (word_lower.ends_with("ted")
            || word_lower.ends_with("ded")
            || word_lower.ends_with("ses")
            || word_lower.ends_with("ces")
            || word_lower.ends_with("ges")
            || word_lower.ends_with("xes")
            || word_lower.ends_with("zes")
            || word_lower.ends_with("ches")
            || word_lower.ends_with("shes"));
    let final_unstressed_closed = english
        && !final_is_open
        && (sounded_ed_es || ENGLISH_UNSTRESSED_SUFFIXES.iter().any(|suf| word_lower.len() > suf.len() + 1 && word_lower.ends_with(suf)));

    let prefix_unstressed = english
        && !ENGLISH_TROCHEE_EXCEPTIONS
            .iter()
            .any(|&ex| ex == word_lower && !matches!(word_lower, "tomorrow" | "forever" | "remember" | "together"))
        && ENGLISH_UNSTRESSED_PREFIXES.iter().any(|pre| {
            word_lower.len() > pre.len() + 2
                && word_lower.starts_with(pre)
                && !matches!(
                    word_lower,
                    "always" | "after" | "all" | "angel" | "answer" | "angry" | "apple" | "any" | "anyone" | "anything" | "anybody"
                )
        });

    let primary = if let Some(acc) = accented {
        acc
    } else if english {
        if sung_e_words().contains(&word_lower) && word_lower != "maybe" {
            count - 1
        } else if count == 2 {
            if matches!(
                word_lower,
                "hello"
                    | "goodbye"
                    | "tonight"
                    | "today"
                    | "away"
                    | "alone"
                    | "alive"
                    | "around"
                    | "about"
                    | "above"
                    | "again"
                    | "believe"
                    | "before"
                    | "behind"
                    | "beyond"
                    | "beside"
                    | "become"
                    | "because"
                    | "begin"
                    | "control"
                    | "desire"
                    | "forget"
                    | "forgive"
                    | "return"
                    | "remain"
                    | "repeat"
                    | "inside"
                    | "outside"
                    | "without"
                    | "within"
                    | "myself"
                    | "yourself"
                    | "herself"
                    | "himself"
                    | "ourselves"
                    | "themselves"
                    | "escape"
                    | "embrace"
                    | "erase"
                    | "awake"
                    | "afraid"
                    | "amaze"
                    | "okay"
            ) {
                1
            } else if ENGLISH_TROCHEE_EXCEPTIONS.contains(&word_lower) || final_unstressed_closed {
                0
            } else if prefix_unstressed
                || ENGLISH_FINAL_STRESS_SUFFIXES.iter().any(|s| word_lower.len() > s.len() + 1 && word_lower.ends_with(s))
            {
                1
            } else {
                0
            }
        } else {
            // 3+ syllables
            if prefix_unstressed {
                // `re-MEM-ber`, `to-GETH-er`, `to-MOR-row`, `for-EV-er`
                1.min(count - 1)
            } else if final_unstressed_closed || ENGLISH_TROCHEE_EXCEPTIONS.contains(&word_lower) {
                // `BEAU-ti-ful`, `WON-der-ful`, `EV-ery-thing`, `SOME-bo-dy`, `HAP-pi-er`, `CHEER-lead-er`
                0
            } else {
                count.saturating_sub(2)
            }
        }
    } else if french {
        // French stresses the final non-silent syllable (`en-SEM-ble` -> `sem`, `a-MOUR` -> `mour`).
        count - 1
    } else {
        // Spanish / Italian / Portuguese / German default:
        // Ends in vowel, `n`, or `s` -> penultimate (`SIEM-pre`, `GEN-te`); other consonant -> final (`a-MOR`, `vi-VIR`).
        let last_ch = ascii[last_sound];
        let penult_default = matches!(last_ch, Some('a' | 'e' | 'i' | 'o' | 'u' | 'n' | 's'));
        if penult_default { count - 2 } else { count - 1 }
    };

    // Speech-rate relative weights per syllable.
    let mut speech_weights = vec![0.85; count];
    speech_weights[primary] = 1.35;
    if prefix_unstressed && primary > 0 {
        speech_weights[0] = 0.58;
    }
    if final_unstressed_closed && primary != count - 1 {
        speech_weights[count - 1] = 0.72;
    }

    // Hold stretch weights per syllable (sum to 1.0).
    // Keep proportions musical and balanced so multi-syllable held words (like "Cheerleader",
    // "history", "hurting") glide steadily across every syllable rather than stalling on one
    // syllable and racing through the others.
    let mut hold_weights = vec![0.0; count];
    if primary == count - 1 {
        // Primary stress IS the last syllable (`tonight`, `believe`, `hello`, `amor`, `karaoke`):
        // give the final stressed syllable clear weight without starving earlier syllables.
        let final_share = if count == 2 { 0.66 } else { 0.56 };
        let lead_share = (1.0 - final_share) / (count - 1) as f64;
        for w in &mut hold_weights[..count - 1] {
            *w = lead_share;
        }
        hold_weights[count - 1] = final_share;
    } else if accented.is_some() || final_unstressed_closed {
        // Explicit accent on earlier syllable (`música`) OR unstressed closed suffix (`beautiful`,
        // `wonderful`, `forever`, `remember`, `together`, `everything`, `cheerleader`, `happier`).
        let primary_share = if count == 2 { 0.64 } else { 0.54 };
        let other_share = (1.0 - primary_share) / (count - 1) as f64;
        for (idx, w) in hold_weights.iter_mut().enumerate() {
            *w = if idx == primary { primary_share } else { other_share };
        }
    } else if final_is_open {
        // Earlier primary stress + open final vowel (`somebody`, `tomorrow`, `siempre`, `maybe`, `gente`):
        // give primary stress clear prominence while letting the open final vowel breathe naturally.
        let other_count = count.saturating_sub(2);
        let other_share = if other_count > 0 { 0.18 / other_count as f64 } else { 0.0 };
        let remaining = 1.0 - other_share * other_count as f64;
        for (idx, w) in hold_weights.iter_mut().enumerate() {
            if idx == primary {
                *w = remaining * 0.54;
            } else if idx == count - 1 {
                *w = remaining * 0.46;
            } else {
                *w = other_share;
            }
        }
    } else {
        let primary_share = if count == 2 { 0.62 } else { 0.52 };
        let other_share = (1.0 - primary_share) / (count - 1) as f64;
        for (idx, w) in hold_weights.iter_mut().enumerate() {
            *w = if idx == primary { primary_share } else { other_share };
        }
    }

    (primary, speech_weights, hold_weights)
}
