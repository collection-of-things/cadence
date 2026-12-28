//! Streaming catalog pages shared by Home, Browse, Radio, Library, detail and artist views.

use std::rc::Rc;
use std::sync::Arc;

use cadence_protocol::{CatalogEntry, CatalogPage, OriginKind, PlaybackStatus, ProviderId, QueueOrigin, RouteId, RouteState, TrackRef};
use cadence_ui::services::service;
use cadence_ui::{LibraryTab, Location, Ui, tokens, tokens::font};
use cadence_widgets::card_look::look;
use cadence_widgets::cards::{fit_side, lead_size, usual};
use cadence_widgets::stage::{narrow_tracks, page_scroll, stage_pad};
use cadence_widgets::{CardActions, EYEBROW_TOP, Lead};
use rune::{Cx, El, Tx, col, el, row, text};

use crate::actions;
use crate::state::LIBRARY_TABS;

pub fn provider_origin(name: Option<String>) -> QueueOrigin {
    QueueOrigin { kind: OriginKind::Provider, id: None, name }
}

pub fn songs_of(entries: &[CatalogEntry]) -> Vec<Arc<TrackRef>> {
    actions::songs_of(entries)
}

fn card_parts(entry: &CatalogEntry) -> (String, String, String, Option<cadence_protocol::ArtworkRef>) {
    match entry {
        CatalogEntry::Album { album } => {
            (format!("album:{}", album.id), album.title.clone(), album.subtitle.clone().unwrap_or_default(), album.artwork.clone())
        }
        CatalogEntry::Playlist { playlist } => (
            format!("playlist:{}", playlist.id),
            playlist.title.clone(),
            playlist.subtitle.clone().unwrap_or_default(),
            playlist.artwork.clone(),
        ),
        CatalogEntry::Artist { artist } => {
            (format!("artist:{}", artist.id), artist.name.clone(), artist.genre.clone().unwrap_or_default(), artist.artwork.clone())
        }
        CatalogEntry::Station { station } => {
            (format!("station:{}", station.id), station.name.clone(), station.subtitle.clone().unwrap_or_default(), station.artwork.clone())
        }
        CatalogEntry::Song { .. } => unreachable!("song entries are not shelf cards"),
    }
}

pub(crate) fn open_catalog_entry(ui: &mut Ui, tx: &mut Tx, entry: CatalogEntry) {
    match entry {
        CatalogEntry::Album { album } => ui.navigate(Location::Detail(album), tx),
        CatalogEntry::Playlist { playlist } => ui.navigate(Location::Detail(playlist), tx),
        CatalogEntry::Artist { artist } => ui.navigate(Location::Artist(artist), tx),
        CatalogEntry::Station { station } => ui.play_tracks(&[Arc::new(station.to_track())], 0, Some(provider_origin(None))),
        CatalogEntry::Song { .. } => {}
    }
}

/// A card on the shelf or grid called `place`. One page can have the same record on two of them.
/// People are round, records are square.
pub fn card_for_entry(ui: &Ui, entry: &CatalogEntry, place: &str, side: f32, remember: bool) -> El {
    let (key, title, subtitle, artwork) = card_parts(entry);
    let label = match entry {
        CatalogEntry::Station { .. } => format!("Listen to {title}"),
        _ => format!("Open {title}"),
    };
    let entry = entry.clone();
    let hover = entry.clone();
    let on = from_entry(ui, &entry) && ui.player.shows_pause();
    let flight = format!("{place}/{key}");
    let source = flight.clone();
    let open = move |ui: &mut Ui, tx: &mut Tx| {
        ui.feature_mut::<crate::Catalog>().sleeve = Some(source.clone());
        if remember {
            actions::remember_recent(ui, &entry);
        }
        open_catalog_entry(ui, tx, entry.clone());
    };
    let actions = CardActions::open(label, open).credit(cadence_widgets::credits::Credit::entry(&hover)).flight(flight);
    let actions = if matches!(hover, CatalogEntry::Album { .. }) { actions.album(on) } else { actions };
    let card = match hover {
        CatalogEntry::Artist { .. } => {
            cadence_widgets::round_card(ui, side, key, artwork.as_ref(), title, (!subtitle.is_empty()).then_some(subtitle), actions)
        }
        _ => cadence_widgets::square_card(ui, side, key, artwork.as_ref(), title, subtitle, actions),
    };
    match hover {
        CatalogEntry::Album { album } => card.on_hover(move |ui: &mut Ui| cadence_ui::CatalogCache::hover_container(ui, &album)),
        CatalogEntry::Playlist { playlist } => card.on_hover(move |ui: &mut Ui| cadence_ui::CatalogCache::hover_container(ui, &playlist)),
        CatalogEntry::Artist { artist } => card.on_hover(move |ui: &mut Ui| cadence_ui::CatalogCache::hover_artist(ui, &artist)),
        _ => card,
    }
}

