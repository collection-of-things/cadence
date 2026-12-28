//! The window's frame: sidebar, top bar, stage, side panel, notices and the app-wide keys.
//!
//! `apps/ui/src/App.tsx`, `components/shell.css` and `motion.css` are the specification. The stage
//! card, the sidebar and the side panel share one black; the ambient colour field lies behind the
//! stage, shares its moving edges and shows in Now Playing only. Shell geometry animates
//! through `Live` values on the `--shell-move` curve, so a slide never rebuilds the view and the
//! page inside keeps the final width it was laid out with.

mod controls;
mod keys;
mod panel;
mod sidebar;
mod switcher;
mod toasts;
mod topbar;
mod welcome;
mod zoom;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use cadence_glass::Glass;
use cadence_protocol::CatalogContainer;
use cadence_ui::player::TOAST_SECONDS;
use cadence_ui::{PanelTab, Ui, View, metrics};
use rune::{Anim, Curve, Cx, Easing, El, Live, Tx, col, el, row};

pub use controls::window_control_order;
pub use keys::{space_capture, space_capture_up};
pub use sidebar::retry_playlists;

/// The views other crates draw inside the shell. The shell gives each its place and size.
#[derive(Clone, Copy)]
pub struct Slots {
    /// The browse stage for [`cadence_ui::History::location`].
    pub page: View,
    /// What the top bar says beside the history buttons once a page's own title has scrolled away.
    pub title: View,
    /// The search field in the top bar with the results that hang from it.
    pub search: View,
    pub player_bar: View,
    pub lyrics_panel: View,
    pub queue_panel: View,
    /// Covers the window while [`Ui::now_playing_open`].
    pub now_playing: View,
    /// The moving colours: the light behind the pages, and the liquid of Now Playing.
    pub ambient: View,
}

/// `--shell-move` as seconds.
pub const SHELL_MOVE_S: f64 = 0.26;
/// How long a dismissed or timed-out toast takes to sink away (`.toast.is-leaving`).
pub const TOAST_EXIT_S: f64 = 0.18;

/// The shell's own state, installed as a feature next to [`Slots`].
pub struct ShellState {
    startup: cadence_widgets::record::Startup,
    /// The stage card's left edge x and width in window points. The x is a leading spacer's
    /// width so it animates through layout instead of a paint offset.
    stage_x: Live<f32>,
    stage_w: Live<f32>,
    /// The ambient field's top-left and size: they share the stage's x and width normally and
    /// open to the whole window under Now Playing.
    amb_x: Live<f32>,
    amb_y: Live<f32>,
    amb_w: Live<f32>,
    amb_h: Live<f32>,
    /// The shape and window size the geometry last settled for. UI thread only.
    shape: Cell<Option<(bool, bool, bool)>>,
    geo_size: Cell<(f32, f32)>,
    /// Collapsed sidebar sections: music, library, pins, playlists.
    closed: [bool; 4],
    /// The sidebar's scroll offset, for arrow-key scrolling inside it.
    sidebar_scroll: Rc<RefCell<cadence_widgets::stage::ScrollMem>>,
    /// What the other sidebar styles keep.
    kit: sidebar::kit::Kit,
    /// Which switcher is open, by where it stands: `"side"` or `"drawer"`.
    switcher: Option<&'static str>,
    /// The playlists of `playlists_of` shown in the sidebar, empty until loaded or signed out.
    playlists_of: Option<cadence_protocol::RouteId>,
    /// The service has more playlists than the sidebar lists.
    playlists_more: bool,
    playlists: Vec<Arc<CatalogContainer>>,
    playlists_gen: u64,
    playlists_cache_gen: u64,
    playlists_inflight: bool,
    playlists_loaded: bool,
    playlists_refreshing: bool,
    playlists_failures: u32,
    playlists_retry_at: Option<f64>,
    /// Keeps the panel mounted through its closing slide (`usePanelMounted`).
    panel_keep: bool,
    panel_open_prev: bool,
    panel_generation: u64,
    /// The tab the panel keeps while it slides away.
    shown_tab: PanelTab,
    /// Toasts the window has shown, and the ones playing their exit.
    seen_toasts: Vec<u64>,
    leaving_toasts: Vec<u64>,
    /// The sidebar nav's opacity, dropped to nothing and eased back on a platform switch
    /// (`.side-scroll.platform-fade`).
    platform_fade: Live<f32>,
    platform_seen: Cell<Option<cadence_protocol::ProviderId>>,
    /// Once Now Playing's fade-out has covered the shell, the hidden page stops building.
    page_covered: bool,
    cover_prev: bool,
    /// The fade's generation: a re-open before it ends keeps the page mounted.
    cover_generation: u64,
}

