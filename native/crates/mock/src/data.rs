use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use cadence_protocol::{ArtistRef, ArtworkRef, Availability, LibraryAlbum, ProviderId, RouteCapabilities, RouteId, TrackRef, TrackSource};

#[derive(Clone, Copy)]
pub struct Mulberry32 {
    seed: i32,
}

impl Mulberry32 {
    pub fn new(seed: i32) -> Self {
        Self { seed }
    }

    pub fn next(&mut self) -> f64 {
        self.seed = self.seed.wrapping_add(0x6d2b79f5);
        let seed = self.seed;
        let mut t = (seed ^ ((seed as u32 >> 15) as i32)).wrapping_mul(1 | seed);
        t = t.wrapping_add((t ^ ((t as u32 >> 7) as i32)).wrapping_mul(61 | t)) ^ t;
        ((t ^ ((t as u32 >> 14) as i32)) as u32) as f64 / 4_294_967_296.0
    }

    fn usize_below(&mut self, upper: usize) -> usize {
        (self.next() * upper as f64).floor() as usize
    }
}

fn encode_uri_component(text: &str) -> String {
    let mut out = String::new();
    for &byte in text.as_bytes() {
        let keep = matches!(byte, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')');
        if keep {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn esc(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtStyle {
    Orbs,
    Sun,
    Figure,
    Grid,
    Type,
    Stripes,
    Halftone,
}

const STYLES: [ArtStyle; 7] =
    [ArtStyle::Orbs, ArtStyle::Sun, ArtStyle::Figure, ArtStyle::Grid, ArtStyle::Type, ArtStyle::Stripes, ArtStyle::Halftone];

/// The deterministic SVG cover generator used by the React mock. Keeping the data URI byte-for-byte
/// identical also keeps palette extraction and screenshot comparisons stable.
pub fn svg_artwork(seed: i32, style: Option<ArtStyle>, label: Option<&str>) -> String {
    let mut rng = Mulberry32::new(seed);
    let kind = style.unwrap_or(STYLES[(seed as usize) % STYLES.len()]);
    let h1 = (rng.next() * 360.0).floor() as i32;
    let h2 = (h1 + 30 + (rng.next() * 60.0).floor() as i32).rem_euclid(360);
    let h3 = (h1 + 180 + (rng.next() * 40.0).floor() as i32).rem_euclid(360);
    let mut body = Vec::new();
    let mut defs = Vec::new();
    match kind {
        ArtStyle::Sun => {
            defs.push(format!("<linearGradient id=\"sky\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\"><stop offset=\"0\" stop-color=\"hsl({h1} 70% 62%)\"/><stop offset=\"1\" stop-color=\"hsl({h2} 75% 38%)\"/></linearGradient>"));
            body.push("<rect width=\"600\" height=\"600\" fill=\"url(#sky)\"/>".to_string());
            body.push(format!(
                "<circle cx=\"{}\" cy=\"300\" r=\"150\" fill=\"hsl({} 95% 82%)\"/>",
                250 + (rng.next() * 100.0).floor() as i32,
                h1 + 20
            ));
            body.push(format!("<rect y=\"360\" width=\"600\" height=\"240\" fill=\"hsl({h2} 55% 18%)\"/>"));
            for i in 0..6 {
                body.push(format!(
                    "<rect y=\"{}\" x=\"{}\" width=\"{}\" height=\"5\" rx=\"2.5\" fill=\"hsl({} 95% 82%)\" opacity=\"{:.2}\"/>",
                    372 + i * 22,
                    60 + i * 18,
                    480 - i * 36,
                    h1 + 20,
                    0.6 - i as f64 * 0.09
                ));
            }
        }
        ArtStyle::Figure => {
            defs.push(format!("<radialGradient id=\"glow\" cx=\"0.45\" cy=\"0.4\" r=\"0.7\"><stop offset=\"0\" stop-color=\"hsl({h1} 85% 46%)\"/><stop offset=\"1\" stop-color=\"hsl({h1} 80% 8%)\"/></radialGradient>"));
            defs.push("<filter id=\"soft\"><feGaussianBlur stdDeviation=\"2.5\"/></filter>".to_string());
            body.push("<rect width=\"600\" height=\"600\" fill=\"url(#glow)\"/>".to_string());
            body.push(format!("<g filter=\"url(#soft)\" fill=\"hsl({} 40% 88%)\"><path d=\"M210 140 C300 60 420 120 400 220 C385 300 300 300 330 380 C350 440 300 520 250 540 C270 470 230 420 190 380 C140 330 150 220 210 140Z\" opacity=\".92\"/><path d=\"M380 210 C460 230 500 300 470 340 C430 300 400 290 360 280Z\" opacity=\".7\"/></g>", h1 + 25));
            body.push(format!(
                "<ellipse cx=\"300\" cy=\"300\" rx=\"60\" ry=\"90\" fill=\"hsl({h1} 60% 10%)\" opacity=\".55\" filter=\"url(#soft)\"/>"
            ));
        }
        ArtStyle::Grid => {
            body.push(format!("<rect width=\"600\" height=\"600\" fill=\"hsl({h1} 12% 12%)\"/>"));
            for y in 0..8 {
                for x in 0..8 {
                    if (x + y) % 2 == 0 {
                        body.push(format!(
                            "<rect x=\"{}\" y=\"{}\" width=\"63\" height=\"63\" rx=\"4\" fill=\"hsl({h1} 18% {}%)\" transform=\"rotate(45 {} {})\" opacity=\".9\"/>",
                            x * 75 + 6,
                            y * 75 + 6,
                            58 + (rng.next() * 14.0).floor() as i32,
                            x * 75 + 37,
                            y * 75 + 37
                        ));
                    }
                }
            }
            body.push(format!(
                "<circle cx=\"{}\" cy=\"{}\" r=\"22\" fill=\"hsl({h3} 85% 50%)\"/>",
                280 + (rng.next() * 40.0).floor() as i32,
                300 + (rng.next() * 40.0).floor() as i32
            ));
        }
        ArtStyle::Type => {
            defs.push(format!("<linearGradient id=\"t\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"1\"><stop offset=\"0\" stop-color=\"hsl({h1} 95% 60%)\"/><stop offset=\"1\" stop-color=\"hsl({h2} 95% 45%)\"/></linearGradient>"));
            body.push("<rect width=\"600\" height=\"600\" fill=\"url(#t)\"/>".to_string());
            let words: Vec<&str> = label.unwrap_or("Cadence").split(' ').take(3).collect();
            for (i, word) in words.iter().enumerate() {
                let size = (1000 / word.chars().count().max(5)).min(120);
                body.push(format!(
                    "<text x=\"300\" y=\"{}\" font-family=\"Segoe UI, Helvetica, Arial, sans-serif\" font-weight=\"800\" font-size=\"{}\" fill=\"hsl({h1} 100% 97%)\" text-anchor=\"middle\" letter-spacing=\"-3\">{}</text>",
                    300_isize - (words.len() as isize - 1) * 55 + i as isize * 110 + 36,
                    size,
                    esc(word)
                ));
            }
        }
        ArtStyle::Stripes => {
            body.push(format!("<rect width=\"600\" height=\"600\" fill=\"hsl({h1} 30% 10%)\"/>"));
            for i in 0..9 {
                let hue = if i % 2 == 1 { h1 } else { h2 };
                body.push(format!(
                    "<rect x=\"{}\" y=\"{}\" width=\"48\" height=\"{}\" rx=\"24\" fill=\"hsl({hue} 75% {}%)\" opacity=\".92\"/>",
                    i * 66 + 6,
                    120 + (rng.next() * 80.0).floor() as i32,
                    260 + (rng.next() * 120.0).floor() as i32,
                    48 + i * 3
                ));
            }
        }
        ArtStyle::Halftone => {
            body.push(format!("<rect width=\"600\" height=\"600\" fill=\"hsl({h1} 14% 9%)\"/>"));
            for y in 0..40 {
                for x in 0..40 {
                    let xf = x as f64;
                    let yf = y as f64;
                    let d = (xf - 14.0 - yf * 0.35 + (yf / 4.0).sin() * 4.0).abs();
                    let r = (6.2 - d * 0.55).max(0.0) + rng.next() * 0.6;
                    if r > 0.6 {
                        body.push(format!(
                            "<circle cx=\"{}\" cy=\"{}\" r=\"{:.1}\" fill=\"hsl({h1} 60% 84%)\"/>",
                            x * 15 + 7,
                            y * 15 + 7,
                            r
                        ));
                    }
                }
            }
        }
        ArtStyle::Orbs => {
            defs.push(format!("<linearGradient id=\"g\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"1\"><stop offset=\"0\" stop-color=\"hsl({h1} 55% 24%)\"/><stop offset=\"1\" stop-color=\"hsl({h2} 60% 14%)\"/></linearGradient>"));
            body.push("<rect width=\"600\" height=\"600\" fill=\"url(#g)\"/>".to_string());
            for i in 0..5 {
                body.push(format!(
                    "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"hsl({} 70% {}%)\" opacity=\"{:.2}\"/>",
                    (rng.next() * 600.0).floor() as i32,
                    (rng.next() * 600.0).floor() as i32,
                    (80.0 + rng.next() * 260.0).floor() as i32,
                    if i % 2 == 1 { h2 } else { h3 },
                    45 + (rng.next() * 20.0).floor() as i32,
                    0.18 + rng.next() * 0.25
                ));
            }
        }
    }
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"600\" height=\"600\" viewBox=\"0 0 600 600\"><defs>{}</defs>{}</svg>",
        defs.join(""),
        body.join("")
    );
    format!("data:image/svg+xml;utf8,{}", encode_uri_component(&svg))
}

pub fn solid_artwork(color: &str) -> ArtworkRef {
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"600\" height=\"600\"><rect width=\"600\" height=\"600\" fill=\"{color}\"/></svg>"
    );
    ArtworkRef { url: format!("data:image/svg+xml;utf8,{}", encode_uri_component(&svg)), width: Some(600.0), height: Some(600.0) }
}

pub fn styled_artwork(seed: i32, style: ArtStyle, label: &str) -> ArtworkRef {
    ArtworkRef { url: svg_artwork(seed, Some(style), Some(label)), width: Some(600.0), height: Some(600.0) }
}

struct AlbumSpec {
    key: &'static str,
    title: &'static str,
    artist: &'static str,
    year: f64,
    route: RouteId,
    provider: ProviderId,
    genre: &'static [&'static str],
    art: ArtStyle,
    format: Option<&'static str>,
}

const ALBUMS: &[AlbumSpec] = &[
    AlbumSpec {
        key: "midnight-cartography",
        title: "Midnight Cartography",
        artist: "Aurora Fields",
        year: 2021.0,
        route: RouteId::Local,
        provider: ProviderId::Local,
        format: Some("flac"),
        genre: &["Indie", "Alternative"],
        art: ArtStyle::Figure,
    },
    AlbumSpec {
        key: "glass-meridian",
        title: "Glass Meridian",
        artist: "Novacane Hearts",
        year: 2023.0,
        route: RouteId::SpotifyLibrespot,
        provider: ProviderId::Spotify,
        genre: &["Electronic", "Ambient"],
        art: ArtStyle::Grid,
        format: None,
    },
    AlbumSpec {
        key: "verdant-static",
        title: "Verdant Static",
        artist: "Moss Cathedral",
        year: 2020.0,
        route: RouteId::SpotifyWeb,
        provider: ProviderId::Spotify,
        genre: &["Indie", "Alternative"],
        art: ArtStyle::Halftone,
        format: None,
    },
    AlbumSpec {
        key: "aurora-live",
        title: "Aurora Borealis Live",
        artist: "Fjordline",
        year: 2024.0,
        route: RouteId::AppleMusickit,
        provider: ProviderId::Apple,
        genre: &["Electronic", "Ambient"],
        art: ArtStyle::Sun,
        format: None,
    },
    AlbumSpec {
        key: "slow-machines",
        title: "Slow Machines",
        artist: "Tessellate",
        year: 2022.0,
        route: RouteId::YoutubeMusic,
        provider: ProviderId::Youtube,
        genre: &["Indie", "Alternative"],
        art: ArtStyle::Stripes,
        format: None,
    },
    AlbumSpec {
        key: "heavy-sun",
        title: "Heavy Sun",
        artist: "Orchard Kid",
        year: 2025.0,
        route: RouteId::Local,
        provider: ProviderId::Local,
        format: Some("flac"),
        genre: &["Hip-Hop"],
        art: ArtStyle::Type,
    },
    AlbumSpec {
        key: "ember-rites",
        title: "Ember Rites",
        artist: "Hollow Saints",
        year: 2025.0,
        route: RouteId::Local,
        provider: ProviderId::Local,
        format: Some("flac"),
        genre: &["Rock", "Alternative"],
        art: ArtStyle::Figure,
    },
    AlbumSpec {
        key: "paper-lanterns",
        title: "Paper Lanterns",
        artist: "Mira Lowe",
        year: 2022.0,
        route: RouteId::Local,
        provider: ProviderId::Local,
        format: Some("mp3"),
        genre: &["Pop"],
        art: ArtStyle::Orbs,
    },
    AlbumSpec {
        key: "ghosttide",
        title: "Ghosttide",
        artist: "Venture Lines",
        year: 2025.0,
        route: RouteId::Local,
        provider: ProviderId::Local,
        format: Some("flac"),
        genre: &["Indie", "Alternative"],
        art: ArtStyle::Halftone,
    },
    AlbumSpec {
        key: "northern-glass",
        title: "Northern Glass",
        artist: "Coastal Static",
        year: 2023.0,
        route: RouteId::Local,
        provider: ProviderId::Local,
        format: Some("flac"),
        genre: &["Electronic", "Ambient"],
        art: ArtStyle::Sun,
    },
];

const TITLES_A: &[&str] = &["Midnight", "Glass", "Verdant", "Slow", "Electric", "Pale", "Golden", "Silent", "Neon", "Paper"];
const TITLES_B: &[&str] = &["Cartography", "Meridian", "Static", "Machines", "Hymn", "Harbor", "Signal", "Weather", "Bloom", "Arcade"];
const TITLES_C: &[&str] = &["II", "Reprise", "Interlude", "Dawn Mix", "for Two", "Overture", "in Rain", "Epilogue"];

pub const LYRIC_LINES: &[&str] = &[
    "Signal on the wire",
    "Carry it through the night",
    "Static in the distance",
    "Everything is fine",
    "Hold the line, hold the line",
    "We are almost there",
    "Neon on the water",
    "Voices in the air",
    "I kept the porch light on for you",
    "Counting cars along the avenue",
    "Every window hums a different tune",
    "And none of them are you",
    "Tell me what you want from me",
    "Tell me what you need",
    "I would give you anything you ask for",
    "Even the part of me I keep",
    "Hold the line, hold the line",
    "We are almost there",
    "Paper boats on a silver tide",
    "Drifting out to the other side",
    "Everything is quiet now",
    "Everything is light",
];

pub fn demo_lrc(duration_ms: f64, lines: &[&str]) -> String {
    let mut rows = Vec::new();
    let mut t = 500.0;
    let mut i = 0usize;
    while t < duration_ms - 2000.0 {
        let m = (t / 60000.0).floor() as u32;
        let s = (t % 60000.0) / 1000.0;
        rows.push(format!("[{m:02}:{s:05.2}]{}", lines[i % lines.len()]));
        t += 4600.0 + (i % 3) as f64 * 700.0;
        i += 1;
    }
    rows.join("\n")
}

const WORST_ALBUM: &str = "An Extraordinarily Long Album Title That Keeps Going (Deluxe Anniversary Remastered Edition)";
const WORST_ARTIST: &str = "The Unreasonably Named Orchestra of Very Long Artist Names & Friends";
const WORST_TITLES: &[&str] = &[
    "A Song Whose Title Simply Refuses To End Before The Row Runs Out Of Room Entirely",
    "Supercalifragilisticexpialidociousandthensomemorewithoutanyspacesatall",
    "夜に駆ける — 月の光の中で踊る長い長いタイトル",
    "🌊🌊 Waves 🌊🌊",
    "I",
];

fn apply_worst_case(tracks: &mut [TrackRef], albums: &mut [LibraryAlbum]) {
    let Some(first) = albums.first_mut() else { return };
    let old_title = first.title.clone();
    first.title = WORST_ALBUM.into();
    first.artist = WORST_ARTIST.into();
    for (i, track) in tracks.iter_mut().filter(|t| t.album.as_deref() == Some(old_title.as_str())).enumerate() {
        track.album = Some(WORST_ALBUM.into());
        track.artists = if i == 1 {
            vec![
                ArtistRef { name: WORST_ARTIST.into(), provider_id: None },
                ArtistRef { name: "Featuring Another Person".into(), provider_id: None },
                ArtistRef { name: "And One More".into(), provider_id: None },
            ]
        } else {
            vec![ArtistRef { name: WORST_ARTIST.into(), provider_id: None }]
        };
        track.title = WORST_TITLES[i % WORST_TITLES.len()].into();
        if i == 1 {
            track.duration_ms = 4_000.0;
        }
        if i == 2 {
            track.duration_ms = 12_420_000.0;
        }
        if i == 3 {
            track.artists.clear();
            track.artwork = None;
        }
    }
}

#[derive(Clone)]
pub struct LibraryData {
    pub tracks: Vec<Arc<TrackRef>>,
    pub albums: Vec<Arc<LibraryAlbum>>,
}

// JavaScript rounds the multiplication and addition separately; LLVM must not fuse them.
#[inline(never)]
fn times_three_unfused(value: f64) -> f64 {
    value * 3.0
}

fn replay_gain(value: f64) -> f64 {
    -6.2 + times_three_unfused(value)
}

fn provider_name(provider: ProviderId) -> &'static str {
    match provider {
        ProviderId::Local => "local",
        ProviderId::Spotify => "spotify",
        ProviderId::Apple => "apple",
        ProviderId::Youtube => "youtube",
    }
}

