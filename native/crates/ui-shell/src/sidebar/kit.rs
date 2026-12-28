//! What the sidebar styles share: the pages, pins, visits and playlists they show, and the parts
//! that behave the same in all of them. Keys, names and roles are those of the Classic sidebar, so
//! that nothing outside has to know which style is on.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

use cadence_protocol::{ArtworkRef, CatalogContainer, OriginKind, PlatformId, PlaybackStatus};
use cadence_ui::color::{color, mix, oklab};
use cadence_ui::services::{Account, Service};
use cadence_ui::{CatalogCache, LibraryTab, Location, Ui, tokens};
use cadence_widgets::{Icon, art, icon, motion};
use rune::{Color, Current, Cursor, Curve, Easing, El, TextStyle, Transition, Tx, col, el, row, text};

use super::{go_page, liked_songs};
use crate::ShellState;

/// How many pages opened lately are kept, over all services.
const VISITS: usize = 24;
/// And how many a sidebar shows.
pub const RECENT: usize = 6;
const TONES: usize = 512;

/// An album or a playlist the listener opened, and in which account.
struct Visit {
    platform: PlatformId,
    account: Option<String>,
    to: Location,
}

/// The playlists a service had when it was last open, for its neighbours to show beside theirs.
pub struct Remembered {
    account: String,
    pub playlists: Vec<Arc<CatalogContainer>>,
}

#[derive(Default)]
pub struct Kit {
    visits: Vec<Visit>,
    remembered: HashMap<PlatformId, Remembered>,
    tones: RefCell<HashMap<String, Color>>,
    pub reduced: Cell<bool>,
    pub spaces: super::spaces::Track,
    pub stack: super::stack::Finger,
}

/// Remember an album or playlist that was opened. One that is in the list keeps its place, so that
/// nothing moves away under the pointer that opened it.
pub fn visited(ui: &mut Ui, _: &mut Tx) {
    let to = ui.nav.location().clone();
    if !matches!(to, Location::Album(_) | Location::Detail(_)) {
        return;
    }
    let platform = ui.nav.platform();
    let account = account_of(ui, platform);
    let visits = &mut ui.feature_mut::<ShellState>().kit.visits;
    if visits.iter().any(|visit| visit.platform == platform && visit.account == account && visit.to.same_page(&to)) {
        return;
    }
    visits.insert(0, Visit { platform, account, to });
    visits.truncate(VISITS);
}

fn account_of(ui: &Ui, platform: PlatformId) -> Option<String> {
    cadence_ui::services::service(platform).route.map(|route| CatalogCache::account_bucket(ui, route))
}

/// Keep the open service's playlists for when it is a neighbour.
pub fn remember_playlists(ui: &mut Ui) {
    let platform = ui.player.platform;
    let Some(account) = account_of(ui, platform) else { return };
    let state = ui.feature::<ShellState>();
    if !state.playlists_loaded || state.playlists_of.is_none_or(|route| route.provider() != platform) {
        return;
    }
    let known = state.kit.remembered.get(&platform);
    if known.is_some_and(|known| known.account == account && known.playlists == state.playlists) {
        return;
    }
    let playlists = state.playlists.clone();
    ui.feature_mut::<ShellState>().kit.remembered.insert(platform, Remembered { account, playlists });
}

/// A page every service has, or that this one has.
pub struct Page {
    pub key: &'static str,
    pub label: &'static str,
    /// The label where there is no room for the whole one.
    pub short: &'static str,
    pub icon: Icon,
    pub to: Location,
    pub here: bool,
}