/// What is on, or paused, was started from this album or playlist.
fn from_entry(ui: &Ui, entry: &CatalogEntry) -> bool {
    match entry {
        CatalogEntry::Album { album } => ui.playing_from(OriginKind::Album, &album.id),
        CatalogEntry::Playlist { playlist } => ui.playing_from(OriginKind::Playlist, &playlist.id),
        _ => false,
    }
}

/// The service's first recommendation, large. `None` for an artist or a song, which have no sleeve.
fn lead_for_entry(ui: &Ui, entry: &CatalogEntry, place: &str, size: [f32; 2]) -> Option<El> {
    let kind = match entry {
        CatalogEntry::Album { .. } => "Album",
        CatalogEntry::Playlist { .. } => "Playlist",
        CatalogEntry::Station { .. } => "Station",
        _ => return None,
    };
    let (key, title, subtitle, artwork) = card_parts(entry);
    let flight = format!("{place}/{key}");
    let playing = from_entry(ui, entry) && ui.player.shows_pause();
    let (source, opened, played) = (flight.clone(), entry.clone(), entry.clone());
    let actions = CardActions::open(format!("Open {title}"), move |ui, tx| {
        ui.feature_mut::<crate::Catalog>().sleeve = Some(source.clone());
        open_catalog_entry(ui, tx, opened.clone());
    })
    .play(move |ui, tx| {
        if from_entry(ui, &played) {
            ui.toggle_play(tx, true);
        } else {
            match &played {
                CatalogEntry::Album { album: container } | CatalogEntry::Playlist { playlist: container } => {
                    actions::play_container_entry(ui, container.clone())
                }
                other => open_catalog_entry(ui, tx, other.clone()),
            }
        }
    })
    .credit(cadence_widgets::credits::Credit::entry(entry))
    .flight(flight);
    Some(cadence_widgets::lead_card(
        ui,
        Lead { key: &key, artwork: artwork.as_ref(), kind, title: &title, subtitle: &subtitle, size, playing, person: false, actions },
    ))
}

pub fn menu_items_for_track(ui: &Ui, track: &Arc<TrackRef>) -> Vec<cadence_widgets::MenuItem> {
    let mut items = Vec::new();
    if let actions::LibraryTarget::Addable { route, collection, id } = actions::target_for_track(track) {
        let key = actions::library_target_key(route, collection, &id);
        let signed_in = ui.player.route_state(route) == Some(RouteState::Ready);
        let saved = ui.feature::<crate::Catalog>().saved_session.contains(&key);
        if signed_in && !saved {
            items.push(cadence_widgets::MenuItem::new(service(track.route.provider()).save_song).on_select(move |ui: &mut Ui, _| {
                actions::add_to_library(ui, actions::LibraryTarget::Addable { route, collection, id: id.clone() });
            }));
        }
    }
    if let Some(song_id) = actions::catalog_song_id(track) {
        let route = track.route;
        let album_id = song_id.clone();
        let artist_id = song_id;
        items.push(cadence_widgets::MenuItem::new("Go to Album").on_select(move |ui: &mut Ui, tx: &mut Tx| {
            actions::open_song_link(ui, tx, route, album_id.clone(), false);
        }));
        items.push(cadence_widgets::MenuItem::new("Go to Artist").on_select(move |ui: &mut Ui, tx: &mut Tx| {
            actions::open_song_link(ui, tx, route, artist_id.clone(), true);
        }));
    }
    items
}

