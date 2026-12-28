//! A daily album and shelves from this library.
use std::sync::Arc;

use cadence_protocol::{LibraryAlbum, OriginKind};
use cadence_ui::{Location, Ui, tokens, tokens::font, tokens::radius};
use cadence_widgets::card_look::look;
use cadence_widgets::cards::{fit_side, usual};
use cadence_widgets::{CardActions, Icon, Shelf, art, icon, motion, record, round_button, skeleton, square_card};
use rune::{Anim, Color, Cursor, Cx, El, TextDecoration, Tx, col, el, row, text};

use crate::load::play_album;
use crate::state::Library;
use cadence_widgets::stage::{page_scroll, stage_pad};

pub(crate) fn play(album: Arc<LibraryAlbum>) -> impl Fn(&mut Ui, &mut Tx) + 'static {
    move |ui: &mut Ui, _: &mut Tx| play_album(ui, &album)
}

/// How large the daily album's sleeve is, and how high its part of the page.
fn geometry(width: f32, window_h: f32) -> (f32, f32) {
    let side = (width * 0.24).min(window_h * 0.265).clamp(136.0, 300.0).round();
    (side, (side + 12.0).max(200.0))
}

fn feature(ui: &Ui, album: &Arc<LibraryAlbum>, [width, window_h]: [f32; 2], count: usize, moves: bool) -> El {
    let paper = ui.paper();
    let ink = ui.room.stage();
    let tiny = width < 550.0;
    let (side, h) = geometry(width, window_h);
    let from_album = ui.playing_from(OriginKind::Album, &album.id);
    let playing = from_album && ui.player.shows_pause();
    let offset = &ui.feature::<Library>().disc_offset;
    let target = if playing { [0.0, 0.0] } else { [-side * 0.12, 0.0] };
    if offset.get() != target {
        if moves && ui.prefs.moving_background && from_album {
            offset.set(target);
        } else {
            offset.snap(target);
        }
    }
    let shift = side * if tiny { 0.30 } else { 0.58 };
    let y = (h - side) * 0.5;
    let image_x = width - side - shift;
    let room = image_x - 28.0;
    // A long name is set smaller before it is cut.
    let largest = (width * 0.058).clamp(26.0, 76.0);
    let title = (room / (album.title.chars().count() as f32 * 0.55).max(1.0)).clamp(largest * 0.66, largest).round();
    let cover = art::artwork(ui, album.artwork.as_ref(), (side / 24.0).ceil() * 24.0, radius::SM).size(side, side);
    let id = format!("spin-{}", album.id);
    let flight = id.clone();
    let open = album.clone();
    let art = el()
        .key("spin-cover")
        .role("button")
        .label(format!("Open {} by {}", album.title, album.artist))
        .focusable(true)
        .cursor(Cursor::Pointer)
        .size(side, side)
        .radius(radius::SM)
        .focus_ring(2.0, 3.0, tokens().focus_ring)
        .press_scale(0.98)
        .press_motion(motion::PRESS, motion::PRESS)
        .child(cadence_widgets::edge_shadows(
            radius::SM,
            [rune::Shadow { y: 12.0, blur: 24.0, spread: -4.0, color: Color::BLACK.alpha(0.5), ..Default::default() }],
        ))
        .child(record::sleeve(cover, &id))
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            ui.feature_mut::<Library>().sleeve = Some(id.clone());
            ui.navigate(Location::Album(open.clone()), tx);
        });
    let artist = match album.year {
        Some(y) => format!("{}   ·   {}", album.artist, y as u64),
        None => album.artist.clone(),
    };
    let start = play(album.clone());
    let label = if playing { "Pause" } else { "Play" };
    let listen = row()
        .key("spin-play")
        .role("button")
        .label(format!("{label} {}", album.title))
        .focusable(true)
        .cursor(Cursor::Pointer)
        .center()
        .gap(7.0)
        .h(40.0)
        .px(if tiny { 16.0 } else { 23.0 })
        .radius(20.0)
        .focus_ring(2.0, 3.0, tokens().focus_ring)
        .fill(paper)
        .hover_fill(Color::WHITE)
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .press_scale(0.96)
        .press_motion(motion::PRESS, motion::PRESS)
        .child(icon(if playing { Icon::Pause } else { Icon::Play }, 15.0, ink))
        .child(text(label).font(font::body(680.0)).color(ink))
        .on_press(move |ui: &mut Ui, tx: &mut Tx| if from_album { ui.toggle_play(tx, true) } else { start(ui, tx) });
    let another = round_button(ui, "spin-next", Icon::Shuffle, "Another album", false, false, |ui, tx| {
        ui.feature_mut::<Library>().spin += 1;
        tx.haptic(rune::Haptic::Selection);
    });
    let mut actions = row().key("actions").center_y().gap(10.0).mt(if tiny { 18.0 } else { 24.0 }).child(listen);
    if count > 1 {
        actions = actions.child(another);
    }
    let copy = col()
        .key("sleeve-notes")
        .absolute(0.0, 0.0)
        .h(h)
        .w(room)
        .justify_center()
        .child(
            text(if ui.feature::<Library>().spin == 0 { "ALBUM OF THE DAY" } else { "ANOTHER SPIN" })
                .font(rune::TextStyle { tracking: 1.65, ..font::caps(700.0) })
                .color(paper)
                .mb(if tiny { 6.0 } else { 12.0 }),
        )
        .child(text(album.title.clone()).role("heading").level(2).font(record::display(title)).color(Color::WHITE).truncate())
        .child(
            cadence_widgets::credits::Credit::Artist(cadence_protocol::RouteId::Local, album.artist.clone())
                .line(&artist, font::lead(550.0), tokens().t2)
                .mt(4.0),
        )
        .child(actions);
    el().key("daily")
        .w_full()
        .h(h)
        .mb(26.0)
        .child(
            el().key("record")
                .absolute(image_x + shift, y + 3.0)
                .live_offset(offset.smooth(motion::SPRING_UI))
                .inert()
                .child(record::inside(record::vinyl(ui.room.light(), side - 6.0), &flight)),
        )
        .child(art.absolute(image_x, y))
        .child(copy)
}