/// The service's own pages, then those of the listener's library.
pub fn pages(ui: &Ui, service: &'static Service) -> [Vec<Page>; 2] {
    let open = service.platform == ui.player.platform;
    let page = |key, label, short, icon, to: Location| {
        let here = open && to.same_page(ui.nav.location());
        Page { key, label, short, icon, to, here }
    };
    let mut music = vec![page("home", service.home, service.home.trim_end_matches(" Now"), Icon::Home, Location::Home)];
    music.extend(service.browse.map(|label| page("browse", label, label, Icon::Browse, Location::Browse)));
    music.extend(service.radio.map(|label| page("radio", label, label, Icon::Radio, Location::Radio)));
    let mut library = Vec::new();
    if let (Some(route), Some((id, title))) = (service.route, service.liked) {
        let to = Location::Detail(Arc::new(liked_songs(service, route, id, title)));
        library.push(page("liked", title, "Liked", Icon::ThumbUp, to));
    }
    library.push(page("songs", "Songs", "Songs", Icon::Song, Location::library(LibraryTab::Songs)));
    library.push(page("albums", "Albums", "Albums", Icon::Albums, Location::library(LibraryTab::Albums)));
    library.push(page("artists", "Artists", "Artists", Icon::Artist, Location::library(LibraryTab::Artists)));
    library.push(page("sources", "Sources", "Sources", Icon::Sources, Location::Sources));
    [music, library]
}

pub fn favourites(ui: &Ui) -> Page {
    Page {
        key: "favorites",
        label: "Favourite Songs",
        short: "Favourites",
        icon: Icon::Star,
        to: Location::Favorites,
        here: matches!(ui.nav.location(), Location::Favorites),
    }
}

/// The page with every playlist, where a service has more than the sidebar lists.
pub fn all_playlists(ui: &Ui) -> Option<Page> {
    let to = Location::library(LibraryTab::Playlists);
    ui.feature::<ShellState>().playlists_more.then(|| Page {
        key: "all-playlists",
        label: "All Playlists",
        short: "All",
        icon: Icon::Queue,
        here: to.same_page(ui.nav.location()),
        to,
    })
}

/// An album or a playlist: something with a cover.
pub struct Thing {
    /// Without the `side-row-` every row starts with.
    pub key: String,
    pub title: String,
    pub by: Option<String>,
    pub art: Option<ArtworkRef>,
    pub to: Location,
    pub here: bool,
    /// The song that is on was started from it.
    pub plays: bool,
    pub songs: Option<f32>,
}

impl Thing {
    fn new(ui: &Ui, prefix: &str, to: &Location) -> Option<Self> {
        let sounding = ui.player.snapshot.status == PlaybackStatus::Playing;
        let here = to.same_page(ui.nav.location());
        Some(match to {
            Location::Album(album) => Self {
                key: format!("{prefix}-{}", album.id),
                title: album.title.clone(),
                by: Some(album.artist.clone()),
                art: album.artwork.clone(),
                here,
                plays: sounding && ui.playing_from(OriginKind::Album, &album.id),
                songs: Some(album.track_count as f32),
                to: to.clone(),
            },
            Location::Detail(list) => Self {
                key: format!("{prefix}-{}", list.id),
                title: list.title.clone(),
                by: list.subtitle.clone(),
                art: list.artwork.clone(),
                here,
                plays: sounding
                    && [OriginKind::Playlist, OriginKind::Album, OriginKind::Provider]
                        .into_iter()
                        .any(|kind| ui.playing_from(kind, &list.id)),
                songs: list.item_count.map(|count| count as f32),
                to: to.clone(),
            },
            _ => return None,
        })
    }

    pub fn help(&self) -> String {
        match &self.by {
            Some(by) if !by.is_empty() => format!("{}, {by}", self.title),
            _ => self.title.clone(),
        }
    }
}

pub fn pins(ui: &Ui) -> Vec<Thing> {
    ui.collection.pins.iter().filter_map(|album| Thing::new(ui, "pin", &Location::Album(album.clone()))).collect()
}