pub fn make_library(worst_case: bool, track_count: Option<usize>) -> LibraryData {
    let mut tracks = Vec::new();
    let mut albums = Vec::new();
    for (ai, spec) in ALBUMS.iter().enumerate() {
        let mut rng = Mulberry32::new(ai as i32 * 7919 + 13);
        let artwork = styled_artwork(ai as i32 * 131 + 7, spec.art, spec.title);
        let n = 7 + (ai % 3);
        for i in 0..n {
            let mut title = format!("{} {}", TITLES_A[rng.usize_below(TITLES_A.len())], TITLES_B[rng.usize_below(TITLES_B.len())]);
            if rng.next() < 0.3 {
                title.push(' ');
                title.push_str(TITLES_C[rng.usize_below(TITLES_C.len())]);
            }
            let duration_ms = ((150.0 + rng.next() * 210.0) * 1000.0).floor();
            let source = if spec.route == RouteId::Local {
                let format = spec.format.unwrap_or("flac");
                TrackSource::File {
                    path: format!("/music/{}/{}/{:02} {}.{}", spec.artist, spec.title, i + 1, title, format),
                    format: Some(format.into()),
                }
            } else {
                TrackSource::Provider {
                    provider_item_id: format!("{}-{}", spec.key, i + 1),
                    uri: Some(format!("{}:{}:{}", provider_name(spec.provider), spec.key, i + 1)),
                    catalog_id: None,
                }
            };
            let replay_gain_db = (spec.route == RouteId::Local).then(|| replay_gain(rng.next()));
            tracks.push(TrackRef {
                id: format!("{}:{}-{}", spec.route, spec.key, i + 1),
                route: spec.route,
                provider: spec.provider,
                title,
                artists: vec![ArtistRef { name: spec.artist.into(), provider_id: None }],
                album: Some(spec.title.into()),
                duration_ms,
                track_number: Some((i + 1) as f64),
                disc_number: Some(1.0),
                year: Some(spec.year),
                genre: Some(spec.genre.iter().map(|s| (*s).into()).collect()),
                artwork: Some(artwork.clone()),
                source,
                replay_gain_db,
                lyrics: (i % 4 != 3).then(|| demo_lrc(duration_ms, LYRIC_LINES)),
                lyrics_offset_ms: None,
                availability: Availability::Available,
                availability_detail: None,
            });
        }
        albums.push(LibraryAlbum {
            id: spec.key.into(),
            title: spec.title.into(),
            artist: spec.artist.into(),
            year: Some(spec.year),
            artwork: Some(artwork),
            track_count: n as u32,
            genre: Some(spec.genre.iter().map(|s| (*s).into()).collect()),
        });
    }
    if worst_case {
        apply_worst_case(&mut tracks, &mut albums);
    }
    let mut tracks: Vec<Arc<TrackRef>> = tracks.into_iter().map(Arc::new).collect();
    if let Some(count) = track_count {
        if tracks.is_empty() {
            tracks = Vec::new();
        } else {
            let base = tracks;
            let mut sized = Vec::with_capacity(count);
            for i in 0..count {
                sized.push(base[i % base.len()].clone());
            }
            tracks = sized;
        }
    }
    LibraryData { tracks, albums: albums.into_iter().map(Arc::new).collect() }
}

