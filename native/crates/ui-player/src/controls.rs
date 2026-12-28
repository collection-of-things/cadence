//! Transport, seek and volume controls. Seek uses the shared drag slider's geometry and input
//! handling; its keyboard path commits immediately while a pointer drag only previews.

use cadence_protocol::{PlaybackStatus, RepeatMode};
use cadence_ui::{Ui, tokens, tokens::font};
use rune::{Color, Cursor, El, Key, KeyEvent, Live, Shadow, Transition, Tx, el, row, text};

use cadence_widgets::{ControlRing, DragSlider, Icon, SliderKind, SliderStep, icon, motion, speaker_icon};

use crate::state::{feature, feature_mut};

fn active_capabilities(ui: &Ui) -> Option<&cadence_protocol::RouteCapabilities> {
    ui.player.active_route().and_then(|route| ui.player.capabilities_of(route))
}

#[allow(clippy::too_many_arguments)]
fn control_button(
    key: impl Into<String>,
    label: impl Into<String>,
    help: impl Into<String>,
    which: Icon,
    icon_size: f32,
    on: bool,
    disabled: bool,
    accent: Color,
    side: bool,
    action: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let t = tokens();
    let color = if on {
        accent
    } else if side {
        t.t2
    } else {
        t.t1
    };
    let hot = if on { accent } else { t.t1 };
    el().key(key.into())
        .role("button")
        .label(label.into())
        .checked(on)
        .focusable(!disabled)
        .disabled(disabled)
        .cursor(if disabled { Cursor::Default } else { Cursor::Pointer })
        .size(38.0, 34.0)
        .radius(17.0)
        .center()
        .opacity(if disabled { 0.32 } else { 1.0 })
        .hover_group()
        .hover_fill(t.glass_hover)
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .press_scale(0.96)
        .press_motion(motion::PRESS, motion::PRESS)
        .control_ring(!disabled, 2.0, 2.0, t.focus_ring)
        .help(help)
        .child(icon(which, icon_size, color).group_color(hot))
        .on_press(action)
}

fn side_button(
    key: impl Into<String>,
    label: &str,
    which: Icon,
    on: bool,
    disabled: bool,
    accent: Color,
    action: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    control_button(key, label, label, which, 18.0, on, disabled, accent, true, action)
}

/// How a transport is drawn.
#[derive(Clone, Copy)]
pub struct TransportLook {
    /// Shuffle and repeat stand on both sides of it.
    pub sides: bool,
    pub previous: bool,
    /// Play is a white disc this wide, and the buttons beside it grow with it.
    pub disc: Option<f32>,
    /// Play is a glyph like the buttons beside it, as large as a `disc` would be if there is one.
    pub plain: bool,
    pub gap: f32,
}

impl TransportLook {
    pub const fn bar(compact: bool) -> Self {
        Self { sides: !compact, previous: true, disc: None, plain: false, gap: 4.0 }
    }

    /// How wide it is.
    pub fn width(self) -> f32 {
        let (play, beside) = self.disc.map_or((44.0, 38.0), |side| (side, side * 0.8));
        play + if self.previous { 2.0 } else { 1.0 } * (beside + self.gap) + if self.sides { 2.0 * (38.0 + self.gap) } else { 0.0 }
    }
}

/// The disc and its two glyphs, which take each other's place in one spot.
fn play_disc(play: El, side: f32, show_pause: bool, moves: bool) -> El {
    play.size(side, side)
        .radius(side / 2.0)
        .fill(Color::WHITE.alpha(0.94))
        .hover_fill(Color::WHITE)
        .box_shadow(Shadow { y: 8.0, blur: 24.0, spread: -6.0, color: Color::BLACK.alpha(0.45), ..Shadow::default() })
        .shadow_outside()
        .child(play_glyph(side, side * 0.46, show_pause, moves, Color::srgb_u8(0x17, 0x16, 0x1a)))
}

fn play_glyph(side: f32, glyph: f32, show_pause: bool, moves: bool, ink: Color) -> El {
    let which = if show_pause { Icon::Pause } else { Icon::Play };
    let swap = if moves { Transition::scale(0.72).combined(Transition::opacity()) } else { Transition::none() };
    el().key(if show_pause { "to-pause" } else { "to-play" })
        .absolute(0.0, 0.0)
        .size(side, side)
        .center()
        // The triangle's weight is left of its box's middle.
        .offset(if show_pause { 0.0 } else { side * 0.03 }, 0.0)
        .animated_changes()
        .transition(swap)
        .transition_motion(motion::FADE, motion::CONTROL)
        .a11y_hidden()
        .child(icon(which, glyph, ink))
}