/// The playlists of `service`: what it has now if it is open, else what it had.
pub fn playlists(ui: &Ui, service: &Service) -> Vec<Thing> {
    let state = ui.feature::<ShellState>();
    let list = if service.platform == ui.player.platform {
        &state.playlists
    } else {
        match state.kit.remembered.get(&service.platform) {
            Some(known)
                if service.account(ui) == Account::SignedIn && account_of(ui, service.platform).as_ref() == Some(&known.account) =>
            {
                &known.playlists
            }
            _ => return Vec::new(),
        }
    };
    // The songs the listener liked have their own page above.
    list.iter()
        .filter(|list| service.liked.is_none_or(|(id, _)| list.id != id))
        .filter_map(|list| Thing::new(ui, "playlist", &Location::Detail(list.clone())))
        .collect()
}

/// What was opened lately in `service` and is not in its sidebar anyway.
pub fn recent(ui: &Ui, service: &Service) -> Vec<Thing> {
    let state = ui.feature::<ShellState>();
    let account = account_of(ui, service.platform);
    if service.route.is_some() && service.account(ui) != Account::SignedIn {
        return Vec::new();
    }
    let shown = |to: &Location| match to {
        Location::Album(album) => ui.collection.is_pinned(&album.id),
        Location::Detail(list) => {
            service.liked.is_some_and(|(id, _)| list.id == id) || state.playlists.iter().any(|playlist| playlist.id == list.id)
        }
        _ => true,
    };
    state
        .kit
        .visits
        .iter()
        .filter(|visit| visit.platform == service.platform && visit.account == account && !shown(&visit.to))
        .filter_map(|visit| Thing::new(ui, "recent", &visit.to))
        .take(RECENT)
        .collect()
}

/// The open service's playlists are on their way and there is nothing to show yet.
pub fn waits_for_playlists(ui: &Ui) -> bool {
    let state = ui.feature::<ShellState>();
    state.playlists_inflight && state.playlists.is_empty()
}

/// What to say of an account, where there is something to say.
pub fn trouble(account: Account) -> Option<&'static str> {
    match account {
        Account::NotNeeded | Account::SignedIn => None,
        Account::SignedOut => Some("Not signed in"),
        Account::SigningIn => Some("Waiting for sign-in…"),
        Account::Unknown => Some("Unavailable"),
    }
}

// --- parts ---------------------------------------------------------------------

pub fn type_at(size: f32, weight: f32) -> TextStyle {
    TextStyle { line_height: (size * 1.4).round(), tracking: -0.003 * size, ..TextStyle::new(size, weight) }
}

/// Names that lead: the open service, and the words of Stack.
pub fn strong(size: f32) -> TextStyle {
    TextStyle { line_height: (size * 1.25).round(), tracking: -0.024 * size, ..TextStyle::new(size, 720.0) }
}

/// A button that opens a page: how it is found, named, pressed and focused. The caller gives it its
/// size, corners and look.
pub fn opens(key: &str, label: &str, help: String, to: Location, here: bool) -> El {
    let button = row()
        .key(format!("side-row-{key}"))
        .role("button")
        .label(label.to_owned())
        .help(help)
        .focusable(true)
        .keyboard_focus_only()
        .cursor(Cursor::Pointer)
        .press_motion(motion::PRESS, motion::PRESS)
        .transition(Transition::none())
        .focus_ring(2.0, 2.0, tokens().focus_ring)
        .hover_group()
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| go_page(ui, to.clone(), tx));
    if here { button.current(Current::Page) } else { button }
}

/// [`opens`] for an album or a playlist, which is fetched once the pointer is on it.
pub fn opens_thing(thing: &Thing) -> El {
    let button = opens(&thing.key, &thing.title, thing.help(), thing.to.clone(), thing.here);
    match &thing.to {
        Location::Detail(list) => {
            let list = list.clone();
            button.on_hover(move |ui: &mut Ui| CatalogCache::hover_container(ui, &list))
        }
        _ => button,
    }
}

/// The plate under where you are. There is one, and it glides from row to row.
pub fn plate(place: &str, radius: f32) -> El {
    el().key("plate")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(radius)
        .fill(Color::WHITE.alpha(0.115))
        .a11y_hidden()
        .transition(Transition::none())
        .matched(format!("{place}-plate"))
        .matched_in_place()
        .matched_motion(rune::Spring::from_response(0.24, 0.92))
}

