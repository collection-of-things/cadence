//! What a piece of glass is, in points, before it meets a window.

use rune::El;

/// The mark of every glass slot.
pub const GLASS_MARK: u32 = 0xCADE_0200;
/// The room around a slot for its shadow, in points.
pub(crate) const ROOM: f32 = 34.0;

/// One material. Its only dial is how thick the piece is: a thin one is clear and bright, a thick
/// one blurs more, bends more at the edge and is darker, which is what a larger surface with more
/// to read needs. The corners and the size come from the element.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glass {
    /// From 0, a button, to 1, a panel.
    pub thickness: f32,
}

impl Glass {
    /// A button or a small label.
    pub const THIN: Self = Self { thickness: 0.0 };
    /// A bar that floats over a page.
    pub const BAR: Self = Self { thickness: 0.45 };
    /// A menu or a panel, with much to read on it.
    pub const THICK: Self = Self { thickness: 1.0 };

    /// Make `el` out of this glass. Give it its corners with `radius`
    /// and `continuous_corners`, and no fill of its own. `name` tells one piece from another.
    pub fn on(self, el: El, name: &str) -> El {
        let id = id_of(name);
        el.effect(GLASS_MARK)
            .effect_backdrop(true)
            .effect_applies_opacity(true)
            .effect_bleed(ROOM)
            .effect_data([self.thickness, id, 0.0, 0.0])
            .effect_fallback(rune::Color { a: 0.96, ..solid() })
    }

    /// Like [`Self::on`], for a piece whose shape is told apart by `shape`: when that number
    /// changes, the glass flows from the old shape to the new one. Otherwise it is always exactly
    /// where the element is.
    pub fn flowing(self, el: El, name: &str, shape: u16) -> El {
        self.on(el, name).effect_data([self.thickness, id_of(name), f32::from(shape), 0.0])
    }

    /// Like [`Self::on`], for a piece that opens out of the element keyed `from`.
    pub fn from(self, el: El, name: &str, from: &str) -> El {
        crate::motion::remember_origin(id_of(name), from);
        self.on(el, name)
    }

    pub(crate) fn look(self, size: [f32; 2], radius: f32) -> Look {
        let t = self.thickness.clamp(0.0, 1.0);
        let mix = |thin: f32, thick: f32| thin + (thick - thin) * t;
        let short = size[0].min(size[1]);
        Look {
            bevel: mix(9.0, 17.0).min(radius.max(5.0)).min(short * 0.42),
            bend: mix(14.0, 38.0).min(short * 0.6),
            clear: mix(0.6, 0.35),
            blur: 3.6 + 10.4 * t * t,
            darkest: mix(0.046, 0.054),
            brightest: mix(0.50, 0.31),
            rich: mix(1.45, 1.75),
            shadow: [mix(2.0, 9.0), mix(7.0, 19.0), mix(0.30, 0.5)],
        }
    }
}

/// What a surface is made of where nothing may shine through it.
pub fn solid() -> rune::Color {
    let c = |v: f32| rune::color::srgb_decode(v);
    rune::Color { r: c(0.102), g: c(0.102), b: c(0.108), a: 1.0 }
}

/// A whole number that a float holds exactly.
fn id_of(name: &str) -> f32 {
    let hash = name.bytes().fold(0x811C_9DC5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    ((hash ^ hash >> 24) & 0x00FF_FFFF).max(1) as f32
}

/// [`Glass`] for one size of element, in points.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Look {
    pub(crate) bevel: f32,
    pub(crate) bend: f32,
    pub(crate) clear: f32,
    pub(crate) blur: f32,
    pub(crate) darkest: f32,
    pub(crate) brightest: f32,
    pub(crate) rich: f32,
    pub(crate) shadow: [f32; 3],
}