#[allow(clippy::too_many_arguments)]
pub fn track_row(
    ui: &Ui,
    cx: &Cx<Ui>,
    tracks: Rc<Vec<Arc<TrackRef>>>,
    index: usize,
    track: &Arc<TrackRef>,
    origin_name: Option<String>,
    variant: cadence_widgets::TrackRowVariant,
    album_artist: Option<String>,
    remember: bool,
) -> El {
    let current = ui.player.track().is_some_and(|current| current.id == track.id);
    let playing = current && ui.player.snapshot.status == PlaybackStatus::Playing;
    let favorite = ui.collection.is_favorite(&track.id);
    let remember_track = track.clone();
    let mut row = cadence_widgets::TrackRow::new(track.clone(), index)
        .variant(variant)
        .current(current, playing)
        .favorite(favorite)
        .narrow(narrow_tracks(ui, cx))
        .menu_items(menu_items_for_track(ui, track))
        .on_play(move |ui: &mut Ui, _tx: &mut Tx| {
            if remember {
                actions::remember_recent(ui, &CatalogEntry::Song { track: remember_track.clone() });
            }
            ui.play_tracks(&tracks, index, Some(provider_origin(origin_name.clone())));
        });
    if let Some(artist) = album_artist {
        row = row.album_artist(artist);
    }
    // Generated stress fixtures can repeat one track inside a section; the wrapper makes each
    // row a different sibling even when the shared row control keys itself by track id.
    el().key(format!("catalog-track-row-{index}")).w_full().child(row.build(ui))
}

/// Songs as rows. Playing one queues the rest of the list, under its title.
fn song_list(ui: &Ui, cx: &Cx<Ui>, key: &str, title: &str, songs: Vec<Arc<TrackRef>>, remember: bool) -> El {
    let variant = cadence_widgets::TrackRowVariant::list(ui, cx);
    let tracks = Rc::new(songs);
    if tracks.len() > 50 {
        let narrow_row = narrow_tracks(ui, cx);
        let title_owned = title.to_owned();
        let tracks_for_keys = tracks.clone();
        let tracks_for_rows = tracks.clone();
        col().key(format!("{key}-songs")).w_full().growth(rune::GrowthSpec::default()).virtual_rows(
            tracks.len(),
            60.0,
            move |_: &Ui, index| {
                let id = tracks_for_keys.get(index).map_or("missing", |t| t.id.as_str());
                std::borrow::Cow::Owned(format!("catalog-track-row-{index}-{id}"))
            },
            move |ui: &Ui, index| {
                let Some(track) = tracks_for_rows.get(index).cloned() else { return el().key("missing") };
                let current = ui.player.track().is_some_and(|current| current.id == track.id);
                let playing = current && ui.player.snapshot.status == PlaybackStatus::Playing;
                let favorite = ui.collection.is_favorite(&track.id);
                let remember_track = track.clone();
                let all_tracks = tracks_for_rows.clone();
                let origin_name = Some(title_owned.clone());
                let row = cadence_widgets::TrackRow::new(track.clone(), index)
                    .variant(variant)
                    .current(current, playing)
                    .favorite(favorite)
                    .narrow(narrow_row)
                    .menu_items(menu_items_for_track(ui, &track))
                    .on_play(move |ui: &mut Ui, _tx: &mut Tx| {
                        if remember {
                            actions::remember_recent(ui, &CatalogEntry::Song { track: remember_track.clone() });
                        }
                        ui.play_tracks(&all_tracks, index, Some(provider_origin(origin_name.clone())));
                    });
                el().key(format!("catalog-track-row-{index}")).w_full().mb(2.0).child(row.build(ui))
            },
        )
    } else {
        let mut list = col().key(format!("{key}-songs")).w_full().gap(2.0);
        for (index, track) in tracks.iter().enumerate() {
            let row = track_row(ui, cx, tracks.clone(), index, track, Some(title.to_owned()), variant, None, remember);
            list = list.child(row);
        }
        list
    }
}

