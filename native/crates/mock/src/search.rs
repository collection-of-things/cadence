use std::cmp::Ordering;
use std::sync::Arc;

use cadence_protocol::{
    CadenceError, CatalogArtist, CatalogContainer, CatalogEntry, CatalogEntryKind, CatalogPage, CatalogSection, CatalogStation,
    ContainerKind, ProviderId, Result, RouteId, SEARCH_TOP_SECTION_ID, TrackRef,
};
use unicode_normalization::UnicodeNormalization;

use crate::data::{ArtStyle, solid_artwork, styled_artwork};

const ROUTE: RouteId = RouteId::AppleMusickit;
const PROVIDER: ProviderId = ProviderId::Apple;

#[derive(Clone, Copy)]
enum ArtSpec {
    Style(ArtStyle),
    Solid(&'static str),
}

#[derive(Clone, Copy)]
enum ArtistArt {
    Default,
    Missing,
}

struct AlbumSpec {
    title: &'static str,
    year: f64,
    art: Option<ArtSpec>,
    pop: f64,
    songs: &'static [(&'static str, f64, f64)],
    artists: Option<&'static str>,
}

struct ArtistSpec {
    name: &'static str,
    pop: f64,
    art: ArtistArt,
    id: Option<&'static str>,
    genre: Option<&'static str>,
    albums: Vec<AlbumSpec>,
    albums_only: bool,
}