/// The outline of an icon, or the whole of it for where you are.
pub fn sign(which: Icon, here: bool, size: f32, ink: Color) -> El {
    let whole = match which {
        _ if !here => None,
        Icon::Home => Some(&HOME),
        Icon::Browse => Some(&BROWSE),
        Icon::Radio => Some(&RADIO),
        Icon::Song => Some(&SONG),
        Icon::Albums => Some(&ALBUMS),
        Icon::Artist => Some(&ARTISTS),
        Icon::ThumbUp => Some(&THUMB),
        Icon::Star => Some(Icon::StarFilled.source()),
        _ => None,
    };
    match whole {
        Some(whole) => rune::icon(whole, size).color(ink),
        None => icon(which, size, ink),
    }
}

macro_rules! whole {
    ($name:ident, $body:expr) => {
        static $name: rune::Icon = rune::Icon { name: concat!("whole-", stringify!($name)), view: 24.0, body: $body };
    };
}
whole!(
    HOME,
    r#"<path fill-rule="evenodd" d="M4 10.2 12 4l8 6.2V19a1 1 0 0 1-1 1h-4.5v-5h-5v5H5a1 1 0 0 1-1-1v-8.8Z" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" fill="currentColor"/>"#
);
whole!(
    BROWSE,
    r#"<path fill-rule="evenodd" d="M12 2.7a9.3 9.3 0 1 0 0 18.6 9.3 9.3 0 0 0 0-18.6Zm4.3 5L13.8 13.8 7.7 16.3 10.2 10.2 16.3 7.7Z" fill="currentColor"/>"#
);
whole!(
    RADIO,
    r#"<path d="m5.4 9 11-4.4" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/><path fill-rule="evenodd" d="M6 8.1h12a2.9 2.9 0 0 1 2.9 2.9v6a2.9 2.9 0 0 1-2.9 2.9H6A2.9 2.9 0 0 1 3.1 17v-6A2.9 2.9 0 0 1 6 8.1Zm2.6 4a2 2 0 1 0 0 4 2 2 0 0 0 0-4Zm5 .4v1.6h4.2v-1.6Zm0 3v1.6h4.2v-1.6Z" fill="currentColor"/>"#
);
whole!(
    SONG,
    r#"<path d="M9 17.5V6l10-2v11.5" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" fill="none"/><path d="M9 6l10-2v3.6L9 9.6Z" fill="currentColor"/><circle cx="6.5" cy="17.5" r="3.4" fill="currentColor"/><circle cx="16.5" cy="15.5" r="3.4" fill="currentColor"/>"#
);
whole!(
    ALBUMS,
    r#"<rect x="3.1" y="7.1" width="17.8" height="13.8" rx="3" fill="currentColor"/><path d="M6.5 4.6h11M9 2.2h6" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/>"#
);
whole!(
    ARTISTS,
    r#"<circle cx="9" cy="8.5" r="4.3" fill="currentColor"/><path d="M2.1 19.6c.6-3.6 3.4-5.8 6.9-5.8s6.3 2.2 6.9 5.8c.1.5-.3.9-.8.9H2.9c-.5 0-.9-.4-.8-.9Z" fill="currentColor"/><circle cx="17" cy="9.5" r="3.2" fill="currentColor"/><path d="M17.2 14c2.6 0 4.4 1.6 4.8 4.2.1.5-.3.9-.8.9h-3.6c-.3-1.9-1-3.5-2.2-4.7.5-.3 1.1-.4 1.8-.4Z" fill="currentColor"/>"#
);
whole!(
    THUMB,
    r#"<rect x="2.1" y="9.6" width="4" height="11.8" rx="1.5" fill="currentColor"/><path d="M7.7 10.7l3.2-7.3a2.3 2.3 0 0 1 2.9 2.9l-1 3.2h6a2 2 0 0 1 2 2.4l-1.3 7a2 2 0 0 1-2 1.6H7.7Z" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" fill="currentColor"/>"#
);

