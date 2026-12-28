//! Spaces: each service is a place of its own. They lie side by side, and two fingers sideways, or
//! a service's tile at the foot, go from one to the next. A place has its pages in a grid, then
//! covers, then its playlists.

use std::cell::Cell;

use cadence_ui::services::{Account, SERVICES, Service};
use cadence_ui::{Ui, tokens};
use cadence_widgets::{motion, service_tile, track_row};
use rune::{Anim, Color, Cursor, El, GesturePhase, Live, Transition, Tx, WheelEvent, col, el, row, text};

use super::kit::{self, Page, Thing};
use super::{SECTION_LIBRARY, SECTION_PINS, SECTION_PLAYLISTS, sign_in_footer, top_pad};
use crate::ShellState;
use crate::switcher;

const PAD: f32 = 10.0;
const GAP: f32 = 6.0;
const DOCK_H: f32 = 58.0;

/// Which way two fingers are going, once they have said so.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Along,
    Across,
}

/// The row of places and how far it is moved, in the sidebar and in Now Playing's drawer.
#[derive(Default)]
pub struct Track {
    at: [Strip; 2],
    way: Option<Way>,
    moved: [f32; 2],
    last: f32,
}

struct Strip {
    offset: Live<[f32; 2]>,
    /// The place it rests at and the width that was for.
    seen: Cell<Option<(usize, f32)>>,
    /// The neighbours that have been on their way in or out, and are kept.
    near: Cell<[bool; SERVICES.len()]>,
}

impl Default for Strip {
    fn default() -> Self {
        Self { offset: Live::new([0.0, 0.0]), seen: Cell::default(), near: Cell::default() }
    }
}

fn slot(place: &str) -> usize {
    usize::from(place == "drawer")
}

fn index(ui: &Ui) -> usize {
    SERVICES.iter().position(|service| service.platform == ui.player.platform).unwrap_or(SERVICES.len() - 1)
}

pub fn body(ui: &Ui, place: &'static str, width: f32, height: f32, moves: bool) -> Vec<El> {
    let narrow = width < 100.0;
    let here = index(ui);
    let strip = &ui.feature::<ShellState>().kit.spaces.at[slot(place)];
    let rest = [-(here as f32) * width, 0.0];
    match strip.seen.replace(Some((here, width))) {
        Some((was, w)) if w == width && was != here && moves => {
            let mut near = strip.near.get();
            near[was] = true;
            strip.near.set(near);
            strip.offset.set(rest);
        }
        Some((was, w)) if w == width && was == here => {}
        _ => {
            strip.offset.snap(rest);
        }
    }
    let near = strip.near.get();
    let dock = if narrow { None } else { Some(dock(ui, place)) };
    let places_h = height - if narrow { 0.0 } else { DOCK_H };
    let places = SERVICES.iter().enumerate().filter(|(at, _)| *at == here || near[*at]).map(|(at, service)| {
        let space = space(ui, service, place, at == here, narrow, width, moves);
        let space = space.key(format!("space-{}", service.key)).absolute(at as f32 * width, 0.0).size(width, places_h);
        if at == here { space } else { space.inert().a11y_hidden() }
    });
    let track = el()
        .key("spaces-track")
        .absolute(0.0, 0.0)
        .size(width, places_h)
        .live_offset(strip.offset.smooth_with(if moves { Anim::from(rune::Spring::from_response(0.34, 0.95)) } else { Anim::INSTANT }))
        .children(places);
    let window = el()
        .key("spaces")
        .size(width, places_h)
        .clip_fade_x_linear(6.0, 6.0)
        .child(track)
        .on_wheel(move |ui: &mut Ui, wheel, tx| swipe(ui, &wheel, tx, slot(place), width));
    std::iter::once(window).chain(dock).collect()
}

