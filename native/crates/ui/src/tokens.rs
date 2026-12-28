//! The design tokens of `apps/ui/src/styles.css`, by the same names.
//!
//! Colours that follow the artwork live in [`crate::Theme`].

use std::sync::LazyLock;

use rune::{Color, Family, TextStyle, oklch, oklcha};

pub struct Tokens {
    /// Text tiers, brightest first, far enough apart to say what to read first. `t4` is for meta text,
    /// never on the player glass: over the
    /// brightest a page gets it has 4.7:1 and little to spare.
    pub t1: Color,
    pub t2: Color,
    pub t3: Color,
    pub t4: Color,
    /// Secondary text over artwork and tinted headers.
    pub on_media_2: Color,
    pub hair: Color,
    pub hair_soft: Color,
    /// Fields and pills that lie in a page and scroll with it. What floats is glass.
    pub capsule: Color,
    pub capsule_hi: Color,
    /// Second lines and quiet icons on glass, where a page's greys would sink into what shows
    /// through.
    pub on_glass: Color,
    /// What the pointer is over, and what is on, on glass.
    pub glass_hover: Color,
    pub glass_on: Color,
    pub well: Color,
    /// A sleeve without a picture. Nothing shows through it.
    pub blank: Color,
    pub well_hi: Color,
    pub row_hover: Color,
    pub chrome_hover: Color,
    /// The black of the window, the sidebar and every page.
    pub bg: Color,
    /// The plate under the row you are on. A step in lightness, so that the light behind the page keeps its hue.
    pub chosen: Color,
    /// What marks each service: its tile and its name over a page.
    pub svc_local: Color,
    pub svc_apple: Color,
    pub svc_youtube: Color,
    /// The keyboard focus ring . White, so that it shows on every light.
    pub focus_ring: Color,
}

static TOKENS: LazyLock<Tokens> = LazyLock::new(|| {
    let white = |a: f32| oklcha(1.0, 0.0, 0.0, a);
    Tokens {
        t1: oklch(0.985, 0.0, 0.0),
        t2: white(0.86),
        t3: white(0.74),
        t4: white(0.66),
        on_media_2: white(0.88),
        hair: white(0.1),
        hair_soft: white(0.06),
        capsule: white(0.08),
        capsule_hi: white(0.13),
        on_glass: white(0.76),
        glass_hover: white(0.1),
        glass_on: white(0.16),
        well: white(0.055),
        blank: crate::color::color([20, 19, 23]),
        well_hi: white(0.095),
        row_hover: white(0.06),
        chrome_hover: white(0.13),
        bg: crate::color::color([5, 5, 6]),
        chosen: white(0.09),
        svc_local: crate::color::color([0xf1, 0xe9, 0xdc]),
        svc_apple: crate::color::color([0xff, 0x4d, 0x7d]),
        svc_youtube: crate::color::color([0xff, 0x45, 0x34]),
        focus_ring: oklcha(0.95, 0.0, 0.0, 0.88),
    }
});

pub fn tokens() -> &'static Tokens {
    &TOKENS
}

/// Corner radii.
pub mod radius {
    pub const XS: f32 = 6.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 18.0;
    pub const XL: f32 = 22.0;
}

/// Layout measures.
pub mod metrics {
    pub const TOPBAR_H: f32 = 56.0;
    /// The stage card's inset from the window's edges, and its corner.
    pub const GAP: f32 = 8.0;
    pub const STAGE_RADIUS: f32 = 12.0;
    /// The room every docked player stands at the bottom of, and how far that is from the stage's lower edge.
    pub const PLAYER_H: f32 = 92.0;
    pub const PLAYER_INSET: f32 = 20.0;
    /// What the docked player takes from the foot of the stage, plus a small gap. Whatever scrolls
    /// under it ends this much higher.
    pub const PLAYER_CLEAR: f32 = PLAYER_H + PLAYER_INSET + 10.0;
    /// Below this window width the sidebar is an icon rail.
    pub const ICON_RAIL_MAX_W: f32 = 900.0;

    /// The sidebar's width for a window width.
    pub fn sidebar_w(window_w: f32) -> f32 {
        if window_w <= ICON_RAIL_MAX_W {
            64.0
        } else if window_w <= 1360.0 {
            218.0
        } else {
            236.0
        }
    }

