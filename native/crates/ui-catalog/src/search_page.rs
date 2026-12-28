//! The full streaming search results page behind “See all results”.

use std::rc::Rc;
use std::sync::Arc;

use cadence_protocol::{CatalogEntry, CatalogEntryKind as Kind, TrackRef};
use cadence_ui::Ui;
use cadence_widgets::stage::{page_scroll, stage_pad};
use cadence_widgets::{CardActions, Lead};
use rune::{Cx, El, col, row};

use crate::actions;
use crate::pages::{catalog_skeleton, empty_with_sign_in, section_view, shelf_title, songs_of, track_row};
use crate::rank;
use crate::search::{needs_sign_in, results_for};
use crate::search_panel::{art_of, sub_of};

/// The best match, put forward as a service's first recommendation is.
fn top_card(ui: &Ui, hit: &rank::Scored, size: [f32; 2]) -> El {
    let item = &hit.item;
    let (opened, played) = (item.entry.clone(), item.entry.clone());
    let key = format!("search-top-{}", item.key);
    let flight = key.clone();
    let current = matches!(&item.entry, CatalogEntry::Song { track } if ui.player.track().is_some_and(|now| now.id == track.id));
    let actions = CardActions::open(format!("Open {}", item.name), move |ui, tx| {
        ui.feature_mut::<crate::Catalog>().sleeve = Some(flight.clone());
        actions::open_entry(ui, tx, opened.clone(), Vec::new())
    })
    .play(move |ui, tx| {
        if current {
            ui.toggle_play(tx, true);
        } else {
            actions::play_entry(ui, played.clone());
        }
    })
    .credit(cadence_widgets::credits::Credit::entry(&item.entry));
    cadence_widgets::lead_card(
        ui,
        Lead {
            key: &key,
            artwork: art_of(&item.entry),
            kind: rank::kind_label(item.kind),
            title: &item.name,
            subtitle: &sub_of(item),
            size,
            playing: current && ui.player.shows_pause(),
            person: item.kind == Kind::Artist,
            actions,
        },
    )
}

fn head(title: &str) -> El {
    row().key("head").h(34.0).center_y().mb(12.0).child(shelf_title(title, None))
}

fn lead_song_row(ui: &Ui, cx: &mut Cx<Ui>, tracks: Rc<Vec<Arc<TrackRef>>>, index: usize, track: &Arc<TrackRef>) -> El {
    track_row(ui, cx, tracks, index, track, Some("Search".into()), cadence_widgets::TrackRowVariant::Song, None, true)
}

