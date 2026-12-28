//! Which crate draws each location.

use cadence_ui::{Location, Ui};
use rune::{Cx, El};

pub fn page(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let streaming = ui.service().route.is_some();
    match ui.nav.location() {
        Location::Home if streaming => cadence_ui_catalog::shelves(ui, cx),
        Location::Home => cadence_ui_library::home(ui, cx),
        Location::Browse | Location::Radio => cadence_ui_catalog::shelves(ui, cx),
        Location::Search { .. } if streaming => cadence_ui_catalog::search_page(ui, cx),
        Location::Search { .. } | Location::Sources => cadence_ui_library::sources(ui, cx),
        Location::Library { .. } if streaming => cadence_ui_catalog::library(ui, cx),
        Location::Library { .. } => cadence_ui_library::library(ui, cx),
        Location::Favorites => cadence_ui_library::favorites(ui, cx),
        Location::Album(_) => cadence_ui_library::album(ui, cx),
        Location::LocalArtist(_) => cadence_ui_library::local_artist(ui, cx),
        Location::Detail(_) => cadence_ui_catalog::detail(ui, cx),
        Location::Artist(_) => cadence_ui_catalog::artist(ui, cx),
        Location::Settings(_) => cadence_ui_settings::settings(ui, cx),
    }
}

/// The open page's name for the top bar, on pages that have one to show there.
pub fn title(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let room = cadence_ui_catalog::title_room(ui, cx);
    match ui.nav.location() {
        Location::Artist(_) => cadence_ui_catalog::title(ui, room),
        Location::LocalArtist(_) => cadence_ui_library::title(ui, room),
        _ => rune::el(),
    }
}
