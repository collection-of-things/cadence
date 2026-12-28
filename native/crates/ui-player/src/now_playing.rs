//! The players of Now Playing: one for each of its styles, and the plain bar for windows too small
//! for any of them. They share the docked bar's controls and keys, laid out for the page they are
//! part of.

pub mod rooms;

use cadence_ui::tokens::FW_BOLD;
use cadence_ui::{Ui, tokens};
use cadence_widgets::{Icon, icon, motion, quiet_route_badge};
use rune::{Align, Color, Curve, Easing, El, TextStyle, Transition, Tx, col, el, row, text};

use cadence_glass::Glass;

use crate::bar::{Classic, NowLine, classic, favourite_button, heading_style, now_line, save_button, seen, time_text, view_buttons};
use crate::controls::{TransportLook, seek_slider, transport, volume_control};
use crate::device::device_picker;

const PREFIX: &str = "floating";
/// Icons and second lines straight on the colours, which a panel's greys would sink into.
const QUIET: Color = Color { r: 1.0, g: 1.0, b: 1.0, a: 0.84 };

/// The heights the page lays these players out with.
pub const PILL_H: f32 = 76.0;
/// The room the pill leaves for the cover at its start, which the page draws.
pub const PILL_ART: f32 = 52.0;
pub const EDGE_H: f32 = 104.0;
pub const SNUG_H: f32 = 92.0;

fn frame(key: &'static str, width: f32, height: f32, parts: impl IntoIterator<Item = El>) -> El {
    el().key("floating-bar").size(width, height).no_window_drag().child(
        el().key(key)
            .role("contentinfo")
            .label("Player")
            .size(width, height)
            .hover_motion_within(motion::CONTROL, motion::CONTROL)
            .on_visible(|ui: &mut Ui, visible: bool, tx: &mut Tx| seen(ui, false, visible, tx))
            .children(parts),
    )
}

/// The Classic player as it stands docked, for a window with no room for more.
pub fn snug(ui: &Ui, width: f32) -> El {
    let glass = Glass::BAR.on(el().key("glass").absolute(0.0, 0.0).size(width, SNUG_H).radius(22.0).continuous_corners(), "snug-player");
    let contents = classic(ui, PREFIX, false, Classic::at(false, width), None);
    el().key("floating-bar").size(width, SNUG_H).child(
        el().key("floating-playerbar")
            .role("contentinfo")
            .label("Player")
            .no_window_drag()
            .size(width, SNUG_H)
            .hover_motion_within(motion::CONTROL, motion::CONTROL)
            .on_visible(|ui: &mut Ui, visible: bool, tx: &mut Tx| seen(ui, false, visible, tx))
            .child(glass.inert().a11y_hidden())
            .child(contents),
    )
}

/// The song's name over its artists, at `size` points. It takes one line each, however long.
pub fn title(ui: &Ui, width: f32, size: f32, centred: bool) -> El {
    let t = tokens();
    let NowLine { track, title, sub, phone, ad } = now_line(ui);
    let align = if centred { Align::Center } else { Align::Start };
    let on_colours = |line: El| line.text_shadow(0.0, 1.0, 16.0, Color::BLACK.alpha(0.4)).align(align).truncate().max_w(width);
    let sub_ink = if phone { cadence_ui::color::mix(t.t1, ui.theme.acc, 0.45) } else { QUIET };
    let sub_size = (size * 0.68).clamp(13.0, 17.0);
    let hint = if ad { format!("{sub}. Your song is next.") } else { sub.clone() };
    let key = track.as_ref().map_or_else(|| format!("{PREFIX}-open-none"), |track| format!("{PREFIX}-open-{}", track.id));
    let mut line = row()
        .key("sub-line")
        .max_w(width)
        .center_y()
        .gap(6.0)
        .child({
            let face = heading_style(TextStyle::new(sub_size, 550.0));
            if let Some(song) = track.as_ref().filter(|_| !phone && !ad) {
                cadence_widgets::credits::both(song, face, sub_ink).key("sub").max_w(width)
            } else {
                on_colours(text(sub).key("sub").font(face).color(sub_ink)).shrink()
            }
        })
        .help(hint);
    if phone {
        line = row().key("sub-phone").max_w(width).center_y().gap(6.0).child(icon(Icon::Phone, sub_size, sub_ink)).child(line.shrink());
    }
    let words = TextStyle { tracking: size * -0.015, ..heading_style(TextStyle::new(size, FW_BOLD)) };
    let block =
        col().key(key).w(width).gap(size * 0.16).child(on_colours(text(title.clone()).key("title").font(words).color(t.t1)).help(title));
    let block = if centred { block.items_center() } else { block.items_start() };
    // The words of the next song come up in the place of the last one's.
    let arrives = if ui.moves() { Transition::opacity().combined(Transition::offset(0.0, 5.0)) } else { Transition::none() };
    block
        .child(line)
        .transition(Transition::asymmetric(arrives, Transition::none()))
        .transition_motion(Curve::tween(0.26, motion::EASE_OUT), rune::Anim::INSTANT)
        .transition_opacity_motion(Curve::tween(0.2, Easing::EASE_OUT), rune::Anim::INSTANT)
}

