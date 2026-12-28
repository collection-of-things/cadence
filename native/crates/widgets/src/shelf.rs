//! Horizontally scrolling shelves with title, subtitle, back/forward buttons and edge fade.
//!
//! ```rust,ignore
//! Shelf::new("recent", "Recently played").children(cards).build(ui)
//! ```
//!
//! The rail's edge fade is the viewport's own mask (Rune's `scroll_fade`), so cards fade against
//! whatever is behind the shelf, as the CSS `mask-image` does. The arrows measure the rail after
//! layout — exactly as the React shelf's ResizeObserver state does — so they appear only when the
//! cards overflow and disable for real at an end. That answer arrives one layout after mount and
//! after each resize, never per scroll frame: the edge state rebuilds the view only when it
//! flips.

use std::cell::Cell;
use std::rc::Rc;

use cadence_ui::{Ui, tokens, tokens::font};
use rune::{Cursor, El, ScrollFade, ScrollSnapAlign, ScrollSnapType, Tx, col, el, row, text};

use crate::state::WidgetsState;
use crate::{ControlRing, Icon, icon, motion};

/// How far the rail reaches out past the page's edge, so that it does not cut a shadow, a plate or the
/// focus ring of the first cover, which stands on that edge.
const BLEED: f32 = 20.0;
/// The same over and under the cards, out of the space the shelf has there anyway.
const ABOVE: f32 = 12.0;
const BELOW: f32 = 14.0;

/// How far a shelf rail is from its ends, measured after layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShelfEdges {
    /// The cards overflow the rail, so the arrows exist at all.
    pub scrolls: bool,
    /// The rail sits at its start: the back arrow has nowhere to go.
    pub start: bool,
    /// The rail sits at its end: the forward arrow has nowhere to go.
    pub end: bool,
}

/// A shelf heading with its optional quiet 13 pt subtitle beside it.
fn heading(title: El, subtitle: Option<Rc<str>>) -> El {
    let mut line = row().key("shelf-title").shrink().min_w(0.0).items_baseline().gap(10.0).child(title);
    if let Some(subtitle) = subtitle {
        line = line.child(text(subtitle).font(font::small(400.0)).color(tokens().t4).shrink().truncate());
    }
    line
}

/// Builder for one horizontal shelf.
pub struct Shelf {
    key: String,
    title: El,
    subtitle: Option<Rc<str>>,
    children: Vec<El>,
    arrows: bool,
    first: Option<El>,
}

impl Shelf {
    /// A shelf titled `title`. Keys of the rail and arrows derive from `key`.
    pub fn new(key: impl Into<String>, title: impl Into<Rc<str>>) -> Self {
        let t = tokens();
        let title = text(title.into()).key("title").font(font::title_3(700.0)).color(t.t1).single_line();
        Self::headed(key, title)
    }

    /// A shelf under a heading of the caller's own, such as "More like" with a small cover.
    pub fn headed(key: impl Into<String>, head: El) -> Self {
        Self { key: key.into(), title: head, subtitle: None, children: Vec::new(), arrows: true, first: None }
    }

