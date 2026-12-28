//! The listener's app preferences, from the Settings page. Playback and audio settings are the
//! backend's and arrive with the snapshot.

use serde::{Deserialize, Deserializer, Serialize};

use crate::color::Rgb;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Accent {
    /// Follow the playing cover.
    #[default]
    Artwork,
    Rose,
    Amber,
    Mint,
    Sky,
    Violet,
}

impl Accent {
    pub const FIXED: [Self; 5] = [Self::Rose, Self::Amber, Self::Mint, Self::Sky, Self::Violet];

    pub fn label(self) -> &'static str {
        match self {
            Self::Artwork => "Artwork",
            Self::Rose => "Rose",
            Self::Amber => "Amber",
            Self::Mint => "Mint",
            Self::Sky => "Sky",
            Self::Violet => "Violet",
        }
    }

    /// The fixed colour; `None` when the accent follows the artwork.
    pub fn rgb(self) -> Option<Rgb> {
        match self {
            Self::Artwork => None,
            Self::Rose => Some([250, 88, 120]),
            Self::Amber => Some([245, 170, 66]),
            Self::Mint => Some([84, 214, 158]),
            Self::Sky => Some([92, 170, 250]),
            Self::Violet => Some([160, 130, 250]),
        }
    }
}

/// How the app draws window controls on Windows and Linux.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowControlStyle {
    #[default]
    Windows,
    Macos,
}

/// How Now Playing is laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NowPlayingStyle {
    /// The cover, framed, with its player under it and the lyrics beside it.
    #[default]
    Gallery,
    /// The lyrics as large as the window lets them be, and a small player in a glass pill.
    Verse,
    /// The queue's covers in a row, the lyrics as captions, the player along the bottom edge.
    Deck,
    /// The cover to the window's edges at the left, the lyrics along the round shore it ends in.
    Shore,
    /// The cover as high as the window, with everything else on one sheet of glass.
    Atrium,
}

impl NowPlayingStyle {
    pub const ALL: [Self; 5] = [Self::Gallery, Self::Verse, Self::Deck, Self::Shore, Self::Atrium];

    pub fn label(self) -> &'static str {
        match self {
            Self::Gallery => "Gallery",
            Self::Verse => "Verse",
            Self::Deck => "Deck",
            Self::Shore => "Shore",
            Self::Atrium => "Atrium",
        }
    }

    /// The part of a key or a file name that stands for it.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Gallery => "gallery",
            Self::Verse => "verse",
            Self::Deck => "deck",
            Self::Shore => "shore",
            Self::Atrium => "atrium",
        }
    }
}

/// How the player at the bottom of the window is laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlayerStyle {
    /// One floating capsule: the controls, the song with its line, the rest.
    #[default]
    Capsule,
    /// Three pieces of glass: the song, the controls, the rest.
    Islands,
    /// Across the whole page, with a large cover and the controls in the middle.
    Classic,
    /// The same in one low line, under a seek line as long as the page is wide.
    Slim,
    /// A small capsule in the corner that opens into the rest.
    Pocket,
    /// The cover is a record that rolls along the glass. The light it leaves is what has played.
    Trail,
}

impl PlayerStyle {
    pub const ALL: [Self; 6] = [Self::Capsule, Self::Islands, Self::Classic, Self::Slim, Self::Pocket, Self::Trail];

    pub fn label(self) -> &'static str {
        match self {
            Self::Capsule => "Capsule",
            Self::Islands => "Islands",
            Self::Classic => "Classic",
            Self::Slim => "Slim",
            Self::Pocket => "Pocket",
            Self::Trail => "Trail",
        }
    }

    /// The part of a key or a file name that stands for it.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Capsule => "capsule",
            Self::Islands => "islands",
            Self::Classic => "classic",
            Self::Slim => "slim",
            Self::Pocket => "pocket",
            Self::Trail => "trail",
        }
    }
}

/// How the sidebar shows the pages, the pins and the playlists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SidebarStyle {
    /// Four lists under each other.
    #[default]
    Classic,
    /// The same lists with one gliding plate, covers, and heads that say what they hold.
    Neat,
    /// Each service is a place of its own, with its pages and covers in a grid.
    Spaces,
    /// Records seen from their spines, each in the colour of its cover.
    Stack,
}

impl SidebarStyle {
    pub const ALL: [Self; 4] = [Self::Classic, Self::Neat, Self::Spaces, Self::Stack];

    pub fn label(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::Neat => "Neat",
            Self::Spaces => "Spaces",
            Self::Stack => "Stack",
        }
    }

    /// The part of a key or a file name that stands for it.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Neat => "neat",
            Self::Spaces => "spaces",
            Self::Stack => "stack",
        }
    }
}