pub struct DemoAlbum {
    pub key: &'static str,
    pub title: &'static str,
    pub artist: &'static str,
    pub year: f64,
    pub genre: &'static [&'static str],
    pub tracks: &'static [(&'static str, &'static str)],
}

pub const DEMO_LOCAL: &[DemoAlbum] = &[
    DemoAlbum {
        key: "rumours",
        title: "Rumours",
        artist: "Fleetwood Mac",
        year: 1977.0,
        genre: &["Rock"],
        tracks: &[
            ("Second Hand News", "2:43"),
            ("Dreams", "4:14"),
            ("Never Going Back Again", "2:02"),
            ("Don't Stop", "3:11"),
            ("Go Your Own Way", "3:38"),
            ("Songbird", "3:20"),
            ("The Chain", "4:28"),
            ("You Make Loving Fun", "3:31"),
            ("I Don't Want to Know", "3:11"),
            ("Oh Daddy", "3:56"),
            ("Gold Dust Woman", "4:51"),
        ],
    },
    DemoAlbum {
        key: "in-rainbows",
        title: "In Rainbows",
        artist: "Radiohead",
        year: 2007.0,
        genre: &["Alternative"],
        tracks: &[
            ("15 Step", "3:57"),
            ("Bodysnatchers", "4:02"),
            ("Nude", "4:15"),
            ("Weird Fishes/Arpeggi", "5:18"),
            ("All I Need", "3:48"),
            ("Faust Arp", "2:09"),
            ("Reckoner", "4:50"),
            ("House of Cards", "5:28"),
            ("Jigsaw Falling into Place", "4:08"),
            ("Videotape", "4:39"),
        ],
    },
    DemoAlbum {
        key: "random-access-memories",
        title: "Random Access Memories",
        artist: "Daft Punk",
        year: 2013.0,
        genre: &["Electronic"],
        tracks: &[
            ("Give Life Back to Music", "4:34"),
            ("The Game of Love", "5:21"),
            ("Giorgio by Moroder", "9:04"),
            ("Within", "3:48"),
            ("Instant Crush", "5:37"),
            ("Lose Yourself to Dance", "5:53"),
            ("Touch", "8:18"),
            ("Get Lucky", "6:09"),
            ("Beyond", "4:50"),
            ("Motherboard", "5:41"),
            ("Fragments of Time", "4:39"),
            ("Doin' It Right", "4:11"),
            ("Contact", "6:21"),
        ],
    },
    DemoAlbum {
        key: "currents",
        title: "Currents",
        artist: "Tame Impala",
        year: 2015.0,
        genre: &["Psychedelic", "Pop"],
        tracks: &[
            ("Let It Happen", "7:47"),
            ("Nangs", "1:47"),
            ("The Moment", "4:15"),
            ("Yes I'm Changing", "4:30"),
            ("Eventually", "5:19"),
            ("Gossip", "0:55"),
            ("The Less I Know the Better", "3:36"),
            ("Past Life", "3:48"),
            ("Disciples", "1:48"),
            ("'Cause I'm a Man", "4:01"),
            ("Reality in Motion", "4:12"),
            ("Love/Paranoia", "3:05"),
            ("New Person, Same Old Mistakes", "6:03"),
        ],
    },
    DemoAlbum {
        key: "blonde",
        title: "Blonde",
        artist: "Frank Ocean",
        year: 2016.0,
        genre: &["R&B"],
        tracks: &[
            ("Nikes", "5:14"),
            ("Ivy", "4:09"),
            ("Pink + White", "3:04"),
            ("Be Yourself", "1:26"),
            ("Solo", "4:17"),
            ("Skyline To", "3:04"),
            ("Self Control", "4:09"),
            ("Good Guy", "1:06"),
            ("Nights", "5:07"),
            ("Solo (Reprise)", "1:18"),
            ("Pretty Sweet", "2:38"),
            ("Facebook Story", "1:08"),
            ("Close to You", "1:25"),
            ("White Ferrari", "4:08"),
            ("Seigfried", "5:34"),
            ("Godspeed", "2:57"),
            ("Futura Free", "9:24"),
        ],
    },
];

