//! Stack: the pages are plain words, and what the listener keeps is a pile of records seen from
//! their spines. Each spine has its cover's colour. A pointer that runs along them pushes them out a
//! little, as a finger does, and the record that plays sticks out of its sleeve.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use cadence_ui::color::mix;
use cadence_ui::{Ui, tokens};
use cadence_widgets::{Icon, art, icon, motion};
use rune::{Color, El, Live, SurfaceFit, Transition, col, el, row, text};

use super::kit::{self, Page, Thing};
use super::{SECTION_LIBRARY, SECTION_PINS, SECTION_PLAYLISTS, platform_fade, top_pad};
use crate::ShellState;
use crate::switcher;

const PAD: f32 = 10.0;
/// How far a spine comes out under the pointer, and how far the open one stands out.
const OUT: f32 = 13.0;
const HERE: f32 = 9.0;
/// The room a group's head takes among the spines.
const HEAD: f32 = 40.0;
const GAP: f32 = 2.0;
/// The strip of the cover at a spine's end.
const FACE: f32 = 30.0;

/// Where the spines stand, and where they are pushed to. UI thread only.
#[derive(Default)]
pub struct Finger {
    spines: RefCell<HashMap<String, Live<[f32; 2]>>>,
    /// Top to bottom: the key, the middle, and whether its page is open.
    order: RefCell<Vec<(String, f32, bool)>>,
    on: Cell<bool>,
}

impl Finger {
    fn at(&self, key: &str) -> Live<[f32; 2]> {
        self.spines.borrow_mut().entry(key.to_owned()).or_insert_with(|| Live::new([0.0, 0.0])).clone()
    }

    /// The pointer is `y` points down the pile, or away.
    fn moves(&self, y: Option<f32>) {
        self.on.set(y.is_some());
        let spines = self.spines.borrow();
        for (key, middle, here) in self.order.borrow().iter() {
            let near = y.map_or(0.0, |y| (-((y - middle) / 27.0).powi(2)).exp());
            let rest = if *here { HERE } else { 0.0 };
            if let Some(spine) = spines.get(key) {
                spine.set([rest + (OUT - rest) * near, 0.0]);
            }
        }
    }
}

pub fn body(ui: &Ui, place: &'static str, width: f32, moves: bool) -> Vec<El> {
    let narrow = width < 100.0;
    let head = switcher::headline(ui, place, narrow, moves).no_window_drag();
    let top = col()
        .key("stack-top")
        .w_full()
        .window_drag()
        .pt(if narrow { top_pad(ui, true) } else { 54.0 })
        .px(if narrow { 8.0 } else { PAD })
        .child(head);
    let parts = if narrow { rail(ui, place) } else { wide(ui, place, width) };
    let scroller =
        kit::scroller(ui, ui.player.platform, parts).live_opacity(platform_fade(ui)).px(if narrow { 8.0 } else { PAD }).pt(6.0).pb(28.0);
    vec![top, scroller]
}