/// Shuffle, previous, play or pause, next and repeat, in this order for the eye and the keyboard.
pub fn transport(ui: &Ui, prefix: &str, look: TransportLook) -> El {
    let [shuffle, previous, play, next, repeat] = transport_buttons(ui, prefix, look);
    row()
        .key(format!("{prefix}-transport"))
        .center_y()
        .justify_center()
        .gap(look.gap)
        .children(look.sides.then_some(shuffle))
        .children(look.previous.then_some(previous))
        .child(play)
        .child(next)
        .children(look.sides.then_some(repeat))
}

/// The buttons of a transport, one by one.
pub fn transport_buttons(ui: &Ui, prefix: &str, look: TransportLook) -> [El; 5] {
    let t = tokens();
    let accent = ui.accent();
    let status = ui.player.snapshot.status;
    let repeat = ui.player.queue.repeat;
    let shuffle = ui.player.queue.shuffle;
    let has_track = ui.player.snapshot.current.is_some() || !ui.player.queue.items.is_empty();
    let cap = active_capabilities(ui);
    let show_pause = ui.player.shows_pause();
    let busy = matches!(status, PlaybackStatus::Loading | PlaybackStatus::Buffering);
    let can_skip = cap.is_none_or(|c| c.playback.can_next_previous);
    let can_pause = cap.is_none_or(|c| c.playback.can_pause);

    let shuffle_btn =
        side_button(format!("{prefix}-shuffle"), "Shuffle", Icon::Shuffle, shuffle, false, accent, |ui, _| ui.toggle_shuffle());
    let skip_icon = look.disc.map_or(24.0, |side| side * 0.5);
    let prev = control_button(
        format!("{prefix}-previous"),
        "Previous track",
        "Previous",
        Icon::Prev,
        skip_icon,
        false,
        !can_skip || !has_track,
        accent,
        false,
        |ui, _| ui.previous(),
    );

    // On the docked player, play is a pill of the room's paper.
    let paper = prefix == "docked" && has_track && !look.plain;
    let play_icon = if show_pause { Icon::Pause } else { Icon::Play };
    let play_label = if show_pause { "Pause" } else { "Play" };
    let mut play = el()
        .key(format!("{prefix}-play"))
        .role("button")
        .label(play_label)
        .focusable(!((show_pause && !can_pause) || !has_track))
        .disabled((show_pause && !can_pause) || !has_track)
        .cursor(if (show_pause && !can_pause) || !has_track { Cursor::Default } else { Cursor::Pointer })
        .size(44.0, 36.0)
        .radius(18.0)
        .fill(if paper { ui.room.light()[2] } else { Color::TRANSPARENT })
        .center()
        .opacity(if busy {
            0.55
        } else if (show_pause && !can_pause) || !has_track {
            0.4
        } else {
            1.0
        })
        .hover_fill(if paper { Color::WHITE } else { t.glass_hover })
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .press_scale(0.93)
        .press_motion(motion::PRESS, motion::PRESS)
        .control_ring(!((show_pause && !can_pause) || !has_track), 2.0, 2.0, t.focus_ring)
        .help(play_label)
        .on_press(|ui: &mut Ui, tx: &mut Tx| ui.toggle_play(tx, true));
    play = match look.disc {
        Some(side) if look.plain => {
            play.size(side, side).radius(side / 2.0).child(play_glyph(side, side * 0.72, show_pause, ui.moves(), t.t1))
        }
        Some(side) => play_disc(play, side, show_pause, ui.moves()),
        None => play.child(
            el().key("icon-swap")
                .center()
                .offset(if show_pause { 0.0 } else { 1.0 }, 0.0)
                .child(icon(play_icon, if paper { 20.0 } else { 28.0 }, if paper { ui.room.stage() } else { t.t1 }))
                .a11y_hidden(),
        ),
    };
    // Round, so that a hover is a circle beside the disc.
    let beside_disc = |button: El| match look.disc {
        Some(side) => button.size(side * 0.8, side * 0.8).radius(side * 0.4),
        None => button,
    };

    let next = control_button(
        format!("{prefix}-next"),
        "Next track",
        "Next",
        Icon::Next,
        skip_icon,
        false,
        !can_skip || !has_track,
        accent,
        false,
        |ui, _| ui.next(),
    );

    let repeat_label = match repeat {
        RepeatMode::Off => "Repeat: off",
        RepeatMode::All => "Repeat: all",
        RepeatMode::One => "Repeat: one",
    };
    let mut repeat_button =
        side_button(format!("{prefix}-repeat"), repeat_label, Icon::Repeat, repeat != RepeatMode::Off, false, accent, |ui, _| {
            ui.cycle_repeat()
        });
    if repeat == RepeatMode::One {
        repeat_button = repeat_button.child(
            el().key("repeat-one")
                .absolute(24.0, 4.0)
                .min_w(11.0)
                .h(11.0)
                .radius(6.0)
                .center()
                .fill(accent)
                .a11y_hidden()
                .child(text("1").font(font::micro(700.0)).color(ui.accent_ink()).single_line()),
        );
    }

    [shuffle_btn, beside_disc(prev), play, beside_disc(next), repeat_button]
}