pub const DEMO_APPLE: &[DemoAlbum] = &[
    DemoAlbum {
        key: "hit-me-hard-and-soft",
        title: "Hit Me Hard and Soft",
        artist: "Billie Eilish",
        year: 2024.0,
        genre: &["Pop"],
        tracks: &[
            ("Skinny", "3:39"),
            ("Lunch", "3:00"),
            ("Chihiro", "5:03"),
            ("Birds of a Feather", "3:30"),
            ("Wildflower", "4:21"),
            ("The Greatest", "4:54"),
            ("L'Amour de Ma Vie", "5:33"),
            ("The Diner", "3:06"),
            ("Bittersuite", "4:58"),
            ("Blue", "5:43"),
        ],
    },
    DemoAlbum {
        key: "after-hours",
        title: "After Hours",
        artist: "The Weeknd",
        year: 2020.0,
        genre: &["R&B", "Pop"],
        tracks: &[
            ("Alone Again", "4:10"),
            ("Too Late", "3:59"),
            ("Hardest to Love", "3:31"),
            ("Scared to Live", "3:11"),
            ("Snowchild", "4:07"),
            ("Escape from LA", "5:55"),
            ("Heartless", "3:18"),
            ("Faith", "4:43"),
            ("Blinding Lights", "3:20"),
            ("In Your Eyes", "3:57"),
            ("Save Your Tears", "3:35"),
            ("Repeat After Me (Interlude)", "3:15"),
            ("After Hours", "6:01"),
            ("Until I Bleed Out", "3:10"),
        ],
    },
    DemoAlbum {
        key: "good-kid-maad-city",
        title: "good kid, m.A.A.d city",
        artist: "Kendrick Lamar",
        year: 2012.0,
        genre: &["Hip-Hop"],
        tracks: &[
            ("Sherane a.k.a Master Splinter's Daughter", "4:33"),
            ("Bitch, Don't Kill My Vibe", "5:10"),
            ("Backseat Freestyle", "3:32"),
            ("The Art of Peer Pressure", "5:24"),
            ("Money Trees", "6:26"),
            ("Poetic Justice", "5:00"),
            ("good kid", "3:34"),
            ("m.A.A.d city", "5:50"),
            ("Swimming Pools (Drank)", "5:13"),
            ("Sing About Me, I'm Dying of Thirst", "12:03"),
            ("Real", "7:23"),
            ("Compton", "4:08"),
        ],
    },
    DemoAlbum {
        key: "melodrama",
        title: "Melodrama",
        artist: "Lorde",
        year: 2017.0,
        genre: &["Pop"],
        tracks: &[
            ("Green Light", "3:54"),
            ("Sober", "3:17"),
            ("Homemade Dynamite", "3:09"),
            ("The Louvre", "4:31"),
            ("Liability", "2:52"),
            ("Hard Feelings/Loveless", "6:07"),
            ("Sober II (Melodrama)", "2:58"),
            ("Writer in the Dark", "3:36"),
            ("Supercut", "4:37"),
            ("Liability (Reprise)", "2:16"),
            ("Perfect Places", "3:41"),
        ],
    },
];