/// Albums, playlists or artists in as many columns as fit, for lists too long for a shelf.
fn card_grid(ui: &Ui, cx: &Cx<Ui>, entries: &Rc<Vec<CatalogEntry>>) -> El {
    let width = ui.stage_w(cx.window_size().0) - 2.0 * stage_pad(ui, cx);
    let (columns, side) = cadence_widgets::cards::grid(ui, width);
    let cards = entries.clone();
    col()
        .key("catalog-library-grid")
        .w(width)
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            entries.len().div_ceil(columns),
            side + look(ui).words + look(ui).rows,
            |_: &Ui, line| std::borrow::Cow::Owned(format!("cards-{line}")),
            move |ui: &Ui, line| {
                let from = line * columns;
                let row_cards = cards.get(from..cards.len().min(from + columns)).unwrap_or_default();
                row()
                    .key(format!("cards-{line}"))
                    .gap(look(ui).gap)
                    .pb(look(ui).rows)
                    .children(row_cards.iter().map(|entry| card_for_entry(ui, entry, "grid", side, false)))
            },
        )
        .virtual_rows_version(format!("{columns}|{width:.0}|{}", ui.prefs.card_style.slug()))
}

/// How much a library page holds, once all of it is here.
fn library_count(lib: &crate::state::ProviderLibrary, tab: LibraryTab) -> Option<El> {
    let count = lib.entries.len();
    if count == 0 || lib.next_offset.is_some() || lib.loading.is_some() {
        return None;
    }
    let (one, many) = match tab {
        LibraryTab::Songs => ("song", "songs"),
        LibraryTab::Albums => ("album", "albums"),
        LibraryTab::Artists => ("artist", "artists"),
        LibraryTab::Playlists => ("playlist", "playlists"),
    };
    let words = format!("{count} {}", if count == 1 { one } else { many });
    Some(text(words).key("count").font(font::tabular(font::small(400.0))).color(tokens().t3).single_line())
}

/// How tall the large first song is at least, and how far the others are from it.
const LEAD_H: f32 = 239.0;
const PICKS_GAP: f32 = 24.0;

/// One catalog section: a track list for its songs, a card shelf for the rest. With `lead`, the
/// first card is large.
#[allow(clippy::too_many_arguments)]
pub fn section_view(
    ui: &Ui,
    cx: &mut Cx<Ui>,
    key: &str,
    title: &str,
    subtitle: Option<&str>,
    entries: &[CatalogEntry],
    remember: bool,
    lead: bool,
) -> El {
    let songs = songs_of(entries);
    let mut cards = entries.iter().filter(|entry| !matches!(entry, CatalogEntry::Song { .. })).collect::<Vec<_>>();
    let mut out = col().key(format!("catalog-section-{key}")).w_full();
    if !songs.is_empty() {
        let list = song_list(ui, cx, key, title, songs, remember);
        out = out.child(
            col()
                .key(format!("{key}-song-shelf"))
                .w_full()
                .mb(26.0)
                .child(row().key("head").w_full().h(34.0).center_y().mb(12.0).child(shelf_title(title, subtitle)))
                .child(list),
        );
    }
    if !cards.is_empty() {
        let width = ui.stage_w(cx.window_size().0) - 2.0 * stage_pad(ui, cx);
        let size = lead_size(ui, width, cards.len().saturating_sub(1));
        let first = cards.first().filter(|_| lead).and_then(|entry| lead_for_entry(ui, entry, key, size));
        let taken = if first.is_some() {
            cards.remove(0);
            size[0] + look(ui).gap
        } else {
            0.0
        };
        // Beside the large card the others keep the size it was measured by.
        let side = if taken > 0.0 { usual(ui, width) } else { fit_side(ui, width, cards.len(), f32::MAX) };
        let children = cards.iter().map(|entry| card_for_entry(ui, entry, key, side, remember)).collect::<Vec<_>>();
        let mut shelf = cadence_widgets::Shelf::new(format!("{key}-cards"), title.to_owned()).children(children);
        if let Some(first) = first {
            shelf = shelf.first(first);
        }
        if let Some(subtitle) = subtitle {
            shelf = shelf.subtitle(subtitle.to_owned());
        }
        out = out.child(shelf.build(ui));
    }
    out
}