/// Publish a seek position and its width-dependent paint offsets together. Input paths use this
/// so even a sub-pixel seek lands exactly; playback's throttled writer lives in `player_poll`.
fn publish_seek_position(ui: &Ui, ratio: f32) {
    feature(ui).place_seek(ratio.clamp(0.0, 1.0));
}

/// Keyboard seeks are immediate and match `SeekBar.tsx`; pointer input is left to the shared
/// slider, which previews through its `Live` value and commits in `on_commit`.
fn seek_key_preview(duration_ms: f64, ev: &KeyEvent, ui: &mut Ui, _tx: &mut Tx) -> bool {
    if ev.mods.cmd || ev.mods.ctrl || ev.mods.alt {
        return false;
    }
    let now = ui.player.clock.now();
    let target = match ev.key {
        Key::Right | Key::Up => Some(now + 5000.0),
        Key::Left | Key::Down => Some(now - 5000.0),
        Key::PageUp => Some(now + duration_ms / 10.0),
        Key::PageDown => Some(now - duration_ms / 10.0),
        Key::Home => Some(0.0),
        Key::End => Some(duration_ms),
        _ => None,
    };
    let Some(target) = target else { return false };
    let target = target.clamp(0.0, duration_ms.max(0.0));
    ui.seek(target);
    let duration = duration_ms.max(1.0);
    publish_seek_position(ui, (target / duration) as f32);
    true
}

#[allow(clippy::too_many_arguments)]
fn seek_track(
    key: &str,
    width: f32,
    hit_h: f32,
    track_h: f32,
    bg: Color,
    fill: Color,
    fill_offset: &Live<[f32; 2]>,
    rest: f32,
    hot: f32,
) -> El {
    el().key(key)
        .absolute(0.0, (hit_h - track_h) / 2.0)
        .size(width, track_h)
        .radius(5.0)
        .clip_rounded(5.0)
        .fill(bg)
        .group_opacity(rest, hot)
        .group_motion(rune::Anim::INSTANT, rune::Anim::INSTANT)
        .a11y_hidden()
        .child(el().key("fill").size(width, track_h).live_offset(fill_offset).fill(fill))
}

fn seek_knob(width: f32, hit_h: f32, offset: &Live<[f32; 2]>, playback: bool, hidden: bool) -> El {
    let key = if playback { "playback-knob" } else { "scrub-knob" };
    let _ = width;
    el().key(key)
        .absolute(-5.5, (hit_h - 11.0) / 2.0)
        .size(11.0, 11.0)
        .live_offset(offset)
        .radius(5.5)
        .fill(Color::WHITE)
        .shadow(1.0, 4.0, Color::BLACK.alpha(0.5))
        .group_opacity(0.0, 1.0)
        .group_motion(rune::Anim::INSTANT, rune::Anim::INSTANT)
        .opacity(if hidden { 0.0 } else { 1.0 })
        .a11y_hidden()
}

/// The player's seek line. The shared slider keeps React's pointer and keyboard input semantics;
/// playback paint is bound to the same `Live` position the poll hook writes, so neither the view
/// nor a render-time tween has to run for the line to move.
pub fn seek_slider(ui: &Ui, prefix: &str, width: f32) -> El {
    seek_slider_in(ui, prefix, width, SeekLook::Line)
}

