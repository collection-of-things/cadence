//! Catalog album and playlist pages, on the same sleeve as the local album page.

use std::sync::Arc;

use cadence_protocol::{CatalogContainer, ContainerKind, PlaybackStatus};
use cadence_ui::{Ui, format, tokens, tokens::font};
use cadence_widgets::stage::narrow_tracks;
use cadence_widgets::{Behind, Icon, Sleeve, add_glyph, icon, play_pill, round_action, sleeve_page};
use rune::{Anim, Color, Cursor, Cx, El, Shadow, Spring, Tx, col, el, row, text, text_input};

use crate::actions;
use crate::pages::catalog_skeleton;
use crate::state::TrackSort;

fn ghost(key: &str, which: Icon, label: String, text_label: Option<&'static str>, action: impl Fn(&mut Ui, &mut Tx) + 'static) -> El {
    let t = tokens();
    let mut content = row().center_y().gap(8.0).child(icon(which, 17.0, t.t3).group_color(t.t1));
    if let Some(text_label) = text_label {
        content = content.child(text(text_label).font(font::small(650.0)).color(t.t3).group_color(t.t1).single_line());
    }
    el().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .h(32.0)
        .min_w(32.0)
        .px(if text_label.is_some() { 10.0 } else { 0.0 })
        .radius(9.0)
        .center()
        .hover_group()
        .hover_fill(t.well)
        .hover_motion(Anim::INSTANT, Anim::INSTANT)
        .focus_ring(2.0, 2.0, t.focus_ring)
        .child(content)
        .on_press(action)
}

fn toolbar(ui: &Ui) -> El {
    let st = ui.feature::<crate::Catalog>();
    let leading = if st.detail_filter_open {
        let focused = st.detail_filter.focused;
        row()
            .key("catalog-detail-filter")
            .h(32.0)
            .px(12.0)
            .radius(16.0)
            .center_y()
            .gap(8.0)
            .fill(if focused { tokens().capsule_hi } else { tokens().capsule })
            .border(1.0, Color::WHITE.alpha(if focused { 0.16 } else { 0.07 }))
            .box_shadow(if focused {
                Shadow { spread: 3.0, color: ui.accent().alpha(0.22), ..Shadow::default() }
            } else {
                Shadow { y: 1.0, color: Color::WHITE.alpha(0.06), inset: true, ..Shadow::default() }
            })
            .motion(Spring::new(0.32, 0.0))
            .child(icon(Icon::Search, 16.0, Color::WHITE.alpha(0.55)))
            .child(
                text_input(&st.detail_filter, font::small(400.0))
                    .key("catalog-detail-filter-input")
                    .label("Filter songs")
                    .placeholder("Filter songs", tokens().t3)
                    .color(tokens().t1)
                    .caret_color(tokens().t1)
                    .w(220.0)
                    .single_line()
                    .on_edit(|ui: &mut Ui| &mut ui.feature_mut::<crate::Catalog>().detail_filter)
                    .on_input_key(|ui: &mut Ui, event, _tx| {
                        if event.key == rune::Key::Escape {
                            let st = ui.feature_mut::<crate::Catalog>();
                            st.detail_filter.replace_text("");
                            st.detail_filter_open = false;
                            crate::load::rebuild_detail_shown(ui);
                            true
                        } else {
                            false
                        }
                    })
                    .on_focus_change(|ui: &mut Ui, focused, _tx| {
                        // React closes the empty filter when it loses focus.
                        if !focused {
                            let st = ui.feature_mut::<crate::Catalog>();
                            if st.detail_filter.text.is_empty() {
                                st.detail_filter_open = false;
                            }
                        }
                    }),
            )
    } else {
        ghost("catalog-detail-filter-open", Icon::Search, "Filter songs".into(), None, |ui: &mut Ui, tx: &mut Tx| {
            ui.feature_mut::<crate::Catalog>().detail_filter_open = true;
            tx.focus_when_shown("catalog-detail-filter-input", false);
        })
    };
    let sort = st.detail_sort;
    let trailing = ghost(
        "catalog-detail-sort",
        Icon::Sort,
        format!("Sort: {}", sort.label()),
        if sort == TrackSort::Track { None } else { Some(sort.label()) },
        |ui: &mut Ui, _| {
            let st = ui.feature_mut::<crate::Catalog>();
            st.detail_sort = st.detail_sort.next();
            crate::load::rebuild_detail_shown(ui);
        },
    );
    row().key("catalog-detail-toolbar").w_full().center_y().justify_between().gap(12.0).px(4.0).mb(10.0).child(leading).child(trailing)
}