pub fn shelf_title(title: &str, subtitle: Option<&str>) -> El {
    let mut line = row()
        .key("shelf-title")
        .items_baseline()
        .gap(10.0)
        .child(text(title.to_owned()).font(font::title_3(700.0)).color(tokens().t1).single_line());
    if let Some(subtitle) = subtitle {
        line = line.child(text(subtitle.to_owned()).font(font::small(400.0)).color(tokens().t4).shrink().truncate());
    }
    line
}

/// `first` is how wide the large card is on the page that has one.
fn skeleton_shelf(ui: &Ui, key: &str, width: f32, first: bool) -> El {
    let (look, side) = (look(ui), usual(ui, width));
    let mut rail = row().gap(look.gap);
    if first {
        let [w, h] = lead_size(ui, width, 3);
        rail = rail.child(cadence_widgets::skeleton(format!("{key}-lead"), w, h, look.corner));
    }
    for index in 0..6 {
        rail = rail.child(cadence_widgets::skeleton(format!("{key}-card-{index}"), side, side, look.corner));
    }
    col()
        .key(key)
        .mb(look.shelf + look.words)
        .child(cadence_widgets::skeleton(format!("{key}-title"), 180.0, 18.0, 5.0).mb(14.0))
        .child(rail)
}

fn skeleton_rows(key: &str) -> El {
    let mut rows = col().key(key).gap(6.0);
    for index in 0..8 {
        rows = rows.child(cadence_widgets::skeleton(format!("{key}-row-{index}"), 720.0, 42.0, 10.0).w_full());
    }
    rows
}

pub fn catalog_skeleton(ui: &Ui, cx: &Cx<Ui>, label: &str, rows: bool, first: bool) -> El {
    let width = ui.stage_w(cx.window_size().0) - 2.0 * stage_pad(ui, cx);
    let content = if rows {
        skeleton_rows("catalog-skeleton-rows")
    } else {
        col().child(skeleton_shelf(ui, "catalog-skeleton-a", width, first)).child(skeleton_shelf(ui, "catalog-skeleton-b", width, false))
    };
    content.role("status").label(label.to_owned())
}

pub fn sign_in_button(ui: &Ui, route: RouteId, primary: bool) -> El {
    let waiting = ui.player.capabilities_of(route).is_some_and(|capabilities| capabilities.signing_in);
    cadence_widgets::button(
        if primary { cadence_widgets::ButtonKind::Primary(ui.paper()) } else { cadence_widgets::ButtonKind::Secondary },
        format!("sign-in-{}", route.as_str()),
        // A second press brings the window forward again.
        if waiting { "Waiting for sign-in…" } else { "Sign in" },
        false,
        move |ui: &mut Ui, _| ui.sign_in(route),
    )
}

pub(crate) fn authish(error: &str) -> bool {
    let lower = error.to_lowercase();
    lower.contains("sign in") || lower.contains("signin") || lower.contains("authoriz") || lower.contains("unauth")
}

/// What went wrong, in the service's own words, and another go at it.
pub(crate) fn failed(key: &str, title: String, error: &str) -> El {
    let retry =
        cadence_widgets::button(cadence_widgets::ButtonKind::Secondary, format!("{key}-retry"), "Try again", false, |ui: &mut Ui, _| {
            crate::load::retry_page(ui);
        });
    cadence_widgets::empty_state(key, cadence_widgets::Icon::Note, title, error.to_owned()).child(retry.mt(14.0)).role("alert")
}

