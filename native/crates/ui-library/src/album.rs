//! An album: its sleeve and record, its facts and actions, and a track list to filter and sort.

use std::sync::Arc;

use cadence_protocol::{LibraryAlbum, OriginKind, PlaybackStatus, QueueOrigin, TrackRef};
use cadence_ui::{Location, Ui, tokens, tokens::font};
use cadence_widgets::{Behind, Icon, Sleeve, add_glyph, icon, motion, play_pill, round_action, skeleton, sleeve_page};
use rune::{Anim, Color, Cursor, Cx, El, Shadow, Spring, Tx, col, el, row, text, text_input};

use crate::state::{Library, TrackSort};

/// The small transparent icon button of the track toolbar (`ghost-btn`).
fn ghost_button(
    key: impl Into<String>,
    which: Icon,
    label: impl Into<String>,
    text_label: Option<&'static str>,
    action: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let t = tokens();
    let mut content = row().key("content").center_y().gap(8.0).child(icon(which, 17.0, t.t3).group_color(t.t1));
    if let Some(text_label) = text_label {
        content = content.child(text(text_label).font(font::small(650.0)).color(t.t3).group_color(t.t1).single_line());
    }
    el().key(key.into())
        .role("button")
        .label(label)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .h(32.0)
        .min_w(32.0)
        .px(8.0)
        .radius(9.0)
        .center()
        .hover_group()
        .hover_fill(t.well)
        .hover_motion(Anim::INSTANT, Anim::INSTANT)
        .focus_ring(2.0, 2.0, t.focus_ring)
        .child(content)
        .on_press(action)
}

/// Filter and sort controls above the album's tracks (`TrackListToolbar`).
fn toolbar(ui: &Ui) -> El {
    let st = ui.feature::<Library>();
    let leading = if st.album_filter_open {
        let focused = st.album_filter.focused;
        row()
            .key("list-filter")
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
                text_input(&st.album_filter, font::small(400.0))
                    .key("album-filter-input")
                    .label("Filter songs")
                    .placeholder("Filter songs", tokens().t3)
                    .color(tokens().t1)
                    .caret_color(tokens().t1)
                    .w(220.0)
                    .single_line()
                    .on_edit(|ui: &mut Ui| &mut ui.feature_mut::<Library>().album_filter)
                    .on_input_key(|ui: &mut Ui, event, _tx| {
                        if event.key == rune::Key::Escape {
                            let st = ui.feature_mut::<Library>();
                            st.album_filter.replace_text("");
                            st.album_filter_open = false;
                            true
                        } else {
                            false
                        }
                    })
                    .on_focus_change(|ui: &mut Ui, focused, _tx| {
                        // React closes an empty filter when it loses focus.
                        if !focused {
                            let st = ui.feature_mut::<Library>();
                            if st.album_filter.text.is_empty() {
                                st.album_filter_open = false;
                            }
                        }
                    }),
            )
    } else {
        ghost_button("filter-open", Icon::Search, "Filter songs", None, |ui, tx| {
            ui.feature_mut::<Library>().album_filter_open = true;
            tx.focus_when_shown("album-filter-input", false);
        })
    };
    let sort = ui.feature::<Library>().album_sort;
    let trailing = ghost_button(
        "sort-cycle",
        Icon::Sort,
        format!("Sort: {}", sort.label()),
        if sort == TrackSort::Track { None } else { Some(sort.label()) },
        |ui, _| {
            let st = ui.feature_mut::<Library>();
            st.album_sort = st.album_sort.next();
        },
    );
    row().key("list-toolbar").w_full().center_y().justify_between().gap(12.0).px(4.0).mb(10.0).child(leading).child(trailing)
}

fn album_track_row(ui: &Ui, cx: &Cx<Ui>, album: &Arc<LibraryAlbum>, index: usize, track: &Arc<TrackRef>) -> El {
    let current = ui.player.track().is_some_and(|t| t.id == track.id);
    let playing = current && ui.player.snapshot.status == PlaybackStatus::Playing;
    let favorite = ui.collection.is_favorite(&track.id);
    let shown = ui.feature::<Library>().album_shown.clone();
    // The number is the track's own number when it has one, else its place in the album.
    let number = track.track_number.map_or(index, |n| (n as usize).saturating_sub(1));
    cadence_widgets::TrackRow::new(track.clone(), number)
        .variant(cadence_widgets::TrackRowVariant::Album)
        .light(ui.page_light())
        .current(current, playing)
        .favorite(favorite)
        .row_hover(Color::WHITE.alpha(0.07))
        .album_artist(album.artist.clone())
        .narrow(cadence_widgets::stage::narrow_tracks(ui, cx))
        .on_play({
            let album = album.clone();
            move |ui: &mut Ui, _: &mut Tx| {
                let origin = QueueOrigin { kind: OriginKind::Album, id: Some(album.id.clone()), name: Some(album.title.clone()) };
                ui.play_tracks(&shown, index, Some(origin));
            }
        })
        .build(ui)
}