/// A cover, or a plain sleeve with the first letter of the name for what has none.
pub fn cover(ui: &Ui, thing: &Thing, side: f32, radius: f32) -> El {
    match &thing.art {
        Some(artwork) => art::artwork(ui, Some(artwork), side, radius),
        None => {
            let tone = paper_of(&thing.title);
            el().key("art")
                .size(side, side)
                .radius(radius)
                .fill(tone)
                .border(1.0, Color::WHITE.alpha(0.11))
                .center()
                .child(text(letter(&thing.title)).font(type_at((side * 0.46).round(), 720.0)).color(ink_on(tone)).single_line())
        }
    }
}

fn letter(title: &str) -> String {
    title.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "♪".into())
}

/// The sleeve of a list without a cover: one of a few deep papers, always the same for a name.
pub fn paper_of(title: &str) -> Color {
    const PAPERS: [[u8; 3]; 7] = [[122, 46, 52], [150, 84, 38], [84, 92, 46], [36, 96, 88], [44, 78, 124], [92, 62, 128], [134, 56, 96]];
    let sum = title.bytes().fold(7_u32, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte.into()));
    color(PAPERS[sum as usize % PAPERS.len()])
}

fn brightness(c: Color) -> f32 {
    0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b
}

/// Black or white, whichever reads better. The better one always has 4.5:1.
pub fn ink_on(ground: Color) -> Color {
    let y = brightness(ground);
    if 1.05 / (y + 0.05) >= (y + 0.05) / 0.052 { Color::WHITE } else { color([12, 11, 14]) }
}

/// The colour a cover has from across the room, once the cover is there.
pub fn tone(ui: &Ui, artwork: &ArtworkRef) -> Option<Color> {
    let tones = &ui.feature::<ShellState>().kit.tones;
    if let Some(known) = tones.borrow().get(&artwork.url) {
        return Some(*known);
    }
    let found = art::cover_pixels(ui, artwork, 32.0)?.with_rgba(|_, _, rgba| main_colour(rgba))??;
    let mut tones = tones.borrow_mut();
    if tones.len() >= TONES {
        tones.clear();
    }
    tones.insert(artwork.url.clone(), found);
    Some(found)
}

/// The colour with the most room on a cover. A real colour wins over a larger grey, as it does in memory.
fn main_colour(rgba: &[u8]) -> Option<Color> {
    const HUES: usize = 12;
    let mut bins = [[0.0_f32; 5]; (HUES + 1) * 4];
    let pixels = rgba.as_chunks::<4>().0;
    for px in pixels.iter().step_by((pixels.len() / 4096).max(1)).filter(|px| px[3] > 127) {
        let [l, a, b] = oklab(color([px[0], px[1], px[2]]));
        let chroma = a.hypot(b);
        let level = ((l * 4.0) as usize).min(3);
        let hue = if chroma < 0.04 { HUES } else { ((b.atan2(a) / std::f32::consts::TAU).rem_euclid(1.0) * HUES as f32) as usize % HUES };
        let weight = if hue == HUES { 1.0 } else { 1.2 + 9.0 * chroma * (l * (1.1 - l) * 4.0).clamp(0.0, 1.0) };
        let bin = &mut bins[hue * 4 + level];
        for (sum, v) in bin.iter_mut().zip([1.0, f32::from(px[0]), f32::from(px[1]), f32::from(px[2]), 1.0]) {
            *sum += v * weight;
        }
    }
    let best = bins.iter().max_by(|a, b| a[4].total_cmp(&b[4])).filter(|bin| bin[0] > 0.0)?;
    let [r, g, b] = [1, 2, 3].map(|at| (best[at] / best[0]).round() as u8);
    let found = color([r, g, b]);
    let l = oklab(found)[0];
    // Paper white glares beside black, and black needs an end.
    Some(if l > 0.9 {
        mix(found, Color::BLACK, 0.07)
    } else if l < 0.22 {
        mix(found, color([58, 56, 64]), 0.45)
    } else {
        found
    })
}

