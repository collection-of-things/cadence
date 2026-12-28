//! The top of a page about one record: its sleeve with the record showing at the side, and its name.
//! They stand in the brightest of the light behind the page.
//!
//! An album and a playlist are told apart by what stands behind the cover. An album has its
//! record, which slides out while it plays. A playlist has the covers of its first songs, set
//! back from each other as the discs of the app's mark are.

use std::cell::RefCell;
use std::rc::Rc;

use cadence_protocol::ArtworkRef;
use cadence_ui::{Ui, tokens, tokens::font};
use rune::{Anim, AnimExt, Color, Cx, El, Shadow, Transition, col, el, row, text};

use crate::stage::{ScrollMem, narrow_stage, page_scroll, stage_pad};
use crate::state::WidgetsState;
use crate::{Icon, art, edge_shadows, icon, motion, record};

/// Where the page's content starts under the top bar.
pub const TOP: f32 = 70.0;
pub const RADIUS: f32 = 9.0;
/// Between the head of the page and its rows.
const UNDER: f32 = 30.0;
/// About what the name and the buttons take under the sleeve in a narrow window.
const STACKED_WORDS: f32 = 170.0;

pub enum Behind {
    Record,
    /// The covers of its songs, nearest first. Two are shown.
    Covers(Vec<ArtworkRef>),
    Nothing,
}

pub struct Sleeve<'a> {
    /// The keys of the parts start with this.
    pub prefix: &'static str,
    pub title: &'a str,
    pub by: Option<El>,
    /// The quiet line under it: genre, year, songs.
    pub facts: Vec<String>,
    /// [`Sleeve::side`] points square.
    pub cover: El,
    /// What the cover and its record are called on the page they were opened from, to travel here.
    pub flight: Option<&'a str>,
    pub behind: Behind,
    /// It is what is playing.
    pub on: bool,
    pub actions: El,
}

/// The name stands under the sleeve in a window that is narrow, and tall enough to show both.
fn stacked(cx: &Cx<Ui>) -> bool {
    let (window_w, window_h) = cx.window_size();
    window_w <= 720.0 && window_h >= 600.0
}

/// How large the sleeve is on a stage of this size.
pub fn side(ui: &Ui, cx: &Cx<Ui>) -> f32 {
    let (window_w, window_h) = cx.window_size();
    if stacked(cx) {
        212.0
    } else if window_w <= 720.0 {
        (window_h * 0.36).clamp(132.0, 168.0).round()
    } else if narrow_stage(ui, cx) {
        168.0
    } else {
        (ui.stage_w(window_w) * 0.25).min(window_h * 0.38).clamp(200.0, 360.0).round()
    }
}

/// Where the rows of a page begin, from the top of the stage.
pub fn rows(ui: &Ui, cx: &Cx<Ui>) -> f32 {
    TOP + side(ui, cx) + UNDER + if stacked(cx) { STACKED_WORDS } else { 0.0 }
}

/// What stands behind a playlist: the first two covers among its songs that differ from its own.
pub fn covers_behind(front: Option<&ArtworkRef>, tracks: &[std::sync::Arc<cadence_protocol::TrackRef>]) -> Behind {
    let mut covers: Vec<ArtworkRef> = Vec::new();
    for art in tracks.iter().take(60).filter_map(|track| track.artwork.as_ref()) {
        if covers.len() == 2 {
            break;
        }
        if front.is_none_or(|front| front.url != art.url) && covers.iter().all(|seen| seen.url != art.url) {
            covers.push(art.clone());
        }
    }
    if covers.is_empty() { Behind::Nothing } else { Behind::Covers(covers) }
}

/// The cover, or a note on dark card where there is none.
pub fn cover(ui: &Ui, artwork: Option<&ArtworkRef>, side: f32) -> El {
    match artwork {
        Some(artwork) => art::artwork(ui, Some(artwork), side, RADIUS),
        None => el().size(side, side).radius(RADIUS).center().fill(tokens().blank).child(icon(Icon::Note, side * 0.24, tokens().t4)),
    }
}

/// The largest size at which the name takes one line, or the one at which it wraps well.
pub(crate) fn title_size(title: &str, room: f32, largest: f32) -> f32 {
    let wide = |s: &str| -> f32 { s.chars().map(|c| if c as u32 >= 0x2e80 { 1.0 } else { 0.55 }).sum::<f32>().max(1.0) };
    let line = room / wide(title);
    let word = room / title.split_whitespace().map(wide).fold(1.0, f32::max);
    let size = if line >= largest * 0.62 { line } else { (line * 1.8).min(largest * 0.62) };
    size.clamp(largest * 0.42, largest).min(word.max(20.0)).round()
}