/// The seek line with its times at both ends.
fn seek_row(ui: &Ui, width: f32, with_times: bool) -> El {
    let line = row().key(format!("{PREFIX}-seek-row")).w(width).h(18.0).center_y().gap(12.0);
    if !with_times {
        return line.child(seek_slider(ui, PREFIX, width));
    }
    let time_w = time_w(ui);
    let time = |name: &str, elapsed: bool| time_text(ui, format!("{PREFIX}-{name}"), elapsed).color(QUIET).w(time_w);
    line.child(time("elapsed", true))
        .child(seek_slider(ui, PREFIX, (width - 2.0 * (time_w + 12.0)).max(60.0)))
        .child(time("remaining", false))
}

fn time_w(ui: &Ui) -> f32 {
    if ui.player.snapshot.duration_ms >= 3_600_000.0 { 60.0 } else { 45.0 }
}

fn device(ui: &Ui) -> El {
    device_picker(ui, "floating-device-trigger", QUIET)
}

fn views(ui: &Ui) -> El {
    row().key("views").center_y().gap(2.0).children(view_buttons(ui, PREFIX, false, QUIET))
}

/// The favourite button, and the one that saves to the service's library where there is one.
fn keep(ui: &Ui, library: bool) -> El {
    let buttons = row().key("keep").center_y().gap(2.0);
    let Some(track) = ui.player.track() else { return buttons };
    let save = library.then(|| save_button(ui, PREFIX, track, QUIET)).flatten();
    buttons.children(save).child(favourite_button(ui, PREFIX, track, QUIET))
}

/// How the player under a cover is laid out at a width.
struct Under {
    /// Volume and tools stand at both ends of the transport, not in a row of their own.
    one_row: bool,
    /// From the glass's edge to what is on it: sides, top and foot.
    pad: [f32; 3],
    title: f32,
    head_h: f32,
    transport_h: f32,
}

impl Under {
    const HEAD_GAP: f32 = 12.0;
    const LINE_H: f32 = 18.0;
    const LINE_GAP: f32 = 6.0;
    const TOOLS_H: f32 = 36.0;

    fn at(width: f32) -> Self {
        let one_row = width >= 560.0;
        // Under a large cover everything is a size larger, or it looks like the cover's fine print.
        if width >= 660.0 {
            Self { one_row, pad: [28.0, 22.0, 13.0], title: 26.0, head_h: 54.0, transport_h: 60.0 }
        } else {
            Self { one_row, pad: [22.0, 16.0, 14.0], title: 21.0, head_h: 46.0, transport_h: 52.0 }
        }
    }

    fn height(&self) -> f32 {
        let tools = if self.one_row { 0.0 } else { Self::TOOLS_H };
        self.pad[1] + self.head_h + Self::HEAD_GAP + Self::LINE_H + Self::LINE_GAP + self.transport_h + tools + self.pad[2]
    }
}

/// How high the player under a cover is at `width`.
pub fn under_h(width: f32) -> f32 {
    Under::at(width).height()
}

/// Under a framed cover, as wide as it: one piece of glass with the song, its line and the
/// controls, which take a row more where the cover is small.
pub fn under(ui: &Ui, width: f32) -> El {
    const KEEP_W: f32 = 74.0;
    const TOOLS_W: f32 = 134.0;
    // From an icon's edge to its button's.
    const ICON_INSET: f32 = 7.0;
    let set = Under::at(width);
    let height = set.height();
    let [side, top, _] = set.pad;
    let inner = width - 2.0 * side;
    let gap = if inner < 300.0 { 2.0 } else { 6.0 };
    let look = TransportLook { sides: true, previous: true, disc: Some(set.transport_h), plain: true, gap };
    let beside = if set.one_row { (inner - look.width()) / 2.0 } else { inner - TOOLS_W };
    let volume = (beside - 60.0).clamp(72.0, 132.0);
    let head = row()
        .key("head")
        .w(inner)
        .h(set.head_h)
        .center_y()
        .justify_between()
        .child(title(ui, inner - KEEP_W, set.title, false))
        .child(keep(ui, true).mr(-ICON_INSET));
    let time_w = time_w(ui);
    let time = |name: &str, elapsed: bool| {
        // The times end where the words and the icons do, not where the line does.
        time_text(ui, format!("{PREFIX}-{name}"), elapsed)
            .align(if elapsed { Align::Start } else { Align::End })
            .color(tokens().on_glass)
            .min_w(0.0)
            .w(time_w - 5.0)
    };
    let line = row()
        .key(format!("{PREFIX}-seek-row"))
        .w(inner)
        .h(Under::LINE_H)
        .center_y()
        .justify_between()
        .child(time("elapsed", true))
        .child(seek_slider(ui, PREFIX, (inner - 2.0 * time_w).max(60.0)))
        .child(time("remaining", false));
    let tools = row()
        .key("tools")
        .w(inner)
        .h(if set.one_row { set.transport_h } else { Under::TOOLS_H })
        .center_y()
        .justify_between()
        .child(volume_control(ui, PREFIX, volume).ml(-ICON_INSET))
        .child(row().key("tools-end").center_y().gap(2.0).mr(-ICON_INSET).child(device(ui)).child(views(ui)));
    let transport_w = look.width();
    let (tools_y, controls_h) = if set.one_row { (0.0, set.transport_h) } else { (set.transport_h, set.transport_h + Under::TOOLS_H) };
    let buttons = row()
        .key("transport-box")
        .absolute((inner - transport_w) / 2.0, 0.0)
        .size(transport_w, set.transport_h)
        .center()
        .child(transport(ui, PREFIX, look));
    let controls = el().key("controls").size(inner, controls_h).child(buttons).child(tools.absolute(0.0, tools_y));
    let glass = Glass::BAR
        .on(el().key("glass").absolute(0.0, 0.0).size(width, height).radius(30.0).continuous_corners(), "now-playing-under")
        .inert()
        .a11y_hidden();
    let parts = col()
        .key("parts")
        .absolute(0.0, 0.0)
        .size(width, height)
        .items_center()
        .pt(top)
        .child(head)
        .child(line.mt(Under::HEAD_GAP))
        .child(controls.mt(Under::LINE_GAP));
    frame("floating-under", width, height, [glass, parts])
}

