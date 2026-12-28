//! The service switcher at the head of the sidebar: the service the listener is in, by its mark
//! and name, and the menu of all of them that it opens.

use cadence_ui::services::{Account, SERVICES, Service};
use cadence_ui::{Ui, font, tokens};
use cadence_widgets::{Icon, icon, motion, service_tile};
use rune::{Align, Anim, Color, Cursor, Cx, El, Key, KeyEvent, Side, Transition, Tx, col, el, row, text};

use crate::ShellState;

const ROW_H: f32 = 50.0;

fn standing(account: Account) -> &'static str {
    match account {
        Account::NotNeeded => "On this computer",
        Account::SignedIn => "Signed in",
        Account::SignedOut => "Not signed in",
        Account::SigningIn => "Waiting for sign-in…",
        Account::Unknown => "Unavailable",
    }
}

/// A small dot on the tile of a service that waits for the listener to sign in.
pub(crate) fn wants_account(account: Account) -> Option<El> {
    matches!(account, Account::SignedOut | Account::SigningIn).then(|| {
        el().key("wants-account")
            .pin(Some(-2.0), Some(-2.0), None, None)
            .size(10.0, 10.0)
            .radius(5.0)
            .fill(rune::oklch(0.8, 0.15, 75.0))
            .border(2.0, Color::srgb_u8(0x24, 0x23, 0x26))
            .a11y_hidden()
    })
}

fn names(service: &Service, line: &str) -> El {
    let t = tokens();
    col()
        .key(format!("names-{}", service.key))
        .transition(Transition::none())
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(1.0)
        .child(text(service.name).font(font::small(650.0)).color(t.t1).truncate())
        .child(text(line.to_owned()).font(font::micro(450.0)).color(t.t3).truncate())
}

/// The service's mark, `side` points square. A new service's lands on the spot the last one left.
fn mark(ui: &Ui, service: &'static Service, side: f32, moves: bool) -> El {
    let arrives = if moves { Transition::scale(0.7).combined(Transition::opacity()) } else { Transition::none() };
    el().key(format!("mark-{}", service.key))
        .transition(Transition::asymmetric(arrives, Transition::none()))
        .transition_motion(motion::SPRING_UI, Anim::INSTANT)
        .transition_opacity_motion(motion::FADE, Anim::INSTANT)
        .child(service_tile(service, side))
        .children(wants_account(service.account(ui)))
}

/// What opens the menu, without its look. `place` tells the sidebar's own from the one in the
/// Now Playing drawer, which can be there at the same time.
fn opener(ui: &Ui, place: &'static str, narrow: bool) -> El {
    let service = ui.service();
    let account = service.account(ui);
    let help = format!("{}, {}. Switch music service", service.name, standing(account).to_lowercase());
    row()
        .key(format!("{place}-switcher"))
        .role("button")
        .label(format!("Music service: {}, {}", service.name, standing(account).to_lowercase()))
        .help(if narrow { help } else { "Switch music service".into() })
        .expanded(ui.feature::<ShellState>().switcher == Some(place))
        .focusable(true)
        .keyboard_focus_only()
        .cursor(Cursor::Pointer)
        .w_full()
        .center_y()
        .gap(10.0)
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .press_scale(0.98)
        .press_motion(motion::PRESS, motion::PRESS)
        .transition(Transition::none())
        .focus_ring(2.0, 2.0, tokens().focus_ring)
        .hover_group()
        .press_on_down()
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            let state = ui.feature_mut::<ShellState>();
            if state.switcher == Some(place) {
                state.switcher = None;
            } else {
                state.switcher = Some(place);
                tx.focus_when_shown(format!("switch-{}", ui.service().key), false);
            }
        })
}

/// The switcher as it stands in the Classic sidebar.
pub fn switcher(ui: &Ui, place: &'static str, narrow: bool, moves: bool) -> El {
    let t = tokens();
    let service = ui.service();
    let open = ui.feature::<ShellState>().switcher == Some(place);
    let tile = mark(ui, service, 30.0, moves);
    let head = opener(ui, place, narrow)
        .h(ROW_H)
        .radius(13.0)
        .fill(Color::WHITE.alpha(if open { 0.13 } else { 0.07 }))
        .hover_fill(Color::WHITE.alpha(if open { 0.13 } else { 0.11 }))
        .border(1.0, Color::WHITE.alpha(0.07));
    if narrow {
        head.justify_center().child(tile)
    } else {
        head.pl(9.0)
            .pr(10.0)
            .child(tile)
            .child(names(service, standing(service.account(ui))))
            .child(icon(Icon::Selector, 13.0, t.t3).group_color(t.t1))
    }
}