/// The end of a list whose next songs are on their way, or did not come.
pub(crate) fn list_end(ui: &Ui, key: &str, error: Option<&str>, more: Option<El>) -> El {
    let line = row().key(key.to_owned()).w_full().center().center_y().gap(12.0).py(20.0).min_h(72.0);
    let words = |line: &str| text(line.to_owned()).font(font::small(450.0)).color(tokens().t3).wrap().shrink();
    match (error, more) {
        (Some(error), _) => line.role("alert").child(words(error)).child(cadence_widgets::button(
            cadence_widgets::ButtonKind::Secondary,
            format!("{key}-retry"),
            "Try again",
            false,
            |ui: &mut Ui, _| crate::load::retry_page(ui),
        )),
        (None, Some(more)) => line.child(more),
        (None, None) => line.role("status").child(crate::search_view::wait_ring(ui)).child(words("Loading more")),
    }
}

pub fn empty_with_sign_in(ui: &Ui, route: RouteId, title: String, body: String) -> El {
    cadence_widgets::service_state("catalog-auth-empty", service(route.provider()), title, body)
        .child(sign_in_button(ui, route, true).mt(14.0))
}

/// The service's first song, large, with the rest of its list to follow.
fn lead_for_song(ui: &Ui, key: &str, title: &str, songs: &Rc<Vec<Arc<TrackRef>>>, size: [f32; 2]) -> El {
    let track = &songs[0];
    let current = ui.player.track().is_some_and(|current| current.id == track.id);
    let (all, origin, song) = (songs.clone(), provider_origin(Some(title.to_owned())), track.clone());
    let actions = CardActions::open(format!("Open the album of {}", track.title), move |ui, tx| {
        if let Some(id) = actions::catalog_song_id(&song) {
            actions::open_song_link(ui, tx, song.route, id, false);
        }
    })
    .play(move |ui, tx| {
        if current {
            ui.toggle_play(tx, true);
        } else {
            ui.play_tracks(&all, 0, Some(origin.clone()));
        }
    })
    .credit(Some(cadence_widgets::credits::Credit::Song(track.clone())));
    let (playing, by) = (current && ui.player.shows_pause(), track.artist_line());
    let key = format!("{key}-first");
    cadence_widgets::lead_card(
        ui,
        Lead {
            key: &key,
            artwork: track.artwork.as_ref(),
            kind: "Song",
            title: &track.title,
            subtitle: &by,
            size,
            playing,
            person: false,
            actions,
        },
    )
}

/// Songs side by side, filling one column after the other, the way YouTube Music lays out its
/// picks. With `lead`, the first one is large and the others follow beside it.
fn song_columns(ui: &Ui, cx: &Cx<Ui>, key: &str, title: &str, subtitle: Option<&str>, songs: Vec<Arc<TrackRef>>, lead: bool) -> El {
    const BETWEEN: f32 = 18.0;
    const ROW_H: f32 = 54.0;
    let width = ui.stage_w(cx.window_size().0) - 2.0 * stage_pad(ui, cx);
    let tracks = Rc::new(songs);
    let lead = (lead && width >= 700.0 && tracks.len() >= 4).then(|| (width * 0.42).min(560.0));
    let (width, before) = lead.map_or((width, 0), |taken| (width - taken - PICKS_GAP, 1));
    let columns = (((width + BETWEEN) / (260.0 + BETWEEN)) as usize).clamp(1, 3);
    let each = (width - BETWEEN * (columns - 1) as f32) / columns as f32;
    let lines = (tracks.len() - before).div_ceil(columns).max(1);
    let mut grid = row().key(format!("{key}-songs")).items_start().gap(BETWEEN);
    for (column, songs) in tracks[before..].chunks(lines).enumerate() {
        let mut list = col().key(format!("column-{column}")).w(each).gap(2.0);
        for (line, track) in songs.iter().enumerate() {
            let index = before + column * lines + line;
            let current = ui.player.track().is_some_and(|current| current.id == track.id);
            let (all, origin) = (tracks.clone(), provider_origin(Some(title.to_owned())));
            let row = cadence_widgets::TrackRow::new(track.clone(), index)
                .cover_plays()
                .height(ROW_H)
                .current(current, current && ui.player.snapshot.status == PlaybackStatus::Playing)
                .favorite(ui.collection.is_favorite(&track.id))
                .narrow(true)
                .menu_items(menu_items_for_track(ui, track))
                .on_play(move |ui: &mut Ui, _: &mut Tx| ui.play_tracks(&all, index, Some(origin.clone())));
            list = list.child(el().key(format!("catalog-track-row-{index}")).w_full().child(row.build(ui)));
        }
        grid = grid.child(list);
    }
    let head = row().key("head").w_full().h(34.0).center_y().mb(12.0).child(shelf_title(title, subtitle));
    let first = lead.map(|taken| {
        let tall = (lines as f32 * (ROW_H + 2.0) - 2.0).clamp(LEAD_H, 318.0);
        lead_for_song(ui, key, title, &tracks, [taken, tall])
    });
    let picks = row().key("picks").w_full().gap(PICKS_GAP).children(first).child(grid.grow(1.0).shrink().min_w(0.0));
    col().key(format!("catalog-section-{key}")).w_full().mb(26.0).child(head).child(picks)
}

