//! The colours Now Playing's liquid field flows between, as the cover has them.

use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};

use crate::color::{color, oklab};

/// How many colours the field flows between.
pub const TONES: usize = 6;
/// A colour in Oklab, and how much room it takes in the field, 0 to 1.
pub type Tone = [f32; 4];

type Lab = [f32; 3];

/// Groups of like pixels a cover is read as, at most.
const GROUPS: usize = 10;
/// The hue of yellow in Oklab.
const YELLOW: f32 = 1.75;
/// And of the gold that cream turns to in the shade.
const GOLD: f32 = 1.3;

/// Six colours of a cover for the liquid field: two for its deep water, three bodies from dark to
/// light, and the light on them.
///
/// They are the core colours that someone would name, each as it really is on the cover where it is
/// at its liveliest. An average of its shades would be duller than any of them. The hue stays the
/// cover's own. Lightness is set for the field, so that every cover gives real light and real dark,
/// and a cover of one colour gives light and dark versions of it. How strong the colours are, and how
/// much room each takes, follows the cover in smooth curves, from a muted dark one to a vivid light
/// one.
pub fn tones_from_pixels(rgba: &[u8]) -> Option<[Tone; TONES]> {
    let pixels: Vec<Lab> = rgba.as_chunks::<4>().0.iter().filter(|px| px[3] >= 128).map(|px| oklab(color([px[0], px[1], px[2]]))).collect();
    if pixels.is_empty() {
        return None;
    }
    let cores = cores(&pixels);
    let total: f32 = cores.iter().map(|core| core.weight).sum();
    // How lively and how bright the cover is, 0 to 1.
    let alive = smooth(0.05, 0.13, cores.iter().map(|core| core.weight * core.strength).sum::<f32>() / total);
    let bright = smooth(0.15, 0.75, cores.iter().map(|core| core.share * core.lab[0]).sum());

    let chosen = chosen(&cores);
    let shown_weight: f32 = chosen[2..].iter().map(|at| cores[*at].weight).sum();
    let dark = 0.12 + 0.07 * bright + 0.17 * alive * bright;
    let lightness = [dark, dark + 0.09, 0.37, 0.48, 0.58, mix(0.70, 0.78, bright)];
    // Where the other colours of the cover lie, for a yellow to lean to.
    let company = cores
        .iter()
        .filter(|core| turn(core.hue, 1.85).abs() > 0.25)
        .fold([0.0; 2], |[a, b], core| [a + core.weight * core.lab[1], b + core.weight * core.lab[2]]);

    Some(std::array::from_fn(|i| {
        let Core { lab: [own, ..], chroma: strength, hue, pastel, yellow, cream, weight, .. } = cores[chosen[i]];
        let body = (2..5).contains(&i);
        let mut l = lightness[i];
        if body {
            l = mix(l, own.clamp(0.32, 0.74), mix(0.5, 0.7, bright * alive));
            l = mix(l, l.max(0.72), yellow * smooth(0.5, 0.8, own));
        }
        // A strong colour is only itself where a screen can show it that strong: a red drawn light is a
        // pink.
        let needed = 0.92 * strength.min(0.2) * smooth(0.05, 0.12, strength);
        while i > 1 && l > 0.5 && chroma(shown(l, 0.4, hue)) < needed {
            l -= 0.01;
        }
        // A colour drawn darker than it is looks stronger, and white paper has a tint that darker paper
        // would show as a colour.
        let lighter = l / own.max(0.05);
        let kept = if lighter > 1.0 { lighter.sqrt() } else { lighter.powf(mix(0.35, 0.15, alive)) * (1.0 + 0.3 * pastel) };
        let sand = yellow * (1.0 - alive) * smooth(0.6, 0.8, own);
        let mut vivid = (strength * kept * mix(1.0, 1.28, alive) * (1.0 - 0.25 * sand)).min(0.2);
        // Dark yellow is khaki, so it leans a little to the hues around it on the cover.
        let mut lean = 0.0;
        if chroma([0.0, company[0], company[1]]) > 1e-3 {
            let to = company[1].atan2(company[0]);
            lean = turn(hue, to).clamp(-0.16, 0.32) * bell(hue - 1.85, 0.3) * ((0.95 - l) / 0.35).clamp(0.0, 1.0);
        }
        // Cream is a warm white. Drawn darker at its own hue it is a grey green, so it goes to the gold
        // that it is a tint of.
        let cream = cream * ((own - l) / 0.3).clamp(0.0, 1.0);
        lean = mix(lean, turn(hue, GOLD), cream);
        vivid = mix(vivid, vivid.max(0.08), cream);
        let share = weight / shown_weight;
        let room = match i {
            0 => mix(0.44, 0.26, bright),
            1 => 1.0,
            5 => (0.22 + 0.5 * share).clamp(0.28, 0.46),
            _ => (0.34 + 0.8 * share).clamp(0.4, 0.9),
        };
        let [l, a, b] = shown(l, vivid, hue + lean);
        [l, a, b, room]
    }))
}