fn empty(ui: &Ui) -> El {
    col()
        .key("home-empty")
        .w_full()
        .center()
        .pt(36.0)
        .gap(13.0)
        .child(record::mark(ui.room, 80.0))
        .child(text("What shall we put on?").font(record::display(29.0)).color(tokens().t1))
        .child(text("Add a music folder or connect a service.").font(font::body(450.0)).color(tokens().t2))
        .child(
            cadence_widgets::button(cadence_widgets::ButtonKind::Primary(ui.paper()), "find-music", "Find music", false, |ui, _| {
                ui.show_welcome()
            })
            .mt(6.0),
        )
}

/// An album on a shelf or in the grid. Its cover flies to the page it opens, and its record is
/// out while it plays. `line` is what stands under the title.
pub(crate) fn album_card(ui: &Ui, album: &Arc<LibraryAlbum>, shelf: &str, side: f32, line: String) -> El {
    let id = format!("{shelf}-{}", album.id);
    let cover = id.clone();
    let open = album.clone();
    let actions = CardActions::open(format!("Open {} by {}", album.title, album.artist), move |ui, tx| {
        ui.feature_mut::<Library>().sleeve = Some(cover.clone());
        ui.navigate(Location::Album(open.clone()), tx);
    })
    .credit(
        line.starts_with(&album.artist)
            .then(|| cadence_widgets::credits::Credit::Artist(cadence_protocol::RouteId::Local, album.artist.clone())),
    )
    .album(ui.playing_from(OriginKind::Album, &album.id) && ui.player.shows_pause())
    .play(play(album.clone()));
    square_card(ui, side, id, album.artwork.as_ref(), album.title.clone(), line, actions)
}

/// Placeholder shelf while the first read is out: a title bar and six cards, static.
pub(crate) fn skeleton_shelf(ui: &Ui, key: &str, width: f32) -> El {
    let (look, side) = (look(ui), usual(ui, width));
    let mut rail = row().key("rail").gap(look.gap);
    for index in 0..6 {
        rail = rail.child(skeleton(format!("{key}-{index}"), side, side, look.corner));
    }
    col()
        .key(key)
        .w_full()
        .mb(look.shelf + look.words)
        .a11y_hidden()
        .child(row().key("head").h(34.0).center_y().mb(12.0).child(skeleton("title", 180.0, 22.0, 6.0)))
        .child(rail)
}