/// Every section of a catalog page, or a message when it came back empty.
pub fn catalog_page_view(ui: &Ui, cx: &mut Cx<Ui>, page: &CatalogPage, home: bool) -> El {
    if page.sections.is_empty() {
        return cadence_widgets::empty_state(
            "catalog-page-empty",
            cadence_widgets::Icon::Note,
            "Nothing here yet",
            "This page came back empty.",
        );
    }
    let mut out = col().key("catalog-page-sections").w_full();
    let side_by_side = ui.player.platform == ProviderId::Youtube;
    for (index, section) in page.sections.iter().enumerate() {
        let songs = songs_of(&section.entries);
        if side_by_side && !songs.is_empty() && songs.len() == section.entries.len() {
            out = out.child(song_columns(
                ui,
                cx,
                &format!("{}-{index}", section.id),
                &section.title,
                section.subtitle.as_deref(),
                songs,
                home && index == 0,
            ));
            continue;
        }
        out = out.child(section_view(
            ui,
            cx,
            &format!("{}-{index}", section.id),
            &section.title,
            section.subtitle.as_deref(),
            &section.entries,
            false,
            home && index == 0,
        ));
    }
    out
}

/// The frame every provider page shares: a title, then loading, failure or children.
#[allow(clippy::too_many_arguments)]
pub fn provider_frame(
    ui: &Ui,
    cx: &mut Cx<Ui>,
    key: &str,
    title: &str,
    loading: bool,
    error: Option<&str>,
    route: Option<RouteId>,
    children: El,
) -> El {
    let pad = stage_pad(ui, cx);
    let mut content = col().key(format!("{key}-content")).w_full().px(pad).pt(EYEBROW_TOP).pb(cadence_ui::metrics::PLAYER_CLEAR + 16.0);
    let window_w = cx.window_size().0;
    content = if *ui.nav.location() == Location::Home {
        content.child(cadence_widgets::home_title_row(ui, window_w, title.to_owned(), None))
    } else {
        let head = cadence_widgets::page_title_row(window_w, title.to_owned(), None);
        content.child(cadence_widgets::service_eyebrow(ui.service())).child(head)
    };
    if loading {
        let first = *ui.nav.location() == Location::Home;
        content = content.child(catalog_skeleton(ui, cx, &format!("Loading {title}"), false, first));
    } else if let Some(error) = error {
        if route.is_some_and(|_| authish(error)) {
            let route = route.expect("checked above");
            content = content.child(empty_with_sign_in(
                ui,
                route,
                format!("Sign in to {}", cadence_ui::routes::route_label(route)),
                format!("{title} and your library appear here once you're signed in."),
            ));
        } else {
            content = content.child(failed("catalog-error", format!("Could not load {title}"), error));
        }
    } else {
        content = content.child(children);
    }
    page_scroll(ui, key, &ui.feature::<crate::Catalog>().scroll, content)
}