fn album(title: &'static str, year: f64, art: ArtSpec, pop: f64, songs: &'static [(&'static str, f64, f64)]) -> AlbumSpec {
    AlbumSpec { title, year, art: Some(art), pop, songs, artists: None }
}

fn artist(name: &'static str, pop: f64, albums: Vec<AlbumSpec>) -> ArtistSpec {
    ArtistSpec { name, pop, art: ArtistArt::Default, id: None, genre: None, albums, albums_only: false }
}

fn demo_artists() -> Vec<ArtistSpec> {
    vec![
        artist(
            "Taylor Swift",
            1.0,
            vec![
                album(
                    "Midnights",
                    2022.0,
                    ArtSpec::Style(ArtStyle::Figure),
                    0.95,
                    &[("Anti-Hero", 200.0, 0.98), ("Lavender Haze", 202.0, 0.86), ("Karma", 204.0, 0.8), ("Midnight Rain", 174.0, 0.72)],
                ),
                album(
                    "folklore",
                    2020.0,
                    ArtSpec::Style(ArtStyle::Halftone),
                    0.88,
                    &[("cardigan", 239.0, 0.86), ("august", 261.0, 0.84), ("exile (feat. Bon Iver)", 285.0, 0.8)],
                ),
            ],
        ),
        artist(
            "The Weeknd",
            0.96,
            vec![
                album(
                    "After Hours",
                    2020.0,
                    ArtSpec::Style(ArtStyle::Stripes),
                    0.93,
                    &[("Blinding Lights", 200.0, 1.0), ("Save Your Tears", 215.0, 0.92), ("After Hours", 361.0, 0.74)],
                ),
                album(
                    "Starboy",
                    2016.0,
                    ArtSpec::Style(ArtStyle::Grid),
                    0.88,
                    &[("Starboy (feat. Daft Punk)", 230.0, 0.93), ("Die For You", 260.0, 0.9)],
                ),
            ],
        ),
        artist(
            "Frank Ocean",
            0.9,
            vec![
                album(
                    "Blonde",
                    2016.0,
                    ArtSpec::Style(ArtStyle::Halftone),
                    0.94,
                    &[("Nights", 307.0, 0.9), ("Pink + White", 184.0, 0.9), ("Ivy", 249.0, 0.86), ("Self Control", 249.0, 0.84)],
                ),
                album(
                    "channel ORANGE",
                    2012.0,
                    ArtSpec::Style(ArtStyle::Sun),
                    0.86,
                    &[("Thinkin Bout You", 200.0, 0.88), ("Pyramids", 592.0, 0.78)],
                ),
            ],
        ),
        artist(
            "Billie Eilish",
            0.95,
            vec![album(
                "HIT ME HARD AND SOFT",
                2024.0,
                ArtSpec::Style(ArtStyle::Orbs),
                0.92,
                &[("BIRDS OF A FEATHER", 210.0, 0.99), ("LUNCH", 179.0, 0.84), ("WILDFLOWER", 261.0, 0.86)],
            )],
        ),
        artist(
            "Kendrick Lamar",
            0.95,
            vec![
                album(
                    "GNX",
                    2024.0,
                    ArtSpec::Style(ArtStyle::Type),
                    0.9,
                    &[("luther", 177.0, 0.92), ("squabble up", 157.0, 0.86), ("tv off", 220.0, 0.84)],
                ),
                album("DAMN.", 2017.0, ArtSpec::Style(ArtStyle::Stripes), 0.9, &[("HUMBLE.", 177.0, 0.94), ("DNA.", 185.0, 0.88)]),
            ],
        ),
        artist(
            "Fleetwood Mac",
            0.86,
            vec![album(
                "Rumours",
                1977.0,
                ArtSpec::Style(ArtStyle::Orbs),
                0.94,
                &[("Dreams", 257.0, 0.95), ("The Chain", 270.0, 0.86), ("Go Your Own Way", 218.0, 0.88)],
            )],
        ),
        artist(
            "Daft Punk",
            0.88,
            vec![
                album(
                    "Random Access Memories",
                    2013.0,
                    ArtSpec::Style(ArtStyle::Sun),
                    0.9,
                    &[
                        ("Get Lucky (feat. Pharrell Williams & Nile Rodgers)", 369.0, 0.94),
                        ("Instant Crush (feat. Julian Casablancas)", 337.0, 0.86),
                    ],
                ),
                album(
                    "Discovery",
                    2001.0,
                    ArtSpec::Style(ArtStyle::Type),
                    0.88,
                    &[("One More Time", 320.0, 0.92), ("Digital Love", 301.0, 0.84)],
                ),
            ],
        ),
        artist(
            "Lorde",
            0.82,
            vec![album(
                "Melodrama",
                2017.0,
                ArtSpec::Style(ArtStyle::Figure),
                0.9,
                &[("Green Light", 234.0, 0.88), ("Supercut", 277.0, 0.8)],
            )],
        ),
    ]
}

fn worst_artists() -> Vec<ArtistSpec> {
    let mut out = vec![
        artist(
            "Fiona Apple",
            0.7,
            vec![album(
                "When the Pawn Hits the Conflicts He Thinks Like a King What He Knows Throws the Blows When He Goes to the Fight and He’ll Win the Whole Thing ’fore He Enters the Ring There’s No Body to Batter When Your Mind Is Your Might So When You Go Solo, You Hold Your Own Hand and Remember That Depth Is the Greatest of Heights and If You Know Where You Stand, Then You Know Where to Land and If You Fall It Won’t Matter, Cuz You’ll Know That You’re Right",
                1999.0,
                ArtSpec::Style(ArtStyle::Halftone),
                0.72,
                &[("Paper Bag", 220.0, 0.8), ("Fast as You Can", 280.0, 0.74)],
            )],
        ),
        artist(
            "DJ Khaled",
            0.8,
            vec![AlbumSpec {
                title: "Grateful",
                year: 2017.0,
                art: Some(ArtSpec::Style(ArtStyle::Type)),
                pop: 0.7,
                artists: Some("DJ Khaled, Justin Bieber, Quavo, Chance the Rapper & Lil Wayne"),
                songs: &[("I’m the One (feat. Justin Bieber, Quavo, Chance the Rapper & Lil Wayne)", 288.0, 0.86)],
            }],
        ),
        artist("!!!", 0.4, vec![album("Myth Takes", 2007.0, ArtSpec::Style(ArtStyle::Grid), 0.4, &[("Must Be the Moon", 310.0, 0.4)])]),
        artist(
            "...And You Will Know Us by the Trail of Dead",
            0.45,
            vec![album("Source Tags & Codes", 2002.0, ArtSpec::Style(ArtStyle::Figure), 0.5, &[("Another Morning Stoner", 343.0, 0.5)])],
        ),
        artist(
            "AC/DC",
            0.92,
            vec![album(
                "Back in Black",
                1980.0,
                ArtSpec::Solid("#0b0b0c"),
                0.94,
                &[("Back In Black", 255.0, 0.95), ("You Shook Me All Night Long", 210.0, 0.92)],
            )],
        ),
        artist(
            "Björk",
            0.7,
            vec![album("Homogenic", 1997.0, ArtSpec::Style(ArtStyle::Orbs), 0.72, &[("Jóga", 305.0, 0.74), ("Bachelorette", 312.0, 0.68)])],
        ),
        artist(
            "Sigur Rós",
            0.66,
            vec![album(
                "Ágætis byrjun",
                1999.0,
                ArtSpec::Style(ArtStyle::Sun),
                0.7,
                &[("Svefn-g-englar", 604.0, 0.7), ("Starálfur", 407.0, 0.64)],
            )],
        ),
    ];
    out.push(ArtistSpec {
        name: "Kendrick Lamar",
        id: Some("ar-Kendrick Lamar"),
        albums_only: true,
        pop: 0.95,
        art: ArtistArt::Default,
        genre: None,
        albums: vec![album("i - Single", 2014.0, ArtSpec::Style(ArtStyle::Type), 0.6, &[("i", 231.0, 0.7)])],
    });
    out.extend([
        artist(
            "X",
            0.4,
            vec![album("Los Angeles", 1980.0, ArtSpec::Style(ArtStyle::Stripes), 0.42, &[("Johny Hit and Run Paulene", 168.0, 0.4)])],
        ),
        artist(
            "米津玄師",
            0.85,
            vec![
                album("KICK BACK - Single", 2022.0, ArtSpec::Style(ArtStyle::Grid), 0.84, &[("KICK BACK", 193.0, 0.9)]),
                album("STRAY SHEEP", 2020.0, ArtSpec::Style(ArtStyle::Figure), 0.82, &[("Lemon", 255.0, 0.92), ("感電", 274.0, 0.84)]),
            ],
        ),
        artist(
            "YOASOBI",
            0.86,
            vec![album(
                "THE BOOK",
                2021.0,
                ArtSpec::Style(ArtStyle::Type),
                0.84,
                &[("夜に駆ける", 261.0, 0.94), ("アイドル", 213.0, 0.95)],
            )],
        ),
        artist(
            "عمرو دياب",
            0.8,
            vec![album("تملي معاك", 2000.0, ArtSpec::Style(ArtStyle::Sun), 0.78, &[("تملي معاك", 315.0, 0.86), ("قمرين", 290.0, 0.74)])],
        ),
    ]);
    out.push(ArtistSpec {
        name: "Nirvana",
        id: Some("ar-nirvana-us"),
        genre: Some("Grunge"),
        pop: 0.92,
        art: ArtistArt::Default,
        albums_only: false,
        albums: vec![album(
            "Nevermind (Remastered)",
            1991.0,
            ArtSpec::Style(ArtStyle::Orbs),
            0.94,
            &[("Smells Like Teen Spirit", 301.0, 0.97), ("Come As You Are", 219.0, 0.92)],
        )],
    });
    out.push(ArtistSpec {
        name: "Nirvana",
        id: Some("ar-nirvana-uk"),
        genre: Some("Psychedelic Pop"),
        pop: 0.3,
        art: ArtistArt::Missing,
        albums_only: false,
        albums: vec![AlbumSpec {
            title: "The Story of Simon Simopath",
            year: 1968.0,
            art: None,
            pop: 0.3,
            artists: None,
            songs: &[("Wings of Love", 162.0, 0.3)],
        }],
    });
    out.extend([
        artist(
            "The Beatles",
            0.95,
            vec![album(
                "The Beatles (The White Album)",
                1968.0,
                ArtSpec::Solid("#f4f3ef"),
                0.9,
                &[("Blackbird", 138.0, 0.92), ("While My Guitar Gently Weeps", 285.0, 0.9)],
            )],
        ),
        artist(
            "Metallica",
            0.9,
            vec![album(
                "Metallica",
                1991.0,
                ArtSpec::Solid("#101011"),
                0.9,
                &[("Enter Sandman", 331.0, 0.95), ("Nothing Else Matters", 388.0, 0.94)],
            )],
        ),
        artist(
            "Charli xcx",
            0.88,
            vec![album(
                "BRAT",
                2024.0,
                ArtSpec::Solid("#8ace00"),
                0.92,
                &[("360", 133.0, 0.9), ("Von dutch", 140.0, 0.88), ("Apple", 151.0, 0.86)],
            )],
        ),
    ]);
    out
}

const DEMO_PLAYLISTS: &[(&str, &str, f64)] = &[
    ("Today’s Hits", "Apple Music Pop", 0.96),
    ("Chill Vibes", "Apple Music Chill", 0.9),
    ("Pure Focus", "Apple Music", 0.8),
    ("Rap Life", "Apple Music Hip-Hop", 0.9),
    ("Taylor Swift Essentials", "Apple Music Pop", 0.88),
    ("Frank Ocean Essentials", "Apple Music R&B", 0.76),
    ("Indie Nights", "Apple Music Alternative", 0.7),
];

const DEMO_STATIONS: &[(&str, &str, f64)] = &[
    ("Apple Music 1", "The new music that matters", 0.9),
    ("Apple Music Hits", "Songs you know and love", 0.84),
    ("Taylor Swift Radio", "", 0.8),
    ("Frank Ocean Radio", "", 0.66),
];

const WORST_PLAYLISTS: &[(&str, &str, f64)] =
    &[("Apple Music’s 100 Best Albums: The Complete List, Ranked From 100 to 1", "Apple Music", 0.7), ("Untitled Playlist", "", 0.2)];

const WORST_STATIONS: &[(&str, &str, f64)] = &[(
    "Beats 1 Replay: The Zane Lowe Show with Very Special Guests — Live from Los Angeles",
    "Hosted by Zane Lowe, Ebro Darden, Brooke Reese and friends every weekday",
    0.5,
)];

#[derive(Clone)]
struct SearchItem {
    entry: CatalogEntry,
    kind: CatalogEntryKind,
    name: String,
    secondary: String,
    tertiary: String,
    prominence: f64,
}

fn item_of(entry: CatalogEntry, prominence: f64) -> SearchItem {
    let (kind, name, secondary, tertiary) = match &entry {
        CatalogEntry::Song { track } => (
            CatalogEntryKind::Song,
            track.title.clone(),
            track.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "),
            track.album.clone().unwrap_or_default(),
        ),
        CatalogEntry::Album { album } => {
            (CatalogEntryKind::Album, album.title.clone(), album.subtitle.clone().unwrap_or_default(), String::new())
        }
        CatalogEntry::Playlist { playlist } => {
            (CatalogEntryKind::Playlist, playlist.title.clone(), playlist.subtitle.clone().unwrap_or_default(), String::new())
        }
        CatalogEntry::Artist { artist } => (CatalogEntryKind::Artist, artist.name.clone(), String::new(), String::new()),
        CatalogEntry::Station { station } => (CatalogEntryKind::Station, station.name.clone(), String::new(), String::new()),
    };
    SearchItem { entry, kind, name, secondary, tertiary, prominence }
}

fn artwork(art: Option<ArtSpec>, label: &str, seed: &mut i32) -> Option<cadence_protocol::ArtworkRef> {
    match art? {
        ArtSpec::Solid(color) => Some(solid_artwork(color)),
        ArtSpec::Style(style) => {
            let out = styled_artwork(*seed, style, label);
            *seed += 1;
            Some(out)
        }
    }
}

fn build(artists: Vec<ArtistSpec>, playlists: &[(&str, &str, f64)], stations: &[(&str, &str, f64)], seed: &mut i32) -> Vec<SearchItem> {
    let mut items = Vec::new();
    for artist in artists {
        let artist_id = artist.id.map(str::to_string).unwrap_or_else(|| format!("ar-{}", artist.name));
        let art = match artist.art {
            ArtistArt::Default => artwork(Some(ArtSpec::Style(ArtStyle::Figure)), artist.name, seed),
            ArtistArt::Missing => None,
        };
        if !artist.albums_only {
            items.push(item_of(
                CatalogEntry::Artist {
                    artist: Arc::new(CatalogArtist {
                        id: artist_id.clone(),
                        route: ROUTE,
                        provider: PROVIDER,
                        name: artist.name.into(),
                        artwork: art,
                        genre: artist.genre.map(str::to_string),
                    }),
                },
                artist.pop,
            ));
        }
        for album in artist.albums {
            let album_id = format!("al-{artist_id}-{}", album.title);
            let cover = artwork(album.art, album.title, seed);
            items.push(item_of(
                CatalogEntry::Album {
                    album: Arc::new(CatalogContainer {
                        kind: ContainerKind::Album,
                        id: album_id.clone(),
                        route: ROUTE,
                        provider: PROVIDER,
                        title: album.title.into(),
                        subtitle: Some(artist.name.into()),
                        artwork: cover.clone(),
                        item_count: Some(album.songs.len() as f64),
                        year: Some(album.year),
                        release_date: None,
                        is_library_item: false,
                    }),
                },
                album.pop,
            ));
            for (i, (title, seconds, pop)) in album.songs.iter().enumerate() {
                let id = format!("{ROUTE}:{album_id}:{i}");
                let names: Vec<&str> = album.artists.unwrap_or(artist.name).split(", ").flat_map(|part| part.split(" & ")).collect();
                let track = TrackRef {
                    id: id.clone(),
                    route: ROUTE,
                    provider: PROVIDER,
                    title: (*title).into(),
                    artists: names.into_iter().map(|name| cadence_protocol::ArtistRef { name: name.into(), provider_id: None }).collect(),
                    album: Some(album.title.into()),
                    duration_ms: seconds * 1000.0,
                    track_number: Some((i + 1) as f64),
                    disc_number: None,
                    year: Some(album.year),
                    genre: None,
                    artwork: cover.clone(),
                    source: cadence_protocol::TrackSource::Provider {
                        provider_item_id: id.clone(),
                        uri: Some(format!("am:song:{id}")),
                        catalog_id: None,
                    },
                    replay_gain_db: None,
                    lyrics: None,
                    lyrics_offset_ms: None,
                    availability: cadence_protocol::Availability::Available,
                    availability_detail: None,
                };
                items.push(item_of(CatalogEntry::Song { track: Arc::new(track) }, *pop));
            }
        }
    }
    for (title, curator, pop) in playlists {
        let art = if *title == "Untitled Playlist" { None } else { artwork(Some(ArtSpec::Style(ArtStyle::Type)), title, seed) };
        items.push(item_of(
            CatalogEntry::Playlist {
                playlist: Arc::new(CatalogContainer {
                    kind: ContainerKind::Playlist,
                    id: format!("pl-{title}"),
                    route: ROUTE,
                    provider: PROVIDER,
                    title: (*title).into(),
                    subtitle: (!curator.is_empty()).then(|| (*curator).into()),
                    artwork: art,
                    item_count: None,
                    year: None,
                    release_date: None,
                    is_library_item: false,
                }),
            },
            *pop,
        ));
    }
    for (name, subtitle, pop) in stations {
        let art = if subtitle.starts_with("Hosted") { None } else { artwork(Some(ArtSpec::Style(ArtStyle::Orbs)), name, seed) };
        items.push(item_of(
            CatalogEntry::Station {
                station: Arc::new(CatalogStation {
                    id: format!("st-{name}"),
                    route: ROUTE,
                    provider: PROVIDER,
                    name: (*name).into(),
                    subtitle: (!subtitle.is_empty()).then(|| (*subtitle).into()),
                    artwork: art,
                }),
            },
            *pop,
        ));
    }
    items
}

pub struct SearchCatalogs {
    demo: Vec<SearchItem>,
    worst: Vec<SearchItem>,
}

impl SearchCatalogs {
    pub fn new() -> Self {
        // The TypeScript module builds its demo catalog twice while initialising both modes, so
        // its artwork seed stream continues across the second build. Repeating that construction
        // keeps the two modes byte-identical to the React fixtures.
        let mut seed = 701;
        let demo = build(demo_artists(), DEMO_PLAYLISTS, DEMO_STATIONS, &mut seed);
        let mut worst = build(demo_artists(), DEMO_PLAYLISTS, DEMO_STATIONS, &mut seed);
        worst.extend(build(worst_artists(), WORST_PLAYLISTS, WORST_STATIONS, &mut seed));
        Self { demo, worst }
    }
}

fn fold_char(c: char) -> String {
    let decomposed: String = c.nfkd().collect();
    let without_marks: String = decomposed.chars().filter(|c| !('\u{0300}'..='\u{036f}').contains(c)).collect();
    let folded = without_marks.to_lowercase();
    if !folded.is_empty() && folded.chars().all(char::is_alphanumeric) { folded } else { " ".into() }
}

fn normalize(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        out.push_str(&fold_char(c));
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() { text.trim().to_lowercase() } else { collapsed }
}

fn unspaced(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            c,
            '\u{4e00}'..='\u{9fff}'
                | '\u{3400}'..='\u{4dbf}'
                | '\u{3040}'..='\u{309f}'
                | '\u{30a0}'..='\u{30ff}'
                | '\u{ac00}'..='\u{d7af}'
                | '\u{1100}'..='\u{11ff}'
                | '\u{0e00}'..='\u{0e7f}'
                | '\u{0e80}'..='\u{0eff}'
                | '\u{1780}'..='\u{17ff}'
                | '\u{1000}'..='\u{109f}'
        )
    })
}