/// A colour that a cover is made of.
#[derive(Clone, Copy)]
struct Core {
    /// Where it is at its liveliest.
    lab: Lab,
    chroma: f32,
    hue: f32,
    /// How much of the cover it takes.
    share: f32,
    /// How strong it looks. Near white a little colour is all there can be, so a pastel counts as the
    /// colour that it is a tint of.
    strength: f32,
    /// Whether it is a colour at all and not a grey, how much of a pastel it is, how much of a yellow,
    /// and how much it is cream, 0 to 1.
    coloured: f32,
    pastel: f32,
    yellow: f32,
    cream: f32,
    /// How much it is part of what one remembers of the cover.
    weight: f32,
}

impl Core {
    /// What it counts for its size alone. Under a hundredth of the cover it is not there.
    fn size(&self, power: f32) -> f32 {
        smooth(0.004, 0.02, self.share) * self.share.powf(power)
    }

    fn force(&self) -> f32 {
        (self.strength / 0.13).min(1.5)
    }

    /// How well it stands for the cover as a large body. Ink is the dark of a cover and not one of its
    /// colours, and cream is its paper.
    fn as_body(&self) -> f32 {
        let ink = mix(smooth(0.14, 0.28, self.lab[0]), 1.0, self.coloured);
        self.weight * ink * (1.0 - 0.7 * self.yellow * self.pastel * (1.0 - smooth(0.08, 0.13, self.chroma)))
    }

    /// How different two look, by colour more than by lightness.
    fn unlike(&self, other: &Self) -> f32 {
        let seen = |core: &Self| [core.hue.cos() * core.strength, core.hue.sin() * core.strength];
        let ([a, b], [c, d]) = (seen(self), seen(other));
        (0.25 * (self.lab[0] - other.lab[0]).powi(2) + (a - c).powi(2) + (b - d).powi(2)).sqrt()
    }
}

fn cores(pixels: &[Lab]) -> Vec<Core> {
    let mut cores: Vec<Core> = groups(pixels)
        .into_iter()
        .map(|mut own| {
            let share = own.len() as f32 / pixels.len() as f32;
            let whole = mean(&own);
            own.sort_unstable_by(|a, b| chroma(*b).total_cmp(&chroma(*a)));
            let lively = mean(&own[..own.len().div_ceil(4)]);
            // The liveliest part of a grey is only its noise.
            let real = smooth(0.015, 0.04, chroma(lively));
            let lab: Lab = std::array::from_fn(|i| mix(whole[i], lively[i], real));
            let (chroma, hue) = (chroma(lab), lab[2].atan2(lab[1]));
            let pastel = smooth(0.68, 0.9, lab[0]);
            let strength = chroma * (1.0 + 1.5 * pastel);
            let yellow = bell(hue - YELLOW, 0.33) * smooth(0.02, 0.06, chroma);
            let faint = smooth(0.012, 0.028, chroma) * (1.0 - smooth(0.06, 0.1, chroma));
            let cream = bell(hue - YELLOW, 0.4) * faint * smooth(0.82, 0.93, lab[0]);
            Core { lab, chroma, hue, share, strength, coloured: 0.0, pastel, yellow, cream, weight: 0.0 }
        })
        .collect();
    // Paper and ink are not what one remembers of a cover that has colours. But one that is mostly
    // black is a black one.
    let vivid = smooth(0.04, 0.10, cores.iter().map(|core| core.share * core.strength).sum());
    for core in &mut cores {
        core.coloured = smooth(0.012 + 0.015 * vivid, 0.04 + 0.04 * vivid, core.strength);
    }
    let ink: f32 = cores.iter().map(|core| core.share * (1.0 - core.coloured) * smooth(0.55, 0.4, core.lab[0])).sum();
    let black = smooth(0.08, 0.3, ink);
    for core in &mut cores {
        let plain = 1.0 - 0.85 * vivid * if core.lab[0] < 0.5 { 1.0 - black } else { 1.0 };
        core.weight = core.size(0.7) * (0.2 + core.force()) * mix(plain, 1.0, core.coloured);
    }
    // A picture of nothing but tiny parts still has colours.
    if cores.iter().all(|core| core.weight <= 0.0) {
        cores.iter_mut().for_each(|core| core.weight = core.share);
    }
    cores
}