/// How the song's line is drawn.
#[derive(Clone, Copy, PartialEq)]
pub enum SeekLook {
    /// A rail that fills, with a knob under the pointer.
    Line,
    /// The same, drawn finer along the edge of the glass.
    Thin,
    /// Nothing but the readout over the pointer: the caller draws the rest from [`Playheads`].
    Bare(f32),
}

/// Where the line has got to: what plays, and what the pointer drags instead while it does.
pub struct Playheads {
    pub playing: crate::state::SeekLine,
    pub scrubbing: crate::state::SeekLine,
    pub playing_opacity: Live<f32>,
    pub scrubbing_opacity: Live<f32>,
}

/// The heads of the seek bar of `prefix` at `width`.
pub fn playheads(ui: &Ui, prefix: &str, width: f32) -> Playheads {
    let state = feature(ui);
    let duration = ui.player.snapshot.duration_ms;
    let ratio = if duration > 0.0 { (ui.player.clock.now() / duration).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let playing = state.seek_line(prefix, width, ratio);
    if !state.seek_scrubbing {
        state.place_seek(ratio);
    }
    Playheads {
        playing,
        scrubbing: state.scrub_line.at(width),
        playing_opacity: state.scrub_shown[0].clone(),
        scrubbing_opacity: state.scrub_shown[1].clone(),
    }
}

pub fn seek_slider_in(ui: &Ui, prefix: &str, width: f32, look: SeekLook) -> El {
    let duration = ui.player.snapshot.duration_ms;
    let can_seek = active_capabilities(ui).is_none_or(|cap| cap.playback.can_seek);
    let disabled = !can_seek || duration <= 0.0;
    let duration_for_commit = duration.max(1.0);
    let position = feature(ui).seek_position.clone();
    // Pointer scrubbing has its own head. Playback stays underneath, hidden for the drag, so the
    // pointer position is always the position on screen.
    let heads = playheads(ui, prefix, width);
    let (playback_fill, playback_knob) = (heads.playing.fill.clone(), heads.playing.knob.clone());
    let (scrub_fill, scrub_knob) = (heads.scrubbing.fill.clone(), heads.scrubbing.knob.clone());
    let (playback_opacity, scrub_opacity) = (heads.playing_opacity.clone(), heads.scrubbing_opacity.clone());
    let scrub = heads.scrubbing;
    let playback_change_opacity = playback_opacity.clone();
    let scrub_change_opacity = scrub_opacity.clone();
    let playback_commit_opacity = playback_opacity.clone();
    let scrub_commit_opacity = scrub_opacity.clone();

    let slider = DragSlider::new(format!("{prefix}-seek"), &position)
        .kind(SliderKind::Seek)
        .width(width)
        .label("Seek")
        .disabled(disabled)
        .accent(Color::TRANSPARENT)
        .step(SliderStep { arrow: (5000.0 / duration_for_commit) as f32, page: 0.10 })
        .value_text(move |value| crate::format::format_time(f64::from(value) * duration_for_commit))
        .on_change(move |ui, value, tx| {
            feature_mut(ui).seek_scrubbing = true;
            scrub.place(value);
            playback_change_opacity.snap(0.0);
            scrub_change_opacity.snap(1.0);
            tx.live_only();
        })
        .on_commit(move |ui, value, _| {
            ui.seek(f64::from(value) * duration_for_commit);
            feature_mut(ui).seek_scrubbing = false;
            publish_seek_position(ui, value);
            playback_commit_opacity.snap(1.0);
            scrub_commit_opacity.snap(0.0);
        })
        .build()
        .no_focus_ring()
        .layer_opacity(0.0)
        .absolute(0.0, if let SeekLook::Bare(_) = look { 0.0 } else { -2.0 })
        .h(if let SeekLook::Bare(height) = look { height } else { 20.0 })
        .on_step({
            let position = position.clone();
            move |ui: &mut Ui, steps: i32, _: &mut Tx| {
                let amount =
                    if steps.abs() >= 10 { 0.10 * steps.signum() as f32 } else { (5000.0 / duration_for_commit) as f32 * steps as f32 };
                let next = (position.get() + amount).clamp(0.0, 1.0);
                publish_seek_position(ui, next);
                ui.seek(f64::from(next) * duration_for_commit);
            }
        })
        .on_step_limit({
            move |ui: &mut Ui, end: bool, _: &mut Tx| {
                let next = if end { 1.0 } else { 0.0 };
                publish_seek_position(ui, next);
                ui.seek(f64::from(next) * duration_for_commit);
            }
        })
        .on_set_value({
            move |ui: &mut Ui, next: f64, _: &mut Tx| {
                let next = next.clamp(0.0, 1.0) as f32;
                publish_seek_position(ui, next);
                ui.seek(f64::from(next) * duration_for_commit);
            }
        })
        .on_key_preview(move |ui: &mut Ui, ev: &KeyEvent, tx: &mut Tx| !disabled && seek_key_preview(duration, ev, ui, tx));

    let hit_h = if let SeekLook::Bare(height) = look { height } else { 16.0 };
    let fill_color = if disabled {
        tokens().t1.alpha(0.4)
    } else if ui.player.snapshot.status == PlaybackStatus::Playing {
        if prefix == "docked" { ui.accent() } else { tokens().t1 }
    } else {
        tokens().t1.alpha(0.55)
    };
    let track_bg = Color::WHITE.alpha(0.2);
    let visual = el()
        .key("seek-visual")
        .size(width, hit_h)
        .focus_ring_for(format!("{prefix}-seek"), 2.0, 3.0, Color::srgb_u8(190, 190, 210).alpha(0.9))
        .focus_ring_radius(6.0)
        .a11y_hidden();
    let (rest, hot) = if look == SeekLook::Thin { (3.0, 5.0) } else { (5.0, 7.0) };
    let line = |visual: El| {
        visual
            .child(
                seek_track("playback-track-5", width, hit_h, rest, track_bg, fill_color, &playback_fill, 1.0, 0.0)
                    .live_opacity(&playback_opacity),
            )
            .child(
                seek_track("playback-track-7", width, hit_h, hot, track_bg, fill_color, &playback_fill, 0.0, 1.0)
                    .live_opacity(&playback_opacity),
            )
            .child(
                seek_track("scrub-track-5", width, hit_h, rest, track_bg, fill_color, &scrub_fill, 1.0, 0.0).live_opacity(&scrub_opacity),
            )
            .child(seek_track("scrub-track-7", width, hit_h, hot, track_bg, fill_color, &scrub_fill, 0.0, 1.0).live_opacity(&scrub_opacity))
            .child(seek_knob(width, hit_h, &playback_knob, true, disabled).live_opacity(&playback_opacity))
            .child(seek_knob(width, hit_h, &scrub_knob, false, disabled).live_opacity(&scrub_opacity))
    };
    let visual = if let SeekLook::Bare(_) = look { visual } else { line(visual) };

    let state = feature(ui);
    let tip_x = state.seek_tip_x.clone();
    let tip_opacity = state.seek_tip_opacity.clone();
    let tip_text = state.seek_tip_text.clone();
    let move_x = tip_x.clone();
    let move_text = tip_text.clone();
    let move_opacity = tip_opacity.clone();
    let hover_opacity = tip_opacity.clone();
    el().key(format!("{prefix}-seek-hover"))
        .size(width, hit_h)
        // The pointer is over this, not over the drawn parts above the slider, so this lights them.
        .hover_group()
        .child(slider)
        .child(visual)
        .child(
            // Wider than any time, and centred on the pointer, so the label stays centred
            // whatever its width.
            row().key("seek-tip-place").absolute(-60.0, -25.0).w(120.0).justify_center().live_offset(&tip_x).a11y_hidden().child(
                el().key("seek-tip")
                    .px(7.0)
                    .py(3.0)
                    .radius(6.0)
                    .fill(rune::oklcha(0.22, 0.007, 285.0, 0.95))
                    .live_opacity(&tip_opacity)
                    .child(
                        text("")
                            .key("seek-tip-text")
                            .live_text_reflow(&tip_text)
                            .font(font::tabular(font::micro(550.0)))
                            .color(Color::WHITE)
                            .single_line(),
                    ),
            ),
        )
        .on_pointer_move_local(move |_ui: &mut Ui, point, tx: &mut Tx| {
            if disabled {
                return;
            }
            let ratio = (point.x / width).clamp(0.0, 1.0);
            move_x.snap([ratio * width, 0.0]);
            move_text.set_instant(crate::format::format_time(f64::from(ratio) * duration));
            move_opacity.snap(1.0);
            tx.live_only();
        })
        .on_hover_change(move |_ui: &mut Ui, inside: bool, tx: &mut Tx| {
            if !inside {
                hover_opacity.snap(0.0);
                tx.live_only();
            }
        })
}

fn send_volume(ui: &mut Ui, value: f32) {
    let value = value.clamp(0.0, 1.0);
    let muted = ui.player.snapshot.muted;
    let state = feature_mut(ui);
    if state.volume_sent == Some(value) && !muted {
        return;
    }
    state.volume_sent = Some(value);
    state.volume_settle = state.volume_settle.wrapping_add(1);
    ui.set_volume(f64::from(value));
}

/// Mute plus the knobless 76/104 pt volume bar. Levels are already levels; no gain conversion.
pub fn volume_control(ui: &Ui, prefix: &str, width: f32) -> El {
    let t = tokens();
    let state = feature(ui);
    let muted = ui.player.snapshot.muted;
    let volume = if muted { 0.0 } else { state.volume_sent.unwrap_or(ui.player.snapshot.volume as f32) };
    let position = state.volume_position.clone();
    let slider = DragSlider::new(format!("{prefix}-volume"), &position)
        .kind(SliderKind::Volume)
        .width(width)
        .stretch(&state.volume_stretch)
        .visuals(&state.volume_visuals)
        .label("Volume")
        .step(SliderStep { arrow: 0.05, page: 0.10 })
        .value_text(|value| format!("{}", (value * 100.0).round() as u32))
        .on_change(|ui, value, tx| {
            send_volume(ui, value);
            tx.live_only();
        })
        .on_commit(|ui, value, tx| {
            send_volume(ui, value);
            let settle = feature_mut(ui).volume_settle;
            ui.after(tx, ("player-volume-settle", settle), 0.6, move |ui, tx| {
                let volume = ui.player.snapshot.volume as f32;
                let state = feature_mut(ui);
                if state.volume_settle == settle {
                    state.volume_sent = None;
                    state.volume_position.snap(volume);
                }
                tx.live_only();
                false
            });
        })
        .build()
        .a11y_value(if muted { "Muted".into() } else { format!("{}%", (volume * 100.0).round() as u32) })
        .on_key_preview(|ui: &mut Ui, ev: &KeyEvent, tx: &mut Tx| {
            // Shift+arrow is React's coarse 10% step. Ordinary arrows use the shared slider's 5%.
            if !ev.mods.shift {
                return false;
            }
            let delta = match ev.key {
                Key::Right | Key::Up => 0.1,
                Key::Left | Key::Down => -0.1,
                _ => return false,
            };
            let next = (feature(ui).volume_position.get() + delta).clamp(0.0, 1.0);
            feature_mut(ui).volume_position.snap(next);
            send_volume(ui, next);
            tx.instant();
            true
        });

    let mute_label = if muted { "Unmute" } else { "Mute" };
    let speaker = el()
        .key(format!("{prefix}-mute"))
        .role("button")
        .label(mute_label)
        .checked(muted)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .size(32.0, 32.0)
        .radius(17.0)
        .center()
        .hover_group()
        .hover_fill(t.glass_hover)
        .press_scale(0.96)
        .press_motion(motion::PRESS, motion::PRESS)
        .focus_ring(2.0, 2.0, t.focus_ring)
        .help(if muted { "Unmute (M)" } else { "Mute (M)" })
        .child(
            icon(speaker_icon(volume, muted), 18.0, t.on_glass)
                .group_color(t.t1)
                .live_offset(state.volume_stretch.push.smooth(motion::SPRING_UI))
                .live_scale(state.volume_stretch.swell.smooth(motion::SPRING_UI)),
        )
        .on_press(|ui: &mut Ui, tx: &mut Tx| {
            ui.without_motion(tx, |ui, _| ui.toggle_mute());
        });

    let mut out = row().key(format!("{prefix}-vol")).center_y().gap(4.0).mr(if width > 32.0 { 8.0 } else { 0.0 }).child(speaker);
    if width > 32.0 {
        out = out.child(slider.transition(rune::Transition::none()).transition_motion(rune::Anim::INSTANT, rune::Anim::INSTANT));
    }
    out
}