fn words_of(text: &str) -> Vec<String> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let normalized = normalize(text);
    let words: Vec<String> = normalized.split(' ').map(str::to_string).collect();
    if words.len() > 1 {
        let mut out = words.clone();
        out.push(words.join(""));
        out
    } else {
        words
    }
}

struct Prepared {
    name: String,
    name_words: Vec<String>,
    joined: String,
    other: Vec<String>,
}

fn prep(item: &SearchItem) -> Prepared {
    let name = normalize(&item.name);
    Prepared {
        name_words: name.split(' ').map(str::to_string).collect(),
        joined: name.replace(' ', ""),
        name,
        other: [words_of(&item.secondary), words_of(&item.tertiary)].concat(),
    }
}

fn near_prefix(token: &str, word: &str) -> bool {
    let token_chars: Vec<char> = token.chars().collect();
    let word_chars: Vec<char> = word.chars().collect();
    if token_chars.len() < 5 || token_chars.first() != word_chars.first() {
        return false;
    }
    for len in [token_chars.len().saturating_sub(1), token_chars.len(), token_chars.len() + 1] {
        let w: Vec<char> = word_chars.iter().copied().take(len).collect();
        if w.len().abs_diff(token_chars.len()) > 1 {
            continue;
        }
        let mut before = vec![0usize; w.len() + 1];
        let mut prev: Vec<usize> = (0..=w.len()).collect();
        for i in 1..=token_chars.len() {
            let mut cur = vec![i];
            for j in 1..=w.len() {
                let mut d = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + usize::from(token_chars[i - 1] != w[j - 1]));
                if i > 1 && j > 1 && token_chars[i - 1] == w[j - 2] && token_chars[i - 2] == w[j - 1] {
                    d = d.min(before[j - 2] + 1);
                }
                cur.push(d);
            }
            before = prev;
            prev = cur;
        }
        if prev[w.len()] <= 1 {
            return true;
        }
    }
    false
}

