//! Named states for `--scene NAME --snap out.png`, matching the reference screenshots of the
//! Electron app. Run them with `CADENCE_MOCK=demo`.

use cadence_protocol::{CatalogCollection, CatalogEntry, CatalogRequest, LibraryQuery, PlatformId, RouteId};
use cadence_ui::prefs::NowPlayingStyle;
use cadence_ui::{LibraryTab, Location, PanelTab, SettingsSection, Ui};
use rune::Tx;

/// A named state of the app: what the picture is called, and how to get there.
type Scene = (&'static str, fn(&mut Ui));

pub const SCENES: &[Scene] = &[
    ("welcome", Ui::show_welcome),
    ("home", |_| {}),
    ("songs", |ui| open(ui, Location::library(LibraryTab::Songs))),
    ("albums", |ui| open(ui, Location::library(LibraryTab::Albums))),
    ("artists", |ui| open(ui, Location::library(LibraryTab::Artists))),
    ("favourites", |ui| open(ui, Location::Favorites)),
    ("sources", |ui| open(ui, Location::Sources)),
    ("album", |ui| {
        let albums = ui.backend().library_albums(LibraryQuery::default());
        ui.run(albums, |ui, tx, result| {
            let album = result.ok().and_then(|page| page.into_iter().find(|a| a.title == "In Rainbows"));
            if let Some(album) = album {
                ui.navigate(Location::Album(album), tx);
            }
        });
    }),
    ("queue", |ui| later(ui, |ui, _| ui.set_panel(Some(PanelTab::Queue)))),
    ("lyrics", |ui| later(ui, |ui, _| ui.set_panel(Some(PanelTab::Lyrics)))),
    ("now-playing", |ui| later(ui, |ui, _| ui.set_now_playing_open(true))),
    ("settings", |ui| open(ui, Location::Settings(SettingsSection::Accounts))),
    ("settings-library", |ui| open(ui, Location::Settings(SettingsSection::Library))),
    ("settings-audio", |ui| open(ui, Location::Settings(SettingsSection::Audio))),
    ("settings-player", |ui| open(ui, Location::Settings(SettingsSection::Player))),
    ("settings-appearance", |ui| open(ui, Location::Settings(SettingsSection::Appearance))),
    ("settings-phone", |ui| open(ui, Location::Settings(SettingsSection::Phone))),
    ("settings-about", |ui| open(ui, Location::Settings(SettingsSection::About))),
    ("playing", |ui| later(ui, |ui, tx| ui.toggle_play(tx, true))),
    ("apple-home", |ui| later(ui, |ui, _| ui.set_platform(PlatformId::Apple))),
    ("apple-browse", |ui| apple(ui, Location::Browse)),
    ("apple-radio", |ui| apple(ui, Location::Radio)),
    ("apple-library", |ui| apple(ui, Location::library(LibraryTab::Songs))),
    ("apple-search", |ui| apple(ui, Location::search("a"))),
    ("youtube-home", |ui| youtube(ui, Location::Home)),
    ("youtube-explore", |ui| youtube(ui, Location::Browse)),
    ("youtube-library", |ui| youtube(ui, Location::library(LibraryTab::Songs))),
    ("youtube-playlists", |ui| youtube(ui, Location::library(LibraryTab::Playlists))),
    ("youtube-search", |ui| youtube(ui, Location::search("a"))),
    ("youtube-signed-out", |ui| {
        ui.sign_out(RouteId::YoutubeMusic);
        youtube(ui, Location::library(LibraryTab::Songs));
    }),
    ("apple-playlist", |ui| {
        ui.set_platform(PlatformId::Apple);
        let playlists = CatalogRequest::Library { collection: CatalogCollection::Playlists, offset: None, limit: Some(50) };
        let playlists = ui.backend().catalog(RouteId::AppleMusickit, playlists);
        ui.run(playlists, |ui, tx, result| {
            let entries = result.into_iter().flat_map(|page| page.sections).flat_map(|section| section.entries);
            if let Some(list) = entries.into_iter().find_map(|entry| match entry {
                CatalogEntry::Playlist { playlist, .. } => Some(playlist),
                _ => None,
            }) {
                ui.navigate(Location::Detail(list), tx);
            }
        });
    }),
    ("apple-artist", |ui| apple_artist(ui, "Kendrick Lamar")),
    ("apple-artist-wide", |ui| apple_artist(ui, "Tame Impala")),
    ("search-recent", |ui| search(ui, "")),
    ("search-panel", |ui| search(ui, "a")),
    ("local-artist", |ui| open(ui, Location::LocalArtist("Fleetwood Mac".into()))),
    ("now-playing-alone", |ui| {
        later(ui, |ui, _| {
            ui.set_now_playing_open(true);
            ui.toggle_now_playing_lyrics();
        })
    }),
    ("now-playing-queue", |ui| {
        later(ui, |ui, _| {
            ui.set_now_playing_open(true);
            ui.toggle_queue();
        })
    }),
    ("now-playing-verse", |ui| later(ui, |ui, _| in_style(ui, NowPlayingStyle::Verse))),
    ("now-playing-verse-alone", |ui| {
        later(ui, |ui, _| {
            in_style(ui, NowPlayingStyle::Verse);
            ui.toggle_now_playing_lyrics();
        })
    }),
    ("now-playing-verse-queue", |ui| {
        later(ui, |ui, _| {
            in_style(ui, NowPlayingStyle::Verse);
            ui.toggle_queue();
        })
    }),
    ("now-playing-deck", |ui| later(ui, |ui, _| in_style(ui, NowPlayingStyle::Deck))),
    ("now-playing-deck-alone", |ui| {
        later(ui, |ui, _| {
            in_style(ui, NowPlayingStyle::Deck);
            ui.toggle_now_playing_lyrics();
        })
    }),
    ("now-playing-deck-queue", |ui| {
        later(ui, |ui, _| {
            in_style(ui, NowPlayingStyle::Deck);
            ui.toggle_queue();
        })
    }),
    ("now-playing-shore", |ui| later(ui, |ui, _| in_style(ui, NowPlayingStyle::Shore))),
    ("now-playing-shore-alone", |ui| {
        later(ui, |ui, _| {
            in_style(ui, NowPlayingStyle::Shore);
            ui.toggle_now_playing_lyrics();
        })
    }),
    ("now-playing-shore-queue", |ui| {
        later(ui, |ui, _| {
            in_style(ui, NowPlayingStyle::Shore);
            ui.toggle_queue();
        })
    }),
    ("now-playing-atrium", |ui| later(ui, |ui, _| in_style(ui, NowPlayingStyle::Atrium))),
    ("now-playing-atrium-alone", |ui| {
        later(ui, |ui, _| {
            in_style(ui, NowPlayingStyle::Atrium);
            ui.toggle_now_playing_lyrics();
        })
    }),
    ("now-playing-atrium-queue", |ui| {
        later(ui, |ui, _| {
            in_style(ui, NowPlayingStyle::Atrium);
            ui.toggle_queue();
        })
    }),
];

fn in_style(ui: &mut Ui, style: NowPlayingStyle) {
    ui.prefs.now_playing_style = style;
    ui.set_now_playing_open(true);
}

/// On the first frame, once every crate's hooks are in.
fn later(ui: &mut Ui, f: fn(&mut Ui, &mut Tx)) {
    ui.handle().update(f);
}

fn open(ui: &mut Ui, to: Location) {
    ui.handle().update(|ui, tx| ui.navigate(to, tx));
}

fn apple(ui: &mut Ui, to: Location) {
    ui.handle().update(|ui, tx| {
        ui.set_platform(PlatformId::Apple);
        ui.navigate(to, tx);
    });
}

fn youtube(ui: &mut Ui, to: Location) {
    ui.handle().update(|ui, tx| {
        ui.set_platform(PlatformId::Youtube);
        ui.navigate(to, tx);
    });
}

/// The search field with the keyboard in it and `query` typed, its panel open.
fn search(ui: &mut Ui, query: &'static str) {
    ui.handle().update(move |ui, tx| {
        ui.set_platform(PlatformId::Apple);
        ui.feature_mut::<cadence_ui_catalog::Catalog>().search_edit.replace_text(query);
        tx.focus_when_shown("catalog-search-input", false);
    });
}

/// The page of `name`, or of the first artist where the mock catalog has nobody of that name.
fn apple_artist(ui: &mut Ui, name: &'static str) {
    ui.set_platform(PlatformId::Apple);
    let artists = CatalogRequest::Library { collection: CatalogCollection::Artists, offset: None, limit: Some(100) };
    let artists = ui.backend().catalog(RouteId::AppleMusickit, artists);
    ui.run(artists, move |ui, tx, result| {
        let entries = result.into_iter().flat_map(|page| page.sections).flat_map(|section| section.entries);
        let artists: Vec<_> = entries
            .filter_map(|entry| match entry {
                CatalogEntry::Artist { artist } => Some(artist),
                _ => None,
            })
            .collect();
        if let Some(artist) = artists.iter().find(|artist| artist.name == name).or(artists.first()) {
            ui.navigate(Location::Artist(artist.clone()), tx);
        }
    });
}
