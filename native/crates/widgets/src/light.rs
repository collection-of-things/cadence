//! The plate under the row you are on.

use cadence_ui::{Light, tokens};
use rune::{Color, El};

/// Crisp and without a colour of its own: the row's icon carries the room's.
pub fn chosen(on: El) -> El {
    on.fill(tokens().chosen).border_gradient(1.0, Color::WHITE.alpha(0.12), Color::WHITE.alpha(0.03))
}

/// [`chosen`], for a caller that has a light at hand.
pub fn lit(on: El, _: Light) -> El {
    chosen(on)
}