/// Two fingers sideways carry the places along, and letting go lands on one.
fn swipe(ui: &mut Ui, wheel: &WheelEvent, tx: &mut Tx, slot: usize, width: f32) -> bool {
    let here = index(ui);
    let state = &mut ui.feature_mut::<ShellState>().kit.spaces;
    // A sideways swipe coasts on after it has landed.
    if wheel.momentum || !wheel.precise {
        return wheel.momentum && state.way == Some(Way::Along);
    }
    if wheel.phase == GesturePhase::Began {
        (state.way, state.moved, state.last) = (None, [0.0; 2], 0.0);
    }
    state.moved[0] += wheel.dx;
    state.moved[1] += wheel.dy;
    let mut starts = false;
    let along = state.moved[0].abs() > state.moved[1].abs();
    if state.way.is_none() && state.moved != [0.0; 2] {
        // Whoever takes the first step has the whole gesture, so it is claimed there and then.
        state.way = Some(if along { Way::Along } else { Way::Across });
        starts = along;
    } else if state.way == Some(Way::Along) && !along && state.moved[0].hypot(state.moved[1]) < 12.0 {
        // It only began a little askew: it is a scroll after all.
        state.way = Some(Way::Across);
        state.at[slot].offset.set([-(here as f32) * width, 0.0]);
        tx.release_wheel_owner();
        return true;
    }
    if state.way != Some(Way::Along) {
        return false;
    }
    if wheel.dx != 0.0 {
        state.last = wheel.dx;
    }
    let strip = &state.at[slot];
    if starts {
        strip.near.set([true; SERVICES.len()]);
    }
    let rest = -(here as f32) * width;
    let least = -((SERVICES.len() - 1) as f32) * width;
    let ended = wheel.phase == GesturePhase::Ended;
    if ended {
        let far = state.moved[0].abs() > width * 0.3 || state.last.abs() > 7.0 && state.last.signum() == state.moved[0].signum();
        let to = here as i32 - if far && !wheel.cancelled { state.moved[0].signum() as i32 } else { 0 };
        if let Some(service) = usize::try_from(to).ok().filter(|to| *to != here).and_then(|to| SERVICES.get(to)) {
            tx.haptic(rune::Haptic::Selection);
            ui.open_service(service.platform, tx);
            return true;
        }
        strip.offset.set([rest, 0.0]);
        tx.live_only();
        return true;
    }
    // Past the first and the last the strip gives, ever less.
    let to = rest + state.moved[0].clamp(-width, width);
    let past = if to > 0.0 { to } else { (to - least).min(0.0) };
    let give = past.signum() * 46.0 * (1.0 - (-past.abs() / 90.0).exp());
    strip.offset.snap([to - past + if past == 0.0 { 0.0 } else { give }, 0.0]);
    if !starts {
        tx.live_only();
    }
    true
}

fn space(ui: &Ui, service: &'static Service, place: &'static str, here: bool, narrow: bool, width: f32, moves: bool) -> El {
    let head = if here { switcher::headline(ui, place, narrow, moves) } else { switcher::name_only(ui, service, narrow) };
    let top = col()
        .key("spaces-top")
        .w_full()
        .window_drag()
        .pt(if narrow { top_pad(ui, true) } else { 54.0 })
        .px(if narrow { 8.0 } else { PAD })
        .child(head.no_window_drag());
    let account = service.account(ui);
    let foot = service.route.filter(|_| matches!(account, Account::SignedOut | Account::SigningIn)).map(|route| {
        let foot = sign_in_footer(service, route, account == Account::SigningIn, narrow);
        if narrow { foot } else { foot.pb(4.0) }
    });
    // Each place has a plate of its own, or it would glide over from the place before.
    let own = format!("{place}-{}", service.key);
    let body = if narrow { rail(ui, service, &own) } else { wide(ui, service, &own, width) };
    let scroller = if here {
        kit::scroller(ui, service.platform, body).px(if narrow { 8.0 } else { PAD }).pt(8.0).pb(24.0)
    } else {
        // Only to be seen on the way in. Its rows get their names and keys once it is open.
        col()
            .key("away")
            .grow(1.0)
            .min_h(0.0)
            .clip_fade_linear(0.0, 8.0, 0.0, 32.0)
            .px(if narrow { 8.0 } else { PAD })
            .pt(8.0)
            .children(body)
    };
    col().child(top).child(scroller).children(foot)
}