fn kind_bias(kind: CatalogEntryKind) -> f64 {
    match kind {
        CatalogEntryKind::Artist => 0.06,
        CatalogEntryKind::Song => 0.03,
        CatalogEntryKind::Album => 0.02,
        CatalogEntryKind::Playlist => 0.0,
        CatalogEntryKind::Station => -0.03,
    }
}

fn match_strength(q: &str, tokens: &[String], prepared: &Prepared) -> f64 {
    let prefix = |t: &str, w: &str| w.starts_with(t);
    let q_joined = q.replace(' ', "");
    if prepared.name == q || prepared.joined == q_joined {
        return 1.0;
    }
    if prepared.name.starts_with(q) || (q.chars().count() > 1 && prepared.joined.starts_with(&q_joined)) {
        return 0.86 + 0.08 * (q.chars().count() as f64 / prepared.name.chars().count().max(1) as f64);
    }
    if tokens.iter().all(|t| prepared.name_words.iter().any(|w| prefix(t, w))) {
        return 0.72;
    }
    if (q.chars().count() > 2 || unspaced(q)) && prepared.name.contains(q) {
        return 0.5;
    }
    let all: Vec<&String> = prepared.name_words.iter().chain(prepared.other.iter()).collect();
    let everywhere = tokens.iter().all(|t| all.iter().any(|w| prefix(t, w)));
    if everywhere && tokens.iter().any(|t| prepared.name_words.iter().any(|w| prefix(t, w))) {
        return 0.62;
    }
    if everywhere {
        return 0.34;
    }
    let typo = |t: &str| prepared.name_words.iter().any(|w| near_prefix(t, w));
    if tokens.iter().any(|t| typo(t)) && tokens.iter().all(|t| all.iter().any(|w| prefix(t, w)) || typo(t)) {
        return 0.42;
    }
    0.0
}

