//! Artwork swatches and the colour maths the shell derives its theme from.

use rune::Color;

/// An 8-bit sRGB swatch, as sampled from artwork.
pub type Rgb = [u8; 3];

pub const DEFAULT_PALETTE: [Rgb; 3] = [[72, 88, 150], [38, 44, 78], [18, 20, 34]];

/// Hue in degrees, saturation and lightness in 0..1.
pub fn to_hsl(rgb: Rgb) -> [f64; 3] {
    hsl(rgb.map(f64::from))
}

/// [`to_hsl`] for channels that need not be whole numbers.
fn hsl(rgb: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = rgb.map(|c| c / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return [0.0, 0.0, l];
    }
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h * 60.0, s, l]
}

pub fn from_hsl([h, s, l]: [f64; 3]) -> Rgb {
    let h = h.rem_euclid(360.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let rgb = match h {
        h if h < 60.0 => [c, x, 0.0],
        h if h < 120.0 => [x, c, 0.0],
        h if h < 180.0 => [0.0, c, x],
        h if h < 240.0 => [0.0, x, c],
        h if h < 300.0 => [x, 0.0, c],
        _ => [c, 0.0, x],
    };
    rgb.map(|v| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// [`Color`] holds linear light, so a swatch has to be decoded on its way in.
pub fn color([r, g, b]: Rgb) -> Color {
    Color::srgb_u8(r, g, b)
}

/// CSS `color-mix(in oklab, b t, a)`: `t` of the way from `a` to `b`, with alpha premultiplied.
/// `Color::mix` works in linear light and gives a much brighter result on dark colours.
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let alpha = a.a + (b.a - a.a) * t;
    if alpha <= 0.0 {
        return Color::TRANSPARENT;
    }
    let (from, to) = (oklab(a), oklab(b));
    let [l, m, n] = std::array::from_fn(|i| (from[i] * a.a * (1.0 - t) + to[i] * b.a * t) / alpha);
    Color { a: alpha, ..from_oklab([l, m, n]) }
}

/// A translucent colour over an opaque one, blended on encoded values as a browser blends.
pub fn over(top: Color, base: Color) -> Color {
    let channel = |t: f32, b: f32| {
        let (t, b) = (rune::color::srgb_encode(t), rune::color::srgb_encode(b));
        rune::color::srgb_decode(b + (t - b) * top.a)
    };
    Color { r: channel(top.r, base.r), g: channel(top.g, base.g), b: channel(top.b, base.b), a: 1.0 }
}

/// Linear light to Oklab: lightness, then the two colour axes.
pub fn oklab(c: Color) -> [f32; 3] {
    let l = (0.412_221_46 * c.r + 0.536_332_55 * c.g + 0.051_445_995 * c.b).cbrt();
    let m = (0.211_903_5 * c.r + 0.680_699_5 * c.g + 0.107_396_96 * c.b).cbrt();
    let s = (0.088_302_46 * c.r + 0.281_718_85 * c.g + 0.629_978_7 * c.b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_038 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn from_oklab(lab: [f32; 3]) -> Color {
    let [r, g, b] = crate::tones::linear(lab).map(|v| v.clamp(0.0, 1.0));
    Color { r, g, b, a: 1.0 }
}

pub use crate::tones::{TONES, Tone, tones_from_pixels};

/// What a cover's small picture says about its colours.
#[derive(Clone, Debug, Default)]
pub struct CoverColors {
    /// Its main hues, for the theme. Empty when it has none worth using.
    pub hues: Vec<Rgb>,
    /// `None` when it could not be read.
    pub tones: Option<[Tone; TONES]>,
    /// What it throws on its own page. `None` when it could not be read.
    pub light: Option<crate::light::Light>,
}

impl CoverColors {
    /// From a small RGBA image, 24 by 24, and a finer one, in which the tones find what is hardly there
    /// in the small one: the lamps of a night, the lettering on a sleeve.
    pub fn from_pixels(small: &[u8], fine: &[u8]) -> Self {
        Self {
            hues: palette_from_pixels(small).unwrap_or_default(),
            tones: tones_from_pixels(fine),
            light: crate::light::light_from_pixels(small),
        }
    }
}

/// The dominant hues of a small RGBA image (24 by 24 is plenty), most common first.
/// `None` when it holds no colour worth using.
pub fn palette_from_pixels(rgba: &[u8]) -> Option<Vec<Rgb>> {
    const BUCKET_DEGREES: f64 = 15.0;
    let mut buckets = [(0.0_f64, [0.0_f64; 3]); 24];
    let mut order: Vec<usize> = Vec::new();
    for px in rgba.as_chunks::<4>().0 {
        let rgb = [px[0], px[1], px[2]];
        let chroma = f64::from(px[0].max(px[1]).max(px[2]) - px[0].min(px[1]).min(px[2])) / 255.0;
        if chroma < 0.08 || px[3] < 128 {
            continue;
        }
        // Favour areas of colour over isolated vivid pixels. Pastels still count.
        let weight = 0.5 + chroma;
        let i = (to_hsl(rgb)[0] / BUCKET_DEGREES) as usize % buckets.len();
        let (total, mean) = &mut buckets[i];
        if *total == 0.0 {
            order.push(i);
        }
        let next = *total + weight;
        for (m, c) in mean.iter_mut().zip(rgb) {
            *m = (*m * *total + f64::from(c) * weight) / next;
        }
        *total = next;
    }
    // Stable, so equal weights keep first-seen order.
    order.sort_by(|a, b| buckets[*b].0.total_cmp(&buckets[*a].0));
    let strongest = buckets[*order.first()?].0;
    let mut selected = Vec::new();
    let mut hues: Vec<f64> = Vec::new();
    for (weight, mean) in order.into_iter().map(|i| buckets[i]) {
        if selected.len() == 3 || weight < strongest * 0.12 {
            break;
        }
        let [hue, saturation, lightness] = hsl(mean);
        let near = |other: &f64| {
            let distance = (hue - other).abs();
            distance.min(360.0 - distance) < 38.0
        };
        if hues.iter().any(near) {
            continue;
        }
        hues.push(hue);
        selected.push(from_hsl([hue, saturation.max(0.35), lightness.clamp(0.38, 0.72)]));
    }
    Some(selected).filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(c: Color) -> Rgb {
        [c.r, c.g, c.b].map(|v| (rune::color::srgb_encode(v) * 255.0).round() as u8)
    }

    #[test]
    fn mixes_like_css() {
        // Values from Chromium's `color-mix(in oklab, …)`.
        assert_eq!(bytes(mix(Color::BLACK, Color::WHITE, 0.5)), [99, 99, 99]);
        assert_eq!(bytes(mix(color([255, 0, 0]), color([0, 0, 255]), 0.5)), [140, 83, 162]);
        let half = mix(Color::WHITE.alpha(0.5), Color::TRANSPARENT, 0.5);
        assert_eq!((bytes(half), half.a), ([255, 255, 255], 0.25));
    }

    #[test]
    fn blends_like_a_browser() {
        assert_eq!(bytes(over(Color::WHITE.alpha(0.2), Color::BLACK)), [51, 51, 51]);
        assert_eq!(bytes(over(color([250, 45, 72]).alpha(0.0), color([27, 26, 25]))), [27, 26, 25]);
    }
}