/// Sleeve and tracks for `Location::Album`. The poll hook reads the cover's light.
pub fn album_view(ui: &Ui, cx: &mut Cx<Ui>, album: &Arc<LibraryAlbum>) -> El {
    let st = ui.feature::<Library>();
    let window_w = cx.window_size().0;

    let pinned = ui.collection.is_pinned(&album.id);
    let album_for_pin = album.clone();
    let pin = el()
        .key("album-pin")
        .role("button")
        .label(if pinned { "Unpin album" } else { "Pin album to sidebar" })
        .checked(pinned)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .size(36.0, 36.0)
        .radius(18.0)
        .center()
        .fill(tokens().capsule)
        .hover_group()
        .hover_fill(tokens().well_hi)
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .press_scale(0.96)
        .press_motion(motion::PRESS, motion::PRESS)
        .focus_ring(2.0, 2.0, tokens().focus_ring)
        .border(1.0, Color::WHITE.alpha(0.07))
        .box_shadow(Shadow { y: 1.0, color: Color::WHITE.alpha(0.06), inset: true, ..Shadow::default() })
        .child(icon(if pinned { Icon::PinFilled } else { Icon::Pin }, 18.0, Color::WHITE.alpha(0.93)).group_color(tokens().t1))
        .on_press(move |ui: &mut Ui, _: &mut Tx| ui.toggle_pin(&album_for_pin));

    let side = cadence_widgets::sleeve::side(ui, cx);
    let cover = cadence_widgets::sleeve::cover(ui, album.artwork.as_ref(), side);
    let flight = st.sleeve.as_deref().filter(|id| id.split_once('-').is_some_and(|(_, key)| key == album.id));

    let tracks = st.album_tracks.value.clone();
    let genre = tracks.as_deref().and_then(|t| t.first()).and_then(|t| t.genre.as_ref()).and_then(|g| g.first()).cloned();
    let year = album.year.or_else(|| tracks.as_deref().and_then(|t| t.first()).and_then(|t| t.year));
    let count = tracks.as_deref().map_or(album.track_count, |t| t.len() as u32);

    let facts =
        [genre, year.map(|year| format!("{}", year as u64)), Some(format!("{count} {}", if count == 1 { "song" } else { "songs" }))];
    let from_here = ui.playing_from(OriginKind::Album, &album.id);
    let playing = from_here && ui.player.shows_pause();

    let ready = tracks.as_deref().is_some_and(|t| !t.is_empty());
    let origin_album = album.clone();
    let play_tracks = tracks.clone();
    let shuffle_album = album.clone();
    let shuffle_tracks = tracks.clone();
    let (which, label) = if playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
    let added = st.album_added;
    let append_tracks = tracks.clone();
    let actions = row()
        .key("album-actions")
        .center_y()
        .gap(12.0)
        .child(round_action(
            "album-shuffle",
            icon(Icon::Shuffle, 18.0, tokens().t1),
            "Shuffle album",
            ready,
            move |ui: &mut Ui, _: &mut Tx| {
                if let Some(tracks) = &shuffle_tracks {
                    let origin = QueueOrigin {
                        kind: OriginKind::Album,
                        id: Some(shuffle_album.id.clone()),
                        name: Some(shuffle_album.title.clone()),
                    };
                    ui.play_shuffled(tracks, Some(origin));
                }
            },
        ))
        .child(play_pill(ui, "album-play", which, label, ready, move |ui: &mut Ui, tx: &mut Tx| {
            if from_here {
                ui.toggle_play(tx, true);
            } else if let Some(tracks) = &play_tracks {
                let origin =
                    QueueOrigin { kind: OriginKind::Album, id: Some(origin_album.id.clone()), name: Some(origin_album.title.clone()) };
                ui.play_tracks(tracks, 0, Some(origin));
            }
        }))
        .child(round_action(
            "album-append",
            add_glyph(ui, added, 18.0, tokens().t1, ui.page_light()[1]),
            if added { "Added to queue" } else { "Add album to queue" },
            ready,
            move |ui: &mut Ui, tx: &mut Tx| {
                if let Some(tracks) = &append_tracks {
                    ui.append(tracks);
                }
                ui.feature_mut::<Library>().album_added = true;
                ui.after(tx, ("album-added", 0), 1.2, |ui, _| {
                    ui.feature_mut::<Library>().album_added = false;
                    true
                });
            },
        ));

    // The tracks: skeleton while the first read is out, then the filtered, sorted list.
    let mut track_list = col().key("album-tracks").w_full().child(toolbar(ui));
    match &tracks {
        None => {
            let mut sk = col().key("album-skeleton").a11y_hidden();
            for index in 0..7 {
                sk = sk.child(skeleton(format!("sk-{index}"), 0.0, 42.0, 10.0).w_full().mb(4.0));
            }
            track_list = track_list.child(sk);
        }
        Some(_) if st.album_shown.is_empty() => {
            let empty = if tracks.as_deref().is_some_and(|t| !t.is_empty()) { "No songs match." } else { "No songs found for this album." };
            track_list = track_list.child(text(empty).font(font::body(400.0)).color(tokens().t3).key("list-empty").padding(32.0).px(16.0));
        }
        Some(_) => {
            let mut rows = col().key("track-list").w_full().gap(2.0);
            for (index, track) in st.album_shown.iter().enumerate() {
                rows = rows.child(album_track_row(ui, cx, album, index, track));
            }
            track_list = track_list.child(rows);
        }
    }

    let sleeve = Sleeve {
        prefix: "album",
        title: &album.title,
        by: Some(cadence_widgets::credits::Credit::Artist(cadence_protocol::RouteId::Local, album.artist.clone()).line(
            &album.artist,
            font::title_3(620.0),
            tokens().t1,
        )),
        facts: facts.into_iter().flatten().collect(),
        cover,
        flight,
        behind: Behind::Record,
        on: playing,
        actions,
    };
    let page = sleeve_page(ui, cx, format!("album-scroll:{}", album.id), &st.scroll, sleeve, track_list);

    // The pin rides above the scroller, fixed at the corner while content passes under it.
    let pin_x = (ui.stage_w(window_w) - 24.0 - 36.0).max(0.0);
    el().w_full().h_full().child(page).child(pin.absolute(pin_x, 70.0))
}

/// `Location::Album` dispatch.
pub fn album(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    match ui.nav.location() {
        Location::Album(album) => album_view(ui, cx, &album.clone()),
        _ => el(),
    }
}