impl ShellState {
    fn new() -> Self {
        Self {
            startup: Default::default(),
            stage_x: Live::new(metrics::GAP),
            stage_w: Live::new(1280.0 - 236.0 - metrics::GAP),
            amb_x: Live::new(metrics::GAP),
            amb_y: Live::new(metrics::GAP),
            amb_w: Live::new(1280.0 - 236.0 - metrics::GAP),
            amb_h: Live::new(800.0 - 2.0 * metrics::GAP),
            shape: Cell::new(None),
            geo_size: Cell::new((0.0, 0.0)),
            closed: [false; 4],
            sidebar_scroll: Rc::new(RefCell::new(cadence_widgets::stage::ScrollMem::default())),
            kit: Default::default(),
            switcher: None,
            playlists_of: None,
            playlists_more: false,
            playlists: Vec::new(),
            playlists_gen: 0,
            playlists_cache_gen: 0,
            playlists_inflight: false,
            playlists_loaded: false,
            playlists_refreshing: false,
            playlists_failures: 0,
            playlists_retry_at: None,
            panel_keep: false,
            panel_open_prev: false,
            panel_generation: 0,
            shown_tab: PanelTab::Lyrics,
            seen_toasts: Vec::new(),
            leaving_toasts: Vec::new(),
            platform_fade: Live::new(1.0),
            platform_seen: Cell::new(None),
            page_covered: false,
            cover_prev: false,
            cover_generation: 0,
        }
    }
}

pub fn install(ui: &mut Ui, slots: Slots) {
    welcome::install(ui);
    ui.install(slots);
    ui.install(ShellState::new());
    ui.hooks.poll.push(shell_poll);
    ui.hooks.navigated.push(sidebar::kit::visited);
    ui.hooks.key.push(zoom::shortcut);
    ui.hooks.key.push(switcher::shortcut);
    ui.hooks.key.push(keys::shell_key);
    ui.hooks.overlays.push(switcher::menu);
    ui.hooks.overlays.push(zoom::percentage);
}

/// Where the stage card's edges settle for this window width, as `(left, width)`.
pub fn stage_geometry(ui: &Ui, window_w: f32) -> (f32, f32) {
    let left = if ui.shell.sidebar_open { metrics::sidebar_w(window_w) } else { 0.0 }.max(metrics::GAP);
    let right = if ui.panel().is_some() && metrics::docks_panel(window_w) { metrics::rail_w(window_w) } else { metrics::GAP };
    (left, (window_w - left - right).max(0.0))
}

/// The frame's shape as a comparable tuple: sidebar open, panel shown, immersive.
fn drawer_or_instant(moves: bool) -> Anim {
    if moves { Anim::new(cadence_widgets::motion::DRAWER) } else { Anim::INSTANT }
}

fn shape_of(ui: &Ui) -> (bool, bool, bool) {
    (ui.shell.sidebar_open, ui.panel().is_some(), ui.now_playing_open())
}

/// The shell geometry for this window and state: `[stage_x, stage_w, amb_x, amb_y, amb_w, amb_h]`.
fn geometry_for(ui: &Ui, ww: f32, wh: f32) -> [f32; 6] {
    let (x, w) = stage_geometry(ui, ww);
    if ui.now_playing_open() { [x, w, 0.0, 0.0, ww, wh] } else { [x, w, x, metrics::GAP, w, wh - 2.0 * metrics::GAP] }
}

fn apply_geometry(ui: &Ui, g: [f32; 6], animate: bool) {
    let st = ui.feature::<ShellState>();
    let lives = [&st.stage_x, &st.stage_w, &st.amb_x, &st.amb_y, &st.amb_w, &st.amb_h];
    for (live, value) in lives.into_iter().zip(g) {
        if animate {
            live.set(value);
        } else {
            live.snap(value);
        }
    }
}