/// How an album, playlist or station on a shelf or in a grid is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CardStyle {
    /// The cover alone with its words under it.
    #[default]
    Clean,
    /// Sharp corners and large titles, and the record slides out of its sleeve.
    Vinyl,
    /// Very round corners, with the words centred.
    Soft,
    /// The cover runs into a foot in its own colour, which has the words.
    Tint,
    /// The cover alone, and a plate in its colour under the pointer.
    Plate,
}

impl CardStyle {
    pub const ALL: [Self; 5] = [Self::Clean, Self::Vinyl, Self::Soft, Self::Tint, Self::Plate];

    pub fn label(self) -> &'static str {
        match self {
            Self::Clean => "Clean",
            Self::Vinyl => "Vinyl",
            Self::Soft => "Soft",
            Self::Tint => "Tint",
            Self::Plate => "Plate",
        }
    }

    /// The part of a key or a file name that stands for it.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Clean => "clean",
            Self::Vinyl => "vinyl",
            Self::Soft => "soft",
            Self::Tint => "tint",
            Self::Plate => "plate",
        }
    }
}

/// How Now Playing gets to know the tempo it pulses at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PulseTempo {
    /// Looked up ahead of time, and set right by listening.
    #[default]
    Online,
    /// Only by listening. Nothing about the song leaves the computer.
    Listen,
}

pub const SKIP_SECONDS: [u32; 4] = [5, 10, 15, 30];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Prefs {
    #[serde(deserialize_with = "lenient")]
    pub accent: Accent,
    /// Whether the colour field behind the app drifts or holds still.
    #[serde(deserialize_with = "lenient_true")]
    pub moving_background: bool,
    #[serde(deserialize_with = "lenient")]
    pub pulse_tempo: PulseTempo,
    /// How far the left and right arrow keys skip.
    #[serde(deserialize_with = "skip_seconds")]
    pub skip_seconds: u32,
    /// Whether Now Playing opens with lyrics beside the artwork.
    #[serde(deserialize_with = "lenient_true")]
    pub lyrics_in_now_playing: bool,
    #[serde(deserialize_with = "lenient")]
    pub now_playing_style: NowPlayingStyle,
    #[serde(deserialize_with = "lenient")]
    pub player_style: PlayerStyle,
    #[serde(deserialize_with = "lenient")]
    pub sidebar_style: SidebarStyle,
    #[serde(deserialize_with = "lenient")]
    pub card_style: CardStyle,
    #[serde(deserialize_with = "lenient")]
    pub window_control_style: WindowControlStyle,
    /// The size of the whole app in percent, one of [`crate::zoom::STEPS`].
    #[serde(deserialize_with = "zoom")]
    pub zoom: u16,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            accent: Accent::Artwork,
            moving_background: true,
            pulse_tempo: PulseTempo::default(),
            skip_seconds: SKIP_SECONDS[0],
            lyrics_in_now_playing: true,
            now_playing_style: NowPlayingStyle::default(),
            player_style: PlayerStyle::default(),
            sidebar_style: SidebarStyle::default(),
            card_style: CardStyle::default(),
            window_control_style: WindowControlStyle::Windows,
            zoom: crate::zoom::ACTUAL,
        }
    }
}

/// One malformed value falls back to its default without losing the others.
fn lenient<'de, D: Deserializer<'de>, T: Default + for<'a> Deserialize<'a>>(d: D) -> Result<T, D::Error> {
    let raw = serde_json::Value::deserialize(d)?;
    Ok(T::deserialize(raw).unwrap_or_default())
}

fn lenient_true<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(serde_json::Value::deserialize(d)?.as_bool().unwrap_or(true))
}

fn skip_seconds<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let stored = serde_json::Value::deserialize(d)?.as_u64();
    Ok(SKIP_SECONDS.into_iter().find(|s| Some(u64::from(*s)) == stored).unwrap_or(SKIP_SECONDS[0]))
}

fn zoom<'de, D: Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
    let stored = serde_json::Value::deserialize(d)?.as_u64();
    Ok(crate::zoom::STEPS.into_iter().find(|s| Some(u64::from(*s)) == stored).unwrap_or(crate::zoom::ACTUAL))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_value_costs_only_itself() {
        let prefs: Prefs =
            serde_json::from_str(r#"{"accent":"mint","movingBackground":"no","skipSeconds":7,"windowControlStyle":"macos"}"#).unwrap();
        assert_eq!(prefs, Prefs { accent: Accent::Mint, window_control_style: WindowControlStyle::Macos, ..Prefs::default() });
    }
}