fn library_round(ui: &Ui, container: &Arc<CatalogContainer>) -> Option<El> {
    let target = actions::target_for_container(container);
    let actions::LibraryTarget::Addable { route, collection, id } = target else {
        let saved = matches!(target, actions::LibraryTarget::Saved);
        return Some(round_action(
            "catalog-detail-library",
            icon(if saved { Icon::LibrarySaved } else { Icon::LibraryAdd }, 18.0, if saved { ui.page_light()[1] } else { tokens().t1 }),
            if saved { "In your library" } else { "Add to Library" },
            true,
            |_, _| {},
        ));
    };
    let key = actions::library_target_key(route, collection, &id);
    let signed_in = ui.player.route_state(route) == Some(cadence_protocol::RouteState::Ready);
    if !signed_in {
        return None;
    }
    let saved = ui.feature::<crate::Catalog>().saved_session.contains(&key);
    let busy = ui.feature::<crate::Catalog>().saving_session.contains(&key);
    Some(round_action(
        "catalog-detail-library",
        icon(if saved { Icon::LibrarySaved } else { Icon::LibraryAdd }, 18.0, if saved { ui.page_light()[1] } else { tokens().t1 }),
        if saved { "In your library" } else { "Add to Library" },
        !busy,
        move |ui: &mut Ui, _| {
            if !saved {
                actions::add_to_library(ui, actions::LibraryTarget::Addable { route, collection, id: id.clone() });
            }
        },
    ))
}

