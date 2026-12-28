//! The "Play on" picker: this computer or a paired phone, opening upward from the player bar.

use cadence_protocol::{RemotePairedDevice, RemoteServerState};
use cadence_ui::{Location, SettingsSection, Ui, tokens, tokens::font};
use rune::{Align, Anim, Color, Cursor, Cx, El, HasPopup, Side, Tx, col, el, row, text};

use cadence_widgets::{Icon, icon, motion};

use crate::bar::Tool;
use crate::state::{feature, feature_mut};

fn close(ui: &mut Ui) {
    feature_mut(ui).device_open = None;
}

fn open_phone_settings(ui: &mut Ui, tx: &mut Tx) {
    close(ui);
    ui.set_now_playing_open(false);
    ui.navigate(Location::Settings(SettingsSection::Phone), tx);
}

const DOCKED: &str = "docked-device-trigger";

/// The picker as a line of the player's card. Its menu then hangs from the card's own button.
pub fn device_tool(ui: &Ui) -> Tool {
    let active = ui.player.remote.active_output.as_ref();
    let label = active.map_or_else(|| "Play on…".to_owned(), |active| format!("Playing on {}", active.device_name));
    Tool::new(DOCKED.to_owned(), label, Icon::Devices, |ui, tx| {
        crate::more::close(ui);
        let state = feature_mut(ui);
        (state.device_open, state.device_from_more) = (Some(DOCKED.to_owned()), true);
        tx.focus_when_shown(format!("{DOCKED}-device-0"), false);
    })
    .accented(active.is_some().then(|| ui.accent()))
}

/// The trigger. `anchor` must be unique to the docked or floating player instance.
pub fn device_picker(ui: &Ui, anchor: &str, quiet: Color) -> El {
    let t = tokens();
    let remote = &ui.player.remote;
    let active = remote.active_output.as_ref();
    let label = active.map_or_else(|| "Play on".to_owned(), |active| format!("Playing on {}", active.device_name));
    let open = feature(ui).device_open.as_deref() == Some(anchor);
    let key = anchor.to_owned();
    el().key(anchor.to_owned())
        .role("button")
        .label(label.clone())
        .has_popup(HasPopup::Menu)
        .expanded(open)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .size(32.0, 32.0)
        .radius(16.0)
        .center()
        .hover_group()
        .hover_fill(t.glass_hover)
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .fill(if open {
            t.glass_hover
        } else if active.is_some() {
            ui.accent().alpha(0.14)
        } else {
            Color::TRANSPARENT
        })
        .press_scale(0.94)
        .press_motion(motion::PRESS, motion::PRESS)
        .focus_ring(2.0, 2.0, t.focus_ring)
        .help(label)
        .child(
            icon(
                Icon::Devices,
                18.0,
                if open {
                    t.t1
                } else if active.is_some() {
                    ui.accent()
                } else {
                    quiet
                },
            )
            .group_color(if open {
                t.t1
            } else if active.is_some() {
                ui.accent()
            } else {
                t.t1
            }),
        )
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            let was_open = feature(ui).device_open.as_deref() == Some(key.as_str());
            if was_open {
                close(ui);
            } else {
                feature_mut(ui).device_open = Some(key.clone());
                feature_mut(ui).device_from_more = false;
                tx.focus_when_shown(format!("{key}-device-0"), false);
            }
        })
}

fn device_line(device: &RemotePairedDevice, playing: bool) -> &'static str {
    if playing {
        "Playing now"
    } else if device.online {
        "Connected"
    } else {
        "Not connected"
    }
}

#[allow(clippy::too_many_arguments)]
fn menu_row(
    key: String,
    icon_kind: Icon,
    name: String,
    sub: String,
    current: bool,
    disabled: bool,
    dot: bool,
    accent: Color,
    action: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let t = tokens();
    let current_color = cadence_ui::color::mix(t.t1, accent, 0.45);
    let row_color = if current { current_color } else { t.on_glass };
    let mut item = row()
        .key(key)
        .role("menuitemradio")
        .checked(current)
        .label(format!("{name}, {sub}"))
        .focusable(!disabled)
        .disabled(disabled)
        .cursor(if disabled { Cursor::Default } else { Cursor::Pointer })
        .w_full()
        .min_w(240.0)
        .px(10.0)
        .py(8.0)
        .radius(11.0)
        .center_y()
        .gap(11.0)
        .hover_fill(t.glass_hover)
        .hover_motion(Anim::INSTANT, Anim::INSTANT)
        .focus_fill(t.glass_hover)
        .no_focus_ring()
        .child(icon(icon_kind, 18.0, if disabled { t.t3.alpha(0.45) } else { row_color }))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(1.0)
                .child(
                    text(name)
                        .font(font::small(650.0))
                        .color(if current {
                            row_color
                        } else if disabled {
                            t.t3
                        } else {
                            t.t1
                        })
                        .truncate(),
                )
                .child(
                    text(sub)
                        .font(font::caption(400.0))
                        .color(if current { cadence_ui::color::mix(t.t2, accent, 0.35) } else { t.on_glass })
                        .truncate(),
                ),
        );
    if dot {
        item = item.child(el().key("online-dot").size(7.0, 7.0).radius(3.5).fill(Color::srgb_u8(86, 210, 126)).a11y_hidden());
    }
    if !disabled {
        item = item.on_press(action);
    }
    item
}

