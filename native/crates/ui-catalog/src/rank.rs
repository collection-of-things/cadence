//! Relevance ranking for catalogue search.
//!
//! Order comes from relevance, never from a fixed type order. Every entity gets one score, how
//! well its name matches the query times how prominent the provider ranked it, and sections are
//! ordered by their best entity. The best entity overall is the top hit.

use std::rc::Rc;

use cadence_protocol::{CatalogEntry, CatalogEntryKind as Kind};
use unicode_normalization::UnicodeNormalization;

/// One searchable entity, flattened from a [`CatalogEntry`].
#[derive(Debug)]
pub struct Item {
    pub entry: CatalogEntry,
    /// Stable across responses: the kind and the id.
    pub key: Rc<str>,
    pub kind: Kind,
    /// The name a person would type.
    pub name: Rc<str>,
    /// Artist for songs and albums, curator for playlists.
    pub secondary: String,
    /// Album for songs.
    pub tertiary: String,
    /// 0 to 1, how highly the provider ranked it: its place in the provider's top results, else
    /// its place within its type. Stands in for popularity, which catalogues do not expose.
    pub prominence: f64,
    folded: Folded,
}

/// An item's fields as they are matched.
#[derive(Debug)]
struct Folded {
    name: String,
    /// "acdc" should still find "AC/DC".
    joined: String,
    words: Vec<String>,
    /// Words of the artist and the album.
    other: Vec<String>,
}

pub fn kind_of(entry: &CatalogEntry) -> Kind {
    match entry {
        CatalogEntry::Song { .. } => Kind::Song,
        CatalogEntry::Album { .. } => Kind::Album,
        CatalogEntry::Playlist { .. } => Kind::Playlist,
        CatalogEntry::Artist { .. } => Kind::Artist,
        CatalogEntry::Station { .. } => Kind::Station,
    }
}

pub fn key_of(entry: &CatalogEntry) -> String {
    match entry {
        CatalogEntry::Song { track } => format!("song:{}", track.id),
        CatalogEntry::Album { album } => format!("album:{}", album.id),
        CatalogEntry::Playlist { playlist } => format!("playlist:{}", playlist.id),
        CatalogEntry::Artist { artist } => format!("artist:{}", artist.id),
        CatalogEntry::Station { station } => format!("station:{}", station.id),
    }
}

impl Item {
    pub fn new(entry: CatalogEntry, prominence: f64) -> Self {
        let (name, secondary, tertiary) = match &entry {
            CatalogEntry::Song { track } => {
                let artists = track.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ");
                (track.title.clone(), artists, track.album.clone().unwrap_or_default())
            }
            CatalogEntry::Album { album: c } | CatalogEntry::Playlist { playlist: c } => {
                (c.title.clone(), c.subtitle.clone().unwrap_or_default(), String::new())
            }
            CatalogEntry::Artist { artist } => (artist.name.clone(), String::new(), String::new()),
            CatalogEntry::Station { station } => (station.name.clone(), String::new(), String::new()),
        };
        let folded_name = normalize(&name);
        let folded = Folded {
            joined: folded_name.replace(' ', ""),
            words: folded_name.split(' ').map(str::to_owned).collect(),
            other: words_of(&secondary).chain(words_of(&tertiary)).collect(),
            name: folded_name,
        };
        Self { key: key_of(&entry).into(), kind: kind_of(&entry), name: name.into(), secondary, tertiary, prominence, folded, entry }
    }
}

// --- folding ------------------------------------------------------------------

/// One character folded for matching: lower case, no accents, punctuation as a space.
fn fold(c: char, out: &mut String) {
    let start = out.len();
    for part in std::iter::once(c).nfkd().filter(|c| !('\u{300}'..='\u{36f}').contains(c)) {
        out.extend(part.to_lowercase());
    }
    let letters = &out[start..];
    if letters.is_empty() || !letters.chars().all(char::is_alphanumeric) {
        out.truncate(start);
        out.push(' ');
    }
}

/// Folds text for matching: case, accents and punctuation do not count, so "bjork" finds "Björk"
/// and "ac dc" finds "AC/DC". A name that is all punctuation ("!!!") keeps its characters, or it
/// could never be found.
pub fn normalize(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    text.chars().for_each(|c| fold(c, &mut folded));
    let words: Vec<&str> = folded.split_whitespace().collect();
    if words.is_empty() { text.trim().to_lowercase() } else { words.join(" ") }
}

