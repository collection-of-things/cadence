//! A local artist: their first cover melting into the page behind their name, play or shuffle
//! everything, their albums on a shelf, then all their songs.

use std::sync::Arc;

use cadence_protocol::{OriginKind, PlaybackStatus, QueueOrigin, TrackRef};
use cadence_ui::{Location, Ui, tokens, tokens::font};
use cadence_widgets::cards::Press;
use cadence_widgets::hero::BarTitle;
use cadence_widgets::{Hero, HeroPicture, Icon, Shelf, empty_state, hero_page, icon, play_pill, round_action, skeleton};
use rune::{Cx, El, Tx, col, row, text};

use crate::home::album_card;
use crate::state::Library;

pub fn local_artist(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let name = match ui.nav.location() {
        Location::LocalArtist(name) => name.clone(),
        _ => return rune::el(),
    };
    artist_view(ui, cx, &name)
}

fn scroll_key(name: &str) -> String {
    format!("artist-scroll:{name}")
}

fn origin(name: &str) -> QueueOrigin {
    QueueOrigin { kind: OriginKind::Manual, id: None, name: Some(name.to_owned()) }
}

/// Whether the loaded song came from this artist's page.
fn is_playing_from(ui: &Ui, name: &str) -> bool {
    let current = ui.player.queue.current().and_then(|item| item.origin.as_ref());
    current.is_some_and(|had| *had == origin(name))
}

fn play_or_pause(ui: &mut Ui, tx: &mut Tx, name: &str, tracks: &[Arc<TrackRef>]) {
    if is_playing_from(ui, name) {
        ui.toggle_play(tx, true);
    } else {
        ui.play_tracks(tracks, 0, Some(origin(name)));
    }
}

/// The artist's name in the top bar while the page's own is out of sight.
pub fn bar_title(ui: &Ui, room: f32) -> El {
    let Location::LocalArtist(name) = ui.nav.location() else { return rune::el() };
    let tracks = ui.feature::<Library>().artist_tracks.value.clone().filter(|tracks| !tracks.is_empty());
    let from = name.clone();
    let title = BarTitle {
        page: &scroll_key(name),
        name,
        playing: is_playing_from(ui, name) && ui.player.shows_pause(),
        play: tracks.map(|tracks| Box::new(move |ui: &mut Ui, tx: &mut Tx| play_or_pause(ui, tx, &from, &tracks)) as Press),
        room,
    };
    cadence_widgets::hero::bar_title(ui, title)
}