    /// Whether the right panel is a column of its own. Under 1001 points it floats over the
    /// stage and takes no room from it.
    pub fn docks_panel(window_w: f32) -> bool {
        window_w > 1000.0
    }

    /// The right panel's width for a window width.
    pub fn rail_w(window_w: f32) -> f32 {
        (window_w * 0.167).clamp(268.0, 320.0)
    }
}

pub const FW_REGULAR: f32 = 400.0;
pub const FW_MEDIUM: f32 = 550.0;
pub const FW_SEMIBOLD: f32 = 650.0;
pub const FW_BOLD: f32 = 700.0;

/// The type scale, by role. Each takes a weight.
pub mod font {
    use super::{Family, TextStyle};

    const LH_BODY: f32 = 1.45;
    const LH_HEADING: f32 = 1.2;
    const LH_DISPLAY: f32 = 1.1;

    /// The lyrics face, with its Latin Extended file and then the UI face behind it.
    // Chromium's macOS fallbacks for Arabic, Hebrew and Simplified Chinese.
    #[cfg(target_os = "macos")]
    pub const LYRICS: Family = Family::Named("Figtree, Figtree Ext, Inter, Geeza Pro, Lucida Grande, PingFang SC");
    #[cfg(not(target_os = "macos"))]
    pub const LYRICS: Family = Family::Named("Figtree, Figtree Ext, Inter");

    fn style(size: f32, weight: f32, line: f32, tracking_em: f32) -> TextStyle {
        TextStyle { line_height: size * line, tracking: size * tracking_em, ..TextStyle::new(size, weight) }
    }

    /// 11: uppercase labels, badges, key caps.
    pub fn micro(weight: f32) -> TextStyle {
        style(11.0, weight, LH_BODY, 0.0)
    }
    /// 11 with the opened-up spacing capitals need.
    pub fn caps(weight: f32) -> TextStyle {
        style(11.0, weight, LH_BODY, 0.05)
    }
    /// 12: meta lines, counts, durations.
    pub fn caption(weight: f32) -> TextStyle {
        style(12.0, weight, LH_BODY, 0.0)
    }
    /// 13: secondary text, menus, buttons, inputs.
    pub fn small(weight: f32) -> TextStyle {
        style(13.0, weight, LH_BODY, 0.0)
    }
    /// 14: names and titles in lists.
    pub fn body(weight: f32) -> TextStyle {
        style(14.0, weight, LH_BODY, 0.0)
    }
    /// 15: ledes and prominent labels.
    pub fn lead(weight: f32) -> TextStyle {
        style(15.0, weight, LH_BODY, 0.0)
    }
    /// 17: section headings.
    pub fn title_3(weight: f32) -> TextStyle {
        style(17.0, weight, LH_HEADING, -0.01)
    }
    /// 20.
    pub fn title_2(weight: f32) -> TextStyle {
        style(20.0, weight, LH_HEADING, -0.01)
    }
    /// 24 to 30: page titles.
    pub fn title_1(window_w: f32, weight: f32) -> TextStyle {
        style((window_w * 0.022).clamp(24.0, 30.0), weight, LH_HEADING, -0.01)
    }
    /// 28 to 46: album and artist names.
    pub fn display(window_w: f32, weight: f32) -> TextStyle {
        style((window_w * 0.03).clamp(28.0, 46.0), weight, LH_DISPLAY, -0.018)
    }
    /// An artist's name over their picture. The header picks the size that fits it.
    pub fn hero(size: f32, weight: f32) -> TextStyle {
        style(size, weight, 1.02, -0.032)
    }
    /// Equal-width figures, for times and counts that change in place.
    pub fn tabular(style: TextStyle) -> TextStyle {
        TextStyle { features: "'tnum' 1", ..style }
    }
}

/// The font files the app registers, in family order. The UI face is the `Sans` slot.
pub static FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/InterVariable.ttf"),
    include_bytes!("../assets/fonts/Figtree.ttf"),
    include_bytes!("../assets/fonts/FigtreeExt.ttf"),
];

/// For `AppSpec::families`.
pub const FAMILIES: (&str, &str) = ("Inter", "ui-monospace");
