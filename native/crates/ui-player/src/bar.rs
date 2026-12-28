//! The one player bar, docked or floating over Now Playing. The transport and seek are first in
//! tree order as in React; their visual centre-column placement is absolute.

use std::collections::BTreeMap;
use std::sync::Arc;

use cadence_protocol::{CatalogCollection, CatalogRequest, RouteState, TrackRef};
use cadence_ui::routes::route_label;
use cadence_ui::services::{InLibrary, SERVICES, Service, in_library, service};
use cadence_ui::{Ui, color::mix as oklab_mix, tokens, tokens::font};
use rune::{Align, Color, Cursor, El, Shadow, Tx, col, el, row, text};

use cadence_widgets::{
    ControlRing, Icon,
    art::{artwork, cover_pixels},
    icon, motion, quiet_route_badge, service_tile,
};

use crate::controls::{TransportLook, seek_slider, transport, volume_control};
use crate::device::device_picker;
use crate::format::artists_line;
use crate::state::{feature, feature_mut};

type Action = Box<dyn Fn(&mut Ui, &mut Tx)>;

/// One of the player's small controls. It is a button where the player has room for it, and a line
/// with its name in the card where it hasn't.
pub struct Tool {
    key: String,
    label: String,
    help: String,
    icon: Icon,
    size: f32,
    on: bool,
    /// The accent, where being on is worth it. A plate stands behind the others.
    lit: Option<Color>,
    disabled: bool,
    /// It says what is so rather than does something.
    says: bool,
    /// The icon changes with a small move.
    swaps: bool,
    action: Action,
}

impl Tool {
    pub fn new(key: String, label: impl Into<String>, icon: Icon, action: impl Fn(&mut Ui, &mut Tx) + 'static) -> Self {
        let label = label.into();
        Self {
            key,
            help: label.clone(),
            label,
            icon,
            size: 17.0,
            on: false,
            lit: None,
            disabled: false,
            says: false,
            swaps: false,
            action: Box::new(action),
        }
    }

    /// On, and in this colour, where there is one.
    pub fn accented(self, lit: Option<Color>) -> Self {
        Self { on: lit.is_some(), lit, ..self }
    }

    fn ink(&self, quiet: Color) -> (Color, Color) {
        let t = tokens();
        match self.lit.filter(|_| self.on) {
            Some(lit) => (lit, lit),
            None => (if self.on { t.t1 } else { quiet }, t.t1),
        }
    }

    fn base(&self, el: El) -> El {
        el.key(self.key.clone())
            .label(self.label.clone())
            .checked(self.on)
            .focusable(!self.disabled)
            .disabled(self.disabled)
            .aria_disabled(self.says)
            .cursor(if self.disabled { Cursor::Default } else { Cursor::Pointer })
            .opacity(if self.disabled { 0.32 } else { 1.0 })
            .hover_group()
    }

    pub fn button(self, quiet: Color) -> El {
        let t = tokens();
        let (ink, hot) = self.ink(quiet);
        let mut glyph = icon(self.icon, self.size, ink).group_color(hot);
        if self.swaps {
            glyph = glyph.animated_changes().transition(rune::Transition::scale(0.82).combined(rune::Transition::opacity()));
        }
        self.base(el())
            .role("button")
            .size(32.0, 32.0)
            .radius(16.0)
            .center()
            .fill(if self.on && self.lit.is_none() { t.glass_on } else { Color::TRANSPARENT })
            .hover_fill(t.glass_hover)
            .hover_motion(motion::CONTROL, motion::CONTROL)
            .press_scale(0.94)
            .press_motion(motion::PRESS, motion::PRESS)
            .control_ring(!self.disabled, 2.0, 2.0, t.focus_ring)
            .help(self.help)
            .child(glyph)
            .on_press(self.action)
    }