/// `Location::Search` with a streaming platform active.
pub fn search_page(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let route = actions::search_route(ui);
    let st = ui.feature::<crate::Catalog>();
    let text_value = st.search_edit.text.clone();
    let results = results_for(ui, route, &text_value);
    let pad = stage_pad(ui, cx);
    let ww = cx.window_size().0;
    let mut content = col().key("catalog-search-page-content").w_full().px(pad).pt(66.0).pb(cadence_ui::metrics::PLAYER_CLEAR + 16.0);

    if results.query.is_empty() {
        content = content.child(cadence_widgets::page_title_row(ww, "Search", None));
        let recents = st
            .recents
            .iter()
            .filter(|entry| route.is_some_and(|route| crate::state::entry_route(entry) == route))
            .take(8)
            .cloned()
            .collect::<Vec<_>>();
        if recents.is_empty() {
            let title = route
                .map(|route| format!("Search {}", cadence_ui::routes::route_label(route)))
                .unwrap_or_else(|| "Search the catalog".into());
            content = content.child(cadence_widgets::empty_state(
                "catalog-search-blank",
                cadence_widgets::Icon::Search,
                title,
                if ui.service().radio.is_some() {
                    "Songs, artists, albums, playlists and radio."
                } else {
                    "Songs, artists, albums and playlists."
                },
            ));
        } else {
            content = content.child(section_view(ui, cx, "search-recents", "Recent", None, &recents, true, false));
        }
        return page_scroll(ui, "catalog-search-scroll", &st.scroll, content);
    }

    if results.all.is_empty() {
        let auth_error = results.error.as_deref().is_some_and(needs_sign_in);
        if auth_error && let Some(route) = route {
            content = content.child(empty_with_sign_in(
                ui,
                route,
                format!("Sign in to search {}", cadence_ui::routes::route_label(route)),
                "Results appear here once you're signed in.".into(),
            ));
        } else if let Some(error) = &results.error {
            let query = results.query.clone();
            content = content.child(
                cadence_widgets::empty_state(
                    "catalog-search-error",
                    cadence_widgets::Icon::Note,
                    format!("Couldn't search {}", ui.service().name),
                    error.clone(),
                )
                .child(
                    cadence_widgets::button(
                        cadence_widgets::ButtonKind::Secondary,
                        "catalog-search-retry",
                        "Try again",
                        false,
                        move |ui: &mut Ui, _| {
                            if let Some(route) = actions::search_route(ui) {
                                let instant = ui.feature_mut::<crate::Catalog>().instant.entry(route).or_default();
                                instant.errors.remove(&query);
                                instant.inflight.remove(&query);
                                crate::load::fetch_search(ui, route, &query);
                            }
                        },
                    )
                    .mt(14.0),
                )
                .role("alert"),
            );
        } else if results.settled {
            content = content.child(cadence_widgets::empty_state(
                "catalog-search-empty",
                cadence_widgets::Icon::Search,
                format!("No results for “{}”", text_value.trim()),
                "Check the spelling, or try an artist, song or album name.",
            ));
        } else {
            content = content.child(catalog_skeleton(ui, cx, "Searching", false, false));
        }
        return page_scroll(ui, "catalog-search-scroll", &st.scroll, content);
    }

    let song_section = results.sections.iter().find(|section| section.kind == Kind::Song);
    let beside = if let (Some(top), Some(songs)) = (&results.top, song_section) {
        songs.items.iter().filter(|hit| hit.item.key != top.item.key).take(4).cloned().collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let mut shown = beside.iter().map(|hit| hit.item.key.to_string()).collect::<std::collections::HashSet<_>>();
    if let Some(top) = &results.top {
        shown.insert(top.item.key.to_string());
        let tracks = Rc::new(songs_of(&beside.iter().map(|hit| hit.item.entry.clone()).collect::<Vec<_>>()));
        let width = ui.stage_w(ww) - 2.0 * pad;
        let stacked = width < 700.0;
        let mut lead = if stacked { col() } else { row().items_start() }
            .key("catalog-search-lead")
            .w_full()
            .gap(28.0)
            .mb(26.0)
            .child(col().key("search-top").child(head("Top Result")).child(top_card(
                ui,
                top,
                if stacked { [width, 244.0] } else { [(width * 0.42).min(520.0), 254.0] },
            )));
        if !beside.is_empty() {
            let mut songs = col().key("search-lead-songs").shrink().grow(if stacked { 0.0 } else { 1.0 }).min_w(0.0).child(head("Songs"));
            let mut list = col().key("search-lead-list").w_full().gap(2.0);
            for (index, track) in tracks.iter().enumerate() {
                list = list.child(lead_song_row(ui, cx, tracks.clone(), index, track));
            }
            songs = songs.child(list);
            lead = lead.child(songs);
        }
        content = content.child(lead);
    }

    for section in results.sections.iter() {
        let rest =
            section.items.iter().filter(|hit| !shown.contains(hit.item.key.as_ref())).map(|hit| hit.item.entry.clone()).collect::<Vec<_>>();
        if rest.is_empty() {
            continue;
        }
        let title = if section.kind == Kind::Song && !beside.is_empty() { "More Songs" } else { rank::kind_title(section.kind) };
        content = content.child(section_view(ui, cx, &format!("search-{:?}", section.kind), title, None, &rest, true, false));
    }

    page_scroll(ui, "catalog-search-scroll", &st.scroll, content)
}
