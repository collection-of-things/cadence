//! The shell's colours, derived from the playing artwork.

use rune::Color;

use crate::color::{DEFAULT_PALETTE, Rgb, TONES, Tone, color, from_hsl, oklab, to_hsl};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// Vivid accent for play buttons, progress and the current row.
    pub acc: Color,
    /// Text colour on top of `acc`.
    pub acc_ink: Color,
    /// Three artwork tones for the ambient wash and for album pages.
    pub amb: [Color; 3],
    /// The four colours of the moving colour field.
    pub field: [Color; 4],
    /// The colours of Now Playing's liquid field.
    pub tones: [Tone; TONES],
}

impl Default for Theme {
    fn default() -> Self {
        Self::from_palette(&DEFAULT_PALETTE, None)
    }
}

impl Theme {
    /// The most saturated swatch becomes the accent, pushed into a lightness band that reads on
    /// near-black; the deep tones follow the most common hues. A fixed `accent` replaces the
    /// artwork's own.
    pub fn from_palette(palette: &[Rgb], accent: Option<Rgb>) -> Self {
        let swatches = if palette.is_empty() { &DEFAULT_PALETTE[..] } else { palette };
        let first = swatches[0];
        let second = swatches.get(1).copied().unwrap_or(first);
        let third = swatches.get(2).copied().unwrap_or(second);
        let mut vivid = first;
        for &swatch in swatches {
            if to_hsl(swatch)[1] > to_hsl(vivid)[1] {
                vivid = swatch;
            }
        }
        // A cream sleeve or a black and white photograph has no useful dominant hue.
        let [h, s, l] = to_hsl(accent.unwrap_or_else(|| {
            let [_, s, l] = to_hsl(vivid);
            if s * (1.0 - (2.0 * l - 1.0).abs()) < 0.16 || swatches == DEFAULT_PALETTE { [255, 157, 98] } else { vivid }
        }));
        let amb = [tint(first, 0.23), tint(second, 0.22), tint(third, 0.22)];
        Self {
            acc: color(from_hsl([h, s.clamp(0.5, 0.9), l.clamp(if (215.0..285.0).contains(&h) { 0.76 } else { 0.69 }, 0.78)])),
            acc_ink: color(from_hsl([h, 0.6, 0.07])),
            amb,
            field: [amb[0], amb[1], tint(vivid, 0.38), amb[2]],
            tones: tones([first, second, third]),
        }
    }
}

/// Tones made up from a palette, for a song whose cover could not be read or has not been yet.
fn tones(swatches: [Rgb; 3]) -> [Tone; TONES] {
    const DRAWN: [[f32; 2]; TONES] = [[0.16, 0.36], [0.25, 1.0], [0.37, 0.6], [0.48, 0.6], [0.58, 0.6], [0.72, 0.36]];
    std::array::from_fn(|i| {
        let [_, a, b] = oklab(color(swatches[i % 3]));
        [DRAWN[i][0], a, b, DRAWN[i][1]]
    })
}

/// Keeps an artwork hue visible on dark surfaces while holding text contrast.
fn tint(swatch: Rgb, lightness: f64) -> Color {
    let [hue, saturation, l] = to_hsl(swatch);
    // An almost white or black pixel can have 100% HSL saturation. Preserve its
    // low chroma instead of turning paper and ink into brown and green shadows.
    let chroma = saturation * (1.0 - (2.0 * l - 1.0).abs());
    let saturation = saturation.min(chroma * 0.88);
    color(from_hsl([hue, saturation.min(0.58), lightness]))
}