pub const DEMO_LYRICS: &[&str] = &[
    "Lyrics scroll with the song, line by line",
    "Cadence reads them from the file’s tags",
    "or from an .lrc file beside the track",
    "The line being sung stays in focus",
    "Click any line to jump straight to it",
    "Apple Music songs bring their own lyrics",
    "These lines stand in for the real ones",
    "Press L to hide or show this panel",
];

pub fn demo_duration(text: &str) -> f64 {
    let mut parts = text.split(':');
    let minutes = parts.next().and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    let seconds = parts.next().and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    (minutes * 60.0 + seconds) * 1000.0
}

fn normalized_manifest_path() -> PathBuf {
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../apps/web/public/demo-art");
    let mut out = PathBuf::new();
    for component in input.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            component => out.push(component.as_os_str()),
        }
    }
    out
}

fn file_url(path: &Path) -> String {
    let mut text = path.to_string_lossy().replace('\\', "/");
    if !text.starts_with('/') {
        text.insert(0, '/');
    }
    let mut out = String::from("file://");
    for &byte in text.as_bytes() {
        let keep = matches!(byte, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':');
        if keep {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// `CADENCE_MOCK_COVERS=<folder>` swaps the covers for others of the same file names.
pub fn demo_artwork(key: &str) -> ArtworkRef {
    let root = std::env::var_os("CADENCE_MOCK_COVERS").map_or_else(normalized_manifest_path, PathBuf::from);
    ArtworkRef { url: format!("{}/{key}.jpg", file_url(&root)), width: Some(600.0), height: Some(600.0) }
}

fn build_demo(specs: &[DemoAlbum], route: RouteId, seed_offset: i32) -> LibraryData {
    let mut tracks = Vec::new();
    let mut albums = Vec::new();
    for (ai, spec) in specs.iter().enumerate() {
        let mut rng = Mulberry32::new(seed_offset + ai as i32 * 7919 + 13);
        let artwork = demo_artwork(spec.key);
        for (i, (title, length)) in spec.tracks.iter().enumerate() {
            let duration_ms = demo_duration(length);
            let source = if route == RouteId::Local {
                TrackSource::File {
                    path: format!("/music/{}/{}/{:02} {}.flac", spec.artist, spec.title, i + 1, title),
                    format: Some("flac".into()),
                }
            } else {
                TrackSource::Provider {
                    provider_item_id: format!("{}-{}", spec.key, i + 1),
                    uri: Some(format!("apple:{}:{}", spec.key, i + 1)),
                    catalog_id: None,
                }
            };
            tracks.push(Arc::new(TrackRef {
                id: format!("{}:{}-{}", route, spec.key, i + 1),
                route,
                provider: if route == RouteId::Local { ProviderId::Local } else { ProviderId::Apple },
                title: (*title).into(),
                artists: vec![ArtistRef { name: spec.artist.into(), provider_id: None }],
                album: Some(spec.title.into()),
                duration_ms,
                track_number: Some((i + 1) as f64),
                disc_number: Some(1.0),
                year: Some(spec.year),
                genre: Some(spec.genre.iter().map(|s| (*s).into()).collect()),
                artwork: Some(artwork.clone()),
                source,
                replay_gain_db: (route == RouteId::Local).then(|| replay_gain(rng.next())),
                lyrics: Some(demo_lrc(duration_ms, DEMO_LYRICS)),
                lyrics_offset_ms: None,
                availability: Availability::Available,
                availability_detail: None,
            }));
        }
        albums.push(Arc::new(LibraryAlbum {
            id: spec.key.into(),
            title: spec.title.into(),
            artist: spec.artist.into(),
            year: Some(spec.year),
            artwork: Some(artwork),
            track_count: spec.tracks.len() as u32,
            genre: Some(spec.genre.iter().map(|s| (*s).into()).collect()),
        }));
    }
    LibraryData { tracks, albums }
}

pub fn make_demo_library() -> (LibraryData, LibraryData) {
    (build_demo(DEMO_LOCAL, RouteId::Local, 0), build_demo(DEMO_APPLE, RouteId::AppleMusickit, 5_000_000))
}

pub fn make_capabilities() -> Vec<RouteCapabilities> {
    vec![
        RouteCapabilities {
            route: RouteId::Local,
            state: cadence_protocol::RouteState::Ready,
            state_detail: None,
            playback: cadence_protocol::PlaybackCapabilities {
                engine: cadence_protocol::PlaybackEngine::NativePcm,
                can_play: true,
                can_pause: true,
                can_seek: true,
                can_next_previous: true,
                gapless: cadence_protocol::Tri::Yes,
                exclusive_output: cadence_protocol::Tri::Unknown,
            },
            audio: cadence_protocol::AudioCapabilities {
                pcm_access: cadence_protocol::Tri::Yes,
                eq: cadence_protocol::Tri::Yes,
                replay_gain: cadence_protocol::Tri::Yes,
                quality_ceiling: Some("up to 32-bit/192kHz lossless".into()),
            },
            visuals: cadence_protocol::VisualsCapabilities { kind: cadence_protocol::VisualsKind::PcmFft },
            can_sign_out: false,
            account_id: None,
            signing_in: false,
            ad_playing: false,
            notes: vec!["Decoded into the shared Rust audio graph.".into()],
        },
        RouteCapabilities {
            route: RouteId::SpotifyLibrespot,
            state: cadence_protocol::RouteState::Ready,
            state_detail: None,
            playback: cadence_protocol::PlaybackCapabilities {
                engine: cadence_protocol::PlaybackEngine::NativePcm,
                can_play: true,
                can_pause: true,
                can_seek: true,
                can_next_previous: true,
                gapless: cadence_protocol::Tri::Unknown,
                exclusive_output: cadence_protocol::Tri::No,
            },
            audio: cadence_protocol::AudioCapabilities {
                pcm_access: cadence_protocol::Tri::Yes,
                eq: cadence_protocol::Tri::Yes,
                replay_gain: cadence_protocol::Tri::Yes,
                quality_ceiling: Some("Ogg Vorbis 320kbps".into()),
            },
            visuals: cadence_protocol::VisualsCapabilities { kind: cadence_protocol::VisualsKind::PcmFft },
            can_sign_out: false,
            account_id: None,
            signing_in: false,
            ad_playing: false,
            notes: vec!["Premium account required. Audio-key refusals can still occur per track.".into()],
        },
        RouteCapabilities {
            route: RouteId::SpotifyWeb,
            state: cadence_protocol::RouteState::Unauthenticated,
            state_detail: Some("Sign in to Spotify to enable the web-player route.".into()),
            playback: cadence_protocol::PlaybackCapabilities {
                engine: cadence_protocol::PlaybackEngine::ProviderEngine,
                can_play: false,
                can_pause: false,
                can_seek: false,
                can_next_previous: false,
                gapless: cadence_protocol::Tri::Unknown,
                exclusive_output: cadence_protocol::Tri::No,
            },
            audio: cadence_protocol::AudioCapabilities {
                pcm_access: cadence_protocol::Tri::No,
                eq: cadence_protocol::Tri::No,
                replay_gain: cadence_protocol::Tri::Unknown,
                quality_ceiling: Some("AAC 256kbps".into()),
            },
            visuals: cadence_protocol::VisualsCapabilities { kind: cadence_protocol::VisualsKind::Ambient },
            can_sign_out: false,
            account_id: None,
            signing_in: false,
            ad_playing: false,
            notes: vec!["Browser engine owns the stream; queue and transitions are provider-controlled.".into()],
        },
        RouteCapabilities {
            route: RouteId::AppleMusickit,
            state: cadence_protocol::RouteState::Degraded,
            state_detail: Some("Lossless unavailable on this build; playback falls back to AAC.".into()),
            playback: cadence_protocol::PlaybackCapabilities {
                engine: cadence_protocol::PlaybackEngine::ProviderEngine,
                can_play: true,
                can_pause: true,
                can_seek: true,
                can_next_previous: true,
                gapless: cadence_protocol::Tri::Unknown,
                exclusive_output: cadence_protocol::Tri::No,
            },
            audio: cadence_protocol::AudioCapabilities {
                pcm_access: cadence_protocol::Tri::Unknown,
                eq: cadence_protocol::Tri::No,
                replay_gain: cadence_protocol::Tri::Unknown,
                quality_ceiling: Some("AAC 256kbps".into()),
            },
            visuals: cadence_protocol::VisualsCapabilities { kind: cadence_protocol::VisualsKind::Ambient },
            can_sign_out: false,
            account_id: None,
            signing_in: false,
            ad_playing: false,
            notes: vec!["MusicKit playback runs in an isolated view.".into()],
        },
        RouteCapabilities {
            route: RouteId::YoutubeMusic,
            state: cadence_protocol::RouteState::Ready,
            state_detail: None,
            playback: cadence_protocol::PlaybackCapabilities {
                engine: cadence_protocol::PlaybackEngine::ProviderEngine,
                can_play: true,
                can_pause: true,
                can_seek: true,
                can_next_previous: true,
                gapless: cadence_protocol::Tri::No,
                exclusive_output: cadence_protocol::Tri::No,
            },
            audio: cadence_protocol::AudioCapabilities {
                pcm_access: cadence_protocol::Tri::Unknown,
                eq: cadence_protocol::Tri::Unknown,
                replay_gain: cadence_protocol::Tri::Unknown,
                quality_ceiling: Some("Opus ~160kbps".into()),
            },
            visuals: cadence_protocol::VisualsCapabilities { kind: cadence_protocol::VisualsKind::Ambient },
            can_sign_out: true,
            account_id: None,
            signing_in: false,
            ad_playing: false,
            notes: vec!["Next item is mirrored only when provider queue state confirms it.".into()],
        },
    ]
}
