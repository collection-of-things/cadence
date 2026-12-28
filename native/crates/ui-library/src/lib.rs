//! The listener's own music: home, library, albums, artists, favourites and sources.

mod album;
mod artist;
mod collate;
mod favorites;
mod home;
mod library;
mod load;
mod sources;
mod state;

use cadence_ui::Ui;
use rune::{Cx, El};

pub use collate::locale_compare;
pub use state::{Library as LibraryState, TrackSort};

/// Install the library feature state and its hooks. `ui-catalog`'s install already installed
/// the shared widgets state.
pub fn install(ui: &mut Ui) {
    ui.install(state::Library::default());
    ui.hooks.poll.push(load::poll);
    ui.hooks.navigated.push(load::navigated);
    ui.hooks.key.push(load::arrow_key);
}

/// Home while local files are the active platform.
pub fn home(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    home::home(ui, cx)
}

/// Albums, artists and songs, for `Location::Library` in the local files.
pub fn library(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    library::library(ui, cx)
}

/// `Location::Album`.
pub fn album(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    album::album(ui, cx)
}

/// `Location::LocalArtist`.
pub fn local_artist(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    artist::local_artist(ui, cx)
}

/// The open artist's name in the top bar, once the page's own is out of sight. `room` is the
/// width it may take.
pub fn title(ui: &Ui, room: f32) -> El {
    artist::bar_title(ui, room)
}

pub fn favorites(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    favorites::favorites(ui, cx)
}

pub fn sources(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    sources::sources(ui, cx)
}
