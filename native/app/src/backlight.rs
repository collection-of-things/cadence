//! Where the light behind each page stands.

use cadence_ambient::PageLook;
use cadence_ui::{Location, Ui, metrics::GAP};
use cadence_widgets::{hero::hero_height, sleeve, stage::stage_pad};
use rune::Cx;

pub fn look(ui: &Ui, cx: &Cx<Ui>) -> PageLook {
    let (w, h) = cx.window_size();
    let stage_w = ui.stage_w(w);
    // The field begins where the page does, beside the sidebar.
    let at = |x: f32, y: f32| [x / h, y / h];
    // Its corner is a little outside the window, so that only folds show and not where they start.
    let corner = stage_w + h * 0.2;
    match ui.nav.location() {
        Location::Album(_) | Location::Detail(_) | Location::Favorites => {
            let side = sleeve::side(ui, cx);
            PageLook::sleeve(at(stage_pad(ui, cx) + side * 0.5, GAP + sleeve::TOP + side * 0.5), side / h, (GAP + sleeve::rows(ui, cx)) / h)
        }
        // From the empty side of their picture, which ends in the dark that the songs stand on.
        Location::LocalArtist(_) | Location::Artist(_) => {
            let songs = (GAP + hero_height(h - 2.0 * GAP)) / h;
            PageLook {
                from_left: true,
                head_ends: [songs - 0.42, songs],
                far: 0.55,
                under: 0.3,
                ..PageLook::side(at(-h * 0.2, h * 0.02), 0.8, 0.42)
            }
        }
        Location::Home | Location::Browse | Location::Radio => PageLook::side(at(corner, h * 0.02), 0.84, 0.37),
        Location::Search { .. } => PageLook::side(at(corner, h * 0.02), 0.76, 0.42),
        Location::Library { .. } => PageLook::side(at(corner, 0.0), 0.72, 0.4),
        Location::Settings(_) | Location::Sources => PageLook::side(at(corner, h * 0.05), 0.72, 0.37),
    }
}