fn wide(ui: &Ui, place: &'static str, width: f32) -> Vec<El> {
    let service = ui.service();
    let [music, library] = kit::pages(ui, service);
    let words = music.iter().chain(&library).filter(|page| page.key != "liked").map(|page| word(ui, place, page));
    let words = col().key("side-section-Pages").label("Pages").w_full().pb(14.0).children(words);

    // The songs the listener likes are the first record of the pile.
    let kept = library.iter().filter(|page| page.key == "liked").map(|page| (page, service.color()));
    let favourites = kit::favourites(ui);
    let kept: Vec<_> = std::iter::once((&favourites, ui.accent())).chain(kept).collect();

    let groups = [
        (SECTION_PINS, "Pins", kit::pins(ui)),
        (SECTION_LIBRARY, "Recent", kit::recent(ui, service)),
        (SECTION_PLAYLISTS, "Playlists", kit::playlists(ui, service)),
    ];
    let state = ui.feature::<ShellState>();
    let finger = &state.kit.stack;
    let mut order = Vec::new();
    let mut y = 0.0;
    let mut stands = |key: &str, height: f32, here: bool| {
        let key = format!("{place}-{key}");
        let middle = y + height / 2.0;
        y += height + GAP;
        let spine = finger.at(&key);
        if !finger.on.get() {
            spine.set([if here { HERE } else { 0.0 }, 0.0]);
        }
        order.push((key, middle, here));
        (spine, middle - height / 2.0)
    };
    let room = width - 2.0 * PAD - OUT - 2.0;
    let mut parts = vec![words];
    let mut first = col().key("side-section-Songs").w_full().gap(GAP);
    for (page, tone) in kept {
        let (spine, top) = stands(page.key, 28.0, page.here);
        first = first.child(pushed(songs(ui, page, tone, room), spine, top));
    }
    parts.push(first);
    for (id, title, things) in groups {
        let waits = id == SECTION_PLAYLISTS && kit::waits_for_playlists(ui);
        let all = kit::all_playlists(ui).filter(|_| id == SECTION_PLAYLISTS);
        if things.is_empty() && !waits {
            continue;
        }
        let mut pile = col().gap(GAP).pb(2.0);
        let closed = state.closed[id];
        // The head lies between, so the pointer in one group hardly moves the next.
        stands(&format!("head-{id}"), HEAD - GAP, false);
        if !closed {
            for thing in &things {
                let (spine, top) = stands(&thing.key, thickness(thing), thing.here);
                pile = pile.child(pushed(spine_of(ui, thing, room), spine, top));
            }
        }
        if waits {
            pile = pile.children(
                (0..3).map(|at| el().key(format!("waiting-{at}")).size(room, 28.0).radius(5.0).fill(tokens().well).a11y_hidden()),
            );
        }
        pile = pile.children(all.map(|page| word(ui, place, &page)));
        let count = closed.then(|| text(things.len().to_string()).font(kit::type_at(11.5, 550.0)).color(tokens().t4).single_line());
        parts.push(kit::group(ui, id, title, Some(kit::head(ui, id, title, 3.0, count).mt(10.0)), pile));
    }
    if ui.collection.pins.is_empty() && parts.len() == 2 {
        parts.push(
            text("Pin an album and its record stands here.")
                .key("stack-hint")
                .font(kit::type_at(12.0, 450.0))
                .color(tokens().t4)
                .wrap()
                .w_full()
                .px(3.0)
                .pt(14.0),
        );
    }
    finger.spines.borrow_mut().retain(|key, _| !key.starts_with(place) || order.iter().any(|(known, _, _)| known == key));
    *finger.order.borrow_mut() = order;
    parts
}

/// A page's name. A small record label stands beside the open one and rolls to the next.
fn word(ui: &Ui, place: &str, page: &Page) -> El {
    let t = tokens();
    let name = text(page.label).font(kit::strong(17.0)).single_line();
    let name = if page.here { name.color(t.t1) } else { name.color(t.t4).group_color(t.t1) };
    let [_, near, paper] = ui.light();
    let label = page.here.then(|| {
        el().key("label")
            .size(14.0, 14.0)
            .radius(7.0)
            .fill(near)
            .center()
            .a11y_hidden()
            .transition(Transition::none())
            .matched(format!("{place}-label"))
            .matched_in_place()
            .matched_motion(rune::Spring::from_response(0.28, 0.86))
            .child(el().size(5.0, 5.0).radius(2.5).fill(paper))
    });
    kit::opens(page.key, page.label, page.label.to_owned(), page.to.clone(), page.here)
        .w_full()
        .h(31.0)
        .radius(8.0)
        .pl(7.0)
        .gap(12.0)
        .center_y()
        .press_scale(0.985)
        .child(el().key("mark").size(22.0, 22.0).center().children(label))
        .child(name)
}

/// A long record has a thicker spine.
fn thickness(thing: &Thing) -> f32 {
    25.0 + (thing.songs.unwrap_or(12.0) / 12.0).sqrt().clamp(0.7, 3.0) * 3.0
}

/// A spine where the pointer puts it. `top` is how far down the pile it starts.
fn pushed(spine: El, out: Live<[f32; 2]>, top: f32) -> El {
    spine
        .live_offset(out.smooth_with(rune::Spring::from_response(0.2, 0.9)))
        .on_pointer_move_local(move |ui: &mut Ui, at, tx| {
            let kit = &ui.feature::<ShellState>().kit;
            if !kit.reduced.get() {
                kit.stack.moves(Some(top + at.y));
            }
            tx.live_only();
        })
        .on_hover_change(|ui: &mut Ui, on, tx| {
            if !on {
                ui.feature::<ShellState>().kit.stack.moves(None);
            }
            tx.live_only();
        })
}

/// Card in the light from above.
fn ground(on: El, tone: Color) -> El {
    on.radius(4.5).gradient(mix(tone, Color::WHITE, 0.07), mix(tone, Color::BLACK, 0.12)).center_y()
}

fn edge(on: El) -> El {
    on.border_gradient(1.0, Color::WHITE.alpha(0.26), Color::WHITE.alpha(0.06))
}