    /// A line of the card.
    pub fn line(self) -> El {
        let t = tokens();
        let (ink, hot) = self.ink(t.on_glass);
        self.base(row())
            .role("button")
            .w_full()
            .h(36.0)
            .px(10.0)
            .gap(11.0)
            .radius(10.0)
            .center_y()
            .hover_fill(t.glass_hover)
            .hover_motion(rune::Anim::INSTANT, rune::Anim::INSTANT)
            .focus_fill(t.glass_hover)
            .no_focus_ring()
            .child(row().w(20.0).justify_center().child(icon(self.icon, self.size, ink).group_color(hot)))
            .child(text(self.label.clone()).font(font::small(550.0)).color(t.t1).truncate().grow(1.0).shrink())
            .children((self.on && self.lit.is_none()).then(|| icon(Icon::Check, 13.0, t.t1)))
            .on_press(self.action)
    }
}

pub fn favourite_tool(ui: &Ui, prefix: &str, track: &Arc<TrackRef>) -> Tool {
    let favorite = ui.collection.is_favorite(&track.id);
    let track = track.clone();
    Tool {
        help: if favorite { "Favourited" } else { "Favourite" }.into(),
        on: favorite,
        lit: Some(ui.accent()),
        swaps: ui.moves(),
        ..Tool::new(
            format!("{prefix}-favourite"),
            if favorite { "Remove from Favourite Songs" } else { "Add to Favourite Songs" },
            if favorite { Icon::StarFilled } else { Icon::Star },
            move |ui, _| ui.toggle_favorite(&track),
        )
    }
}

pub fn favourite_button(ui: &Ui, prefix: &str, track: &Arc<TrackRef>, quiet: Color) -> El {
    favourite_tool(ui, prefix, track).button(quiet)
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct LibraryKey {
    route: cadence_protocol::RouteId,
    collection: CatalogCollection,
    id: String,
}

enum LibraryTarget {
    Hidden,
    Saved,
    Busy(LibraryKey),
    Ready(LibraryKey),
}

fn library_key(track: &TrackRef) -> Option<LibraryKey> {
    match in_library(track) {
        InLibrary::Addable(id) => Some(LibraryKey { route: track.route, collection: CatalogCollection::Songs, id }),
        InLibrary::Saved | InLibrary::Never => None,
    }
}

fn library_target(ui: &Ui, track: &TrackRef) -> LibraryTarget {
    if in_library(track) == InLibrary::Saved {
        return LibraryTarget::Saved;
    }
    let Some(key) = library_key(track) else {
        return LibraryTarget::Hidden;
    };
    let state = feature(ui);
    if state.library_saved.contains(&(key.route, key.collection, key.id.clone())) {
        return LibraryTarget::Saved;
    }
    if ui.player.route_state(key.route) != Some(RouteState::Ready) {
        return LibraryTarget::Hidden;
    }
    if state.library_busy.contains(&(key.route, key.collection, key.id.clone())) {
        LibraryTarget::Busy(key)
    } else {
        LibraryTarget::Ready(key)
    }
}

/// Saves the song to the service's own library, where it has one.
pub fn save_tool(ui: &Ui, prefix: &str, track: &TrackRef) -> Option<Tool> {
    let (saved, busy, key) = match library_target(ui, track) {
        LibraryTarget::Hidden => return None,
        LibraryTarget::Saved => (true, false, None),
        LibraryTarget::Busy(key) => (false, true, Some(key)),
        LibraryTarget::Ready(key) => (false, false, Some(key)),
    };
    let service = service(track.route.provider());
    let action = move |ui: &mut Ui, _: &mut Tx| {
        let Some(key) = key.clone() else {
            return;
        };
        if feature(ui).library_busy.contains(&(key.route, key.collection, key.id.clone())) {
            return;
        }
        feature_mut(ui).library_busy.insert((key.route, key.collection, key.id.clone()));
        let mut ids = BTreeMap::new();
        ids.insert("songs".to_owned(), vec![key.id.clone()]);
        let task = ui.backend().catalog(key.route, CatalogRequest::AddToLibrary { ids });
        ui.run(task, move |ui, tx, result| {
            feature_mut(ui).library_busy.remove(&(key.route, key.collection, key.id.clone()));
            match result {
                Ok(_) => {
                    feature_mut(ui).library_saved.insert((key.route, key.collection, key.id));
                }
                Err(error) => ui.toast(tx, key.route, error.message, true),
            }
        });
    };
    Some(Tool {
        lit: Some(ui.accent()),
        on: saved,
        says: saved,
        disabled: busy,
        ..Tool::new(
            format!("{prefix}-library"),
            if saved { service.saved_song } else { service.save_song },
            if saved { Icon::LibrarySaved } else { Icon::LibraryAdd },
            action,
        )
    })
}

pub fn save_button(ui: &Ui, prefix: &str, track: &TrackRef, quiet: Color) -> Option<El> {
    Some(save_tool(ui, prefix, track)?.button(quiet))
}

pub fn heading_style(mut style: rune::TextStyle) -> rune::TextStyle {
    style.line_height = style.size * 1.2;
    style
}

/// Now Playing takes focus as it opens, so that closing it can hand focus back to the player bar.
fn open_now_playing(ui: &mut Ui, tx: &mut Tx) {
    ui.set_now_playing_open(true);
    tx.focus_when_shown("npf", false);
}

/// What is said about the song that is on.
pub struct NowLine {
    pub track: Option<Arc<TrackRef>>,
    pub title: String,
    pub sub: String,
    /// The second line names the phone that plays.
    pub phone: bool,
    /// The second line names the service whose ad plays. The song waits for it at its beginning,
    /// which would look stuck without a word.
    pub ad: bool,
}

pub fn now_line(ui: &Ui) -> NowLine {
    let track = ui.player.snapshot.current.as_ref().map(|item| item.track.clone());
    let title = track.as_ref().map_or_else(|| "Nothing playing".to_owned(), |track| track.title.to_string());
    let phone = ui.player.remote.active_output.as_ref().map(|active| active.device_name.to_string());
    let ad = track
        .as_ref()
        .filter(|track| ui.player.capabilities_of(track.route).is_some_and(|capabilities| capabilities.ad_playing))
        .and_then(|track| SERVICES.iter().find(|service| service.route == Some(track.route)));
    let sub = if let Some(phone) = &phone {
        format!("Playing on {phone}")
    } else if let Some(service) = ad {
        format!("Ad from {}", service.name)
    } else if let Some(track) = &track {
        let artists = artists_line(&track.artists);
        let parts = [artists.as_str(), track.album.as_deref().unwrap_or("")];
        parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" – ")
    } else {
        "Choose a song to start".into()
    };
    NowLine { track, title, sub, phone: phone.is_some(), ad: ad.is_some() }
}

