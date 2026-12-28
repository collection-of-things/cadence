//! Favourite Songs: every starred track, behind a rose sleeve of its own.

use cadence_protocol::{OriginKind, PlaybackStatus, QueueOrigin};
use cadence_ui::{Ui, tokens, tokens::font};
use cadence_widgets::silk::{Silk, silk};
use cadence_widgets::{Icon, Sleeve, icon, play_pill, round_action, sleeve_page};
use rune::{Color, Cx, El, Tx, col, row, text};

use crate::state::Library;

fn origin() -> QueueOrigin {
    QueueOrigin { kind: OriginKind::Playlist, id: Some("favorites".into()), name: Some("Favourite Songs".into()) }
}

pub fn favorites(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let st = ui.feature::<Library>();

    // Favourites come from the collection, not a backend read — they're always loaded.
    let tracks = std::rc::Rc::new(ui.collection.favorites.clone());
    let ready = !tracks.is_empty();

    // It has no cover: a sleeve of rose light with a star, in front of its first songs.
    let side = cadence_widgets::sleeve::side(ui, cx);
    let light = ui.page_light();
    let glyph = if ready { Icon::StarFilled } else { Icon::Star };
    let art = rune::el()
        .key("fav-cover")
        .size(side, side)
        .radius(cadence_widgets::sleeve::RADIUS)
        .center()
        .clip_rounded(cadence_widgets::sleeve::RADIUS)
        .fill(tokens().bg)
        .a11y_hidden()
        .child(silk("rose", [side, side], light, tokens().bg, Silk::cover(side)).absolute(0.0, 0.0))
        .child(icon(glyph, side * 0.30, light[2]));

    let count = tracks.len();
    let facts = if ready {
        vec![format!("{count} {}", if count == 1 { "song" } else { "songs" })]
    } else {
        vec!["Your starred songs, in one place.".to_owned()]
    };
    let from_here = ui.playing_from(OriginKind::Playlist, "favorites");
    let playing = from_here && ui.player.shows_pause();
    let (which, label) = if playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };

    let shuffle_tracks = tracks.clone();
    let play_tracks = tracks.clone();
    let actions = row()
        .key("fav-actions")
        .center_y()
        .gap(12.0)
        .child(round_action(
            "fav-shuffle",
            icon(Icon::Shuffle, 18.0, tokens().t1),
            "Shuffle favourites",
            ready,
            move |ui: &mut Ui, _: &mut Tx| {
                if !shuffle_tracks.is_empty() {
                    ui.play_shuffled(&shuffle_tracks, Some(origin()));
                }
            },
        ))
        .child(play_pill(ui, "fav-play", which, label, ready, move |ui: &mut Ui, tx: &mut Tx| {
            if from_here {
                ui.toggle_play(tx, true);
            } else if !play_tracks.is_empty() {
                ui.play_tracks(&play_tracks, 0, Some(origin()));
            }
        }));

    let behind = cadence_widgets::sleeve::covers_behind(None, &tracks);
    let mut list = col().key("fav-list").w_full();
    if ready {
        // Rows window against the page scroller at any depth, as the React virtualizer does
        // with its scrollMargin. A row is 58 px plus the 2 px gap.
        let variant = cadence_widgets::TrackRowVariant::list(ui, cx);
        let narrow = cadence_widgets::stage::narrow_tracks(ui, cx);
        let rows = col().key("track-list").w_full().growth(rune::GrowthSpec::default()).virtual_rows(
            tracks.len(),
            60.0,
            |ui: &Ui, row| {
                ui.collection
                    .favorites
                    .get(row)
                    .map_or(std::borrow::Cow::Owned(format!("missing-{row}")), |t| std::borrow::Cow::Owned(format!("track-{}", t.id)))
            },
            move |ui: &Ui, row| {
                let track = match ui.collection.favorites.get(row) {
                    Some(track) => track.clone(),
                    None => return rune::el().key("missing"),
                };
                let current = ui.player.track().is_some_and(|t| t.id == track.id);
                let playing = current && ui.player.snapshot.status == PlaybackStatus::Playing;
                let favorite = ui.collection.is_favorite(&track.id);
                cadence_widgets::TrackRow::new(track, row)
                    .variant(variant)
                    .light(ui.page_light())
                    .current(current, playing)
                    .favorite(favorite)
                    .row_hover(Color::WHITE.alpha(0.07))
                    .narrow(narrow)
                    .on_play(move |ui: &mut Ui, _: &mut Tx| {
                        let tracks = ui.collection.favorites.clone();
                        if row < tracks.len() {
                            ui.play_tracks(&tracks, row, Some(origin()));
                        }
                    })
                    .build(ui)
                    .mb(2.0)
            },
        );
        list = list.child(rows);
    } else {
        list = list.child(
            col()
                .key("fav-empty")
                .w_full()
                .center()
                .px(24.0)
                .pt(56.0)
                .pb(72.0)
                .gap(6.0)
                .child(text("No favourites yet").role("heading").level(2).font(font::title_3(700.0)).color(tokens().t1).mt(12.0))
                .child(
                    text("Star a song in the player or from a song’s ⋯ menu and it will appear here.")
                        .font(font::body(400.0))
                        .color(tokens().t3)
                        .wrap()
                        .max_w(520.0),
                ),
        );
    }
    let sleeve =
        Sleeve { prefix: "fav", title: "Favourite Songs", by: None, facts, cover: art, flight: None, behind, on: playing, actions };
    sleeve_page(ui, cx, "fav-scroll".into(), &st.scroll, sleeve, list)
}