/// Home, Browse and Radio of the active streaming platform.
pub fn shelves(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let Some(route) = actions::search_route(ui) else { return el() };
    let location = ui.nav.location();
    let service = ui.service();
    let (read, key, title) = match location {
        Location::Home => (&ui.feature::<crate::Catalog>().home, "catalog-home-scroll", service.home),
        Location::Browse => (&ui.feature::<crate::Catalog>().browse, "catalog-browse-scroll", service.browse.unwrap_or("Browse")),
        Location::Radio => (&ui.feature::<crate::Catalog>().radio, "catalog-radio-scroll", service.radio.unwrap_or("Radio")),
        _ => return el(),
    };
    // A replacement page is loading behind the last one; a first load is the skeleton.
    let first_loading = read.loading.is_some() && read.value.is_none();
    let error = if read.value.is_none() { read.error.as_deref() } else { None };
    let body = read.value.as_ref().map(|page| catalog_page_view(ui, cx, page, *location == Location::Home)).unwrap_or_else(el);
    provider_frame(ui, cx, key, title, first_loading, error, Some(route), body)
}

fn tab_button(ui: &Ui, tab: LibraryTab, label: &'static str, selected: bool) -> El {
    cadence_widgets::toggle_chip(ui, format!("catalog-library-tab-{label}"), label, selected, move |ui: &mut Ui, tx: &mut Tx| {
        ui.navigate(Location::library(tab), tx);
    })
}

/// `Location::Library` with a streaming platform active.
pub fn library(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let Some(route) = actions::search_route(ui) else { return el() };
    let Location::Library { tab, .. } = *ui.nav.location() else { return el() };
    let label = LIBRARY_TABS.iter().find(|(each, _)| *each == tab).map_or("Library", |(_, label)| *label);
    let st = ui.feature::<crate::Catalog>();
    let lib = &st.provider_library;
    let authorized = ui.player.route_state(route) == Some(RouteState::Ready);
    let pad = stage_pad(ui, cx);
    let mut tabs = row().key("catalog-library-tabs").w_full().flex_wrap().gap(6.0).mb(22.0);
    for (each, label) in LIBRARY_TABS {
        tabs = tabs.child(tab_button(ui, each, label, each == tab));
    }
    let mut content = col()
        .key("catalog-library-content")
        .w_full()
        .px(pad)
        .pt(EYEBROW_TOP)
        .pb(cadence_ui::metrics::PLAYER_CLEAR + 16.0)
        .child(cadence_widgets::service_eyebrow(ui.service()))
        .child(
            cadence_widgets::page_title_row(cx.window_size().0, label, None)
                .justify_start()
                .items_baseline()
                .gap(12.0)
                .children(library_count(lib, tab)),
        )
        .child(tabs);
    if !authorized {
        content = content.child(
            cadence_widgets::service_state(
                "catalog-library-auth",
                ui.service(),
                "Sign in to see your library",
                format!("Your {} songs, albums, artists and playlists appear here.", ui.service().name),
            )
            .child(sign_in_button(ui, route, true).mt(14.0)),
        );
    } else if lib.loading.is_some() && lib.entries.is_empty() {
        content = content.child(catalog_skeleton(ui, cx, "Loading your library", tab == LibraryTab::Songs, false));
    } else if let Some(error) = lib.error.as_ref().filter(|_| lib.entries.is_empty()) {
        content = content.child(failed("catalog-library-error", "Could not load your library".into(), error));
    } else if !lib.entries.is_empty() {
        let songs = songs_of(&lib.entries);
        content = content.child(if songs.is_empty() {
            card_grid(ui, cx, &lib.entries)
        } else {
            song_list(ui, cx, "provider-library", label, songs, false)
        });
    } else if lib.loading.is_none() {
        content = content.child(cadence_widgets::empty_state(
            "catalog-library-empty",
            cadence_widgets::Icon::Note,
            "Nothing saved yet",
            "Music you add to your library will show up here.",
        ));
    }
    if !lib.entries.is_empty() && (lib.next_offset.is_some() || lib.error.is_some()) {
        content = content.child(list_end(ui, "catalog-library-more", lib.error.as_deref(), None));
    }
    page_scroll(ui, crate::load::LIBRARY_SCROLL, &st.scroll, content)
}