/// A pill of clear glass that holds everything in one line, after the cover the page puts in it.
pub fn pill(ui: &Ui, width: f32) -> El {
    let roomy = width >= 900.0;
    let look = TransportLook { sides: roomy, previous: true, disc: Some(44.0), plain: false, gap: if roomy { 4.0 } else { 2.0 } };
    let transport_w = 44.0 + 2.0 * 35.2 + 2.0 * look.gap + if roomy { 2.0 * (38.0 + look.gap) } else { 0.0 };
    let volume = match width {
        w if w >= 1040.0 => Some(84.0),
        w if w >= 780.0 => Some(32.0),
        _ => None,
    };
    let volume_w = volume.map_or(0.0, |w| if w > 32.0 { 32.0 + 4.0 + w + 8.0 + 2.0 } else { 34.0 });
    let keep_w = if width >= 1040.0 { 66.0 } else { 32.0 };
    const START: f32 = (PILL_H - PILL_ART) / 2.0;
    const END: f32 = 16.0;
    const GAP: f32 = 16.0;
    let fixed = START + PILL_ART + 14.0 + 8.0 + keep_w + GAP + transport_w + GAP + GAP + 34.0 + volume_w + 100.0 + END;
    let rest = (width - fixed).max(180.0);
    let title_w = (rest * 0.4).clamp(84.0, 250.0);
    let seek_w = rest - title_w;
    let glass = Glass::BAR
        .on(el().key("glass").absolute(0.0, 0.0).size(width, PILL_H).radius(PILL_H / 2.0), "now-playing-pill")
        .inert()
        .a11y_hidden();
    let parts = row()
        .key("parts")
        .absolute(0.0, 0.0)
        .size(width, PILL_H)
        .pl(START + PILL_ART + 14.0)
        .pr(END)
        .center_y()
        .child(title(ui, title_w, 15.0, false))
        .child(keep(ui, width >= 1040.0).ml(8.0))
        .child(transport(ui, PREFIX, look).ml(GAP))
        .child(seek_row(ui, seek_w, seek_w >= 220.0).ml(GAP))
        .child(
            row()
                .key("pill-end")
                .ml(GAP)
                .center_y()
                .gap(2.0)
                .children(volume.map(|w| volume_control(ui, PREFIX, w)))
                .child(device(ui))
                .child(views(ui)),
        );
    frame("floating-pill", width, PILL_H, [glass, parts])
}

/// Along the bottom of the window with nothing around it: the song's whole width to seek in, and
/// the controls under it.
pub fn edge(ui: &Ui, width: f32) -> El {
    let roomy = width >= 880.0;
    let look = TransportLook { sides: true, previous: true, disc: Some(56.0), plain: false, gap: 10.0 };
    let badge = ui.player.track().filter(|_| width >= 900.0).map(|track| quiet_route_badge(track.route).ml(8.0));
    let controls = el()
        .key("controls")
        .size(width, 64.0)
        .child(row().key("transport-box").absolute(0.0, 0.0).size(width, 64.0).center().child(transport(ui, PREFIX, look)))
        .child(row().key("edge-start").absolute(0.0, 0.0).h(64.0).center_y().child(keep(ui, true).ml(-7.0)).children(badge))
        .child(
            row()
                .key("edge-end")
                .pin(None, Some(0.0), Some(-7.0), None)
                .h(64.0)
                .center_y()
                .gap(2.0)
                .child(volume_control(ui, PREFIX, if roomy { 104.0 } else { 32.0 }))
                .child(device(ui))
                .child(views(ui)),
        );
    let parts = col().key("parts").size(width, EDGE_H).child(seek_row(ui, width, true)).child(controls.mt(10.0));
    frame("floating-edge", width, EDGE_H, [parts])
}