/// A field's words, plus the field with its spaces removed ("AC/DC" also gives "acdc").
fn words_of(text: &str) -> impl Iterator<Item = String> + use<> {
    let folded = if text.trim().is_empty() { String::new() } else { normalize(text) };
    let joined = folded.contains(' ').then(|| folded.replace(' ', ""));
    let words: Vec<String> = folded.split(' ').filter(|w| !w.is_empty()).map(str::to_owned).collect();
    words.into_iter().chain(joined)
}

/// Scripts written without spaces between words: a match can start anywhere.
fn unspaced(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(c,
            '\u{e00}'..='\u{eff}' // Thai, Lao
            | '\u{1000}'..='\u{109f}' // Myanmar
            | '\u{1100}'..='\u{11ff}' | '\u{ac00}'..='\u{d7ff}' // Hangul
            | '\u{1780}'..='\u{17ff}' // Khmer
            | '\u{2e80}'..='\u{2fdf}' | '\u{3005}'..='\u{3007}' | '\u{3040}'..='\u{30ff}' | '\u{3130}'..='\u{318f}'
            | '\u{31f0}'..='\u{31ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}'
            | '\u{20000}'..='\u{323af}')
    })
}

/// True when `token` is within one edit of the start of `word`. Only from five letters up, and
/// the first letter must match: below that, one edit turns "brat" into "beat".
fn near_prefix(token: &str, word: &str) -> bool {
    let token: Vec<char> = token.chars().collect();
    let word: Vec<char> = word.chars().take(token.len() + 1).collect();
    if token.len() < 5 || token.first() != word.first() {
        return false;
    }
    (token.len() - 1..=token.len() + 1).any(|len| {
        let word = &word[..len.min(word.len())];
        word.len() + 1 >= token.len() && one_edit(&token, word)
    })
}

/// Whether at most one letter was added, dropped, changed or swapped with its neighbour.
fn one_edit(a: &[char], b: &[char]) -> bool {
    let same = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[same..], &b[same..]);
    match (a, b) {
        ([], rest) | (rest, []) => rest.len() <= 1,
        ([a0, ar @ ..], [b0, br @ ..]) => {
            ar == br || a == br || ar == b || (ar.first() == Some(b0) && br.first() == Some(a0) && ar[1..] == br[1..])
        }
    }
}

// --- scoring ------------------------------------------------------------------

/// People mostly search for artists by name; stations rarely. A nudge, not a rule.
fn bias(kind: Kind) -> f64 {
    match kind {
        Kind::Artist => 0.06,
        Kind::Song => 0.03,
        Kind::Album => 0.02,
        Kind::Playlist => 0.0,
        Kind::Station => -0.03,
    }
}

/// A query folded once for every item it is compared with.
pub struct Query {
    text: String,
    joined: String,
    tokens: Vec<String>,
    letters: usize,
    unspaced: bool,
}

impl Query {
    pub fn new(text: &str) -> Self {
        let text = normalize(text);
        Self {
            joined: text.replace(' ', ""),
            tokens: text.split(' ').map(str::to_owned).collect(),
            letters: text.chars().count(),
            unspaced: unspaced(&text),
            text,
        }
    }

    /// How well the name matches, 0 when it does not.
    fn strength(&self, item: &Folded) -> f64 {
        let starts = |words: &[String], token: &str| words.iter().any(|w| w.starts_with(token));
        if item.name == self.text || item.joined == self.joined {
            return 1.0;
        }
        if item.name.starts_with(&self.text) || (self.letters > 1 && item.joined.starts_with(&self.joined)) {
            return 0.86 + 0.08 * (self.letters as f64 / item.name.chars().count() as f64);
        }
        if self.tokens.iter().all(|t| starts(&item.words, t)) {
            return 0.72;
        }
        if (self.letters > 2 || self.unspaced) && item.name.contains(&self.text) {
            return 0.5;
        }
        let anywhere = |t: &String| starts(&item.words, t) || starts(&item.other, t);
        if self.tokens.iter().all(anywhere) {
            // "weeknd blinding", or only the artist or album matched: their songs, lower down.
            return if self.tokens.iter().any(|t| starts(&item.words, t)) { 0.62 } else { 0.34 };
        }
        // "taylr": a typo counts only against the name itself, so a misspelt word cannot drag in
        // a whole discography.
        let typo = |t: &String| item.words.iter().any(|w| near_prefix(t, w));
        if self.tokens.iter().any(typo) && self.tokens.iter().all(|t| anywhere(t) || typo(t)) { 0.42 } else { 0.0 }
    }

