//! Music credits have their own hit targets even inside a play button. Resolve missing IDs
//! only on activation, on the credited service (which can differ from the open one).
use std::sync::Arc;

use cadence_protocol::{CatalogArtist, CatalogEntry, CatalogEntryKind, CatalogRequest, LibraryQuery, RouteId, TrackRef, TrackSource};
use cadence_ui::{Location, Ui, tokens};
use rune::{Color, Cursor, El, TextStyle, Tx, row, text};

use crate::state::WidgetsState;

pub fn song_id(track: &TrackRef) -> Option<String> {
    let TrackSource::Provider { provider_item_id, uri, catalog_id } = &track.source else { return None };
    catalog_id
        .clone()
        .or_else(|| {
            (matches!(track.route, RouteId::YoutubeMusic | RouteId::SpotifyLibrespot)
                || uri.as_deref().is_some_and(|uri| uri.starts_with("am:song:")))
            .then(|| provider_item_id.clone())
        })
        .filter(|id| !id.is_empty())
}

fn unique<T: PartialEq>(mut matches: impl Iterator<Item = T>) -> Option<T> {
    let first = matches.next()?;
    matches.all(|other| other == first).then_some(first)
}

fn resolve(ui: &mut Ui, tx: &mut Tx, route: RouteId, name: &str, id: Option<&str>, track: Option<&TrackRef>, album: bool) {
    // The web player has no catalog API. Spotify Connect uses the same catalog IDs.
    let route = if route == RouteId::SpotifyWeb { RouteId::SpotifyLibrespot } else { route };
    tx.blur();
    let state = ui.feature_mut::<WidgetsState>();
    state.lookup += 1;
    let lookup = state.lookup;
    if !album {
        if route == RouteId::Local {
            return ui.open_page(route.provider(), Location::LocalArtist(name.into()), tx);
        }
        if let Some(id) = id.filter(|id| !id.is_empty()) {
            let artist = CatalogArtist { id: id.into(), route, provider: route.provider(), name: name.into(), artwork: None, genre: None };
            return ui.open_page(route.provider(), Location::Artist(Arc::new(artist)), tx);
        }
    }
    let backend = ui.backend().clone();
    let song = track.and_then(song_id);
    let primary = track.and_then(|t| t.artists.first()).map(|a| a.name.clone());
    let by = track.map(TrackRef::artist_line).unwrap_or_default();
    let name = name.to_owned();
    let fallback = name.clone();
    let task = async move {
        if route == RouteId::Local {
            let albums = backend.library_albums(LibraryQuery { album: Some(name), ..Default::default() }).await?;
            let exact = albums.iter().find(|a| Some(&a.artist) == primary.as_ref());
            return Ok(exact.or_else(|| (albums.len() == 1).then(|| &albums[0])).cloned().map(Location::Album));
        }
        let find = |page: &cadence_protocol::CatalogPage, related: bool| {
            unique(page.sections.iter().flat_map(|s| &s.entries).filter_map(|entry| match entry {
                CatalogEntry::Artist { artist } if !album && artist.route == route && artist.name.eq_ignore_ascii_case(&name) => {
                    Some(Location::Artist(artist.clone()))
                }
                CatalogEntry::Album { album: item }
                    if album
                        && item.route == route
                        && item.title.eq_ignore_ascii_case(&name)
                        && (related || item.subtitle.as_ref().is_some_and(|s| s.eq_ignore_ascii_case(&by))) =>
                {
                    Some(Location::Detail(item.clone()))
                }
                _ => None,
            }))
        };
        if let Some(song_id) = song
            && let Ok(page) = backend.catalog(route, CatalogRequest::SongLinks { song_id }).await
            && let Some(page) = find(&page, true)
        {
            return Ok(Some(page));
        }
        let kind = if album { CatalogEntryKind::Album } else { CatalogEntryKind::Artist };
        let query = CatalogRequest::Search { text: name.clone(), types: Some(vec![kind]), limit: Some(20), offset: None };
        Ok(find(&backend.catalog(route, query).await?, false))
    };
    ui.run(Box::pin(task), move |ui, tx, result| {
        if ui.feature::<WidgetsState>().lookup != lookup {
            return;
        }
        match result {
            Ok(Some(page)) => ui.open_page(route.provider(), page, tx),
            // Let the listener pick between namesakes; never guess from search order.
            Ok(None) if route != RouteId::Local => ui.open_page(route.provider(), Location::search(fallback), tx),
            Ok(None) => ui.toast(tx, route, format!("Couldn't identify {fallback} in the library"), false),
            Err(error) => ui.toast(tx, route, error.message, true),
        }
    });
}