/// How the song's two lines are set.
#[derive(Clone, Copy, PartialEq)]
pub enum Words {
    /// A large title over its line.
    Lead,
    /// A title over its line, one size smaller each.
    Small,
    /// Both on one line.
    OneLine,
}

/// The song's title and the line that says whose it is.
pub fn words(ui: &Ui, set: Words, second: Color) -> El {
    let t = tokens();
    let NowLine { track, title, sub, phone, ad } = now_line(ui);
    let one_line = set == Words::OneLine;
    // AppKit picks a tooltip by rectangle, not by depth, so the cover, the title and the line
    // under it each have their own and none lies over another.
    let titled = |line: El, help: &str| if track.is_some() { line.help(help) } else { line };
    let title_font = heading_style(if set == Words::Lead { font::lead(650.0) } else { font::body(650.0) });
    let title_el =
        titled(text(title.clone()).key("title").font(title_font).color(if track.is_some() { t.t1 } else { t.t2 }).truncate(), &title);
    let small = heading_style(if set == Words::Lead { font::small(400.0) } else { font::caption(450.0) });
    let sub_el = if phone {
        let ink = oklab_mix(t.t1, ui.accent(), 0.45);
        row()
            .key("remote-line")
            .center_y()
            .gap(5.0)
            .child(icon(Icon::Phone, 13.0, ink))
            .child(text(sub.clone()).key("sub").font(small).color(ink).truncate().shrink().min_w(0.0))
            .w_full()
            .help(sub.clone())
    } else if let Some(song) = track.as_ref().filter(|_| !ad) {
        cadence_widgets::credits::both(song, small, second).key("sub").help(sub.clone())
    } else {
        titled(
            text(sub.clone()).key("sub").font(small).color(if ad { t.t2 } else { second }).truncate(),
            &if ad { format!("{sub}. Your song is next.") } else { sub.clone() },
        )
    };
    if one_line {
        // The title keeps its room for longer than what follows it.
        row()
            .key("meta")
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .center_y()
            .gap(8.0)
            .child(title_el.shrink().min_w(56.0))
            .child(sub_el.shrink().min_w(0.0))
    } else {
        col().key("meta").grow(1.0).shrink().min_w(0.0).items_start().gap(3.0).child(title_el).child(sub_el)
    }
}