    pub fn score(&self, item: &Item) -> f64 {
        let strength = self.strength(&item.folded);
        strength * (0.6 + 0.4 * item.prominence) + bias(item.kind) * strength
    }
}

#[derive(Clone, Debug)]
pub struct Scored {
    pub item: Rc<Item>,
    pub score: f64,
}

/// Everything that matches, best first. Ties keep the provider's order.
pub fn rank<'a>(query: &str, items: impl Iterator<Item = &'a Rc<Item>>) -> Vec<Scored> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let query = Query::new(query);
    let mut out: Vec<Scored> =
        items.map(|item| Scored { item: item.clone(), score: query.score(item) }).filter(|s| s.score > 0.0).collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then(b.item.prominence.total_cmp(&a.item.prominence)));
    out
}

/// The provider's ranking as 0..1 prominence: its top results first, then each type's own order.
/// Entries repeated across sections keep the stronger prominence.
pub fn items_of_page(page: &cadence_protocol::CatalogPage) -> Vec<Rc<Item>> {
    use std::collections::HashMap;

    let mut by_key: HashMap<String, Rc<Item>> = HashMap::new();
    let mut order = Vec::new();
    for section in &page.sections {
        let n = section.entries.len().max(1) as f64;
        let is_top = section.id == cadence_protocol::SEARCH_TOP_SECTION_ID;
        for (index, entry) in section.entries.iter().enumerate() {
            let prominence = if is_top { 1.0 - 0.5 * (index as f64 / n) } else { 0.5 - 0.4 * (index as f64 / n) };
            let item = Rc::new(Item::new(entry.clone(), prominence));
            match by_key.get(item.key.as_ref()) {
                Some(had) if had.prominence >= prominence => {}
                _ => {
                    if !by_key.contains_key(item.key.as_ref()) {
                        order.push(item.key.to_string());
                    }
                    by_key.insert(item.key.to_string(), item);
                }
            }
        }
    }
    order.into_iter().filter_map(|key| by_key.get(&key).cloned()).collect()
}

/// Keeps the provider's cross-type choices in order, including aliases and songs by the requested
/// artist whose titles do not contain the query. Unlike [`rank`], this does not filter zero matches.
pub fn rank_response(query: &str, items: &[Rc<Item>]) -> Vec<Scored> {
    let query = Query::new(query);
    let mut out: Vec<Scored> = items
        .iter()
        .map(|item| {
            let score = if item.prominence > 0.5 { 1.0 + item.prominence } else { query.score(item).max(item.prominence * 0.6) };
            Scored { item: item.clone(), score }
        })
        .collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    out
}

// --- grouping -----------------------------------------------------------------

pub fn kind_title(kind: Kind) -> &'static str {
    match kind {
        Kind::Song => "Songs",
        Kind::Artist => "Artists",
        Kind::Album => "Albums",
        Kind::Playlist => "Playlists",
        Kind::Station => "Radio",
    }
}

pub fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Song => "Song",
        Kind::Artist => "Artist",
        Kind::Album => "Album",
        Kind::Playlist => "Playlist",
        Kind::Station => "Station",
    }
}

#[derive(Clone, Debug)]
pub struct Group {
    pub kind: Kind,
    /// Best first, never empty.
    pub items: Vec<Scored>,
}

const PER_KIND: usize = 10;
/// Below this, nothing stands out enough to be called the top hit.
const TOP_HIT_MIN: f64 = 0.42;

/// One section per kind, ordered by each section's best score.
pub fn group(all: &[Scored]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for scored in all {
        match groups.iter_mut().find(|g| g.kind == scored.item.kind) {
            Some(group) if group.items.len() >= PER_KIND => {}
            Some(group) => group.items.push(scored.clone()),
            None => groups.push(Group { kind: scored.item.kind, items: vec![scored.clone()] }),
        }
    }
    groups.sort_by(|a, b| b.items[0].score.total_cmp(&a.items[0].score));
    groups
}

/// The one entity the query most likely means, when one stands out.
pub fn top_hit(all: &[Scored]) -> Option<&Scored> {
    all.first().filter(|first| first.score >= TOP_HIT_MIN)
}