/// The "More like" shelf head: the seed album's small cover, a quiet label and its title,
/// the whole head a button opening the seed.
fn seed_head(ui: &Ui, seed: &Arc<LibraryAlbum>) -> El {
    let t = tokens();
    let open = seed.clone();
    let len = seed.title.len();
    let normal = text(seed.title.clone())
        .key("title-plain")
        .font(font::title_3(700.0))
        .color(t.t1)
        .single_line()
        .group_opacity(1.0, 0.0)
        .group_motion(Anim::INSTANT, Anim::INSTANT);
    let underlined = text(seed.title.clone())
        .key("title-underlined")
        .font(font::title_3(700.0))
        .color(t.t1)
        .text_decoration(TextDecoration::underline(0..len).offset(3.0))
        .single_line()
        .absolute(0.0, 0.0)
        .group_opacity(0.0, 1.0)
        .group_motion(Anim::INSTANT, Anim::INSTANT);
    row()
        .key("shelf-seed")
        .role("button")
        .label(format!("Open {} by {}", seed.title, seed.artist))
        .focusable(true)
        .cursor(Cursor::Pointer)
        .hover_group_pointer()
        .focus_ring(2.0, 2.0, t.focus_ring)
        .center_y()
        .gap(12.0)
        .child(cadence_widgets::art::artwork(ui, seed.artwork.as_ref(), 40.0, radius::XS))
        .child(col().key("copy").child(text("More like").font(font::caption(400.0)).color(t.t4).single_line()).child(
            row().key("title").center_y().gap(4.0).child(el().key("title-stack").child(normal).child(underlined)).child(icon(
                Icon::ChevronRight,
                18.0,
                t.t1,
            )),
        ))
        .on_press(move |ui: &mut Ui, tx: &mut Tx| ui.navigate(Location::Album(open.clone()), tx))
}

pub fn home(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let st = ui.feature::<Library>();
    let pad = stage_pad(ui, cx);
    let window_w = cx.window_size().0;
    let width = ui.stage_w(window_w) - 2.0 * pad;

    let refresh = round_button(ui, "home-refresh", Icon::Refresh, "Refresh", false, false, |ui, _| {
        ui.feature_mut::<Library>().refresh += 1;
    });
    let head = cadence_widgets::home_title_row(ui, window_w, "Home", Some(refresh));

    let mut body = col()
        .key("home-content")
        .w_full()
        .px(pad)
        .pt(cadence_widgets::EYEBROW_TOP)
        .pb(cadence_ui::metrics::PLAYER_CLEAR + 48.0)
        .child(head);
    match &st.home_albums.value {
        None => {
            body = body
                .child(skeleton("sk-spin", width, geometry(width, cx.window_size().1).1, look(ui).corner).mb(26.0))
                .child(skeleton_shelf(ui, "sk-squares", width));
        }
        Some(_) if st.home_albums.failed => {
            body = body.child(cadence_widgets::error_state("home-failed", "Couldn’t read your library.", |ui, _| {
                ui.feature_mut::<Library>().refresh += 1
            }));
        }
        Some(albums) if albums.is_empty() => {
            body = body.child(empty(ui));
        }
        Some(albums) => {
            let day = (ui.wall_ms(0.0) / 86_400_000.0) as usize;
            let index = day.wrapping_add(st.spin) % albums.len();
            body = body.child(feature(
                ui,
                &albums[index],
                [width, cx.window_size().1],
                albums.len(),
                ui.moves() && !cx.system_reduced_motion(),
            ));
            // Under the daily album, the first shelf keeps its titles above the player.
            let first = fit_side(ui, width, (albums.len() - 1).min(24), cx.window_size().1 - 616.0);
            let choices = albums
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != index)
                .take(24)
                .map(|(_, album)| album_card(ui, album, "shelf", first, album.artist.clone()))
                .collect::<Vec<_>>();
            if !choices.is_empty() {
                body = body.child(Shelf::new("shelf-albums", "From your library").children(choices).build(ui));
            }
            if !st.home_played.is_empty() {
                let side = fit_side(ui, width, st.home_played.len(), f32::MAX);
                let cards = st.home_played.iter().map(|album| album_card(ui, album, "recent", side, album.artist.clone())).collect();
                body = body.child(Shelf::new("shelf-recent", "Recently played").children(cards).build(ui));
            }
            if let Some(seed) = &st.home_seed
                && !st.home_similar.is_empty()
            {
                let side = fit_side(ui, width, st.home_similar.len().min(24), f32::MAX);
                let cards =
                    st.home_similar.iter().take(24).map(|album| album_card(ui, album, "similar", side, album.artist.clone())).collect();
                body = body.child(Shelf::headed("shelf-similar", seed_head(ui, seed)).children(cards).build(ui));
            }
        }
    }
    page_scroll(ui, "home-scroll", &st.scroll, body)
}
