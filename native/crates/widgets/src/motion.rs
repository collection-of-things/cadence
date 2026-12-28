//! Motion tokens ported from `apps/ui/src/motion.css`.
//!
//! Spatial motion uses the critically damped UI spring only where the CSS uses `--spring-ui`.
//! Presses and fades are short ease-out tweens; nothing here uses an ease-in curve.

use rune::{Anim, Curve, Easing, Spring};

/// `--spring-ui`: critically damped, response 0.3 s, sampled by the CSS over 360 ms.
pub const SPRING_UI: Spring = Spring::from_response(0.3, 1.0);
/// `--spring-lyric`: critically damped, response 0.6 s, sampled by the CSS over 810 ms.
pub const SPRING_LYRIC: Spring = Spring::from_response(0.6, 1.0);
/// `--ease-drawer`, the shell's 260 ms side-panel curve.
pub const DRAWER: Curve = Curve::tween(0.26, Easing::cubic(0.32, 0.72, 0.0, 1.0));
/// A cover on its way between the player bar, Now Playing's styles and the places in its deck. The
/// overshoot is a hair: enough to feel thrown, too little to see as a bounce.
pub const COVER_FLIGHT: Spring = Spring::from_response(0.46, 0.86);
/// `--ease-out`, steeper than the CSS `ease-out` keyword.
pub const EASE_OUT: Easing = Easing::cubic(0.23, 1.0, 0.32, 1.0);
/// `--t-press`, used for pointer-down scale.
pub const PRESS: Anim = Anim::new(Curve::tween(0.11, EASE_OUT));
/// The 90–160 ms fades that remain under Reduce Motion.
pub const FADE: Anim = Anim::new(Curve::tween(0.16, Easing::EASE_OUT));
/// Short control colour/hover transition (`110ms ease`).
pub const CONTROL: Anim = Anim::new(Curve::tween(0.11, Easing::EASE));
/// Row and card hover fill (`90ms ease`).
pub const ROW: Anim = Anim::new(Curve::tween(0.09, Easing::EASE));
/// Row-revealed actions (`.row-more`, `.q-acts` opacity) (`120ms ease-out`).
pub const ROW_REVEAL: Anim = Anim::new(Curve::tween(0.12, Easing::EASE_OUT));
/// Field focus colour/ring (`160ms ease`).
pub const FIELD: Anim = Anim::new(Curve::tween(0.16, Easing::EASE));
/// Shell popover transform (`140ms ease-out`).
pub const MENU_MOVE: Anim = Anim::new(Curve::tween(0.14, Easing::EASE_OUT));
/// Shell popover fade (`120ms ease-out`).
pub const MENU_FADE: Anim = Anim::new(Curve::tween(0.12, Easing::EASE_OUT));
/// A popover on its way out: gone before what it chose shows through it.
pub const MENU_LEAVE: Anim = Anim::new(Curve::tween(0.06, Easing::EASE_OUT));
/// The 300 ms ease-out cover zoom on media-card hover.
pub const COVER_ZOOM: Anim = Anim::new(Curve::tween(0.3, EASE_OUT));
/// A header photograph fading in as it settles, once per page.
pub const HERO: Anim = Anim::new(Curve::tween(0.6, EASE_OUT));
/// The card play disc's 140 ms opacity fade.
pub const REVEAL_FADE: Anim = Anim::new(Curve::tween(0.14, Easing::EASE_OUT));
/// The card play disc's 200 ms ease-out transform.
pub const REVEAL_MOVE: Anim = Anim::new(Curve::tween(0.2, EASE_OUT));
/// A cover's light coming up around it, once the cover has been read.
pub const BLOOM: Anim = Anim::new(Curve::tween(0.45, EASE_OUT));