fn wide(ui: &Ui, service: &'static Service, place: &str, width: f32) -> Vec<El> {
    let [mut music, library] = kit::pages(ui, service);
    let inner = width - 2.0 * PAD;
    let side = (inner - 2.0 * GAP) / 3.0;
    music.extend(library);
    music.push(kit::favourites(ui));
    let mut parts =
        vec![grid(music.iter().map(|page| page_tile(ui, place, page, side)).collect()).key("side-section-Pages").label("Pages")];
    let pins = kit::pins(ui);
    if !pins.is_empty() {
        let head = kit::head(ui, SECTION_PINS, "Pins", 3.0, None).mt(10.0);
        parts.push(kit::group(ui, SECTION_PINS, "Pins", Some(head), grid(pins.iter().map(|pin| cover_tile(ui, pin, side)).collect())));
    } else {
        // Three empty sleeves say what the room is for.
        let sleeves =
            (0..3).map(|at| el().key(format!("sleeve-{at}")).size(side, side).radius(11.0).border(1.0, tokens().hair_soft)).collect();
        parts.push(col().key("spaces-hint").w_full().pt(18.0).gap(10.0).child(grid(sleeves).a11y_hidden()).child(
            text("Pin an album and its cover goes here.").font(kit::type_at(12.0, 450.0)).color(tokens().t4).wrap().w_full().px(3.0),
        ));
    }
    let recent = kit::recent(ui, service);
    if !recent.is_empty() {
        let head = kit::head(ui, SECTION_LIBRARY, "Recent", 3.0, None).mt(10.0);
        parts.push(kit::group(
            ui,
            SECTION_LIBRARY,
            "Recent",
            Some(head),
            grid(recent.iter().map(|one| cover_tile(ui, one, side)).collect()),
        ));
    }
    let lists = kit::playlists(ui, service);
    let open = service.platform == ui.player.platform;
    let all = kit::all_playlists(ui).filter(|_| open);
    if !lists.is_empty() || open && kit::waits_for_playlists(ui) {
        let head = kit::head(ui, SECTION_PLAYLISTS, "Playlists", 3.0, None).mt(10.0);
        let mut rows = col().gap(1.0).children(lists.iter().map(|list| list_row(ui, place, list)));
        if open && kit::waits_for_playlists(ui) {
            rows = rows.children((0..2).map(|at| {
                row()
                    .key(format!("waiting-{at}"))
                    .h(38.0)
                    .pl(6.0)
                    .gap(10.0)
                    .center_y()
                    .a11y_hidden()
                    .child(el().size(28.0, 28.0).radius(6.0).fill(tokens().well))
                    .child(el().size([104.0, 76.0][at], 8.0).radius(4.0).fill(tokens().well))
            }));
        }
        let rows = rows.children(all.map(|page| {
            let button = kit::opens(page.key, page.label, page.label.to_owned(), page.to.clone(), page.here)
                .w_full()
                .h(32.0)
                .radius(9.0)
                .pl(10.0)
                .center_y();
            let button = if page.here { button.child(kit::plate(place, 9.0)) } else { button.hover_fill(tokens().well) };
            button.child(text(page.label).font(kit::type_at(12.5, 600.0)).color(tokens().t3).group_color(tokens().t1).single_line())
        }));
        parts.push(kit::group(ui, SECTION_PLAYLISTS, "Playlists", Some(head), rows));
    }
    parts
}

fn grid(tiles: Vec<El>) -> El {
    let mut tiles = tiles.into_iter();
    let mut lines = Vec::new();
    loop {
        let line: Vec<El> = tiles.by_ref().take(3).collect();
        if line.is_empty() {
            return col().w_full().gap(GAP).children(lines);
        }
        lines.push(row().key(format!("line-{}", lines.len())).gap(GAP).transition(Transition::none()).children(line));
    }
}

/// A page: its sign over its name.
fn page_tile(ui: &Ui, place: &str, page: &Page, side: f32) -> El {
    let t = tokens();
    let button = kit::opens(page.key, page.label, page.label.to_owned(), page.to.clone(), page.here)
        .size(side, 52.0)
        .radius(13.0)
        .continuous_corners()
        .center()
        .press_scale(0.95);
    let button = if page.here { button.child(kit::plate(place, 13.0)) } else { button.hover_fill(t.well) };
    let ink = if page.here { ui.accent() } else { t.t2 };
    let name = text(page.short).font(kit::type_at(10.5, if page.here { 650.0 } else { 560.0 })).single_line();
    let name = if page.here { name.color(t.t1) } else { name.color(t.t3).group_color(t.t1) };
    button.child(col().key("face").center().items_center().gap(4.0).child(kit::sign(page.icon, page.here, 20.0, ink)).child(name))
}

