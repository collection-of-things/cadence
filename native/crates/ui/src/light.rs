//! What a record throws on the wall behind it. A room and a cover both give one, so whatever is
//! drawn with a light can be lit by either.

use crate::color::oklab;
use crate::tones::{golden, linear, shown};
use rune::Color;

/// The deep edge, the lit edge, and the paper of the label: near-white, for the thing to press.
pub type Light = [Color; 3];

/// Hue buckets around the wheel.
const HUES: usize = 24;
/// Under this Oklab chroma a cover is black, white or grey, and so is its light.
const GREY: f32 = 0.016;

/// The light of a small RGBA picture of a cover. `None` when nothing in it can be seen.
///
/// Plain darkening makes yellow khaki and cream brown. So the light keeps only the cover's hues
/// and how strong they are, and sets the brightness itself.
pub fn light_from_pixels(rgba: &[u8]) -> Option<Light> {
    let mut weight = [0.0_f32; HUES];
    let mut axes = [[0.0_f32; 3]; HUES];
    let (mut strong, mut seen) = (0.0_f32, 0.0_f32);
    for px in rgba.as_chunks::<4>().0.iter().filter(|px| px[3] >= 128) {
        let [l, a, b] = oklab(crate::color::color([px[0], px[1], px[2]]));
        let chroma = a.hypot(b);
        seen += 1.0;
        // A little of a strong colour is what people remember of a cover; a lot of a faint one is
        // its paper. Near black and near white, a hue is mostly noise.
        let shown = chroma * chroma * (l * (1.15 - l) * 4.0).clamp(0.0, 1.0);
        strong += shown;
        let at = ((b.atan2(a) / std::f32::consts::TAU).rem_euclid(1.0) * HUES as f32) as usize % HUES;
        weight[at] += shown;
        for (sum, v) in axes[at].iter_mut().zip([a, b, chroma]) {
            *sum += v * shown;
        }
    }
    if seen == 0.0 {
        return None;
    }
    // One hue often falls on both sides of a bucket's edge.
    let around = |i: usize| [(i + HUES - 1) % HUES, i, (i + 1) % HUES];
    let total = |i: usize| -> f32 { around(i).map(|j| weight[j]).iter().sum() };
    let best = (0..HUES).max_by(|a, b| total(*a).total_cmp(&total(*b)))?;
    let hue_of = |i: usize| {
        let [a, b, c] = around(i).iter().fold([0.0; 3], |sum: [f32; 3], j| std::array::from_fn(|k| sum[k] + axes[*j][k]));
        (b.atan2(a), c / total(i).max(1e-6))
    };
    let (hue, chroma) = hue_of(best);
    if strong / seen < 2e-5 || chroma < GREY {
        return Some(lamp([0.0, 0.0], [0.0, 0.0], [0.0; 2]));
    }
    let away = |i: usize| {
        let steps = i.abs_diff(best);
        steps.min(HUES - steps)
    };
    // A second hue the cover really has. Without one, both edges share the first. Opposite hues
    // meet in grey, so they are left apart.
    let second = (0..HUES)
        .filter(|i| (3..=7).contains(&away(*i)))
        .max_by(|a, b| total(*a).total_cmp(&total(*b)))
        .filter(|i| total(*i) > total(best) * 0.16);
    let (other, other_chroma) = second.map_or((hue, chroma), hue_of);
    // Yellow is bright and blue is deep: the lighter of the two is the lit edge.
    let ([near, far], [near_c, far_c]) =
        if brightness(other) > brightness(hue) { ([other, hue], [other_chroma, chroma]) } else { ([hue, other], [chroma, other_chroma]) };
    Some(lamp([far, near], [far_c, near_c], [1.0; 2]))
}

/// How light a hue is at its strongest, 0 to 1: most at yellow, least at blue-violet.
fn brightness(hue: f32) -> f32 {
    0.5 + 0.5 * (hue - 1.9).cos()
}

/// `present` is 0 for a cover without colour.
fn lamp([far, near]: [f32; 2], [far_c, near_c]: [f32; 2], present: [f32; 2]) -> Light {
    // More colour than the cover has, as light through coloured glass is stronger than the glass.
    // Cream is close to white, and dark cream is brown, so a faint colour stays faint.
    let strength = |chroma: f32, most: f32| (chroma * (1.0 + 0.6 * (chroma / 0.06).min(1.0))).min(most);
    let (deep, lit) = (0.55 + 0.05 * brightness(far), 0.755 + 0.04 * brightness(near));
    [
        oklch(deep * if present[0] > 0.0 { 1.0 } else { 0.8 }, strength(far_c, 0.21) * present[0], far),
        oklch(lit, strength(near_c, 0.17) * present[1], near),
        oklch(0.965, (strength(near_c, 0.17) * 0.28).min(0.034) * present[1], near),
    ]
}

/// The colour itself, or the strongest one a screen can show at that lightness and hue.
fn oklch(l: f32, chroma: f32, hue: f32) -> Color {
    let [r, g, b] = linear(shown(l, chroma, golden(hue, chroma).lean(hue, l))).map(|v| v.clamp(0.0, 1.0));
    Color { r, g, b, a: 1.0 }
}
