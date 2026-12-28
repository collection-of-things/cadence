//! Light through folded glass, for a picture made of light: the sleeve of the favourites, a room's
//! preview, the first page of the welcome. Sheets of a room's or a cover's colours lie over each
//! other, each bright at its edge and running into black. Behind the pages is the field.
//!
//! The picture is drawn anew with each frame that changes it. Don't put `.cache()` around one that
//! can be scrolled: Rune draws a shader only as far as the window shows it, so a picture kept while
//! part of it was outside stays black there.

use std::sync::LazyLock;

use cadence_ui::Light;
use rune::{Color, El, ElementShader, ShaderSpec, el};

/// How the folds hang. Lengths are in points of the element they lie in.
#[derive(Clone, Copy)]
pub struct Silk {
    /// Where the light comes from, and how far it goes across and down before nothing is left.
    pub at: [f32; 2],
    pub reach: [f32; 2],
    /// The folds hang from the side the light is on.
    pub from_left: bool,
    /// The size everything else is measured in: a fold is about half of it wide.
    pub unit: f32,
    pub folds: u8,
    /// The first edge's distance from the lit side, and from one edge to the next, in units.
    pub first: f32,
    pub step: f32,
    /// How the first edge leans, and how much more each one after it does.
    pub lean: f32,
    pub fan: f32,
    /// How much the edges wave.
    pub bend: f32,
    pub phase: f32,
    pub gain: f32,
}

static SPEC: LazyLock<ShaderSpec> = LazyLock::new(|| ShaderSpec::new(include_str!("silk.wgsl")));

/// Compiled at launch, so that the first page is drawn whole.
pub fn shader() -> ShaderSpec {
    SPEC.clone()
}

/// `size` points of `light` in folds on `ground`. Clear where none of it is left, so that it has no edge.
pub fn silk(key: &str, size: [f32; 2], [far, near, paper]: Light, ground: Color, cloth: Silk) -> El {
    let Silk { at, reach, from_left, unit, folds, first, step, lean, fan, bend, phase, gain } = cloth;
    let shader = ElementShader::new(shader())
        .hide_while_compiling()
        .uniform_color(ground)
        .uniform_color(far)
        .uniform_color(near)
        .uniform_color(paper)
        .uniform_vec4([at[0], at[1], reach[0], reach[1]])
        .uniform_vec4([unit, -first, step, lean])
        .uniform_vec4([fan, bend, phase, gain])
        .uniform_vec4([f32::from(u8::from(from_left)), f32::from(folds), 0.0, 0.0]);
    let body = el().size(size[0], size[1]).fill(ground);
    el().key(key.to_owned()).size(size[0], size[1]).inert().a11y_hidden().child(body.shader(shader))
}

impl Silk {
    /// Across a card that is lit from its right end.
    pub fn card(w: f32, h: f32) -> Self {
        Self {
            at: [w * 0.93, 0.0],
            reach: [w * 0.87, h * 1.58],
            from_left: false,
            unit: h,
            folds: ((w / h - 0.55) / 0.55).round().clamp(4.0, 8.0) as u8,
            first: (w * 0.80 / h).min(3.3),
            step: 0.55,
            lean: 0.34,
            fan: 0.045,
            bend: 0.14,
            phase: 0.5,
            gain: 1.35,
        }
    }

    /// Across a whole window, from its upper right. Its middle is left dark enough for words.
    pub fn window(w: f32, h: f32) -> Self {
        Self {
            at: [w * 1.02, -h * 0.06],
            reach: [w * 0.92, h * 1.24],
            from_left: false,
            unit: h * 0.82,
            folds: 7,
            first: (w * 0.72 / (h * 0.82)).min(2.6),
            step: 0.36,
            lean: 0.42,
            fan: 0.05,
            bend: 0.16,
            phase: 0.9,
            gain: 1.25,
        }
    }

    /// A whole sleeve of it, `side` points large, darker at the foot.
    pub fn cover(side: f32) -> Self {
        Self {
            at: [side * 0.92, side * 0.02],
            reach: [side * 1.5, side * 1.36],
            from_left: false,
            unit: side * 0.92,
            folds: 6,
            first: 1.25,
            step: 0.27,
            lean: 0.46,
            fan: 0.06,
            bend: 0.14,
            phase: 0.5,
            gain: 1.5,
        }
    }
}