/// Panel mounting and toast entrances/exits: the timers React keeps in `usePanelMounted` and
/// `Toasts`.
fn shell_poll(ui: &mut Ui, now: f64, tx: &mut Tx) -> bool {
    let mut changed = false;

    // The hidden page stops building once Now Playing's fade has covered it (0.2s ease-out).
    let immersive = ui.now_playing_open();
    let mut arm_cover = None;
    {
        let st = ui.feature_mut::<ShellState>();
        if immersive != st.cover_prev {
            st.cover_prev = immersive;
            st.cover_generation += 1;
            if immersive {
                arm_cover = Some(st.cover_generation);
            } else if st.page_covered {
                st.page_covered = false;
                changed = true;
            }
        }
    }
    if let Some(generation) = arm_cover {
        ui.after(tx, ("shell-cover", generation), 0.22, move |ui, _tx| {
            if ui.now_playing_open() {
                let st = ui.feature_mut::<ShellState>();
                if st.cover_generation == generation && !st.page_covered {
                    st.page_covered = true;
                    return true;
                }
            }
            false
        });
    }

    // The panel stays mounted through its closing slide and keeps its tab while it leaves.
    let open = ui.panel().is_some() && !ui.now_playing_open();
    let tab = ui.panel();
    {
        let st = ui.feature_mut::<ShellState>();
        if let Some(tab) = tab {
            st.shown_tab = tab;
        }
        if open != st.panel_open_prev {
            st.panel_open_prev = open;
            if open {
                st.panel_keep = true;
                st.panel_generation += 1;
            } else {
                let generation = st.panel_generation;
                ui.after(tx, ("shell-panel-close", generation), SHELL_MOVE_S, move |ui, _tx| {
                    let st = ui.feature_mut::<ShellState>();
                    if st.panel_generation == generation {
                        st.panel_keep = false;
                        true
                    } else {
                        false
                    }
                });
            }
        }
    }

    // A new toast enters even when its change was unprompted, and starts leaving just before
    // the store drops it so it sinks away instead of vanishing.
    let ids: Vec<u64> = ui.player.toasts.iter().map(|t| t.id).collect();
    let mut new_toast = false;
    let mut fresh = Vec::new();
    {
        let st = ui.feature_mut::<ShellState>();
        for &id in &ids {
            if !st.seen_toasts.contains(&id) {
                st.seen_toasts.push(id);
                new_toast = true;
                fresh.push(id);
            }
        }
        let before = st.leaving_toasts.len() + st.seen_toasts.len();
        st.leaving_toasts.retain(|id| ids.contains(id));
        st.seen_toasts.retain(|id| ids.contains(id));
        if st.leaving_toasts.len() + st.seen_toasts.len() != before {
            changed = true;
        }
    }
    for id in fresh {
        ui.after(tx, ("toast-leaving", id), TOAST_SECONDS - TOAST_EXIT_S - 0.04, move |ui, _tx| {
            let live = ui.player.toasts.iter().any(|t| t.id == id);
            let st = ui.feature_mut::<ShellState>();
            if live && !st.leaving_toasts.contains(&id) {
                st.leaving_toasts.push(id);
                true
            } else {
                false
            }
        });
    }
    if sidebar::load_playlists(ui, now, tx) {
        changed = true;
    }
    sidebar::kit::remember_playlists(ui);
    if new_toast {
        tx.animated();
        changed = true;
    }
    changed
}