/// The switcher as the title of a sidebar: the mark and the name, and a plate only under the
/// pointer. It speaks of the account when something is wrong with it.
pub fn headline(ui: &Ui, place: &'static str, narrow: bool, moves: bool) -> El {
    let service = ui.service();
    let open = ui.feature::<ShellState>().switcher == Some(place);
    let head = opener(ui, place, narrow)
        .h(HEADLINE_H)
        .radius(12.0)
        .fill(if open { tokens().well_hi } else { Color::TRANSPARENT })
        .hover_fill(if open { tokens().well_hi } else { tokens().well });
    if narrow {
        return head.justify_center().child(mark(ui, service, 30.0, moves));
    }
    title(head, ui, service, mark(ui, service, 26.0, moves)).child(icon(Icon::Selector, 12.0, tokens().t4).group_color(tokens().t1))
}

/// The same for a service that is on its way in and has no menu yet.
pub fn name_only(ui: &Ui, service: &'static Service, narrow: bool) -> El {
    let head = row().key("name-only").w_full().h(HEADLINE_H).center_y().gap(10.0);
    if narrow {
        return head.justify_center().child(service_tile(service, 30.0));
    }
    title(head, ui, service, el().key("mark").child(service_tile(service, 26.0)).children(wants_account(service.account(ui))))
}

const HEADLINE_H: f32 = 42.0;

fn title(head: El, ui: &Ui, service: &'static Service, mark: El) -> El {
    let t = tokens();
    let trouble = crate::sidebar::kit::trouble(service.account(ui));
    let name = text(service.name).font(crate::sidebar::kit::strong(16.5)).color(t.t1).truncate();
    let line = trouble.map(|said| text(said).key("said").font(font::micro(500.0)).color(t.t3).truncate());
    head.pl(6.0).pr(10.0).child(mark).child(
        col().key(format!("names-{}", service.key)).transition(Transition::none()).grow(1.0).shrink().min_w(0.0).child(name).children(line),
    )
}

fn close(ui: &mut Ui) {
    ui.feature_mut::<ShellState>().switcher = None;
}

/// The open menu, over everything.
pub fn menu(ui: &Ui, _: &mut Cx<Ui>) -> Option<El> {
    let place = ui.feature::<ShellState>().switcher?;
    let anchor = format!("{place}-switcher");
    let rows = SERVICES.iter().enumerate().map(|(index, service)| choice(ui, index, service));
    let list = col().key("switcher-list").w_full().padding(5.0).gap(2.0).children(rows);
    let panel = cadence_widgets::menu::surface(ui, "switcher-menu", Some(&anchor))
        .label("Music services")
        .w(248.0)
        .child(cadence_widgets::menu::contents(ui, list))
        .focus_return(anchor.clone())
        .on_escape(|ui: &mut Ui, _| close(ui))
        .modal_tx(true, |ui: &mut Ui, tx: &mut Tx| {
            close(ui);
            tx.instant();
        })
        .anchored_fit(anchor, Side::Bottom, Align::Start, 6.0)
        .anchored_round();
    Some(cadence_widgets::menu::layer(ui, "switcher-layer", panel))
}

fn choice(ui: &Ui, index: usize, service: &'static Service) -> El {
    let t = tokens();
    let here = service.platform == ui.player.platform;
    let account = service.account(ui);
    let playing = service.is_playing(ui);
    let line = if playing { "Playing now" } else { standing(account) };
    let shortcut = format!("{}{}", if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" }, index + 1);
    let end = if here { icon(Icon::Check, 14.0, t.t1) } else { text(shortcut).font(font::caption(450.0)).color(t.on_glass).single_line() };
    row()
        .key(format!("switch-{}", service.key))
        .role("menuitemradio")
        .label(format!("{}, {}", service.name, line.to_lowercase()))
        .checked(here)
        .focusable(true)
        .no_focus_ring()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(ROW_H)
        .pl(9.0)
        .pr(12.0)
        .radius(11.0)
        .center_y()
        .gap(11.0)
        .fill(if here { Color::WHITE.alpha(0.07) } else { Color::TRANSPARENT })
        .hover_fill(t.glass_hover)
        .hover_motion(Anim::INSTANT, Anim::INSTANT)
        .focus_fill(t.glass_hover)
        .child(el().key("mark").child(service_tile(service, 30.0)).children(wants_account(account)))
        .child(names(service, line))
        .child(end)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            close(ui);
            if ui.player.platform != service.platform {
                ui.open_service(service.platform, tx);
            }
        })
}

/// Command (or Control) and a service's place in the menu opens it from anywhere.
pub fn shortcut(ui: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    let command = if cfg!(target_os = "macos") { event.mods.cmd } else { event.mods.ctrl };
    let digit = match &event.key {
        Key::Command(digit) => digit.to_digit(10),
        Key::Text(text) => text.parse().ok(),
        _ => None,
    };
    let Some(index) = digit.filter(|_| command && !event.mods.alt && !event.mods.shift).and_then(|digit| digit.checked_sub(1)) else {
        return false;
    };
    let Some(service) = SERVICES.get(index as usize) else { return false };
    ui.without_motion(tx, |ui, tx| {
        close(ui);
        if ui.player.platform != service.platform {
            ui.open_service(service.platform, tx);
        }
    });
    true
}
