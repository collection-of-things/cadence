//! Shadows painted only where they show.

use rune::{El, Shadow, el};

/// The length a strip's copy of the surface runs on past the strip, so that its far edge's own
/// blur stays out of sight.
const BEYOND: f32 = 320.0;

/// The shadows, ring and rim of a surface that is expensive to shade whole. Add it as the
/// surface's first child, in place of `box_shadow`s on the surface itself.
///
/// A shadow is worked out for every pixel under its box, so a window-sized card pays for the
/// whole window, once a layer, to darken a few points at its edges, and a page of covers pays
/// for what the covers hide. This paints the same shadows clipped to one strip along each edge.
/// The surface must fill its middle itself: nothing is drawn `radius` points and more inside it.
pub fn edge_shadows(radius: f32, shadows: impl IntoIterator<Item = Shadow>) -> El {
    let shadows: Vec<Shadow> = shadows.into_iter().collect();
    // At two and a half deviations, or one and a quarter blur lengths, nothing is left to see.
    let reach =
        shadows.iter().filter(|shadow| !shadow.inset).map(|shadow| shadow.blur * 1.25 + shadow.spread + shadow.x.abs().max(shadow.y.abs()));
    let reach = reach.fold(0.0, f32::max).ceil();
    let inner = radius + 2.0;
    let thick = reach + inner;
    // Each strip holds a copy of the surface in the surface's own place; only the edge the
    // strip runs along, and the two that meet it, have to be where they are.
    let copy = |key: &'static str| {
        let card = el().key(key).radius(radius).shadow_outside();
        shadows.iter().fold(card, |card, shadow| card.box_shadow(*shadow))
    };
    let strip = |key: &'static str| el().key(key).clip_corners([0.0; 4]);
    let (out, far) = (Some(-reach), thick + BEYOND);
    el().key("edge-shadows")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .inert()
        .a11y_hidden()
        .child(strip("left").pin(out, out, None, out).w(thick).child(copy("card").pin(Some(reach), Some(reach), None, Some(reach)).w(far)))
        .child(strip("right").pin(None, out, out, out).w(thick).child(copy("card").pin(None, Some(reach), Some(reach), Some(reach)).w(far)))
        .child(
            strip("top")
                .pin(Some(inner), out, Some(inner), None)
                .h(thick)
                .child(copy("card").pin(Some(-inner), Some(reach), Some(-inner), None).h(far)),
        )
        .child(
            strip("bottom")
                .pin(Some(inner), None, Some(inner), out)
                .h(thick)
                .child(copy("card").pin(Some(-inner), None, Some(-inner), Some(reach)).h(far)),
        )
}