/// The whole window.
pub fn view(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    // As in a browser, a control that goes away takes its focus with it. Moving on to a neighbour
    // would open the search panel, which shows whenever its field has focus.
    cx.no_focus_rescue();
    // Space is play/pause everywhere, so Enter is the key that presses the focused button.
    cx.press_on_return();
    let slots = *ui.feature::<Slots>();
    let st = ui.feature::<ShellState>();
    let (ww, wh) = ui.settle_zoom(cx.window_size());
    cx.zoom(ui.zoom());
    cx.titlebar_height(metrics::TOPBAR_H * ui.zoom());
    let reduced = cx.system_reduced_motion();
    if ui.welcome {
        st.startup.finish();
        let mut front = welcome::view(ui, ww, wh, reduced).child(toasts::toasts(ui, cx, 0.0, ww, wh, false));
        if let Some(controls) = controls::window_controls(ui, cx, ww) {
            front = front.child(controls);
        }
        return front;
    }
    let shape = shape_of(ui);
    let first = st.shape.get().is_none() || st.geo_size.get() != (ww, wh);
    let shape_changed = st.shape.get().is_some_and(|previous| previous != shape);
    if first {
        apply_geometry(ui, geometry_for(ui, ww, wh), false);
        st.shape.set(Some(shape));
        st.geo_size.set((ww, wh));
    } else if shape_changed {
        // A pointer toggle slides on `--ease-drawer`; keyboard shortcuts (`without_motion`),
        // reduced motion and the first layout land at once.
        apply_geometry(ui, geometry_for(ui, ww, wh), ui.moves() && !reduced);
        st.shape.set(Some(shape));
    }

    let immersive = ui.now_playing_open();
    let wide = ww > 1000.0;
    let moves = ui.moves() && !reduced;
    let (stage_l, _) = stage_geometry(ui, ww);

    // The ambient field behind everything, clipped to the stage's moving edges. Its content is
    // always the window's size, so moving edges crop it instead of stretching it.
    let radius = if immersive { 0.0 } else { metrics::STAGE_RADIUS };
    let drawer = Anim::new(cadence_widgets::motion::DRAWER);
    let ambient = col()
        .key("ambient-wrap")
        .absolute(0.0, 0.0)
        .size(ww, wh)
        .child(el().key("ambient-top").w_full().live_height(st.amb_y.smooth_with(drawer)))
        .child(
            row()
                .key("ambient-row")
                .w_full()
                .grow(1.0)
                .child(el().key("ambient-left").h_full().live_width(st.amb_x.smooth_with(drawer)))
                .child(
                    el().key("ambient")
                        .live_width(st.amb_w.smooth_with(drawer))
                        .live_height(st.amb_h.smooth_with(drawer))
                        .clip_corners([radius, radius, radius, radius])
                        .child(el().key("ambient-fill").size(ww, wh).child((slots.ambient)(ui, cx))),
                ),
        );

    // z-order, back to front: the docked panel sits under the stage (z1 < z2); the narrow
    // floating panel is a glass card above it (z3).
    let sidebar = sidebar::sidebar(ui, cx, ww, wh, moves);
    let stage = stage(ui, cx, slots, ww, moves);
    let stage_wrap = row()
        .key("stage-wrap")
        .absolute(0.0, metrics::GAP)
        .w_full()
        .h(wh - 2.0 * metrics::GAP)
        // Unseen, its bars would still be painted in every frame of Now Playing. The sidebar stays:
        // its rows slide into place when they come back.
        .hidden(immersive && st.page_covered)
        .child(el().key("stage-left").h_full().live_width(st.stage_x.smooth_with(drawer)))
        .child(stage);
    let panel = panel::side_panel(ui, cx, ww, wh, moves);
    let mut app = el().key("app").w_full().h_full().child(ambient_drag_strip(immersive)).child(sidebar);
    match (panel, wide) {
        (Some(panel), true) => app = app.child(panel).child(stage_wrap),
        (Some(panel), false) => app = app.child(stage_wrap).child(panel),
        (None, _) => app = app.child(stage_wrap),
    }

    // The app shell steps back behind Now Playing. The ambient field and the window surface do
    // not: they are siblings of `.app` in the React tree too.
    let app = el()
        .key("app-shell")
        .w_full()
        .h_full()
        .opacity(if immersive { 0.0 } else { 1.0 })
        .opacity_motion(Anim::new(Curve::tween(if moves { 0.2 } else { 0.0 }, Easing::EASE_OUT)))
        .child(app);
    let app = if immersive { app.inert() } else { app };

    let mut root = el().key("shell-root").w_full().h_full().fill(ui.room.frame()).child(ambient).child(app);
    if immersive {
        root = root.child(el().key("now-playing").absolute(0.0, 0.0).size(ww, wh).child((slots.now_playing)(ui, cx)));
    }
    if ui.now_playing_sidebar() {
        root = root.child(npf_sidebar(ui, cx, ww, wh, moves));
    }
    root = root.child(toasts::toasts(ui, cx, stage_l, ww, wh, moves));
    for overlay in &ui.hooks.overlays {
        if let Some(el) = overlay(ui, cx) {
            root = root.child(el);
        }
    }
    if let Some(controls) = controls::window_controls(ui, cx, ww) {
        root = root.child(controls);
    }
    welcome::reveal(ui, root, ww, wh, reduced)
}