fn score(q: &str, tokens: &[String], item: &SearchItem) -> f64 {
    let strength = match_strength(q, tokens, &prep(item));
    if strength == 0.0 { 0.0 } else { strength * (0.6 + 0.4 * item.prominence) + kind_bias(item.kind) * strength }
}

fn rank(query: &str, items: &[SearchItem]) -> Vec<(SearchItem, f64)> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let q = normalize(query);
    let tokens: Vec<String> = q.split(' ').map(str::to_string).collect();
    let mut out: Vec<(SearchItem, f64)> = items
        .iter()
        .filter_map(|item| {
            let s = score(&q, &tokens, item);
            (s > 0.0).then(|| (item.clone(), s))
        })
        .collect();
    out.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(Ordering::Equal)
            .then_with(|| b.0.prominence.partial_cmp(&a.0.prominence).unwrap_or(Ordering::Equal))
    });
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchMode {
    #[default]
    Normal,
    Empty,
    Offline,
}

fn kind_title(kind: CatalogEntryKind) -> &'static str {
    match kind {
        CatalogEntryKind::Song => "Songs",
        CatalogEntryKind::Artist => "Artists",
        CatalogEntryKind::Album => "Albums",
        CatalogEntryKind::Playlist => "Playlists",
        CatalogEntryKind::Station => "Radio",
    }
}