/// Splits `text` into runs that match `query` and runs that do not, at word starts, blind to
/// accents and case.
pub fn highlight(text: &str, query: &str) -> Vec<(String, bool)> {
    let query = normalize(query);
    let chars: Vec<char> = text.chars().collect();
    let folded: Vec<String> = chars
        .iter()
        .map(|&c| {
            let mut out = String::new();
            fold(c, &mut out);
            out
        })
        .collect();
    let mut hit = vec![false; chars.len()];
    for token in query.split(' ').filter(|t| !t.is_empty()) {
        let anywhere = unspaced(token);
        for start in 0..chars.len() {
            // Words start after a gap; unspaced scripts match anywhere.
            if folded[start] == " " || (!anywhere && start > 0 && folded[start - 1] != " ") {
                continue;
            }
            let (mut end, mut built) = (start, String::new());
            while end < chars.len() && built.len() < token.len() && folded[end] != " " {
                built.push_str(&folded[end]);
                end += 1;
            }
            if built.starts_with(token) {
                hit[start..end].fill(true);
            }
        }
    }
    let mut runs: Vec<(String, bool)> = Vec::new();
    for (c, hit) in chars.into_iter().zip(hit) {
        match runs.last_mut() {
            Some((text, last)) if *last == hit => text.push(c),
            _ => runs.push((c.into(), hit)),
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{album, artist, playlist, song};

    fn names(query: &str, entries: &[CatalogEntry]) -> Vec<String> {
        let items: Vec<Rc<Item>> = entries.iter().map(|e| Rc::new(Item::new(e.clone(), 0.5))).collect();
        rank(query, items.iter()).iter().map(|s| s.item.name.to_string()).collect()
    }

    fn items(entries: &[CatalogEntry]) -> Vec<Rc<Item>> {
        entries.iter().map(|e| Rc::new(Item::new(e.clone(), 0.5))).collect()
    }

    #[test]
    fn orders_by_relevance_not_by_type() {
        let mut entries = vec![
            album("Midnights", "Taylor Swift"),
            song("Nights", "Frank Ocean", "Blonde"),
            playlist("Indie Nights"),
            artist("Nights Like These"),
        ];
        assert_eq!(names("nights", &entries)[0], "Nights");
        entries.extend([artist("Taylor Swift"), playlist("Taylor Swift Essentials")]);
        assert_eq!(names("taylor", &entries)[0], "Taylor Swift");
    }

    #[test]
    fn orders_sections_by_their_best_result() {
        let all = rank("frank", items(&[artist("Frank Ocean"), album("Blonde", "Frank Ocean"), song("Nights", "Frank Ocean", "")]).iter());
        assert_eq!(group(&all)[0].kind, Kind::Artist);
        let songs = rank("blinding", items(&[artist("The Weeknd"), song("Blinding Lights", "The Weeknd", "")]).iter());
        assert_eq!(group(&songs).iter().map(|g| g.kind).collect::<Vec<_>>(), [Kind::Song]);
    }

    #[test]
    fn matches_words_across_name_artist_and_album() {
        let entries = [song("Blinding Lights", "The Weeknd", ""), song("Save Your Tears", "The Weeknd", "")];
        assert_eq!(names("weeknd blinding", &entries), ["Blinding Lights"]);
        assert_eq!(names("acdc", &[artist("AC/DC"), song("Back In Black", "AC/DC", "Back in Black")]), ["AC/DC", "Back In Black"]);
    }

    #[test]
    fn forgives_accents_case_punctuation_and_one_typo_but_not_the_first_letter() {
        assert_eq!(names("bjork", &[artist("Björk")]), ["Björk"]);
        assert_eq!(names("acdc", &[artist("AC/DC")]), ["AC/DC"]);
        assert_eq!(names("taylr", &[artist("Taylor Swift")]), ["Taylor Swift"]);
        assert!(names("nights", &[song("Green Light", "Lorde", "")]).is_empty());
    }

    #[test]
    fn keeps_typos_off_short_words_and_off_artist_and_album_names() {
        let beatles = "The Beatles (The White Album)";
        assert_eq!(
            names("brat", &[album("BRAT", "Charli xcx"), artist("The Beatles"), song("Blackbird", "The Beatles", beatles)]),
            ["BRAT"]
        );
        assert!(names("acdc", &[song("Random Access Memories", "Daft Punk", "")]).is_empty());
        assert_eq!(names("beatels", &[artist("The Beatles"), song("Blackbird", "The Beatles", "")]), ["The Beatles"]);
    }

    #[test]
    fn one_edit_is_a_letter_added_dropped_changed_or_swapped() {
        let near = |a: &str, b: &str| one_edit(&a.chars().collect::<Vec<_>>(), &b.chars().collect::<Vec<_>>());
        assert!(
            near("taylor", "taylor")
                && near("taylr", "taylor")
                && near("tayllor", "taylor")
                && near("taylur", "taylor")
                && near("tayolr", "taylor")
        );
        assert!(near("taylor", "taylors") && near("taylors", "taylor"));
        assert!(!near("taylro", "tayler") && !near("tylr", "taylor") && !near("atylro", "taylor"));
    }

    #[test]
    fn matches_scripts_without_spaces_from_the_middle() {
        assert_eq!(names("駆け", &[song("夜に駆ける", "YOASOBI", "")]), ["夜に駆ける"]);
        assert_eq!(highlight("夜に駆ける", "駆け"), [("夜に".into(), false), ("駆け".into(), true), ("る".into(), false)]);
        assert_eq!(highlight("ﬁre 夜に駆ける", "駆け").into_iter().find(|r| r.1).unwrap().0, "駆け");
    }

    #[test]
    fn finds_a_name_made_only_of_punctuation() {
        assert_eq!(normalize("!!!"), "!!!");
        assert_eq!(names("!!!", &[artist("!!!"), artist("Frank Ocean")]), ["!!!"]);
    }

    #[test]
    fn the_provider_breaks_ties_and_nothing_may_stand_out() {
        let twice = [(artist("Nirvana"), 0.2), (artist("Nirvana"), 0.9)].map(|(e, p)| Rc::new(Item::new(e, p)));
        assert_eq!(rank("nirvana", twice.iter())[0].item.prominence, 0.9);
        let weak = [Rc::new(Item::new(song("Johny Hit and Run Paulene", "X", "Ivy League Live"), 0.1))];
        let ranked = rank("ivy", weak.iter());
        assert!(ranked.len() == 1 && top_hit(&ranked).is_none());
    }

    #[test]
    fn highlights_matched_word_starts() {
        assert_eq!(highlight("Sigur Rós", "ros"), [("Sigur ".into(), false), ("Rós".into(), true)]);
        assert_eq!(highlight("Anti-Hero", "hero").into_iter().find(|r| r.1).unwrap().0, "Hero");
        assert_eq!(highlight("Nights", ""), [("Nights".into(), false)]);
    }

    #[test]
    fn provider_top_results_keep_order_and_aliases() {
        use cadence_protocol::{CatalogPage, CatalogSection, SEARCH_TOP_SECTION_ID};
        let page = CatalogPage {
            sections: vec![
                CatalogSection {
                    id: SEARCH_TOP_SECTION_ID.into(),
                    title: "Top Results".into(),
                    subtitle: None,
                    entries: vec![artist("Daft Punk"), song("One More Time", "Daft Punk", "")],
                },
                CatalogSection {
                    id: "songs".into(),
                    title: "Songs".into(),
                    subtitle: None,
                    entries: vec![
                        song("Daft Punk", "Pentatonix", ""),
                        song("One More Time", "Daft Punk", ""),
                        song("An Alias", "Another", ""),
                    ],
                },
            ],
            ..Default::default()
        };
        let result = rank_response("daft punk", &items_of_page(&page));
        assert_eq!(
            result.iter().map(|s| s.item.name.to_string()).collect::<Vec<_>>(),
            ["Daft Punk", "One More Time", "Daft Punk", "An Alias"]
        );
        assert_eq!(group(&result).iter().find(|g| g.kind == Kind::Song).unwrap().items[0].item.name.as_ref(), "One More Time");
    }

    #[test]
    fn top_section_prominence_wins_over_per_type_order() {
        use cadence_protocol::{CatalogPage, CatalogSection, SEARCH_TOP_SECTION_ID};
        let page = CatalogPage {
            sections: vec![
                CatalogSection {
                    id: SEARCH_TOP_SECTION_ID.into(),
                    title: "Top Results".into(),
                    subtitle: None,
                    entries: vec![song("Nights", "Frank Ocean", "")],
                },
                CatalogSection {
                    id: "search-songs".into(),
                    title: "Songs".into(),
                    subtitle: None,
                    entries: vec![song("Nights", "Frank Ocean", ""), song("Nights Out", "Metronomy", "")],
                },
            ],
            ..Default::default()
        };
        let items = items_of_page(&page);
        assert_eq!(items.len(), 2);
        let nights = items.iter().find(|i| i.name.as_ref() == "Nights").unwrap().prominence;
        let out = items.iter().find(|i| i.name.as_ref() == "Nights Out").unwrap().prominence;
        assert!(nights > out);
    }
}