/// A cover to press. Its name is in its tip.
fn cover_tile(ui: &Ui, thing: &Thing, side: f32) -> El {
    let radius = 11.0;
    let mut button = kit::opens_thing(thing)
        .size(side, side)
        .radius(radius)
        .press_scale(0.95)
        .hover_scale(1.045)
        .hover_motion(motion::SPRING_UI, motion::SPRING_UI)
        .transition(if ui.moves() { Transition::scale(0.8).combined(Transition::opacity()) } else { Transition::none() })
        .child(kit::cover(ui, thing, side, radius));
    if thing.plays {
        let bars = track_row::now_bars(true, Color::WHITE);
        let shade =
            el().key("plays").pin(Some(5.0), None, None, Some(5.0)).size(26.0, 20.0).radius(7.0).fill(Color::BLACK.alpha(0.62)).center();
        button = button.child(shade.child(bars));
    }
    if thing.here {
        // A ring with the sidebar's black between it and the cover, as wide as the cover's rim is not.
        button = button.child(
            el().key("here")
                .pin(Some(-3.0), Some(-3.0), Some(-3.0), Some(-3.0))
                .radius(radius + 3.0)
                .border(1.75, tokens().t1)
                .a11y_hidden(),
        );
    }
    button
}

fn list_row(ui: &Ui, place: &str, thing: &Thing) -> El {
    let t = tokens();
    let button = kit::opens_thing(thing).w_full().h(38.0).radius(10.0).pl(5.0).pr(10.0).gap(10.0).center_y().press_scale(0.985);
    let button = if thing.here { button.child(kit::plate(place, 10.0)) } else { button.hover_fill(t.well) };
    let name = text(thing.title.clone()).font(kit::type_at(13.0, if thing.here { 620.0 } else { 520.0 })).truncate().grow(1.0);
    let name = if thing.here { name.color(t.t1) } else { name.color(t.t2).group_color(t.t1) };
    button.child(kit::cover(ui, thing, 28.0, 7.0)).child(name).children(thing.plays.then(|| track_row::now_bars(true, ui.accent())))
}

fn rail(ui: &Ui, service: &'static Service, place: &str) -> Vec<El> {
    let [mut pages, library] = kit::pages(ui, service);
    pages.extend(library);
    pages.push(kit::favourites(ui));
    let pages = col().key("rail-pages").w_full().items_center().gap(2.0).children(pages.iter().map(|page| kit::rail_page(ui, place, page)));
    let covers: Vec<Thing> = kit::pins(ui).into_iter().chain(kit::recent(ui, service)).chain(kit::playlists(ui, service)).collect();
    let covers =
        col().key("rail-covers").w_full().items_center().pt(12.0).gap(8.0).children(covers.iter().map(|thing| cover_tile(ui, thing, 40.0)));
    vec![pages, covers]
}

/// The services, one step from anywhere. The open one is the large one.
fn dock(ui: &Ui, place: &'static str) -> El {
    let tiles = SERVICES.iter().map(|service| {
        let here = service.platform == ui.player.platform;
        let state = kit::trouble(service.account(ui)).unwrap_or("Ready");
        let tile = el()
            .key("mark")
            .scale(if here { 1.0 } else { 0.78 })
            .scale_motion(motion::SPRING_UI)
            .child(service_tile(service, 28.0))
            .children(switcher::wants_account(service.account(ui)));
        let tile = if here { tile } else { tile.group_opacity(0.5, 1.0).group_motion(motion::CONTROL, motion::CONTROL) };
        el().key(format!("dock-{}-{}", place, service.key))
            .role("button")
            .label(format!("Go to {}", service.name))
            .help(if here { service.name.to_owned() } else { format!("{}: {}", service.name, state.to_lowercase()) })
            .checked(here)
            .focusable(true)
            .keyboard_focus_only()
            .cursor(Cursor::Pointer)
            .size(44.0, 40.0)
            .radius(12.0)
            .center()
            .hover_group()
            .press_scale(0.92)
            .press_motion(motion::PRESS, motion::PRESS)
            .focus_ring(2.0, 0.0, tokens().focus_ring)
            .child(tile)
            .on_press(move |ui: &mut Ui, tx: &mut Tx| {
                if ui.player.platform != service.platform {
                    ui.open_service(service.platform, tx);
                }
            })
    });
    row().key("spaces-dock").role("group").label("Music services").w_full().h(DOCK_H).pb(8.0).center().center_y().gap(2.0).children(tiles)
}
