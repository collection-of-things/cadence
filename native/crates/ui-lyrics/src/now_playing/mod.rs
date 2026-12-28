//! Now Playing: five layouts of the same parts over the liquid field. The song's cover, a player
//! made for the page, and the lyrics or the queue with no card around them.
//!
//! [`plan`] says where everything stands. The parts keep their identity from one style to the next
//! where they can, so changing the style moves the cover instead of cutting to another page.

mod covers;
pub(crate) mod melt;
mod plan;
mod poster;
mod rooms;
mod styles;

use cadence_glass::Glass;
use cadence_ui::prefs::NowPlayingStyle;
use cadence_ui::tokens::{FW_BOLD, font};
use cadence_ui::{PanelTab, Ui, metrics, tokens};
use cadence_widgets::{Icon, motion};
use rune::{Anim, AnimExt, Color, Cursor, Curve, Cx, Easing, El, Key, KeyEvent, Mods, Transition, Tx, col, el, row, text};

use crate::Lyrics;
use crate::stage::Skin;
use crate::view::{self, lyrics_view};
use plan::{Column, Place, Plan, plan};

pub use styles::{key as style_key, overlay};

fn column(ui: &Ui) -> Option<Column> {
    if ui.panel() == Some(PanelTab::Queue) { Some(Column::Queue) } else { ui.now_playing_lyrics().then_some(Column::Lyrics) }
}

fn current_plan(ui: &Ui, w: f32, h: f32) -> Plan {
    let track = &ui.feature::<Lyrics>().track;
    let wordless = track.track_id.is_some() && track.is_empty() && !track.loading;
    let left = if ui.now_playing_sidebar() { metrics::sidebar_w(w) } else { 0.0 };
    let plan = plan(ui.prefs.now_playing_style, column(ui), wordless, left, w, h);
    if ui.feature::<Lyrics>().electron_place {
        let (right, width) = if w <= 1000.0 { (20.0, w * 0.52) } else { (w * 0.04, (w * 0.44).min(720.0)) };
        return Plan {
            column: Some([w - right - width, 66.0, width, h - 202.0]),
            lyric_size: (w * 0.025).clamp(26.0, 40.0),
            centred: false,
            ..plan
        };
    }
    plan
}

/// How the style that is open sets the lyrics.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Setting {
    pub width: f32,
    pub height: f32,
    pub size: f32,
    pub centred: bool,
    /// See [`crate::stage::StageKey::lead`].
    pub lead: bool,
    /// How far left of the lyrics a file's tools stand, where there is room beside the words.
    pub tools_aside: Option<f32>,
    /// The radius of the curve that the lines stand along, 0 for a straight column.
    pub arc: f32,
    /// They lie on a sheet of glass, which holds no other glass.
    pub on_glass: bool,
}

pub fn setting(ui: &Ui, w: f32, h: f32) -> Setting {
    let plan = current_plan(ui, w, h);
    let [x, _, width, height] = plan.column.unwrap_or_default();
    let beside = x - plan.player[0];
    let tools_aside = (plan.centred && beside >= view::TOOLS_W).then_some(beside);
    let lead = plan.style == NowPlayingStyle::Gallery && !plan.snug && !ui.feature::<Lyrics>().electron_place;
    Setting {
        width,
        height,
        size: plan.lyric_size,
        centred: plan.centred,
        lead,
        tools_aside,
        arc: plan.room.arc,
        on_glass: plan.room.sheet.is_some(),
    }
}

/// Everything in the room comes up just after what it replaces starts to leave, so neither shows
/// through the other.
fn room(ui: &Ui, part: El, rise: f32) -> El {
    if !ui.moves() {
        return part.transition(Transition::none());
    }
    let fade = Curve::tween(0.24, Easing::EASE_OUT).delay(0.06);
    let enter = Curve::tween(0.42, motion::EASE_OUT).delay(0.06);
    part.transition(Transition::asymmetric(Transition::opacity().combined(Transition::offset(0.0, rise)), Transition::opacity()))
        .transition_motion(enter, Curve::tween(0.1, Easing::EASE_OUT))
        .transition_opacity_motion(fade, Curve::tween(0.1, Easing::EASE_OUT))
}