/// A page under a sleeve: `list` follows it in the same scroller, keyed `key`.
pub fn sleeve_page(ui: &Ui, cx: &mut Cx<Ui>, key: String, mem: &Rc<RefCell<ScrollMem>>, sleeve: Sleeve<'_>, list: El) -> El {
    let t = tokens();
    let (window_w, _) = cx.window_size();
    let stage_w = ui.stage_w(window_w);
    let (side, pad) = (side(ui, cx), stage_pad(ui, cx) + 6.0);
    let stacked = stacked(cx);
    let prefix = sleeve.prefix;
    let state = ui.feature::<WidgetsState>();

    // What stands behind shows this much at the side, and above.
    let (across, above) = match &sleeve.behind {
        Behind::Record => (side * 0.42, 0.0),
        Behind::Covers(covers) => {
            let shown = covers.len().min(2) as f32;
            (side * 0.085 * shown, side * 0.05 * shown)
        }
        Behind::Nothing => (0.0, 0.0),
    };
    let mut art = el().key(format!("{prefix}-art")).size(side, side);
    match sleeve.behind {
        Behind::Record => {
            let out = &state.record_out;
            let target = [side * if sleeve.on { 0.42 } else { 0.19 }, 0.0];
            let same_page = state.record_page.replace(key.clone()) == key;
            if out.get() != target {
                if same_page && ui.moves() {
                    out.set(target)
                } else {
                    out.snap(target)
                };
            }
            let disc = record::vinyl(ui.page_light(), side - 10.0);
            let disc = match sleeve.flight {
                Some(flight) => record::inside(disc, flight),
                None => disc,
            };
            art = art.child(el().key("record").absolute(0.0, 5.0).live_offset(out.smooth(motion::SPRING_UI)).inert().child(disc));
        }
        Behind::Covers(covers) => {
            for (i, cover) in covers.iter().take(2).enumerate().rev() {
                let back = i as f32 + 1.0;
                let size = side * (1.0 - 0.05 * back);
                let at = (side * 0.085 * back + side - size, -side * 0.05 * back + (side - size) * 0.5);
                art = art.child(
                    el().key(format!("behind-{i}"))
                        .absolute(at.0, at.1)
                        .size(size, size)
                        .radius(RADIUS)
                        .child(edge_shadows(RADIUS, [CARD]))
                        .child(art::artwork(ui, Some(cover), size, RADIUS))
                        .child(el().absolute(0.0, 0.0).size(size, size).radius(RADIUS).fill(Color::BLACK.alpha(0.26 * back)))
                        .inert()
                        .a11y_hidden(),
                );
            }
        }
        Behind::Nothing => {}
    }
    // Its shadow and its edge are there once the cover has come to rest.
    let rests = |part: El| match sleeve.flight {
        Some(_) => {
            part.animated_changes().transition(Transition::opacity()).transition_opacity_motion(motion::FADE.delay(0.14), Anim::INSTANT)
        }
        None => part,
    };
    let art = art
        .child(rests(edge_shadows(RADIUS, [CARD])))
        .child(match sleeve.flight {
            Some(flight) => record::sleeve(sleeve.cover, flight),
            None => sleeve.cover,
        })
        .child(rests(
            el().key("rim").absolute(0.0, 0.0).size(side, side).radius(RADIUS).border(1.0, Color::WHITE.alpha(0.13)).a11y_hidden(),
        ));

    let room = if stacked { stage_w - 2.0 * pad } else { stage_w - 2.0 * pad - side - across - 30.0 };
    let mut words = col().key(format!("{prefix}-info")).grow(1.0).shrink().min_w(0.0).child(
        text(sleeve.title.to_owned())
            .role("heading")
            .level(1)
            .font(record::display(title_size(sleeve.title, room - 8.0, (room * 0.13).clamp(32.0, 82.0))))
            .color(Color::WHITE)
            .wrap()
            .max_lines(3),
    );
    if let Some(by) = sleeve.by {
        words = words.child(by.key(format!("{prefix}-byline")).mt(7.0));
    }
    let facts = sleeve.facts.join("   ·   ");
    if !facts.is_empty() {
        words = words.child(
            text(facts).key(format!("{prefix}-facts")).font(font::tabular(font::small(500.0))).color(t.on_media_2).truncate().mt(7.0),
        );
    }
    let words = words.child(sleeve.actions.mt(22.0));
    let head = if stacked { col().gap(26.0) } else { row().items_end().gap(across + 30.0) };
    let head = head.key(format!("{prefix}-hero")).w_full().pt(above).mb(UNDER).child(art).child(words);

    let content = col()
        .key(format!("{prefix}-content"))
        .w_full()
        .px(pad)
        .pt(TOP)
        .pb(cadence_ui::metrics::PLAYER_CLEAR + 48.0)
        .child(head)
        .child(list);
    el().key(format!("{prefix}-page")).w_full().h_full().child(page_scroll(ui, key, mem, content))
}

const CARD: Shadow = Shadow { x: 0.0, y: 18.0, blur: 36.0, spread: -8.0, color: Color { r: 0.0, g: 0.0, b: 0.0, a: 0.55 }, inset: false };