/// The name over a group, which opens and shuts it. It starts `x` points in, over what it names, and
/// `end` stands at its right.
pub fn head(ui: &Ui, id: usize, title: &'static str, x: f32, end: Option<El>) -> El {
    let closed = ui.feature::<ShellState>().closed[id];
    let chevron = el().key("chevron").size(12.0, 12.0).center().child(
        icon(Icon::ChevronDown, 11.0, tokens().t3)
            .rotate(if closed { -std::f32::consts::FRAC_PI_2 } else { 0.0 })
            .rotate_motion(Curve::tween(0.16, Easing::EASE_OUT)),
    );
    // Under the pointer it says that it shuts. Shut, it always says that there is more.
    let chevron = if closed { chevron } else { chevron.group_opacity(0.0, 1.0).group_motion(motion::CONTROL, motion::CONTROL) };
    row()
        .key(format!("side-section-head-{title}"))
        .role("button")
        .label(title)
        .expanded(!closed)
        .focusable(true)
        .keyboard_focus_only()
        .cursor(Cursor::Pointer)
        .hover_group()
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .transition(Transition::none())
        .focus_ring(2.0, -2.0, tokens().focus_ring)
        .w_full()
        .h(28.0)
        .radius(8.0)
        .center_y()
        .gap(4.0)
        .pl(x)
        .pr(8.0)
        .child(text(title).font(type_at(11.5, 600.0)).color(tokens().t4).group_color(tokens().t1).single_line())
        .child(chevron)
        .child(el().key("rest").grow(1.0))
        .children(end)
        .on_press(move |ui: &mut Ui, _: &mut Tx| {
            let state = ui.feature_mut::<ShellState>();
            state.closed[id] = !state.closed[id];
        })
}

/// A group under its [`head`]. It opens and shuts at its lower edge, over nothing.
pub fn group(ui: &Ui, id: usize, title: &'static str, head: Option<El>, content: El) -> El {
    let closed = head.is_some() && ui.feature::<ShellState>().closed[id];
    let mut group = col()
        .key(format!("side-section-{title}"))
        .label(title)
        .w_full()
        .transition(Transition::none())
        .fold_glide(rune::Spring::new(0.22, 0.0))
        .fold_feather(10.0)
        .children(head);
    if !closed {
        group = group.child(
            content.key("rows").w_full().transition(Transition::opacity()).transition_opacity_motion(rune::Anim::INSTANT, motion::FADE),
        );
    }
    group
}

/// The scroller between the head and the foot of a sidebar.
pub fn scroller(ui: &Ui, platform: PlatformId, content: Vec<El>) -> El {
    let key = format!("side-scroll-{platform:?}");
    let mem = ui.feature::<ShellState>().sidebar_scroll.clone();
    col()
        .key(key.clone())
        .label("Main navigation")
        .grow(1.0)
        .min_h(0.0)
        .scroll(rune::ScrollSpec::default())
        .growth(rune::GrowthSpec::default())
        .on_scroll_offset(cadence_widgets::stage::watch_scroll(&mem, key))
        .clip_fade_linear(0.0, 8.0, 0.0, 32.0)
        .transition(Transition::none())
        .children(content)
}

/// A page in the narrow rail.
pub fn rail_page(ui: &Ui, place: &str, page: &Page) -> El {
    let mut button = opens(page.key, page.label, page.label.to_owned(), page.to.clone(), page.here)
        .size(44.0, 38.0)
        .radius(11.0)
        .center()
        .press_scale(0.95);
    button = if page.here { button.child(plate(place, 11.0)) } else { button.hover_fill(tokens().well_hi) };
    let ink = if page.here { ui.accent() } else { tokens().t2 };
    button.child(sign(page.icon, page.here, 19.0, ink))
}