/// Now Playing over the whole window.
pub fn now_playing(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let Some(track) = ui.player.track().cloned() else { return el() };
    let (w, h) = cx.window_size();
    let plan = current_plan(ui, w, h);
    cadence_ambient::pour(ui, plan.look);
    melt::stand_still(ui, cx.is_reduced_motion());

    el().key("npf")
        .role("dialog")
        .label(format!("Now playing: {}", track.title))
        .a11y_modal()
        .focusable(true)
        .tab_index(-1)
        .no_focus_ring()
        .focus_return(format!("docked-open-{}", track.id))
        .size(w, h)
        // First, so its transport is the first play-named control here.
        .child(player(ui, &plan))
        .child(el().key("npf-drag").absolute(0.0, 0.0).size(w, metrics::TOPBAR_H).window_drag().a11y_hidden())
        .child(covers::covers(ui, &plan, w, h))
        .children(rooms::sheet(ui, &plan, column(ui)))
        .children(song_title(ui, &plan))
        .children(column_view(ui, cx, &plan))
        .child(room(ui, corner(ui, w), 0.0))
}

fn player(ui: &Ui, plan: &Plan) -> El {
    use cadence_ui_player as parts;
    let [x, y, width, height] = plan.player;
    let (slug, body) = match plan.style {
        _ if plan.snug => ("snug", parts::snug(ui, width)),
        NowPlayingStyle::Gallery => ("gallery", parts::under(ui, width)),
        NowPlayingStyle::Verse => ("verse", parts::pill(ui, width)),
        NowPlayingStyle::Deck => ("deck", parts::edge(ui, width)),
        NowPlayingStyle::Shore => ("shore", parts::card(ui, width)),
        NowPlayingStyle::Atrium => ("atrium", parts::sheet(ui, width)),
    };
    let place = el()
        .key(format!("npf-player-{slug}"))
        .absolute(x, y)
        .size(width, height)
        // With the cover, which it stands under or holds.
        .frame_motion(motion::COVER_FLIGHT)
        .child(el().key("npf-player").size(width, height).instant_changes().child(body));
    room(ui, place, 10.0)
}

fn song_title(ui: &Ui, plan: &Plan) -> Option<El> {
    let place = plan.title?;
    let [x, y, width, height] = place;
    if plan.style == NowPlayingStyle::Verse {
        return Some(room(ui, poster::poster(ui, place, plan.title_size), 14.0));
    }
    let words = cadence_ui_player::title(ui, width, plan.title_size, true);
    let title = el().key("npf-title").absolute(x, y).size(width, height).frame_motion(motion::COVER_FLIGHT).child(words);
    Some(room(ui, title, 8.0))
}