    /// Quiet text beside the title.
    pub fn subtitle(mut self, subtitle: impl Into<Rc<str>>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Cards in display order. They are not copied or rewrapped; each keeps its own keys.
    pub fn children(mut self, children: Vec<El>) -> Self {
        self.children = children;
        self
    }

    /// A [`lead_card`](crate::lead_card) ahead of the cards, in the same rail.
    pub fn first(mut self, lead: El) -> Self {
        self.first = Some(lead);
        self
    }

    /// Hide the back/forward arrows (the rail still scrolls horizontally).
    pub fn arrows(mut self, arrows: bool) -> Self {
        self.arrows = arrows;
        self
    }

    /// Build the shelf. `ui` carries the rail's measured edge state: on the first frame the
    /// arrows are absent, as in the React shelf before its first measure; they appear one layout
    /// later when the cards overflow.
    pub fn build(self, ui: &Ui) -> El {
        let rail_key = format!("{}-rail", self.key);
        let edges = if self.arrows {
            ui.feature::<WidgetsState>().shelves.get(&self.key).copied().unwrap_or_default()
        } else {
            ShelfEdges::default()
        };
        // Shared geometry the layout observers publish and the arrow presses read. Both observers
        // run the same measure, so the answer is right whichever layout report lands first.
        let rail_rect = Rc::new(Cell::new([0.0_f32; 4]));
        let content_rect = Rc::new(Cell::new([0.0_f32; 4]));

        let measure = {
            let shelf_key = self.key.clone();
            let rail_rect = rail_rect.clone();
            let content_rect = content_rect.clone();
            Rc::new(move |ui: &mut Ui, tx: &mut Tx| {
                let rail = rail_rect.get();
                let content = content_rect.get();
                measure_edges(&shelf_key, rail, content, ui, tx);
            })
        };

        let mut head =
            row().key("head").w_full().h(34.0).center_y().justify_between().gap(16.0).mb(12.0).child(heading(self.title, self.subtitle));
        if self.arrows && edges.scrolls {
            head = head.child(
                row()
                    .key("arrows")
                    .gap(2.0)
                    .mr(-6.0)
                    .child(shelf_arrow(
                        &self.key,
                        &rail_key,
                        "back",
                        "Scroll back",
                        Icon::ChevronLeft,
                        edges.start,
                        -1.0,
                        &rail_rect,
                        &content_rect,
                    ))
                    .child(shelf_arrow(
                        &self.key,
                        &rail_key,
                        "forward",
                        "Scroll forward",
                        Icon::ChevronRight,
                        edges.end,
                        1.0,
                        &rail_rect,
                        &content_rect,
                    )),
            );
        }

        let look = crate::card_look::look(ui);
        let mut rail_content = row().key("content").gap(look.gap).pl(BLEED).pr(32.0).pt(ABOVE).pb(BELOW);
        if let Some(lead) = self.first {
            rail_content = rail_content.child(lead.scroll_snap_align(ScrollSnapAlign::Start));
        }
        for child in self.children {
            rail_content = rail_content.child(child.scroll_snap_align(ScrollSnapAlign::Start));
        }

        let rail = el()
            .key(rail_key.clone())
            .w_full()
            .scroll_x()
            .clip_x()
            .scroll_fade(ScrollFade::strength(24.0).linear().with_end(ScrollFade::strength(36.0).linear()))
            .scroll_padding_sides([0.0, 0.0, 0.0, BLEED])
            .scroll_snap_type(ScrollSnapType::x_proximity());
        let rail = if self.arrows {
            let content_rect2 = content_rect.clone();
            let measure2 = measure.clone();
            rail_content = rail_content.on_layout_tx(move |ui: &mut Ui, rect: [f32; 4], tx: &mut Tx| {
                content_rect2.set(rect);
                measure2(ui, tx);
            });
            let rail_rect2 = rail_rect.clone();
            rail.on_layout_tx(move |ui: &mut Ui, rect: [f32; 4], tx: &mut Tx| {
                rail_rect2.set(rect);
                measure(ui, tx);
            })
        } else {
            rail
        };

        let wrap = col().key("rail-wrap").mt(-ABOVE).ml(-BLEED).mr(-32.0);
        col().key(self.key).w_full().mb(look.shelf - BELOW).child(head).child(wrap.child(rail.child(rail_content)))
    }
}

/// One 30×30 round arrow. `direction` is -1 back, +1 forward; the press glides the rail by
/// most of a viewport, as `useRail.step` scrolls by the cards in view less one.
#[allow(clippy::too_many_arguments)]
fn shelf_arrow(
    shelf_key: &str,
    rail_key: &str,
    name: &str,
    label: &str,
    which: Icon,
    at_edge: bool,
    direction: f32,
    rail_rect: &Rc<Cell<[f32; 4]>>,
    content_rect: &Rc<Cell<[f32; 4]>>,
) -> El {
    let t = tokens();
    let key = format!("{}-{}", shelf_key, name);
    let button = el()
        .key(key)
        .role("button")
        .label(label)
        .focusable(!at_edge)
        .disabled(at_edge)
        .cursor(if at_edge { Cursor::Default } else { Cursor::Pointer })
        .size(30.0, 30.0)
        .radius(9.0)
        .center()
        .opacity(if at_edge { 0.3 } else { 1.0 })
        .hover_group()
        .hover_fill(t.well_hi)
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .press_scale(0.96)
        .press_motion(motion::PRESS, motion::PRESS)
        .control_ring(!at_edge, 2.0, 2.0, t.focus_ring)
        .child(icon(which, 18.0, t.t3).group_color(t.t1));
    if at_edge {
        button
    } else {
        let rail_key = rail_key.to_string();
        let rail_rect = rail_rect.clone();
        let content_rect = content_rect.clone();
        button.on_press(move |_ui: &mut Ui, tx: &mut Tx| {
            // `Tx::scroll_page` is instant; the React rail glides (`behavior: 'smooth'`). Its
            // step is the cards in view less one — close to 80% of the viewport for Cadence's
            // card widths. `scroll_to` glides on the standard spring and jumps under reduced
            // motion.
            let rail = rail_rect.get();
            let content = content_rect.get();
            let offset = (rail[0] - content[0]).max(0.0);
            let max = (content[2] - rail[2]).max(0.0);
            let target = (offset + direction * 0.8 * rail[2]).clamp(0.0, max);
            tx.scroll_to(rail_key.clone(), target, 0.0);
        })
    }
}

/// Write the rail's edge answer into the shared state when it flips, rebuilding once so the
/// arrows appear, leave or disable. Every other report — each frame of a scroll, the page's
/// vertical scroll moving the rail — only moves live geometry and runs no view.
fn measure_edges(shelf_key: &str, rail: [f32; 4], content: [f32; 4], ui: &mut Ui, tx: &mut Tx) {
    if rail[2] <= 0.0 || content[2] <= 0.0 {
        // One side has not reported its first layout yet; the other's report runs this again.
        tx.live_only();
        return;
    }
    let offset = (rail[0] - content[0]).max(0.0);
    let max = (content[2] - rail[2]).max(0.0);
    let next = ShelfEdges { scrolls: max > 1.0, start: offset <= 2.0, end: offset >= max - 2.0 };
    let shelves = &mut ui.feature_mut::<WidgetsState>().shelves;
    if shelves.get(shelf_key).copied().unwrap_or_default() == next {
        tx.live_only();
    } else {
        shelves.insert(shelf_key.to_string(), next);
    }
}
