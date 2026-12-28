//! Liquid glass: one material for everything that floats over the app.
//!
//! A view makes an element out of [`Glass`]. The window's compositor hands every frame to
//! [`Glazing`], which copies what is painted behind the glass into a texture a sixteenth of the
//! size, blurs that, and draws each piece from it as a lens with a lit edge. Nothing is copied or
//! blurred again until something behind the glass changes.

mod engine;
mod glazing;
mod look;
mod motion;

pub use engine::{Engine, MOST, Pane, Site};
pub use glazing::{Glazing, Moment};
pub use look::{GLASS_MARK, Glass, solid};