fn spine_of(ui: &Ui, thing: &Thing, width: f32) -> El {
    let height = thickness(thing);
    let tone = match &thing.art {
        Some(artwork) => kit::tone(ui, artwork).unwrap_or(tokens().blank),
        None => kit::paper_of(&thing.title),
    };
    let name = text(thing.title.clone()).font(kit::type_at(12.5, 640.0)).color(kit::ink_on(tone)).truncate().grow(1.0);
    let face = match &thing.art {
        Some(artwork) => art::picture(ui, artwork, FACE, |pixels| {
            let face = el().size(FACE, height).corners([4.5, 0.0, 0.0, 4.5]);
            match pixels {
                Some(pixels) => face.pixels_fit(&pixels, SurfaceFit::Fill),
                None => face,
            }
        }),
        None => el().key("art").size(FACE, height).center().child(icon(Icon::Note, 13.0, kit::ink_on(tone))),
    };
    // The edge of the sleeve lies over both, so that they are one thing.
    let edge = edge(el().key("edge").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(4.5)).a11y_hidden();
    let face = ground(row().key("sleeve"), tone).size(width, height).pr(9.0).gap(9.0).child(face).child(name).child(edge);
    let button = kit::opens_thing(thing).size(width, height).radius(4.5).press_scale(0.985);
    button.children(thing.plays.then(|| record(ui, height, width))).child(face)
}

/// What plays has its record half out: the same label that marks the page you are on.
fn record(ui: &Ui, height: f32, width: f32) -> El {
    let side = height - 5.0;
    let [far, near, paper] = ui.light();
    el().key("record")
        .absolute(width - side + 11.0, 2.5)
        .size(side, side)
        .radius(side / 2.0)
        .gradient(near, mix(near, far, 0.6))
        .border(1.0, Color::WHITE.alpha(0.2))
        .center()
        .a11y_hidden()
        .transition(if ui.moves() { Transition::offset(-18.0, 0.0) } else { Transition::none() })
        .transition_motion(motion::SPRING_UI, motion::SPRING_UI)
        .child(el().size(6.0, 6.0).radius(3.0).fill(paper))
}

/// The songs the listener likes: a dark sleeve with light at its end.
fn songs(ui: &Ui, page: &Page, tone: Color, width: f32) -> El {
    let [far, near, _] = if page.key == "favorites" { ui.room.light() } else { [mix(tone, Color::BLACK, 0.25), tone, tone] };
    let ground_tone = mix(mix(far, near, 0.25), tokens().bg, 0.72);
    let ink = kit::ink_on(ground_tone);
    let sign = if page.icon == Icon::Star { Icon::StarFilled } else { page.icon };
    let count = ui.collection.favorites.len();
    let count =
        (page.key == "favorites" && count > 0).then(|| text(count.to_string()).font(kit::type_at(11.5, 600.0)).color(ink).single_line());
    let light = el()
        .key("face")
        .size(FACE, 28.0)
        .corners([4.5, 0.0, 0.0, 4.5])
        .linear_gradient(2.4, [(0.0, near), (1.0, far)])
        .center()
        .child(icon(sign, 14.0, kit::ink_on(mix(near, far, 0.5))));
    let button = kit::opens(page.key, page.label, page.label.to_owned(), page.to.clone(), page.here).size(width, 28.0).press_scale(0.985);
    edge(ground(button, ground_tone))
        .pr(9.0)
        .gap(9.0)
        .child(light)
        .child(text(page.label).font(kit::type_at(12.5, 640.0)).color(ink).truncate().grow(1.0))
        .children(count)
}

/// The rail has the covers themselves, one over the edge of the next.
fn rail(ui: &Ui, place: &'static str) -> Vec<El> {
    let service = ui.service();
    let [mut pages, library] = kit::pages(ui, service);
    pages.extend(library);
    pages.push(kit::favourites(ui));
    let pages = col().key("rail-pages").w_full().items_center().gap(2.0).children(pages.iter().map(|page| kit::rail_page(ui, place, page)));
    let things: Vec<Thing> = kit::pins(ui).into_iter().chain(kit::recent(ui, service)).chain(kit::playlists(ui, service)).collect();
    let pile = things.iter().enumerate().map(|(at, thing)| {
        kit::opens_thing(thing)
            .size(44.0, 44.0)
            .radius(7.0)
            .mt(if at == 0 { 0.0 } else { -18.0 })
            .offset(if thing.here { 5.0 } else { 0.0 }, 0.0)
            .offset_motion(motion::SPRING_UI)
            .press_scale(0.97)
            .hover_brightness(1.12)
            .shadow(-2.0, 6.0, Color::BLACK.alpha(0.6))
            .children(thing.plays.then(|| record(ui, 26.0, 44.0)))
            .child(kit::cover(ui, thing, 44.0, 7.0))
    });
    let pile = col().key("rail-pile").w_full().items_center().pt(14.0).children(pile);
    let all = kit::all_playlists(ui).map(|page| kit::rail_page(ui, place, &page).mt(8.0));
    vec![pages, pile, col().key("rail-all").w_full().items_center().children(all)]
}