fn link(key: String, name: &str, face: TextStyle, ink: Color, press: impl Fn(&mut Ui, &mut Tx) + 'static) -> El {
    let label = text(name.to_owned()).font(face).color(ink).truncate().shrink().min_w(0.0);
    if name.trim().is_empty() || name.eq_ignore_ascii_case("Unknown Artist") || name.eq_ignore_ascii_case("Various Artists") {
        return label;
    }
    row()
        .key(key)
        .role("link")
        .label(name.to_owned())
        .focusable(true)
        .cursor(Cursor::Pointer)
        .focus_ring(2.0, 1.0, tokens().focus_ring)
        .radius(3.0)
        .hover_fill(Color::WHITE.alpha(0.08))
        .hover_group()
        .center_y()
        .min_h(18.0)
        .min_w(0.0)
        .shrink()
        .on_press(press)
        .child(label.group_color(Color::WHITE).group_motion(crate::motion::CONTROL, crate::motion::CONTROL))
}

pub fn artists(track: &Arc<TrackRef>, face: TextStyle, ink: Color) -> El {
    let mut line = row().key("artists").min_w(0.0).shrink().center_y();
    if track.artists.is_empty() {
        return line.child(text("Unknown Artist").font(face).color(ink).truncate());
    }
    for (i, artist) in track.artists.iter().enumerate() {
        if i > 0 {
            line = line.child(text(", ").font(face).color(ink));
        }
        let song = track.clone();
        line = line.child(link(format!("credit-artist-{i}"), &artist.name, face, ink, move |ui, tx| {
            let artist = &song.artists[i];
            resolve(ui, tx, song.route, &artist.name, artist.provider_id.as_deref(), Some(&song), false)
        }));
    }
    line
}

pub fn album(track: &Arc<TrackRef>, face: TextStyle, ink: Color) -> El {
    let song = track.clone();
    link("credit-album".into(), track.album.as_deref().unwrap_or_default(), face, ink, move |ui, tx| {
        if let Some(name) = &song.album {
            resolve(ui, tx, song.route, name, None, Some(&song), true)
        }
    })
}

pub fn both(track: &Arc<TrackRef>, face: TextStyle, ink: Color) -> El {
    let mut line = row().center_y().shrink().min_w(0.0).child(artists(track, face, ink));
    if track.album.as_ref().is_some_and(|a| !a.is_empty()) {
        line = line.child(text("  ·  ").font(face).color(ink)).child(album(track, face, ink));
    }
    line
}

/// What is known about the second line on a card or a sleeve. Curators and years stay plain.
pub enum Credit {
    Artist(RouteId, String),
    Song(Arc<TrackRef>),
}

impl Credit {
    pub fn entry(entry: &CatalogEntry) -> Option<Self> {
        match entry {
            CatalogEntry::Song { track } => Some(Self::Song(track.clone())),
            CatalogEntry::Album { album } => Some(Self::Artist(album.route, album.subtitle.clone()?)),
            _ => None,
        }
    }

    pub fn line(self, label: &str, face: TextStyle, ink: Color) -> El {
        match self {
            Self::Song(song) if label == song.artist_line() => artists(&song, face, ink),
            Self::Song(song) => both(&song, face, ink),
            Self::Artist(route, name) => {
                let Some(tail) = label.strip_prefix(&name) else { return text(label.to_owned()).font(face).color(ink).truncate() };
                let by = name.clone();
                let artist = link("credit-artist-0".into(), &name, face, ink, move |ui, tx| resolve(ui, tx, route, &by, None, None, false));
                row().center_y().min_w(0.0).child(artist).children((!tail.is_empty()).then(|| text(tail.to_owned()).font(face).color(ink)))
            }
        }
    }
}