/// The song's cover on the bar, or the record that waits for one.
pub fn cover(ui: &Ui, docked: bool, size: f32, radius: f32) -> El {
    let t = tokens();
    let track = ui.player.snapshot.current.as_ref().map(|item| item.track.clone());
    let mut art_box = el()
        .key("art-slot")
        .size(size, size)
        .radius(radius)
        .center()
        .fill(t.well)
        .opacity(if track.is_some() { 1.0 } else { 0.8 })
        .box_shadow(Shadow { y: 4.0, blur: 14.0, spread: -4.0, color: Color::BLACK.alpha(0.6), ..Shadow::default() })
        .shadow_outside()
        .a11y_hidden();
    if docked {
        art_box = art_box.help("Now playing");
    }
    let Some(track) = track else {
        return art_box.child(cadence_widgets::record::mark(ui.room, size * 0.66));
    };
    // The cover itself is in Now Playing while that is open, and flies between the two places.
    if docked && ui.now_playing_open() {
        return art_box;
    }
    let id = ui.player.snapshot.current.as_ref().map(|item| crate::cover_flight(&item.queue_id));
    let mut cover = artwork(ui, track.artwork.as_ref(), size, radius).transition(rune::Transition::none());
    // It comes back from a much larger place, where its own few pixels would show.
    let large = track.artwork.as_ref().filter(|_| feature(ui).cover_lands);
    if let Some(large) = large.and_then(|artwork| cover_pixels(ui, artwork, f32::INFINITY)) {
        cover = cover.pixels_fit(&large, rune::SurfaceFit::Fill);
    }
    if let Some(id) = id {
        cover = cover.animated_changes().matched(id).matched_motion(motion::COVER_FLIGHT);
    }
    let cover = el().key("art-cover").size(size, size).child(cover);
    art_box.child(if docked { cadence_widgets::record::docked(ui, cover, size, &track.id) } else { cover })
}

/// `parts` as the way into Now Playing.
pub fn opens(ui: &Ui, prefix: &str, docked: bool, parts: El) -> El {
    let track = ui.player.track();
    let there = track.is_some();
    let key = track.map_or_else(|| format!("{prefix}-open-none"), |track| format!("{prefix}-open-{}", track.id));
    let open = parts
        .key(key)
        .animated_changes()
        .transition(if ui.moves() { rune::Transition::opacity() } else { rune::Transition::none() })
        .transition_motion(rune::Curve::tween(0.18, rune::Easing::EASE_OUT), rune::Anim::INSTANT);
    if !docked {
        return open;
    }
    open.role("button")
        .label("Open now playing")
        .focusable(there)
        .disabled(!there)
        .cursor(if there { Cursor::Pointer } else { Cursor::Default })
        .control_ring(there, 2.0, 3.0, ui.accent().alpha(0.7))
        .on_press(|ui: &mut Ui, tx: &mut Tx| {
            if ui.player.snapshot.current.is_some() {
                open_now_playing(ui, tx);
            }
        })
}

/// The song's service, when it is from another one than the one that is open.
pub fn elsewhere(ui: &Ui) -> Option<&'static Service> {
    let from = ui.player.track()?.route.provider();
    SERVICES.iter().find(|service| service.platform == from && from != ui.player.platform)
}