pub fn mock_apple_search(text: &str, mode: SearchMode, worst: bool, catalogs: &SearchCatalogs, limit: usize) -> Result<CatalogPage> {
    if mode == SearchMode::Offline {
        return Err(CadenceError::new("Apple Music API: The network connection was lost."));
    }
    if mode == SearchMode::Empty {
        return Ok(CatalogPage { title: Some(format!("Search: {text}")), sections: Vec::new(), ..Default::default() });
    }
    let items = if worst { &catalogs.worst } else { &catalogs.demo };
    let ranked = rank(text, items);
    let mut sections = Vec::new();
    let top: Vec<CatalogEntry> = ranked.iter().take(6).map(|s| s.0.entry.clone()).collect();
    if !top.is_empty() {
        sections.push(CatalogSection { id: SEARCH_TOP_SECTION_ID.into(), title: "Top Results".into(), subtitle: None, entries: top });
    }
    for kind in
        [CatalogEntryKind::Album, CatalogEntryKind::Artist, CatalogEntryKind::Playlist, CatalogEntryKind::Song, CatalogEntryKind::Station]
    {
        let entries: Vec<CatalogEntry> = ranked.iter().filter(|s| s.0.kind == kind).take(limit).map(|s| s.0.entry.clone()).collect();
        if !entries.is_empty() {
            sections.push(CatalogSection {
                id: format!(
                    "search-{}s",
                    match kind {
                        CatalogEntryKind::Album => "album",
                        CatalogEntryKind::Artist => "artist",
                        CatalogEntryKind::Playlist => "playlist",
                        CatalogEntryKind::Song => "song",
                        CatalogEntryKind::Station => "station",
                    }
                ),
                title: kind_title(kind).into(),
                subtitle: None,
                entries,
            });
        }
    }
    Ok(CatalogPage { title: Some(format!("Search: {text}")), sections, ..Default::default() })
}
