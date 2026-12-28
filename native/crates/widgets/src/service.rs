//! What a music service looks like: its tile, and the line that names it over a page's title.
//!
//! A tile's outline is part of the mark, so that services tell apart without their colour: a
//! rounded square for Apple Music, a disc for YouTube Music, a folder on a square for the files.

use cadence_protocol::ProviderId;
use cadence_ui::services::Service;
use cadence_ui::{color::mix, tokens::font};
use rune::{Color, El, Shadow, el, row, text};

use crate::{Icon, icon};

fn mark(service: &Service) -> Icon {
    match service.platform {
        ProviderId::Apple => Icon::AppleMusic,
        ProviderId::Youtube => Icon::YoutubeMusic,
        _ => Icon::LocalFiles,
    }
}

/// The service's mark on its colour, `side` points square.
pub fn service_tile(service: &Service, side: f32) -> El {
    let round = service.platform == ProviderId::Youtube;
    let color = service.color();
    // The files have no brand: their tile is paper.
    let ink = if service.route.is_some() { Color::WHITE } else { Color::srgb_u8(43, 38, 40) };
    el().key(format!("tile-{}", service.key))
        .size(side, side)
        .radius(if round { side / 2.0 } else { (side * 0.27).round() })
        .center()
        .gradient(mix(color, Color::WHITE, 0.08), mix(color, Color::BLACK, 0.14))
        .box_shadow(Shadow { spread: 1.0, color: Color::WHITE.alpha(0.18), inset: true, ..Shadow::default() })
        .a11y_hidden()
        .child(icon(mark(service), (side * if round { 0.72 } else { 0.6 }).round(), ink))
}

/// Where a page starts that opens with its [`service_eyebrow`]: just under the top bar.
pub const EYEBROW_TOP: f32 = 58.0;

/// The service signs the page: its mark and its name, in its own colour, over the title.
pub fn service_eyebrow(service: &Service) -> El {
    row()
        .key("service-eyebrow")
        .center_y()
        .gap(7.0)
        .mb(6.0)
        .child(service_tile(service, 16.0))
        .child(text(service.name).font(font::small(600.0)).color(service.color()).single_line())
}
