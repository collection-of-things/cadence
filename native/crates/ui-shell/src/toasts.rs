//! Route notices, bottom-left over the stage. `Toasts.tsx` and the toast rules in `styles.css`
//! and `motion.css` are the specification: they rise in from the bottom edge and sink back out
//! the same way.

use cadence_glass::Glass;
use cadence_ui::player::Toast;
use cadence_ui::{Ui, font, tokens};
use cadence_widgets::{ControlRing, Icon, icon, motion, route_badge};
use rune::{Anim, Color, Cursor, Curve, Cx, Easing, El, Tx, col, el, row, text};

use crate::{ShellState, TOAST_EXIT_S};

pub fn toasts(ui: &Ui, cx: &mut Cx<Ui>, stage_l: f32, ww: f32, wh: f32, moves: bool) -> El {
    let _ = cx;
    if ui.player.toasts.is_empty() {
        // Another element, or the first notice would travel here from where this one lies.
        return el().key("no-toasts").size(0.0, 0.0).a11y_hidden();
    }
    let st = ui.feature::<ShellState>();
    let enter: Anim = if moves { Anim::new(Curve::tween(0.24, Easing::EASE_OUT)) } else { Anim::INSTANT };
    let exit: Anim = if moves { Anim::new(Curve::tween(TOAST_EXIT_S as f32, Easing::EASE_OUT)) } else { Anim::INSTANT };
    let fade_enter: Anim = if moves { Anim::new(Curve::tween(0.18, Easing::EASE_OUT)) } else { Anim::INSTANT };
    let fade_exit: Anim = if moves { Anim::new(Curve::tween(TOAST_EXIT_S as f32, Easing::EASE_OUT)) } else { Anim::INSTANT };

    let mut list = col().key("toasts-list").gap(8.0).max_w(360.0);
    for toast in &ui.player.toasts {
        list = list.child(toast_row(ui, toast, st.leaving_toasts.contains(&toast.id), enter, exit, fade_enter, fade_exit));
    }

    // Below 1024px toasts move to the top, as `@media (max-width: 1024px)` has them.
    let narrow = ww < 1024.0;
    let placed = el().key("toasts").label("Notices").child(list);
    if narrow {
        placed.absolute(stage_l + 16.0, 68.0)
    } else {
        let bottom = cadence_ui::metrics::PLAYER_CLEAR + cadence_ui::metrics::GAP + 8.0;
        let _ = wh;
        placed.pin(Some(stage_l + 18.0), None, None, Some(bottom))
    }
}

fn toast_row(ui: &Ui, toast: &Toast, leaving: bool, enter: Anim, exit: Anim, fade_enter: Anim, fade_exit: Anim) -> El {
    let t = tokens();
    let id = toast.id;
    let unauthenticated = toast.code.as_deref() == Some("unauthenticated");

    let mut message =
        col().key("toast-text").min_w(0.0).shrink().child(text(toast.message.clone()).font(font::small(550.0)).color(t.t1).wrap_anywhere());
    if !unauthenticated && toast.retriable {
        message = message.child(text("Try again.").font(font::small(550.0)).color(t.on_glass).wrap());
    }

    let mut actions = row().key("toast-actions").center_y().gap(6.0);
    if unauthenticated {
        actions = actions.child(
            el().key("toast-action")
                .role("button")
                .label("Sign in")
                .focusable(true)
                .keyboard_focus_only()
                .cursor(Cursor::Pointer)
                .h(28.0)
                .px(11.0)
                .radius(14.0)
                .center()
                .fill(ui.accent())
                .hover_fill(cadence_ui::color::mix(ui.accent(), Color::WHITE, 0.12))
                .hover_motion(motion::CONTROL, motion::CONTROL)
                .press_scale(0.97)
                .press_motion(motion::PRESS, motion::PRESS)
                .focus_ring(2.0, 2.0, t.focus_ring)
                .child(text("Sign in").font(font::caption(700.0)).color(Color::WHITE).single_line())
                .on_press(move |ui: &mut Ui, tx: &mut Tx| {
                    if let Some(route) = toast_route(ui, id) {
                        ui.sign_in(route);
                    }
                    dismiss(ui, tx, id);
                }),
        );
    }
    actions = actions.child(
        el().key("toast-dismiss")
            .role("button")
            .label("Dismiss")
            .focusable(!leaving)
            .disabled(leaving)
            .keyboard_focus_only()
            .cursor(Cursor::Pointer)
            .size(32.0, 32.0)
            .center()
            .radius(16.0)
            .hover_group()
            .hover_fill(t.glass_hover)
            .hover_motion(motion::CONTROL, motion::CONTROL)
            .press_scale(0.96)
            .press_motion(motion::PRESS, motion::PRESS)
            .control_ring(!leaving, 2.0, 2.0, t.focus_ring)
            .child(icon(Icon::Close, 14.0, t.on_glass).group_color(t.t1))
            .on_press(move |ui: &mut Ui, tx: &mut Tx| dismiss(ui, tx, id)),
    );

    let name = format!("toast-{id}");
    Glass { thickness: 0.75 }
        .on(row().key(name.clone()).radius(22.0).continuous_corners(), &name)
        .role("status")
        // Over the page, which must not get the presses and hover beside the buttons.
        .no_window_drag()
        .max_w(360.0)
        .center_y()
        .gap(9.0)
        .min_h(44.0)
        .pl(14.0)
        .pr(6.0)
        .py(6.0)
        .transition(rune::Transition::opacity().combined(rune::Transition::offset(0.0, 10.0)))
        .transition_motion(enter, exit)
        .transition_opacity_motion(fade_enter, fade_exit)
        .opacity(if leaving { 0.0 } else { 1.0 })
        .offset(0.0, if leaving { 10.0 } else { 0.0 })
        .opacity_motion(Anim::new(Curve::tween(TOAST_EXIT_S as f32, Easing::EASE_OUT)))
        .offset_motion(Anim::new(Curve::tween(TOAST_EXIT_S as f32, Easing::EASE_OUT)))
        .child(route_badge(toast.route))
        .child(el().key("toast-msg").grow(1.0).shrink().min_w(0.0).child(message))
        .child(actions)
}

fn toast_route(ui: &Ui, id: u64) -> Option<cadence_protocol::RouteId> {
    ui.player.toasts.iter().find(|t| t.id == id).map(|t| t.route)
}

/// Dismissal sinks the toast out before the store drops it, unless motion is off.
fn dismiss(ui: &mut Ui, tx: &mut rune::Tx, id: u64) {
    if ui.moves() {
        {
            let st = ui.feature_mut::<ShellState>();
            if !st.leaving_toasts.contains(&id) {
                st.leaving_toasts.push(id);
            }
        }
        tx.animated();
        ui.after(tx, ("toast-dismiss", id), TOAST_EXIT_S, move |ui, _| {
            let st = ui.feature_mut::<ShellState>();
            st.leaving_toasts.retain(|&leaving| leaving != id);
            ui.dismiss_toast(id);
            true
        });
    } else {
        ui.dismiss_toast(id);
    }
}
