//! The measures of each [`CardStyle`], and the colours that a cover lends its card.

use cadence_protocol::ArtworkRef;
use cadence_ui::color::oklab;
use cadence_ui::prefs::CardStyle;
use cadence_ui::{Ui, font, tokens};
use rune::{Color, El, Shadow, TextStyle, el};

/// A card is as wide as its cover, so that covers and words stand on the page's edge.
pub struct Look {
    /// How large a cover usually is.
    pub side: f32,
    /// Between two covers, under a line of a grid, and under a shelf.
    pub gap: f32,
    pub rows: f32,
    pub shelf: f32,
    pub corner: f32,
    /// How high the words under a cover are, with the space over them.
    pub words: f32,
    /// How much the cover grows under the pointer.
    pub(crate) swell: f32,
}

const CLEAN: Look = Look { side: 176.0, gap: 20.0, rows: 28.0, shelf: 34.0, corner: 10.0, words: 50.0, swell: 1.025 };
const VINYL: Look = Look { side: 188.0, gap: 34.0, rows: 38.0, shelf: 42.0, corner: 3.0, words: 54.0, swell: 1.0 };
const SOFT: Look = Look { side: 172.0, gap: 26.0, rows: 32.0, shelf: 38.0, corner: 24.0, words: 50.0, swell: 1.035 };
const TINT: Look = Look { side: 180.0, gap: 16.0, rows: 16.0, shelf: 34.0, corner: 14.0, words: 60.0, swell: 1.0 };
const PLATE: Look = Look { side: 146.0, gap: 24.0, rows: 26.0, shelf: 32.0, corner: 8.0, words: 47.0, swell: 1.0 };

/// How far the plate of [`CardStyle::Plate`] reaches past the card. Two neighbours never touch.
pub(crate) const PLATE_REACH: f32 = 10.0;

pub fn look(ui: &Ui) -> &'static Look {
    of(ui.prefs.card_style)
}

fn of(style: CardStyle) -> &'static Look {
    match style {
        CardStyle::Clean => &CLEAN,
        CardStyle::Vinyl => &VINYL,
        CardStyle::Soft => &SOFT,
        CardStyle::Tint => &TINT,
        CardStyle::Plate => &PLATE,
    }
}

/// The faces of the title and of the line under it, the space over each, and the lines a title may take.
pub struct Words {
    pub title: TextStyle,
    pub line: TextStyle,
    pub over: f32,
    pub between: f32,
    pub lines: usize,
}

pub fn words(style: CardStyle) -> Words {
    let (title, line, over, between, lines) = match style {
        CardStyle::Clean => (font::body(600.0), font::small(400.0), 10.0, 0.0, 1),
        CardStyle::Vinyl => {
            (TextStyle { tracking: -0.3, line_height: 20.0, ..TextStyle::new(16.0, 720.0) }, font::caption(450.0), 14.0, 3.0, 2)
        }
        CardStyle::Soft => (font::body(650.0), font::caption(450.0), 12.0, 0.0, 1),
        CardStyle::Tint => (font::body(650.0), font::caption(500.0), 10.0, 0.0, 1),
        CardStyle::Plate => (font::small(600.0), font::caption(400.0), 10.0, 0.0, 1),
    };
    Words { title, line: font::tabular(line), over, between, lines }
}

/// What lifts a cover off the lit page.
pub(crate) fn shadow(style: CardStyle) -> Option<Shadow> {
    let (y, blur, spread, alpha) = match style {
        CardStyle::Clean => (5.0, 14.0, -4.0, 0.5),
        CardStyle::Vinyl => (9.0, 18.0, -5.0, 0.7),
        _ => return None,
    };
    Some(Shadow { y, blur, spread, color: Color::BLACK.alpha(alpha), ..Default::default() })
}

/// The light hairline on the inside of a cover's edge, which a black cover on a black page needs.
/// It is brighter above, where the light comes from.
pub(crate) fn rim(corners: [f32; 4]) -> El {
    el().key("rim")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .corners(corners)
        .border_gradient(1.0, Color::WHITE.alpha(0.2), Color::WHITE.alpha(0.09))
        .a11y_hidden()
}

/// The ground of a tinted card: the cover's deep colour, dark enough for white words on every cover.
pub(crate) fn tint(ui: &Ui, artwork: Option<&ArtworkRef>, size: f32) -> [Color; 2] {
    match artwork.and_then(|art| crate::art::light(ui, art, size)) {
        Some([deep, ..]) => {
            // A cover without colour gets near-black: a grey foot is the one that looks cheap.
            let [_, a, b] = oklab(deep);
            let colour = (a.hypot(b) / 0.05).min(1.0);
            [dark(deep, 0.2 + 0.13 * colour), dark(deep, 0.17 + 0.08 * colour)]
        }
        None => [tokens().blank; 2],
    }
}

/// The plate that comes up under the pointer.
pub(crate) fn plate(ui: &Ui, artwork: Option<&ArtworkRef>, size: f32) -> Color {
    artwork.and_then(|art| crate::art::light(ui, art, size)).map_or(Color::WHITE.alpha(0.08), |[_, near, _]| near.alpha(0.17))
}

/// `color` at another lightness, its strength in step with it.
pub(crate) fn dark(color: Color, lightness: f32) -> Color {
    let [l, a, b] = oklab(color);
    let k = lightness / l.max(0.01);
    Color::from_oklab([lightness, a * k * 0.88, b * k * 0.88, 1.0])
}