/// `Location::Detail`: an album or playlist.
pub fn detail(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let cadence_ui::Location::Detail(container) = ui.nav.location() else { return el() };
    let container = container.clone();
    let st = ui.feature::<crate::Catalog>();
    let page = st.detail.value.clone();
    let detail_matches = {
        let wanted = crate::load::detail_key(ui, &container);
        st.detail.key.as_deref() == Some(wanted.as_str()) || st.detail.loading.as_deref() == Some(wanted.as_str())
    };
    let page = if detail_matches { page } else { None };
    let loading = !detail_matches || st.detail.loading.is_some();
    let detail_error = if detail_matches { st.detail.error.as_deref() } else { None };
    let title = page.as_ref().and_then(|page| page.title.clone()).unwrap_or_else(|| container.title.clone());
    let byline = page.as_ref().and_then(|page| page.subtitle.clone()).or_else(|| container.subtitle.clone());
    let artwork = page.as_ref().and_then(|page| page.artwork.clone()).or_else(|| container.artwork.clone());
    let all_tracks = if detail_matches { st.detail_tracks.clone() } else { std::rc::Rc::new(Vec::new()) };
    let total_ms = if detail_matches { st.detail_total_ms } else { 0.0 };
    let next = page.as_ref().and_then(|page| page.next_offset);
    let known =
        page.as_ref().and_then(|p| p.total_count.map(|c| c as usize)).unwrap_or_else(|| container.item_count.unwrap_or(0.0) as usize);
    let count = if all_tracks.is_empty() { known } else { all_tracks.len() };

    let album = container.kind == ContainerKind::Album;
    let side = cadence_widgets::sleeve::side(ui, cx);
    let id = format!("{}:{}", if album { "album" } else { "playlist" }, container.id);
    let cover = cadence_widgets::sleeve::cover(ui, artwork.as_ref(), side);
    let flight = st.sleeve.as_deref().filter(|flight| flight.ends_with(&format!("/{id}")));

    let mut facts = Vec::new();
    if let Some(year) = container.year {
        facts.push(format!("{}", year as u64));
    }
    if !(loading && count == 0) {
        let count_label = if page.as_ref().is_some_and(|page| page.truncated) {
            format!("First {} songs", all_tracks.len())
        } else if next.is_some() && known > all_tracks.len() {
            format!("{} of {} songs", all_tracks.len(), known)
        } else if next.is_some() {
            format!("{}+ songs", all_tracks.len())
        } else {
            format!("{count} {}", if count == 1 { "song" } else { "songs" })
        };
        facts.push(count_label);
    }
    if total_ms > 0.0 && next.is_none() {
        facts.push(format::time(total_ms));
    }

    let needs_sign_in = cadence_ui::routes::needs_sign_in(&ui.player.capabilities, container.route);
    let ready = !all_tracks.is_empty() && !needs_sign_in;
    let origin = actions::container_origin(&container);
    let from_here = ui.playing_from(origin.kind, &container.id);
    let playing = from_here && ui.player.shows_pause();
    let play_tracks = all_tracks.clone();
    let shuffle_tracks = all_tracks.clone();
    let shuffle_origin = origin.clone();
    let (shuffle_list, play_list, append_list) = (container.clone(), container.clone(), container.clone());
    let play_origin = origin.clone();
    let append_tracks = all_tracks.clone();
    let added = st.detail_added;
    let mut actions_row = row().key("catalog-detail-actions").center_y().gap(12.0);
    actions_row = actions_row.child(round_action(
        "catalog-detail-shuffle",
        icon(Icon::Shuffle, 18.0, tokens().t1),
        "Shuffle",
        ready,
        move |ui: &mut Ui, _| {
            let started = ui.queue_started();
            ui.play_shuffled(&shuffle_tracks, Some(shuffle_origin.clone()));
            if ui.queue_started() != started {
                actions::queue_rest(ui, shuffle_list.clone(), next, shuffle_origin.clone(), true);
            }
        },
    ));
    if needs_sign_in {
        let route = container.route;
        actions_row =
            actions_row
                .child(play_pill(ui, "catalog-detail-play", Icon::Play, "Sign in to play", true, move |ui: &mut Ui, _| ui.sign_in(route)));
    } else {
        let (which, label) = if playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
        actions_row = actions_row.child(play_pill(ui, "catalog-detail-play", which, label, ready, move |ui: &mut Ui, tx| {
            if from_here {
                return ui.toggle_play(tx, true);
            }
            let started = ui.queue_started();
            ui.play_tracks(&play_tracks, 0, Some(play_origin.clone()));
            if ui.queue_started() != started {
                actions::queue_rest(ui, play_list.clone(), next, play_origin.clone(), false);
            }
        }));
    }
    actions_row = actions_row.child(round_action(
        "catalog-detail-append",
        add_glyph(ui, added, 18.0, tokens().t1, ui.page_light()[1]),
        if added { "Added to queue" } else { "Add to queue" },
        !all_tracks.is_empty(),
        move |ui: &mut Ui, tx: &mut Tx| {
            ui.append(&append_tracks);
            actions::append_rest(ui, append_list.clone(), next);
            ui.feature_mut::<crate::Catalog>().detail_added = true;
            ui.after(tx, ("catalog-detail-added", 0), 1.2, |ui, _| {
                ui.feature_mut::<crate::Catalog>().detail_added = false;
                true
            });
        },
    ));
    if let Some(library) = library_round(ui, &container) {
        actions_row = actions_row.child(library);
    }

    let show_list = !loading && detail_error.is_none() && !all_tracks.is_empty();
    let mut list = col().key("catalog-detail-tracks").w_full();
    if show_list {
        list = list.child(toolbar(ui));
    }
    if loading && page.is_none() {
        list = list.child(catalog_skeleton(ui, cx, "Loading songs", true, false));
    } else if let Some(error) = detail_error {
        if page.is_none() {
            list = list.child(if crate::pages::authish(error) {
                crate::pages::empty_with_sign_in(
                    ui,
                    container.route,
                    error.to_owned(),
                    format!("{title} opens here once you're signed in."),
                )
            } else {
                crate::pages::failed("catalog-detail-error", format!("Could not load {title}"), error)
            });
        }
    } else if all_tracks.is_empty() {
        list = list.child(
            text(format!("No songs on this {}.", if container.kind == ContainerKind::Album { "album" } else { "playlist" }))
                .font(font::body(400.0))
                .color(tokens().t3)
                .padding(32.0)
                .px(16.0),
        );
    } else if st.detail_shown.is_empty() {
        list = list.child(text("No songs match.").font(font::body(400.0)).color(tokens().t3).padding(32.0).px(16.0));
    } else {
        let shown = st.detail_shown.clone();
        let variant = cadence_widgets::TrackRowVariant::list(ui, cx);
        let narrow_row = narrow_tracks(ui, cx);
        let container_for_rows = container.clone();
        let byline_for_rows = byline.clone();
        let as_listed = st.detail_filter.text.trim().is_empty() && st.detail_sort == TrackSort::Track;
        let rows = col().key("catalog-detail-track-list").w_full().growth(rune::GrowthSpec::default()).virtual_rows(
            shown.len(),
            60.0,
            move |ui: &Ui, row| {
                let id = ui.feature::<crate::Catalog>().detail_shown.get(row).map_or("missing", |t| t.id.as_str());
                // Include row index: playlists legitimately contain the same track more than once.
                std::borrow::Cow::Owned(format!("detail-row-{row}-{id}"))
            },
            move |ui: &Ui, row| {
                let tracks = ui.feature::<crate::Catalog>().detail_shown.clone();
                let Some(track) = tracks.get(row).cloned() else { return el().key("missing") };
                let current = ui.player.track().is_some_and(|current| current.id == track.id);
                let playing = current && ui.player.snapshot.status == PlaybackStatus::Playing;
                let favorite = ui.collection.is_favorite(&track.id);
                let origin = actions::container_origin(&container_for_rows);
                let list = container_for_rows.clone();
                let mut item = cadence_widgets::TrackRow::new(track.clone(), row)
                    .variant(if container_for_rows.kind == ContainerKind::Album {
                        cadence_widgets::TrackRowVariant::Album
                    } else {
                        variant
                    })
                    .light(ui.page_light())
                    .current(current, playing)
                    .favorite(favorite)
                    .row_hover(Color::WHITE.alpha(0.07))
                    .narrow(narrow_row)
                    .menu_items(crate::pages::menu_items_for_track(ui, &track))
                    .on_play(move |ui: &mut Ui, _| {
                        let started = ui.queue_started();
                        ui.play_tracks(&tracks, row, Some(origin.clone()));
                        // A filtered or sorted list plays what it shows.
                        if as_listed && ui.queue_started() != started {
                            actions::queue_rest(ui, list.clone(), next, origin.clone(), false);
                        }
                    });
                if let Some(ref artist) = byline_for_rows {
                    item = item.album_artist(artist.clone());
                }
                item.build(ui).mb(2.0)
            },
        );
        list = list.child(rows);
    }
    if show_list && next.is_some() {
        let rest = &st.detail_rest;
        let waiting = rest.loading.is_none() && rest.error.is_none();
        let more = waiting.then(|| {
            cadence_widgets::button(
                cadence_widgets::ButtonKind::Secondary,
                "catalog-detail-more",
                "Load more songs",
                false,
                |ui: &mut Ui, _| {
                    crate::load::load_more_detail(ui);
                },
            )
        });
        list = list.child(crate::pages::list_end(ui, "catalog-detail-rest", rest.error.as_deref(), more));
    }

    let sleeve = Sleeve {
        prefix: "catalog-detail",
        title: &title,
        by: byline.map(|by| {
            use cadence_widgets::credits::Credit;
            let face = font::title_3(620.0);
            if let Some(track) = all_tracks.iter().take(32).find(|t| t.artist_line() == by) {
                Credit::Song(track.clone()).line(&by, face, tokens().t1)
            } else if album {
                Credit::Artist(container.route, by.clone()).line(&by, face, tokens().t1)
            } else {
                text(by).font(face).color(tokens().t1).truncate()
            }
        }),
        facts,
        cover,
        flight,
        behind: if album { Behind::Record } else { cadence_widgets::sleeve::covers_behind(artwork.as_ref(), &st.detail_tracks) },
        on: playing,
        actions: actions_row,
    };
    sleeve_page(ui, cx, format!("catalog-detail-scroll:{}", container.id), &st.scroll, sleeve, list)
}