/// Which core is the deep of the field, its ground, its three bodies from dark to light, and its light.
fn chosen(cores: &[Core]) -> [usize; TONES] {
    let most = |score: &dyn Fn(usize) -> f32| {
        let scores: Vec<f32> = (0..cores.len()).map(score).collect();
        let best = (0..scores.len()).max_by(|a, b| scores[*a].total_cmp(&scores[*b])).unwrap_or(0);
        (best, scores[best])
    };
    let vivid = smooth(0.04, 0.10, cores.iter().map(|core| core.share * core.strength).sum());
    let light = match most(&|i| {
        let core = &cores[i];
        core.size(0.75) * smooth(0.3, 0.9, core.lab[0]) * (0.3 + core.force()) * mix(1.0 - 0.6 * vivid, 1.0, core.coloured)
    }) {
        (at, score) if score > 1e-4 => at,
        _ => most(&|i| cores[i].weight * (0.1 + cores[i].lab[0])).0,
    };

    // Each body is another of the main colours as long as there are any.
    let mut taken = vec![light];
    for _ in 0..3 {
        let next = most(&|i| {
            if taken.contains(&i) {
                return 0.0;
            }
            let unlike = taken.iter().map(|at| cores[i].unlike(&cores[*at])).fold(f32::MAX, f32::min);
            cores[i].as_body() * (0.06 + smooth(0.02, 0.14, unlike))
        });
        taken.push(if next.1 > 1e-4 { next.0 } else { most(&|i| cores[i].as_body()).0 });
    }
    let mut bodies = [taken[1], taken[2], taken[3]];
    bodies.sort_by(|a, b| cores[*a].lab[0].total_cmp(&cores[*b].lab[0]));

    let heaviest = cores.iter().map(|core| core.weight).fold(0.0, f32::max);
    let known = || cores.iter().filter(|core| core.weight >= 0.1 * heaviest).map(|core| core.lab[0]);
    let (darkest, lightest) = (known().fold(1.0, f32::min), known().fold(0.0, f32::max));
    // Yellow has no dark version that anyone would call yellow.
    let darkens = |core: &Core| 1.0 - 0.95 * core.yellow * smooth(0.3, 0.6, core.lab[0]);
    let deep = most(&|i| {
        let up = ((cores[i].lab[0] - darkest) / (lightest - darkest).max(0.1)).clamp(0.0, 1.0);
        cores[i].weight * ((1.0 - up).powi(2) + 0.02) * darkens(&cores[i])
    })
    .0;
    // Nor does a pale skin or sand: it would be mud.
    let ground = most(&|i| {
        let core = &cores[i];
        let part = if i == deep { 0.6 } else { f32::from(u8::from(bodies.contains(&i))) };
        let sandy = bell(((core.hue - 1.4).abs() - 0.5).max(0.0), 0.2) * smooth(0.02, 0.05, core.chroma);
        part * core.as_body() * darkens(core) * (1.0 - 0.85 * sandy * smooth(0.6, 0.85, core.lab[0]))
    });
    [deep, if ground.1 > 1e-4 { ground.0 } else { bodies[0] }, bodies[0], bodies[1], bodies[2], light]
}