/// The sidebar as a drawer over Now Playing: a tall pane of glass that comes in from the left.
fn npf_sidebar(ui: &Ui, cx: &mut Cx<Ui>, ww: f32, wh: f32, moves: bool) -> El {
    const INSET: f32 = 6.0;
    let width = metrics::sidebar_w(ww);
    let enter: Anim = if moves { cadence_widgets::motion::SPRING_UI.into() } else { Anim::INSTANT };
    let fade = if moves { Anim::new(Curve::tween(0.2, Easing::EASE_OUT)) } else { Anim::INSTANT };
    Glass::THICK
        .on(el().key("npf-nav").radius(20.0).continuous_corners(), "npf-nav")
        // Over Now Playing, which must not get the presses and hover the drawer doesn't use.
        .no_window_drag()
        .absolute(INSET, INSET)
        .size(width, wh - 2.0 * INSET)
        .transition(rune::Transition::opacity().combined(rune::Transition::offset(-16.0, 0.0)))
        .transition_motion(enter, Anim::INSTANT)
        .transition_opacity_motion(fade, Anim::INSTANT)
        .child(
            el().key("npf-nav-clip")
                .absolute(0.0, 0.0)
                .size(width, wh - 2.0 * INSET)
                .clip_corners([20.0; 4])
                .child(sidebar::drawer_sidebar(ui, cx, ww, wh - 2.0 * INSET, moves).offset(0.0, -INSET)),
        )
}

/// The 8px strip of window above the card that still drags it (`.app::before`).
fn ambient_drag_strip(immersive: bool) -> El {
    let strip = el().key("drag-strip").pin(Some(0.0), Some(0.0), Some(0.0), None).h(metrics::GAP).window_drag().a11y_hidden();
    if immersive { strip.hidden(true) } else { strip }
}

fn stage(ui: &Ui, cx: &mut Cx<Ui>, slots: Slots, ww: f32, moves: bool) -> El {
    let st = ui.feature::<ShellState>();
    let (_, final_w) = stage_geometry(ui, ww);

    // The page lays out once at the width the slide settles into; the moving card clips it.
    let page_key = format!("{:?}:{}", ui.player.platform, ui.nav.location().page_key());
    // Once Now Playing's fade has covered the shell the page stops building; the keyed
    // wrapper stays so coming back does not replay the page's entrance.
    let covered = ui.now_playing_open() && ui.feature::<ShellState>().page_covered;
    let fade = |seconds| if moves { Anim::new(Curve::tween(seconds, Easing::EASE_OUT)) } else { Anim::INSTANT };
    let mut page_inner = el()
        .key(format!("page:{page_key}"))
        .w(final_w)
        .h_full()
        .instant_changes()
        // Pages have no ground of their own: they change over the light behind them, which goes on.
        // Two pages of words over each other can't be read, so the one that leaves is quick. They
        // lie as in the history, and turning back half-way goes on from what is showing.
        .paint_order(ui.nav.depth().min(i16::MAX as usize) as i16)
        .transition(rune::Transition::opacity())
        .transition_motion(fade(PAGE_ENTER_S), fade(PAGE_LEAVE_S));
    if !covered {
        page_inner = page_inner.child((slots.page)(ui, cx));
    }
    let page = el().key("stage-main").absolute(0.0, 0.0).w_full().h_full().clip_corners([metrics::STAGE_RADIUS; 4]).child(page_inner);

    // The transport leads the top bar in tree order, as the docked PlayerBar leads the DOM.
    let player_bar = el()
        .key("player-bar")
        .pin(Some(10.0), None, Some(10.0), Some(metrics::PLAYER_INSET))
        .h(metrics::PLAYER_H)
        .child((slots.player_bar)(ui, cx));

    let top_bar = topbar::top_bar(ui, cx, slots, ww, moves);

    el().key("stage")
        .h_full()
        .live_width(st.stage_w.smooth_with(Anim::new(cadence_widgets::motion::DRAWER)))
        .child(page)
        .child(player_bar)
        .child(top_bar)
}

const PAGE_ENTER_S: f32 = 0.2;
const PAGE_LEAVE_S: f32 = 0.1;
