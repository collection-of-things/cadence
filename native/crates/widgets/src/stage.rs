//! The stage every page is built on: its paddings and breakpoints, its scrollers with the fades
//! under the top bar and above the player, and the scroll positions they report.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use cadence_ui::{Ui, metrics};
use rune::{Cx, El, Key, KeyEvent, Mods, ScrollPos, ScrollSpec, Tx, col, el};

/// Where a page starts to show under the top bar (`--topbar-h - 10px`), and the distance over
/// which it fades in.
const TOP: f32 = metrics::TOPBAR_H - 10.0;
const TOP_FADE: f32 = 22.0;
/// The player's own inset from the stage's bottom edge, where a page is gone, and the distance over
/// which it fades out above that.
const BOTTOM: f32 = metrics::PLAYER_INSET;
const BOTTOM_FADE: f32 = 14.0;
/// A page's mask stays this far inside the stage's sides, which clears the card's round corners.
/// If it touched them, Rune would draw the whole page into a layer of its own to clip it twice.
const SIDE: f32 = 2.0;

/// The width `@container stage` queries compare against: the stage element's own width, which
/// the sliding side panel does not narrow. With the queue open the reference keeps its wide
/// layout although [`Ui::stage_w`] is under the breakpoint.
pub fn container_w(ui: &Ui, window_w: f32) -> f32 {
    let left = if ui.shell.sidebar_open { metrics::sidebar_w(window_w) } else { metrics::GAP };
    window_w - left - metrics::GAP
}

/// The horizontal padding of `.stage-scroll`: 32 px, 24 once the window narrows past 1100 or
/// the stage past 820 (`@media` and `@container stage` respectively).
pub fn stage_pad(ui: &Ui, cx: &Cx<Ui>) -> f32 {
    if cx.window_size().0 <= 1100.0 || narrow_stage(ui, cx) { 24.0 } else { 32.0 }
}

/// Whether the `@container stage (max-width: 820px)` rules apply: hero layouts, the album
/// grid's compact variant and the library's own paddings.
pub fn narrow_stage(ui: &Ui, cx: &Cx<Ui>) -> bool {
    container_w(ui, cx.window_size().0) <= 820.0
}

/// Whether the narrow track-list columns apply: the album column drops under a 900 px window
/// (`@media`) or an 820 px stage (`@container stage`).
pub fn narrow_tracks(ui: &Ui, cx: &Cx<Ui>) -> bool {
    cx.window_size().0 <= 900.0 || ui.stage_w(cx.window_size().0) <= 820.0
}

/// Scroll positions and ranges reported by the page scrollers. Written from view-time
/// `on_scroll_offset` closures, read by the poll hooks; single-threaded, so a `RefCell` is
/// enough.
#[derive(Default)]
pub struct ScrollMem {
    /// Last reported offset of each scroller, by element key.
    pub positions: HashMap<String, [f32; 2]>,
    /// Last reported content height minus viewport height of each scroller.
    pub max: HashMap<String, f32>,
}

/// A vertical scroller filling the stage under the mask `--fade-both`: `content` fades out under
/// the top bar and before the card's bottom edge, so nothing shows beneath the floating player.
pub fn page_scroll(ui: &Ui, key: impl Into<String>, mem: &Rc<RefCell<ScrollMem>>, content: El) -> El {
    page_scroll_watched(ui, key, mem, content, |_| ())
}

/// [`page_scroll`] whose scroll position also goes to `watch`, which may only set `Live` values.
pub fn page_scroll_watched(
    ui: &Ui,
    key: impl Into<String>,
    mem: &Rc<RefCell<ScrollMem>>,
    content: El,
    watch: impl Fn(ScrollPos) + 'static,
) -> El {
    let scrolled = ui.scrolled.clone();
    page_mask(scroller(key.into(), mem, content).chain_scroll_offset(move |at| {
        scrolled.set(at.offset[1]);
        watch(at);
    }))
}

/// A scroller for lists that sit under a fixed header, which have only the bottom fade
/// (`--fade-bottom`).
pub fn list_scroll(key: impl Into<String>, mem: &Rc<RefCell<ScrollMem>>, content: El) -> El {
    mask(scroller(key.into(), mem, content), [0.0; 2], 0.0)
}

/// The mask of [`page_scroll`] around a page's own scroller.
pub fn page_mask(scroller: El) -> El {
    mask(scroller, [SIDE, TOP], TOP_FADE)
}

/// A soft clip's ramp starts at its own edge, while these start inside the page. So the mask is a
/// smaller box around the scroller, which keeps the stage's full size inside it.
fn mask(scroller: El, [side, top]: [f32; 2], fade: f32) -> El {
    let mask = el().key("mask").pin(Some(side), Some(top), Some(side), Some(BOTTOM)).clip_fade_linear(0.0, fade, 0.0, BOTTOM_FADE);
    // Keyed, so that a light arriving behind a page does not mount the page anew.
    el().key("scrolled").w_full().h_full().child(mask.child(scroller.pin(Some(-side), Some(-top), Some(-side), Some(-BOTTOM))))
}

fn scroller(key: String, mem: &Rc<RefCell<ScrollMem>>, content: El) -> El {
    col().key(key.clone()).scroll(ScrollSpec::default()).on_scroll_offset(watch_scroll(mem, key)).child(content)
}

/// Report a scroller's offset and range into the shared scroll memory.
pub fn watch_scroll(mem: &Rc<RefCell<ScrollMem>>, key: String) -> impl Fn(ScrollPos) + 'static {
    let mem = mem.clone();
    move |pos: ScrollPos| {
        let mut mem = mem.borrow_mut();
        // Reported every frame of a scroll; only the first report of a key allocates.
        if let Some(offset) = mem.positions.get_mut(&key) {
            *offset = pos.offset;
        } else {
            mem.positions.insert(key.clone(), pos.offset);
        }
        if let Some(max) = mem.max.get_mut(&key) {
            *max = pos.max[1];
        } else {
            mem.max.insert(key.clone(), pos.max[1]);
        }
    }
}

/// How far one arrow press scrolls a page, as the browser scrolls the nearest scrollable
/// ancestor of the focused element.
const ARROW_STEP: f32 = 40.0;

/// Scroll the viewport the focused element sits in by one arrow step, as a browser scrolls the
/// nearest scrollable ancestor. `mem` must track that viewport (its key is a segment of the
/// focused path). Plain Up and Down only.
pub fn arrow_scroll(mem: &ScrollMem, focused_path: Option<&str>, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.mods != Mods::default() {
        return false;
    }
    let step = match event.key {
        Key::Down => ARROW_STEP,
        Key::Up => -ARROW_STEP,
        _ => return false,
    };
    let Some(path) = focused_path else { return false };
    let Some(scroller) =
        mem.positions.keys().chain(mem.max.keys()).find(|key| path.split('/').any(|segment| segment == key.as_str())).cloned()
    else {
        return false;
    };
    let offset = mem.positions.get(&scroller).map_or(0.0, |pos| pos[1]);
    let max = mem.max.get(&scroller).copied().unwrap_or(f32::INFINITY).max(0.0);
    let y = (offset + step).clamp(0.0, max);
    tx.scroll_to_instant(&scroller, 0.0, y);
    true
}