fn artist_view(ui: &Ui, cx: &mut Cx<Ui>, name: &str) -> El {
    let st = ui.feature::<Library>();
    let albums = st.artist_albums.value.clone();
    let tracks = st.artist_tracks.value.clone();
    let cover = albums.as_deref().and_then(|a| a.iter().find_map(|album| album.artwork.as_ref()));
    let ready = tracks.as_deref().is_some_and(|t| !t.is_empty());

    let facts = [
        albums.as_deref().filter(|a| !a.is_empty()).map(|a| format!("{} {}", a.len(), if a.len() == 1 { "album" } else { "albums" })),
        tracks.as_deref().filter(|t| !t.is_empty()).map(|t| format!("{} {}", t.len(), if t.len() == 1 { "song" } else { "songs" })),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");

    let (shuffle_tracks, play_tracks) = (tracks.clone(), tracks.clone());
    let (shuffle_name, play_name) = (name.to_owned(), name.to_owned());
    let playing = is_playing_from(ui, name) && ui.player.shows_pause();
    let actions = row()
        .key("album-actions")
        .center_y()
        .gap(12.0)
        .child(play_pill(
            ui,
            "artist-play",
            if playing { Icon::Pause } else { Icon::Play },
            if playing { "Pause" } else { "Play" },
            ready,
            move |ui: &mut Ui, tx: &mut Tx| {
                if let Some(tracks) = &play_tracks {
                    play_or_pause(ui, tx, &play_name, tracks);
                }
            },
        ))
        .child(
            round_action(
                "artist-shuffle",
                icon(Icon::Shuffle, 18.0, tokens().t1),
                &format!("Shuffle {name}"),
                ready,
                move |ui: &mut Ui, _: &mut Tx| {
                    if let Some(tracks) = &shuffle_tracks {
                        ui.play_shuffled(tracks, Some(origin(&shuffle_name)));
                    }
                },
            )
            .help("Shuffle"),
        );
    let hero = Hero { name, meta: facts, picture: cover.map(HeroPicture::Square), actions };

    let mut body = col().key("artist-content").w_full();

    // Albums shelf: skeleton until the first read lands, hidden when the artist has none.
    let width = ui.stage_w(cx.window_size().0) - 2.0 * cadence_widgets::stage::stage_pad(ui, cx);
    match &albums {
        None => body = body.child(crate::home::skeleton_shelf(ui, "artist-albums-sk", width)),
        Some(albums) if !albums.is_empty() => {
            let side = cadence_widgets::cards::fit_side(ui, width, albums.len(), 200.0);
            let cards = albums
                .iter()
                .map(|album| {
                    let year = album.year.map(|y| format!("{}", y as u64)).unwrap_or_default();
                    album_card(ui, album, "artist-album", side, year)
                })
                .collect();
            body = body.child(Shelf::new("artist-albums", "Albums").children(cards).build(ui));
        }
        _ => {}
    }

    // Songs: every track the artist has, in backend order.
    let mut songs = col().key("artist-songs").w_full().mb(36.0).child(
        row()
            .key("head")
            .w_full()
            .h(34.0)
            .center_y()
            .mb(12.0)
            .child(text("Songs").role("heading").level(2).font(font::title_3(700.0)).color(tokens().t1).single_line()),
    );
    match &tracks {
        None => {
            let mut sk = col().key("artist-songs-sk").a11y_hidden();
            for index in 0..8 {
                sk = sk.child(skeleton(format!("sk-{index}"), 0.0, 42.0, 10.0).w_full().mb(4.0));
            }
            songs = songs.child(sk);
        }
        Some(list) if list.is_empty() => {
            songs = songs.child(empty_state("artist-no-songs", Icon::Note, "No songs found", "This artist has no tracks in your library."));
        }
        Some(list) => {
            let count = list.len();
            let variant = cadence_widgets::TrackRowVariant::list(ui, cx);
            let narrow_row = cadence_widgets::stage::narrow_tracks(ui, cx);
            let name_for_rows = name.to_owned();
            let version = st.artist_tracks.key.clone().unwrap_or_default();
            let rows = col()
                .key("track-list")
                .w_full()
                .growth(rune::GrowthSpec::default())
                .virtual_rows(
                    count,
                    60.0,
                    |ui: &Ui, row| {
                        ui.feature::<Library>()
                            .artist_tracks
                            .value
                            .as_deref()
                            .and_then(|t| t.get(row))
                            .map_or_else(|| std::borrow::Cow::Owned(format!("artist-row-{row}")), |t| std::borrow::Cow::Owned(t.id.clone()))
                    },
                    move |ui: &Ui, index| {
                        let Some(tracks) = ui.feature::<Library>().artist_tracks.value.clone() else { return rune::el().key("missing") };
                        let Some(track) = tracks.get(index).cloned() else { return rune::el().key("missing") };
                        let current = ui.player.track().is_some_and(|t| t.id == track.id);
                        let playing = current && ui.player.snapshot.status == PlaybackStatus::Playing;
                        let favorite = ui.collection.is_favorite(&track.id);
                        let name_o = name_for_rows.clone();
                        cadence_widgets::TrackRow::new(track, index)
                            .variant(variant)
                            .current(current, playing)
                            .favorite(favorite)
                            .narrow(narrow_row)
                            .on_play(move |ui: &mut Ui, _: &mut Tx| {
                                ui.play_tracks(&tracks, index, Some(origin(&name_o)));
                            })
                            .build(ui)
                            .mb(2.0)
                    },
                )
                .virtual_rows_version(version);
            songs = songs.child(rows);
        }
    }
    body = body.child(songs);
    hero_page(ui, cx, scroll_key(name), &st.scroll, hero, body)
}
