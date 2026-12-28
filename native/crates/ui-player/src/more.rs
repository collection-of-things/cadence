//! The card that opens out of the player's last button, with whatever the player has no room for.

use cadence_glass::Glass;
use cadence_ui::{Ui, tokens, tokens::font};
use cadence_widgets::{Icon, icon, motion};
use rune::{Align, Color, Cursor, Cx, El, HasPopup, Side, Tx, col, el, row, text};

use crate::bar::{elsewhere, from_service, time_text};
use crate::controls::{TransportLook, seek_slider, transport_buttons, volume_control};
use crate::device::device_tool;
use crate::state::{feature, feature_mut};
use crate::styles::{Fit, Parts, clear_of_glass, fit, lines};

const W: f32 = 296.0;
pub const TRIGGER: &str = "docked-more";

pub fn close(ui: &mut Ui) {
    feature_mut(ui).more_open = None;
}

/// What makes the card go away on its own: anything it can open.
fn beside(ui: &Ui) -> (Option<cadence_ui::PanelTab>, bool) {
    (ui.panel(), ui.now_playing_open())
}

/// Close the card once it has opened something else. Returns whether it did.
pub fn follow(ui: &mut Ui) -> bool {
    let done = feature(ui).more_open.is_some_and(|was| was != beside(ui));
    if done {
        close(ui);
    }
    done
}

pub fn button(ui: &Ui) -> El {
    let t = tokens();
    let open = feature(ui).more_open.is_some();
    el().key(TRIGGER)
        .role("button")
        .label("More player controls")
        .has_popup(HasPopup::Dialog)
        .expanded(open)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .size(32.0, 32.0)
        .radius(16.0)
        .center()
        .hover_group()
        .fill(if open { t.glass_on } else { Color::TRANSPARENT })
        .hover_fill(t.glass_hover)
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .press_scale(0.94)
        .press_motion(motion::PRESS, motion::PRESS)
        .focus_ring(2.0, 2.0, t.focus_ring)
        .help("More")
        .child(icon(Icon::More, 18.0, if open { t.t1 } else { t.on_glass }).group_color(t.t1))
        .on_press(|ui: &mut Ui, tx: &mut Tx| {
            if feature(ui).more_open.is_some() {
                close(ui);
            } else {
                feature_mut(ui).device_open = None;
                feature_mut(ui).more_open = Some(beside(ui));
                tx.focus_when_shown("docked-more-card", false);
            }
        })
}

fn rule(key: &str) -> El {
    el().key(key.to_owned()).h(1.0).mx(10.0).my(5.0).fill(Color::WHITE.alpha(0.1)).a11y_hidden()
}

/// The line and its times, or the times alone where the line is on the player.
fn time_block(ui: &Ui, missing: Parts) -> Option<El> {
    if !missing.has(Parts::SEEK) && !missing.has(Parts::TIMES) {
        return None;
    }
    let ink = tokens().on_glass;
    let w = W - 32.0;
    let times = missing.has(Parts::TIMES).then(|| {
        row()
            .key("docked-more-times")
            .w(w)
            .justify_between()
            .child(time_text(ui, "docked-elapsed".into(), true).align(Align::Start).color(ink))
            .child(time_text(ui, "docked-remaining".into(), false).align(Align::End).color(ink))
    });
    let line = missing.has(Parts::SEEK).then(|| seek_slider(ui, "docked", w));
    Some(col().key("docked-more-seek").px(11.0).pt(13.0).gap(3.0).children(line).children(times))
}

fn transport_block(ui: &Ui, missing: Parts) -> Option<El> {
    if !missing.has(Parts::PREVIOUS) && !missing.has(Parts::SIDES) {
        return None;
    }
    let [shuffle, previous, _, _, repeat] = transport_buttons(ui, "docked", TransportLook::bar(false));
    let line = row().key("docked-more-transport").w_full().h(40.0).px(6.0).center_y().justify_center().gap(22.0);
    let sides = missing.has(Parts::SIDES);
    Some(
        line.children(sides.then_some(shuffle))
            .children(missing.has(Parts::PREVIOUS).then_some(previous))
            .children(sides.then_some(repeat)),
    )
}

/// The open card, over the player.
pub fn overlay(ui: &Ui, cx: &mut Cx<Ui>) -> Option<El> {
    feature(ui).more_open?;
    let Fit { missing, .. } = fit(ui, cx.window_width());
    if missing.is_empty() || ui.now_playing_open() {
        return None;
    }
    let t = tokens();
    let mut parts = col().key("docked-more-parts").w_full().padding(5.0);
    let (time, buttons) = (time_block(ui, missing), transport_block(ui, missing));
    let volume = missing.has(Parts::VOLUME).then(|| {
        row().key("docked-more-volume").w_full().h(40.0).pl(4.0).center_y().child(volume_control(
            ui,
            "docked",
            W - 10.0 - 4.0 - 36.0 - 16.0,
        ))
    });
    let above = time.is_some() || buttons.is_some() || volume.is_some();
    parts = parts.children(time).children(buttons).children(volume);
    let mut tools = lines(ui, missing);
    if missing.has(Parts::DEVICE) {
        tools.push(device_tool(ui));
    }
    if above && !tools.is_empty() {
        parts = parts.child(rule("docked-more-rule"));
    }
    parts = parts.children(tools.into_iter().map(|tool| tool.line()));
    if let Some(service) = elsewhere(ui).filter(|_| missing.has(Parts::SERVICE)) {
        parts = parts.child(
            row()
                .key("docked-more-service")
                .w_full()
                .h(38.0)
                .pl(10.0)
                .pr(6.0)
                .center_y()
                .justify_between()
                .child(text("Playing from").font(font::small(550.0)).color(t.on_glass).single_line())
                .child(from_service("docked", service, true)),
        );
    }
    let card = Glass::THICK
        .from(col().key("docked-more-card").radius(22.0).continuous_corners(), "player-more", TRIGGER)
        .role("dialog")
        .label("Player controls")
        .w(W)
        .focus_group()
        .no_focus_ring()
        .focusable(true)
        .no_window_drag()
        .transition(rune::Transition::none())
        .child(cadence_widgets::menu::contents(ui, parts))
        .focus_return(TRIGGER)
        .on_escape(|ui: &mut Ui, _| close(ui))
        .modal_tx(true, |ui: &mut Ui, tx: &mut Tx| {
            close(ui);
            tx.instant();
        })
        .anchored_fit(TRIGGER, Side::Top, Align::End, clear_of_glass(ui, cx.window_width()))
        .anchored_margin(10.0);
    Some(cadence_widgets::menu::layer(ui, "docked-more-layer", card))
}