fn now_open(ui: &Ui, prefix: &str, docked: bool, compact: bool, small_sub: bool, width: f32, show_route: bool) -> El {
    let track = ui.player.track().cloned();
    let second = if docked { tokens().on_glass } else { tokens().t3 };
    let art_size = if compact { 46.0 } else { 58.0 };
    let save = track.as_ref().filter(|_| !compact).and_then(|track| save_button(ui, prefix, track, second));
    let set = if compact || small_sub { Words::Small } else { Words::Lead };
    // The song may be from another service than the one that is open. Say which, and lead there.
    let elsewhere = elsewhere(ui).filter(|_| docked && !compact);
    let mut reserve = 8.0;
    if let Some(track) = &track {
        if !compact {
            if save.is_some() {
                reserve += 6.0 + 32.0;
            }
            reserve += 6.0 + 32.0;
        }
        if let Some(service) = elsewhere {
            reserve += 6.0 + from_service_w(service, show_route);
        } else if show_route && !docked {
            reserve += 6.0 + 14.0 + route_label(track.route).chars().count() as f32 * 6.2;
        }
    }
    let open = row()
        .max_w((width - reserve).max(72.0))
        .shrink()
        .min_w(0.0)
        .h(art_size)
        .center_y()
        .gap(if compact { 11.0 } else { 13.0 })
        .mr(8.0)
        .child(cover(ui, docked, art_size, if docked { 9.0 } else { 7.0 }))
        .child(words(ui, set, second));

    let mut outer =
        row().key(format!("{prefix}-now")).w(width).h(art_size).center_y().gap(6.0).child(opens(ui, prefix, docked, open)).children(save);
    if let Some(track) = track {
        if !compact {
            outer = outer.child(favourite_button(ui, prefix, &track, second));
        }
        if let Some(service) = elsewhere {
            outer = outer.child(from_service(prefix, service, show_route));
        } else if show_route && !docked {
            outer = outer.child(quiet_route_badge(track.route));
        }
    }
    outer
}

fn from_service_w(service: &Service, named: bool) -> f32 {
    if named { 37.0 + service.name.chars().count() as f32 * 6.4 } else { 30.0 }
}

/// Which service the song is from, when it is not the open one. A press goes there.
pub fn from_service(prefix: &str, service: &'static Service, named: bool) -> El {
    let t = tokens();
    let name = named.then(|| text(service.name).font(font::caption(600.0)).color(t.t2).group_color(t.t1).single_line());
    row()
        .key(format!("{prefix}-from-service"))
        .role("button")
        .label(format!("Playing from {}. Open {}", service.name, service.name))
        .help(format!("Playing from {}", service.name))
        .focusable(true)
        .cursor(Cursor::Pointer)
        .w(from_service_w(service, named))
        .h(28.0)
        .radius(14.0)
        .center()
        .center_y()
        .gap(6.0)
        .hover_group()
        .fill(if named { t.well } else { Color::TRANSPARENT })
        .hover_fill(t.well_hi)
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .press_scale(0.96)
        .press_motion(motion::PRESS, motion::PRESS)
        .focus_ring(2.0, 2.0, t.focus_ring)
        .child(service_tile(service, 16.0))
        .children(name)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| ui.open_service(service.platform, tx))
}

pub fn time_text(ui: &Ui, key: String, elapsed: bool) -> El {
    let state = crate::state::feature(ui);
    let value = if elapsed { &state.elapsed_text } else { &state.remaining_text };
    text("")
        .key(key)
        .role("text")
        .live_text_reflow(value)
        .align(if elapsed { Align::End } else { Align::Start })
        .font(font::tabular(font::caption(400.0)))
        .color(tokens().t2)
        .a11y_hidden()
        .min_w(if ui.player.snapshot.duration_ms >= 3_600_000.0 { 60.0 } else { 45.0 })
        .single_line()
}

