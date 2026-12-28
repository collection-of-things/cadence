//! The one right-hand panel beneath the stage, mirroring the sidebar: Lyrics and Up Next share
//! it as tabs. `SidePanel.tsx`, the `.lyrics-rail` rules and the narrow-window glass card are the
//! specification.

use cadence_glass::Glass;
use cadence_ui::{PanelTab, Ui, font, metrics, tokens};
use cadence_widgets::motion;
use rune::{Anim, AnimExt, Color, Cursor, Curve, Cx, Easing, El, Transition, col, el, row, text};

use crate::{ShellState, Slots};

/// The panel while it is mounted: open or playing its closing slide. `None` unmounts it.
pub fn side_panel(ui: &Ui, cx: &mut Cx<Ui>, ww: f32, wh: f32, moves: bool) -> Option<El> {
    let st = ui.feature::<ShellState>();
    let open = ui.panel().is_some() && !ui.now_playing_open();
    if !open && !st.panel_keep {
        return None;
    }
    let tab = if ui.panel().is_some() { ui.panel().unwrap_or(st.shown_tab) } else { st.shown_tab };
    let wide = metrics::docks_panel(ww);
    let rail = metrics::rail_w(ww);
    let reduced = cx.system_reduced_motion();
    // Keyboard toggles (`without_motion`) land at once; reduced motion keeps the fades and drops
    // the 20 pt travel, as `motion.css` does.
    let instant = !ui.moves();
    let drawer = crate::drawer_or_instant(moves);
    let fade = if instant {
        Anim::INSTANT
    } else if open {
        if wide && !reduced {
            Anim::new(Curve::tween(0.18, Easing::EASE_OUT)).delay(0.09)
        } else {
            Anim::new(Curve::tween(0.2, Easing::EASE))
        }
    } else if reduced {
        Anim::new(Curve::tween(0.2, Easing::EASE))
    } else {
        Anim::new(Curve::tween(0.08, Easing::EASE_OUT))
    };

    let tabs = panel_tabs(tab, rail - 24.0, moves);
    let head_pad_top = if cfg!(target_os = "macos") {
        metrics::GAP + 5.0
    } else if wide {
        54.0
    } else {
        10.0
    };
    let slots = *ui.feature::<Slots>();
    let content = match tab {
        PanelTab::Queue => (slots.queue_panel)(ui, cx),
        PanelTab::Lyrics => (slots.lyrics_panel)(ui, cx),
    };

    let mut panel = col()
        .key("side-panel")
        .label("Lyrics and queue")
        .child(
            row()
                .key("side-panel-head")
                .center_y()
                .gap(8.0)
                .px(12.0)
                .pt(head_pad_top)
                .pb(if cfg!(target_os = "macos") { 12.0 } else { 8.0 })
                .window_drag()
                .child(tabs),
        )
        .child(el().key("side-panel-body").w_full().grow(1.0).min_h(0.0).transition(Transition::none()).instant_changes().child(content));
    if !open {
        panel = panel.inert();
    }
    let slide = |card: El| {
        card.offset(if open { 0.0 } else { 20.0 }, 0.0)
            .offset_motion(drawer)
            .opacity(if open { 1.0 } else { 0.0 })
            .opacity_motion(fade)
            .transition(Transition::opacity().combined(Transition::offset(20.0, 0.0)))
            .transition_motion(drawer, Anim::INSTANT)
            .transition_opacity_motion(fade, Anim::INSTANT)
    };

    if wide {
        // Docked beneath the stage at the window's right edge, full height.
        Some(slide(panel).absolute(ww - rail, 0.0).size(rail, wh))
    } else {
        // Too narrow for a third column: a pane of glass floating over the stage's right edge.
        let sb = if ui.shell.sidebar_open { metrics::sidebar_w(ww) } else { 0.0 };
        let width = rail.min(ww - sb - 2.0 * metrics::GAP - 40.0).max(0.0);
        let top = metrics::GAP + 52.0;
        let bottom = metrics::GAP + metrics::PLAYER_CLEAR - 2.0;
        let float = Glass::THICK
            .on(el().key("side-panel-float").radius(24.0).continuous_corners(), "side-panel")
            // Over the page, which must not get the presses and hover the card doesn't use.
            .no_window_drag()
            .absolute(ww - metrics::GAP - 10.0 - width, top)
            .size(width, (wh - top - bottom).max(0.0))
            .child(panel.w_full().h_full());
        Some(slide(float))
    }
}

/// The Lyrics / Up Next tabs sharing one gliding indicator, a `side-switch` as a tablist.
fn panel_tabs(tab: PanelTab, width: f32, moves: bool) -> El {
    let index = match tab {
        PanelTab::Lyrics => 0.0f32,
        PanelTab::Queue => 1.0,
    };
    let spring: Anim = if moves { motion::SPRING_UI.into() } else { Anim::INSTANT };
    let inner = (width - 6.0).max(0.0);

    let tab_button = |key: &'static str, which: PanelTab, label: &'static str| {
        let on = tab == which;
        row()
            .key(format!("panel-tab-{key}"))
            .role("tab")
            .a11y_selected(on)
            .label(label)
            .focusable(true)
            .keyboard_focus_only()
            .cursor(Cursor::Pointer)
            .w_full()
            .h(32.0)
            .center()
            .center_y()
            .hover_group()
            .press_scale(0.95)
            .press_motion(motion::PRESS, motion::PRESS)
            .hover_motion(motion::CONTROL, motion::CONTROL)
            .focus_ring(2.0, 2.0, tokens().focus_ring)
            .child(
                text(label)
                    .font(font::small(650.0))
                    .color(if on { tokens().t1 } else { tokens().t3 })
                    .group_color(tokens().t1)
                    .single_line(),
            )
            .on_press(move |ui: &mut Ui, _tx: &mut rune::Tx| ui.set_panel(Some(which)))
    };

    row()
        .key("panel-tabs")
        .role("tablist")
        .label("Panel")
        .w_full()
        .padding(3.0)
        .radius(12.0)
        .fill(Color::BLACK.alpha(0.3))
        .no_window_drag()
        .child(el().key("cell-lyrics").grow(1.0).child(tab_button("lyrics", PanelTab::Lyrics, "Lyrics")))
        .child(el().key("cell-queue").grow(1.0).child(tab_button("queue", PanelTab::Queue, "Up Next")))
        .child(
            el().key("panel-tabs-ind")
                .absolute(3.0, 3.0)
                .size(inner / 2.0, 32.0)
                .radius(9.0)
                .fill(Color::WHITE.alpha(0.11))
                .offset(index * inner / 2.0, 0.0)
                .offset_motion(spring)
                .a11y_hidden(),
        )
}
