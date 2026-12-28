//! Streaming catalogue pages and search.

mod actions;
mod artist;
mod detail;
mod load;
mod pages;
mod rank;
pub mod search;
mod search_page;
mod search_panel;
mod search_view;
mod state;

pub use load::retry_failed;
pub use state::Catalog;

use cadence_ui::Ui;
use rune::{Cx, El};

pub fn install(ui: &mut Ui) {
    ui.install(crate::Catalog::default());
    ui.hooks.setup.push(load::setup);
    ui.hooks.poll.push(load::poll);
    ui.hooks.navigated.push(load::navigated);
    ui.hooks.key.push(load::key);
    ui.hooks.key.push(load::arrow_key);
}

/// The search field in the top bar, with the panel that hangs from it.
pub fn search(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    search_view::search(ui, cx)
}

/// Home, Browse and Radio of the active streaming platform.
pub fn shelves(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    pages::shelves(ui, cx)
}

/// `Location::Search` with a streaming platform active.
pub fn search_page(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    search_page::search_page(ui, cx)
}

/// `Location::Library` with a streaming platform active.
pub fn library(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    pages::library(ui, cx)
}

/// `Location::Detail`: an album or playlist.
pub fn detail(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    detail::detail(ui, cx)
}

/// `Location::Artist`.
pub fn artist(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    artist::artist(ui, cx)
}

/// The open artist's name beside the top bar's history buttons, once the page's own is out of sight.
/// `room` is the width it may take, see [`title_room`].
pub fn title(ui: &Ui, room: f32) -> El {
    artist::bar_title(ui, room)
}

/// The width between the top bar's history buttons and its search field.
pub fn title_room(ui: &Ui, cx: &Cx<Ui>) -> f32 {
    search_view::title_room(ui, cx)
}

#[cfg(test)]
mod fixtures {
    use std::sync::Arc;

    use cadence_protocol::{
        ArtistRef, Availability, CatalogArtist, CatalogContainer, CatalogEntry, ContainerKind, ProviderId, RouteId, TrackRef, TrackSource,
    };

    fn artist_ref(name: &str) -> CatalogArtist {
        CatalogArtist {
            id: name.into(),
            route: RouteId::AppleMusickit,
            provider: ProviderId::Apple,
            name: name.into(),
            artwork: None,
            genre: None,
        }
    }

    fn container(kind: ContainerKind, title: &str, by: Option<&str>) -> CatalogContainer {
        CatalogContainer {
            kind,
            id: title.into(),
            route: RouteId::AppleMusickit,
            provider: ProviderId::Apple,
            title: title.into(),
            subtitle: by.map(str::to_owned),
            artwork: None,
            item_count: None,
            year: None,
            release_date: None,
            is_library_item: false,
        }
    }

    pub fn artist(name: &str) -> CatalogEntry {
        CatalogEntry::Artist { artist: Arc::new(artist_ref(name)) }
    }

    pub fn album(title: &str, by: &str) -> CatalogEntry {
        CatalogEntry::Album { album: Arc::new(container(ContainerKind::Album, title, Some(by))) }
    }

    pub fn playlist(title: &str) -> CatalogEntry {
        CatalogEntry::Playlist { playlist: Arc::new(container(ContainerKind::Playlist, title, None)) }
    }

    pub fn song(title: &str, by: &str, album: &str) -> CatalogEntry {
        CatalogEntry::Song {
            track: Arc::new(TrackRef {
                id: format!("apple-musickit:{title}"),
                route: RouteId::AppleMusickit,
                provider: ProviderId::Apple,
                title: title.into(),
                artists: vec![ArtistRef { name: by.into(), provider_id: None }],
                album: (!album.is_empty()).then(|| album.into()),
                duration_ms: 1.0,
                track_number: None,
                disc_number: None,
                year: None,
                genre: None,
                artwork: None,
                source: TrackSource::Provider { provider_item_id: title.into(), uri: None, catalog_id: None },
                replay_gain_db: None,
                lyrics: None,
                lyrics_offset_ms: None,
                availability: Availability::Available,
                availability_detail: None,
            }),
        }
    }
}
