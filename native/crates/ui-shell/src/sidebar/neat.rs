//! Neat: the lists of Classic, set with more care. One plate glides to the page you open, its icon
//! fills in, covers stand where a list has one, and a list that is shut keeps its covers in its head.

use cadence_ui::services::Service;
use cadence_ui::{Ui, font, tokens};
use cadence_widgets::track_row;
use rune::{Color, El, Transition, col, el, row, text};

use super::kit::{self, Page, Thing};
use super::{SECTION_LIBRARY, SECTION_PINS, SECTION_PLAYLISTS, platform_fade, top_pad};
use crate::ShellState;
use crate::switcher;

const PAD: f32 = 10.0;
const ROW: f32 = 32.0;
const COVER: f32 = 22.0;

pub fn body(ui: &Ui, place: &'static str, narrow: bool, moves: bool) -> Vec<El> {
    vec![top(ui, place, narrow, moves), lists(ui, place, narrow)]
}

fn top(ui: &Ui, place: &'static str, narrow: bool, moves: bool) -> El {
    let mark = ui.feature::<ShellState>().startup.brand(ui.room, moves);
    let top = col().key("neat-top").w_full().window_drag();
    let head = switcher::headline(ui, place, narrow, moves).no_window_drag();
    if narrow {
        let mark = row().key("side-brand").h(30.0).justify_center().center_y().label(cadence_ui::NAME).child(mark);
        return top.pt(top_pad(ui, true)).px(8.0).child(mark).child(head.mt(8.0));
    }
    // Beside the window's own buttons, in line with the top bar's.
    let mark = el().key("side-brand").label(cadence_ui::NAME).pin(None, Some(23.0), Some(16.0), None).child(mark);
    top.pt(60.0).px(PAD).child(mark).child(head)
}

fn lists(ui: &Ui, place: &'static str, narrow: bool) -> El {
    let service = ui.service();
    let [music, library] = kit::pages(ui, service);
    let pins = kit::pins(ui);
    let mut parts = Vec::new();
    if narrow {
        let pages = |list: &[Page]| col().items_center().gap(2.0).children(list.iter().map(|page| kit::rail_page(ui, place, page)));
        parts.push(pages(&music).key("rail-music"));
        parts.push(rule("rule-library"));
        parts.push(pages(&library).key("rail-library").child(kit::rail_page(ui, place, &kit::favourites(ui))));
        let lists = kit::playlists(ui, service);
        if pins.len() + lists.len() > 0 {
            parts.push(rule("rule-covers"));
        }
        parts.push(
            col().key("rail-covers").items_center().gap(2.0).children(pins.iter().chain(&lists).map(|thing| rail_cover(ui, place, thing))),
        );
        parts.extend(kit::all_playlists(ui).map(|page| kit::rail_page(ui, place, &page)));
    } else {
        parts.push(rows(music.iter().map(|page| page_row(ui, place, page, None))).key("side-section-Music").label("Music"));
        let content = rows(library.iter().map(|page| page_row(ui, place, page, None)));
        parts.push(kit::group(
            ui,
            SECTION_LIBRARY,
            "Library",
            Some(kit::head(ui, SECTION_LIBRARY, "Library", 10.0, None).mt(12.0)),
            content,
        ));
        if !pins.is_empty() {
            let head = kit::head(ui, SECTION_PINS, "Pins", 10.0, kept(ui, place, SECTION_PINS, &pins)).mt(12.0);
            parts.push(kit::group(ui, SECTION_PINS, "Pins", Some(head), rows(pins.iter().map(|pin| thing_row(ui, place, pin)))));
        }
        parts.push(playlists(ui, place, service));
    }
    kit::scroller(ui, ui.player.platform, parts)
        .live_opacity(platform_fade(ui))
        .px(if narrow { 8.0 } else { PAD })
        .pt(if narrow { 10.0 } else { 6.0 })
        .pb(28.0)
}

fn playlists(ui: &Ui, place: &'static str, service: &'static Service) -> El {
    let lists = kit::playlists(ui, service);
    let count = ui.collection.favorites.len();
    let count =
        (count > 0).then(|| text(count.to_string()).font(font::tabular(kit::type_at(11.5, 550.0))).color(tokens().t4).single_line());
    let mut content = rows(std::iter::once(page_row(ui, place, &kit::favourites(ui), count)).chain(lists.iter().map(|list| {
        // They come in after the rest of the sidebar.
        let arrives = if ui.moves() { Transition::opacity() } else { Transition::none() };
        thing_row(ui, place, list).transition(Transition::asymmetric(arrives, Transition::none()))
    })));
    if kit::waits_for_playlists(ui) {
        content = content.children((0..3).map(|at| waiting(at, [96.0, 124.0, 78.0][at])));
    }
    content = content.children(kit::all_playlists(ui).map(|page| page_row(ui, place, &page, None)));
    let head = kit::head(ui, SECTION_PLAYLISTS, "Playlists", 10.0, kept(ui, place, SECTION_PLAYLISTS, &lists)).mt(12.0);
    kit::group(ui, SECTION_PLAYLISTS, "Playlists", Some(head), content)
}