/// The open output menu, anchored above its trigger.
pub fn overlay(ui: &Ui, cx: &mut Cx<Ui>) -> Option<El> {
    let anchor = feature(ui).device_open.clone()?;
    let t = tokens();
    let remote = &ui.player.remote;
    let active = remote.active_output.as_ref();
    let has_track = ui.player.snapshot.current.is_some();
    let playing_here = ui.player.local_snapshot.status == cadence_protocol::PlaybackStatus::Playing;
    let server_on = matches!(remote.server, RemoteServerState::On { .. });
    let accent = ui.accent();

    let mut rows = col().key("device-menu-rows").w_full().padding(5.0);
    rows = rows
        .child(text("Play on").key("device-menu-head").font(font::caption(550.0)).color(t.on_glass).px(10.0).pt(7.0).pb(5.0).a11y_hidden());

    if let RemoteServerState::Error { message } = &remote.server {
        rows = rows.child(
            text(message.clone())
                .key("device-menu-error")
                .role("alert")
                .font(font::caption(550.0))
                .color(Color::srgb_u8(255, 128, 128))
                .px(10.0)
                .pb(4.0)
                .wrap(),
        );
    }

    let computer_sub = if active.is_some() {
        "Bring playback back here"
    } else if playing_here {
        "Playing here"
    } else if has_track {
        "Paused"
    } else {
        "Ready"
    };
    rows = rows.child(menu_row(
        format!("{anchor}-device-0"),
        Icon::Computer,
        "This computer".into(),
        computer_sub.into(),
        active.is_none(),
        false,
        false,
        accent,
        |ui, _| {
            if ui.player.remote.active_output.is_some() {
                ui.play_here();
            }
            close(ui);
        },
    ));

    if server_on {
        for (index, device) in remote.devices.iter().enumerate() {
            let is_active = active.is_some_and(|active| active.device_id == device.id);
            let disabled = !is_active && (!device.online || !has_track);
            let id = device.id.clone();
            rows = rows.child(menu_row(
                format!("{anchor}-device-{}", index + 1),
                Icon::Phone,
                device.name.clone(),
                device_line(device, is_active).into(),
                is_active,
                disabled,
                device.online && !is_active,
                accent,
                move |ui, _| {
                    if !is_active {
                        ui.play_on_phone(id.clone());
                    }
                    close(ui);
                },
            ));
        }
    }

    rows = rows.child(el().key("device-menu-separator").h(1.0).mx(6.0).my(5.0).fill(Color::WHITE.alpha(0.1)).a11y_hidden());
    let link_label = if !server_on {
        "Set up phone sync"
    } else if remote.devices.is_empty() {
        "Pair a phone"
    } else {
        "Phone settings"
    };
    rows = rows.child(
        el().key(format!("{anchor}-device-settings"))
            .role("menuitem")
            .label(link_label)
            .focusable(true)
            .cursor(Cursor::Pointer)
            .w_full()
            .h(34.0)
            .px(10.0)
            .radius(11.0)
            .center_y()
            .hover_fill(t.glass_hover)
            .hover_motion(Anim::INSTANT, Anim::INSTANT)
            .focus_fill(t.glass_hover)
            .no_focus_ring()
            .child(text(link_label).font(font::small(400.0)).color(t.t1).truncate())
            .on_press(open_phone_settings),
    );

    let gap = if anchor == DOCKED { crate::styles::clear_of_glass(ui, cx.window_width()) } else { 14.0 };
    let hangs_from = if feature(ui).device_from_more { crate::more::TRIGGER.to_owned() } else { anchor.clone() };
    let panel = cadence_widgets::menu::surface(ui, format!("{anchor}-device-menu"), Some(&hangs_from))
        .label("Play on")
        .min_w(260.0)
        .max_w(320.0)
        .child(cadence_widgets::menu::contents(ui, rows))
        .focus_return(hangs_from.clone())
        .on_escape(|ui: &mut Ui, _| close(ui))
        .modal_tx(true, |ui: &mut Ui, tx: &mut Tx| {
            close(ui);
            tx.instant();
        })
        .anchored_fit(hangs_from, Side::Top, Align::End, gap)
        .anchored_margin(8.0);

    Some(cadence_widgets::menu::layer(ui, format!("{anchor}-device-layer"), panel))
}