/// The pixels in groups of like ones, by hue more than by lightness.
fn groups(pixels: &[Lab]) -> Vec<Vec<Lab>> {
    let apart = |x: Lab, y: Lab| 0.3 * (x[0] - y[0]).powi(2) + (x[1] - y[1]).powi(2) + (x[2] - y[2]).powi(2);
    // Nearly equal pixels go together first, which leaves a few hundred to compare.
    let mut cells: BTreeMap<[i32; 3], Vec<Lab>> = BTreeMap::new();
    for px in pixels {
        cells.entry([px[0] / 0.06, px[1] / 0.025, px[2] / 0.025].map(|v| v.round() as i32)).or_default().push(*px);
    }
    let cells: Vec<(Lab, Vec<Lab>)> = cells.into_values().map(|own| (mean(&own), own)).collect();
    // A good start for a group is unlike the ones there are, and has company.
    let company = |own: &[Lab]| (own.len() as f32 / pixels.len() as f32).min(0.02);
    let mut centres: Vec<Lab> = cells.iter().max_by_key(|(_, own)| own.len()).map(|(middle, _)| *middle).into_iter().collect();
    while centres.len() < GROUPS.min(cells.len()) {
        let far = |px: Lab| centres.iter().map(|centre| apart(px, *centre)).fold(f32::MAX, f32::min);
        let next = cells.iter().map(|(middle, own)| (far(*middle) * company(own), *middle)).max_by(|a, b| a.0.total_cmp(&b.0));
        match next {
            Some((score, middle)) if score > 1e-9 => centres.push(middle),
            _ => break,
        }
    }
    let nearest =
        |centres: &[Lab], px: Lab| (0..centres.len()).min_by(|a, b| apart(px, centres[*a]).total_cmp(&apart(px, centres[*b]))).unwrap_or(0);
    let mut groups = Vec::new();
    for _ in 0..12 {
        groups = vec![Vec::new(); centres.len()];
        for (middle, own) in &cells {
            groups[nearest(&centres, *middle)].extend_from_slice(own);
        }
        for (centre, own) in centres.iter_mut().zip(&groups).filter(|(_, own)| !own.is_empty()) {
            *centre = mean(own);
        }
    }
    groups.retain(|own| !own.is_empty());
    groups
}

/// The middle of at least one pixel.
fn mean(of: &[Lab]) -> Lab {
    let sum = of.iter().fold([0.0; 3], |sum, px| std::array::from_fn(|i| sum[i] + px[i]));
    sum.map(|v: f32| v / of.len() as f32)
}

fn chroma([_, a, b]: Lab) -> f32 {
    a.hypot(b)
}

/// The way from one hue to another, the short way round.
pub(crate) fn turn(from: f32, to: f32) -> f32 {
    (to - from + PI).rem_euclid(TAU) - PI
}

/// How a yellow keeps from turning khaki when it is drawn darker than it is.
pub(crate) struct Golden {
    /// Yellow and strong.
    rich: f32,
    /// Yellow and faint, as cream is.
    faint: f32,
}

pub(crate) fn golden(hue: f32, chroma: f32) -> Golden {
    let yellow = bell(hue - YELLOW, 0.32);
    Golden { rich: yellow * smooth(0.08, 0.15, chroma), faint: yellow * (1.0 - smooth(0.03, 0.06, chroma)) }
}

impl Golden {
    /// The hue to draw it with. A strong yellow leans at most 9 degrees, which leaves it yellow.
    /// Cream leans further, where the difference is only that it looks warm and not green.
    pub(crate) fn lean(&self, hue: f32, lightness: f32) -> f32 {
        hue - (0.16 * self.rich + 0.3 * self.faint) * ((0.95 - lightness) / 0.4).clamp(0.0, 1.0)
    }
}

/// The colour itself, or the strongest one of its hue that a screen can show at that lightness.
/// Cutting off the channels instead would change the hue.
pub(crate) fn shown(l: f32, chroma: f32, hue: f32) -> Lab {
    let at = |c: f32| [l, hue.cos() * c, hue.sin() * c];
    let shows = |c: f32| linear(at(c)).iter().all(|v| (-1e-4..=1.0001).contains(v));
    if shows(chroma) {
        return at(chroma);
    }
    let (mut fits, mut over) = (0.0, chroma);
    for _ in 0..12 {
        let mid = (fits + over) * 0.5;
        if shows(mid) {
            fits = mid;
        } else {
            over = mid;
        }
    }
    at(fits)
}

/// Oklab to linear light, past what a screen shows if need be.
pub(crate) fn linear([l, a, b]: Lab) -> [f32; 3] {
    let x = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let y = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let z = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z,
        -1.268_438 * x + 2.609_757_4 * y - 0.341_319_4 * z,
        -0.004_196_086 * x - 0.703_418_6 * y + 1.707_614_7 * z,
    ]
}

pub(crate) fn smooth(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(crate) fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// 1 at zero, and less the further away.
fn bell(off: f32, width: f32) -> f32 {
    (-(off / width).powi(2)).exp()
}