fn rows(rows: impl IntoIterator<Item = El>) -> El {
    col().gap(1.0).children(rows)
}

fn rule(key: &'static str) -> El {
    row().key(key).w_full().h(17.0).center().a11y_hidden().child(el().size(20.0, 1.0).fill(tokens().hair))
}

fn waiting(at: usize, width: f32) -> El {
    row()
        .key(format!("waiting-{at}"))
        .h(ROW)
        .pl(8.0)
        .gap(10.0)
        .center_y()
        .a11y_hidden()
        .child(el().size(COVER, COVER).radius(5.0).fill(tokens().well))
        .child(el().size(width, 8.0).radius(4.0).fill(tokens().well))
}

/// The shape of every row: a sign or a cover, the name, and what is at the end.
fn line(ui: &Ui, place: &str, button: El, label: &str, here: bool, sign: El, end: Option<El>) -> El {
    let t = tokens();
    let name = text(label.to_owned()).font(kit::type_at(13.5, if here { 620.0 } else { 520.0 })).truncate().grow(1.0);
    let name = if here { name.color(t.t1) } else { name.color(t.t2).group_color(t.t1) };
    let button = button.w_full().h(ROW).radius(9.0).pl(8.0).pr(10.0).gap(10.0).center_y().press_scale(0.985);
    let button = if here { button.child(kit::plate(place, 9.0)) } else { button.hover_fill(t.well) };
    let _ = ui;
    button.child(el().key("sign").size(COVER, COVER).center().child(sign)).child(name).children(end)
}

fn page_row(ui: &Ui, place: &str, page: &Page, end: Option<El>) -> El {
    let ink = if page.here { ui.accent() } else { tokens().t3 };
    let button = kit::opens(page.key, page.label, page.label.to_owned(), page.to.clone(), page.here);
    line(ui, place, button, page.label, page.here, kit::sign(page.icon, page.here, 18.0, ink), end)
}

fn thing_row(ui: &Ui, place: &str, thing: &Thing) -> El {
    let bars = thing.plays.then(|| track_row::now_bars(true, ui.accent()));
    line(ui, place, kit::opens_thing(thing), &thing.title, thing.here, flies(ui, place, thing, COVER, 5.0), bars)
}

/// A cover that goes from its row into the head when the list shuts, and back.
fn flies(ui: &Ui, place: &str, thing: &Thing, side: f32, radius: f32) -> El {
    el().key(format!("flies-{}", thing.key))
        .size(side, side)
        .transition(Transition::none())
        .matched(format!("{place}-{}", thing.key))
        .matched_motion(rune::Spring::from_response(0.3, 0.86))
        .child(kit::cover(ui, thing, side, radius))
}

/// The first covers of a list that is shut, fanned in its head.
fn kept(ui: &Ui, place: &str, id: usize, things: &[Thing]) -> Option<El> {
    const SIDE: f32 = 18.0;
    const STEP: f32 = 11.0;
    if !ui.feature::<ShellState>().closed[id] || things.is_empty() {
        return None;
    }
    let shown = things.len().min(3);
    let fan = el().key("fan").size(SIDE + STEP * (shown - 1) as f32, SIDE).a11y_hidden().children((0..shown).rev().map(|at| {
        // A line of the sidebar's black parts one from the next.
        el().key(format!("place-{at}"))
            .absolute(at as f32 * STEP - 1.5, -1.5)
            .size(SIDE + 3.0, SIDE + 3.0)
            .radius(6.0)
            .fill(tokens().bg)
            .center()
            .child(flies(ui, place, &things[at], SIDE, 4.5))
    }));
    let more = things.len() - shown;
    let more = (more > 0).then(|| text(format!("+{more}")).font(font::tabular(kit::type_at(11.0, 600.0))).color(tokens().t4).single_line());
    Some(row().key("kept").center_y().gap(6.0).child(fan).children(more))
}

fn rail_cover(ui: &Ui, place: &str, thing: &Thing) -> El {
    let button = kit::opens_thing(thing).size(44.0, 40.0).radius(11.0).center().press_scale(0.95);
    let button = if thing.here { button.child(kit::plate(place, 11.0)) } else { button.hover_fill(tokens().well_hi) };
    let playing = thing.plays.then(|| {
        el().key("plays")
            .absolute(0.0, 0.0)
            .size(28.0, 28.0)
            .radius(7.0)
            .fill(Color::BLACK.alpha(0.55))
            .center()
            .child(track_row::now_bars(true, Color::WHITE))
    });
    button.child(el().key("cover").size(28.0, 28.0).child(kit::cover(ui, thing, 28.0, 7.0)).children(playing))
}