fn column_view(ui: &Ui, cx: &mut Cx<Ui>, plan: &Plan) -> Option<El> {
    let [x, y, width, height]: Place = plan.column?;
    let t = tokens();
    let which = column(ui)?;
    let content = col().key("column").absolute(0.0, 0.0).size(width, height);
    let (key, content) = match which {
        Column::Lyrics => ("npf-lyrics", content.child(lyrics_view(ui, cx, Skin::NowPlaying))),
        Column::Queue => {
            let title = text("Up Next")
                .key("title")
                .role("heading")
                .level(2)
                .font(font::title_2(FW_BOLD))
                .color(t.t1)
                .text_shadow(0.0, 1.0, 16.0, Color::BLACK.alpha(0.4))
                .ml(18.0)
                .mb(8.0);
            let queue = el().key("queue").w_full().grow(1.0).min_h(0.0).child(cadence_ui_player::queue_panel(ui, cx));
            ("npf-queue", content.child(title).child(queue))
        }
    };
    // The field is already calm here. This holds the dim lines over a cover's lightest tones.
    let pool = el()
        .key("pool")
        .absolute(width * -0.12, height * -0.14)
        .size(width * 1.24, height * 1.28)
        .radial_gradient(
            [0.5, 0.5],
            [width * 0.62, height * 0.64],
            [(0.0, Color::BLACK.alpha(0.24)), (0.6, Color::BLACK.alpha(0.13)), (1.0, Color::TRANSPARENT)],
        )
        .a11y_hidden();
    let body = el()
        .key("npf-column-body")
        .w_full()
        .h_full()
        .transition(Transition::none())
        .instant_changes()
        .child(el().key(key).w_full().h_full().transition(Transition::none()).child(content));
    // One for each style: the lyrics are set anew, not stretched from one to the other.
    let slug = if plan.snug { "snug" } else { plan.style.slug() };
    // The sheet has to get there first.
    let wait = if plan.room.sheet.is_some() { 0.16 } else { 0.08 };
    let column = el()
        .key(format!("npf-column-{slug}-{key}"))
        .absolute(x, y)
        .size(width, height)
        .children(plan.room.sheet.is_none().then_some(pool))
        .child(body);
    Some(
        room(ui, column, 12.0)
            .transition_motion(Curve::tween(0.42, motion::EASE_OUT).delay(0.06), Anim::INSTANT)
            .transition_opacity_motion(Curve::tween(0.26, Easing::EASE_OUT).delay(wait), Anim::INSTANT),
    )
}

/// The sidebar and back buttons, where the top bar's own sit so they do not jump as this opens,
/// and the one that changes the style.
fn corner(ui: &Ui, w: f32) -> El {
    let open = ui.now_playing_sidebar();
    let left = if open {
        metrics::sidebar_w(w) + metrics::GAP + 10.0
    } else if cfg!(target_os = "macos") {
        88.0 / ui.zoom()
    } else {
        metrics::GAP + 10.0
    };
    row()
        .key("npf-corner")
        .absolute(0.0, metrics::GAP + 10.0)
        .offset(left, 0.0)
        .offset_motion(motion::DRAWER)
        .gap(6.0)
        .child(
            corner_button("npf-sidebar", "Sidebar", if open { "Hide sidebar" } else { "Show sidebar" }, Icon::Sidebar, open, |ui, _| {
                ui.toggle_now_playing_sidebar();
            })
            .checked(open),
        )
        .child(corner_button("npf-back", "Back", "Back", Icon::ChevronLeft, false, |ui, _| ui.set_now_playing_open(false)))
        .child(styles::trigger(ui))
}

fn corner_button(
    key: &'static str,
    label: &'static str,
    help: &'static str,
    glyph: Icon,
    on: bool,
    action: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let t = tokens();
    Glass::THIN
        .on(el().key(key).radius(18.0), key)
        .role("button")
        .label(label)
        .help(help)
        .size(36.0, 36.0)
        .center()
        .fill(if on { t.glass_on } else { Color::TRANSPARENT })
        .hover_fill(t.glass_hover)
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .press_scale(0.96)
        .press_motion(motion::PRESS, motion::PRESS)
        .focus_ring(2.0, 2.0, t.focus_ring)
        .child(cadence_widgets::icon(glyph, 18.0, t.t1))
        .on_press(action)
}

/// Escape closes the queue first, which the player handles, then Now Playing.
pub fn key(ui: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    if !ui.now_playing_open() {
        return false;
    }
    if style_key(ui, event, tx) {
        return true;
    }
    let plain_escape = event.key == Key::Escape && event.mods == Mods::default();
    if !plain_escape || ui.panel() == Some(PanelTab::Queue) {
        return false;
    }
    ui.without_motion(tx, |ui, _| ui.set_now_playing_open(false));
    true
}