/// Lyrics, Up Next, and the way into or out of Now Playing.
pub fn view_tools(ui: &Ui, prefix: &str, docked: bool) -> [Tool; 3] {
    let has_track = ui.player.snapshot.current.is_some();
    let lyrics_on = if docked {
        ui.panel() == Some(cadence_ui::PanelTab::Lyrics)
    } else {
        ui.now_playing_lyrics() && ui.panel() != Some(cadence_ui::PanelTab::Queue)
    };
    let lyrics = Tool {
        help: if docked { "Lyrics (L)" } else { "Lyrics" }.into(),
        size: 18.0,
        on: lyrics_on,
        disabled: !has_track,
        ..Tool::new(format!("{prefix}-lyrics"), "Lyrics", Icon::Lyrics, move |ui, _| {
            if docked {
                ui.toggle_lyrics();
            } else {
                ui.toggle_now_playing_lyrics();
            }
        })
    };
    let queue = Tool {
        help: "Queue (Q)".into(),
        size: 18.0,
        on: ui.panel() == Some(cadence_ui::PanelTab::Queue),
        ..Tool::new(format!("{prefix}-queue"), "Queue", Icon::Queue, |ui, tx| {
            if ui.panel() != Some(cadence_ui::PanelTab::Queue) {
                feature_mut(ui).queue_opener = tx.focused().map(str::to_owned);
            }
            ui.toggle_queue();
        })
    };
    let full = Tool {
        help: if docked { "Full screen" } else { "Exit full screen (Esc)" }.into(),
        disabled: !has_track,
        ..Tool::new(
            format!("{prefix}-fullscreen"),
            if docked { "Full screen player" } else { "Exit full screen" },
            if docked { Icon::Expand } else { Icon::Collapse },
            move |ui, tx| {
                if has_track && docked {
                    open_now_playing(ui, tx);
                } else if has_track {
                    ui.set_now_playing_open(false);
                }
            },
        )
    };
    [lyrics, queue, full]
}

pub fn view_buttons(ui: &Ui, prefix: &str, docked: bool, quiet: Color) -> [El; 3] {
    view_tools(ui, prefix, docked).map(|tool| tool.button(quiet))
}

/// The playhead moves only while a player that shows it is on screen.
pub fn seen(ui: &mut Ui, docked: bool, visible: bool, tx: &mut Tx) {
    let state = feature_mut(ui);
    let before = if docked { &mut state.bar_visible } else { &mut state.controls_visible };
    if *before == visible {
        tx.live_only();
    } else {
        *before = visible;
    }
}

/// What the Classic player shows at one width, and where. Now Playing has the same bar in windows
/// too small for its own players.
#[derive(Clone, Copy)]
pub struct Classic {
    pub bar_w: f32,
    /// In two rows: the line over everything else.
    pub compact: bool,
    /// No room for the times, shuffle, repeat and the buttons beside the title.
    pub tiny: bool,
    pub volume_rail: bool,
    pub output: bool,
    /// A last button holds what is missing.
    pub more: bool,
}

impl Classic {
    pub fn at(docked: bool, bar_w: f32) -> Self {
        let pill_w = bar_w - 36.0;
        let compact = bar_w <= 700.0;
        let tiny = pill_w <= 700.0;
        // The docked bar stands a little further from the stage's sides, and keeps its parts there.
        let volume_rail = pill_w > if docked { 852.0 } else { 860.0 };
        let output = pill_w > 520.0;
        // A lone speaker button can only mute.
        Self { bar_w, compact, tiny, volume_rail, output: output && (volume_rail || !docked), more: docked && (tiny || !volume_rail) }
    }

    fn right_w(self) -> f32 {
        let volume = match (self.output, self.volume_rail) {
            (false, _) => 0.0,
            (true, false) => 34.0 + 34.0,
            (true, true) => 34.0 + 150.0,
        };
        volume + 3.0 * 32.0 + 2.0 * 2.0 + if self.more { 34.0 } else { 0.0 }
    }
}

pub const CLASSIC_H: f32 = cadence_ui::metrics::PLAYER_H;

/// The Classic player's controls, to be laid over its glass.
pub fn classic(ui: &Ui, prefix: &str, docked: bool, look: Classic, more: Option<El>) -> El {
    let Classic { bar_w, compact, tiny, volume_rail, output, .. } = look;
    let quiet = if docked { tokens().on_glass } else { tokens().t3 };
    let mid = bar_w <= 980.0;
    // The docked line grows once a long title has its room.
    let center_w: f32 = if mid {
        320.0
    } else if docked {
        (bar_w - 1036.0).clamp(340.0, 640.0)
    } else {
        340.0
    };
    let center_w = center_w.min((bar_w - 300.0).max(240.0));
    let transport_el = transport(ui, prefix, TransportLook::bar(tiny));
    let seek_row_w = if compact { bar_w - 32.0 } else { center_w };
    let time_space = if tiny {
        0.0
    } else if ui.player.snapshot.duration_ms >= 3_600_000.0 {
        140.0
    } else {
        110.0
    };
    let seek_width = (seek_row_w - time_space).max(96.0);
    let mut seek_row = row().key(format!("{prefix}-seek-row")).w(seek_row_w).h(18.0).center_y().gap(10.0);
    if !tiny {
        seek_row = seek_row.child(time_text(ui, format!("{prefix}-elapsed"), true));
    }
    seek_row = seek_row.child(seek_slider(ui, prefix, seek_width));
    if !tiny {
        seek_row = seek_row.child(time_text(ui, format!("{prefix}-remaining"), false));
    }

    let right_w = look.right_w();
    let mut right = row().key(format!("{prefix}-right")).center_y().gap(2.0);
    if output {
        right = right.child(device_picker(ui, &format!("{prefix}-device-trigger"), quiet)).child(volume_control(
            ui,
            prefix,
            if volume_rail { 104.0 } else { 32.0 },
        ));
    }
    let right = right.children(view_buttons(ui, prefix, docked, quiet)).children(more);

    // Tree order first: transport, then seek. Positions make the visual two-row centre column.
    let transport_w = if tiny { 128.0 } else { 212.0 };
    let compact_now_w = if compact { (bar_w - transport_w - right_w - 60.0).max(0.0) } else { 0.0 };
    let (transport_x, transport_y, seek_x, seek_y) = if compact {
        // The transport is not centred: it follows whatever width the title column gets.
        (30.0 + compact_now_w, 39.0, 16.0, 12.0)
    } else if mid {
        let left_w = (bar_w - 36.0 - center_w - 24.0 - right_w).max(0.0);
        let center_x = 18.0 + left_w + 12.0;
        (center_x + (center_w - transport_w) / 2.0, 39.0, center_x, 16.0)
    } else {
        ((bar_w - transport_w) / 2.0, 39.0, (bar_w - center_w) / 2.0, 16.0)
    };
    let now_w = if compact {
        compact_now_w
    } else if mid {
        (bar_w - 36.0 - center_w - 2.0 * 12.0 - right_w).max(120.0)
    } else {
        ((bar_w - 36.0 - center_w - 2.0 * 16.0) / 2.0).max(150.0)
    };
    let now_y = if compact { 34.0 } else { 17.0 };
    let side_pad = if compact { 16.0 } else { 18.0 };
    let right_y = if compact { 41.0 } else { 30.0 };

    let now = now_open(ui, prefix, docked, tiny, !volume_rail, now_w, bar_w > 1076.0).absolute(side_pad, now_y + TIP_ROOM);
    let transport = transport_el.absolute(transport_x.max(0.0), transport_y + TIP_ROOM);
    let seek = seek_row.absolute(seek_x.max(0.0), seek_y + TIP_ROOM);
    let right = right.pin(None, Some(right_y + TIP_ROOM), Some(side_pad), None);
    // The compact seek row spans the top row above the right controls, so it clips only at the
    // bar's edge.
    if compact {
        sliding([now, transport], right, right_w + side_pad, Some(seek))
    } else {
        sliding([transport, seek, now], right, right_w + side_pad, None)
    }
}

/// The readouts float 24 pt above the seek and volume controls, above the bar's top edge.
pub const TIP_ROOM: f32 = 30.0;

/// The contents of a piece of glass. While the shell slides, the glass follows the stage and the
/// contents keep their final layout: they clip at the glass's edges and, beside the controls at its
/// end, at their left edge, so that the two never overlap. Everything stands [`TIP_ROOM`] lower
/// than in the glass.
pub fn sliding(start: impl IntoIterator<Item = El>, end: El, end_w: f32, over: Option<El>) -> El {
    let left = el().key("left").pin(Some(0.0), Some(0.0), Some(end_w), Some(0.0)).clip_rounded(0.0).children(start);
    el().key("content").pin(Some(0.0), Some(-TIP_ROOM), Some(0.0), Some(0.0)).clip_rounded(12.0).children(over).child(left).child(end)
}
