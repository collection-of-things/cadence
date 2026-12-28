//! Album and square media cards.
//!
//! Cards separate the press that opens the page (the large surface) from the small play
//! disc. Both are real buttons in the accessibility tree.

use cadence_protocol::ArtworkRef;
use cadence_ui::prefs::CardStyle;
use cadence_ui::{Ui, tokens, tokens::font};
use rune::{Color, Cursor, El, Shadow, Tx, col, el, row, text};

use crate::card_look::{self, look};
use crate::{Icon, art, edge_shadows, icon, motion};

/// What a press runs.
pub type Press = Box<dyn Fn(&mut Ui, &mut Tx)>;

/// What a media card does: opening its page, and perhaps playing it in place.
pub struct CardActions {
    /// The accessible name of the card, as in "Open Blue by Joni Mitchell".
    label: String,
    open: Press,
    play: Option<Press>,
    on: bool,
    album: bool,
    flight: Option<String>,
    credit: Option<crate::credits::Credit>,
}

/// How much larger than its style's own size a cover gets to fill a short shelf.
const MOST: f32 = 1.34;
/// Covers are up to this much smaller than usual where that shows one more of them whole.
const GIVE: f32 = 7.0;

/// How large a cover is on a page `width` wide where nothing asks for another size. A large window has
/// larger covers, and not only more of them.
pub fn usual(ui: &Ui, width: f32) -> f32 {
    (look(ui).side * (1.0 + ((width - 1100.0) / 5500.0).clamp(0.0, 0.2))).round()
}

/// The size at which `count` cards fill a page `width` wide, where a full shelf would leave part
/// of it empty. More cards than fit scroll, at the usual size or a little under it.
pub fn fit_side(ui: &Ui, width: f32, count: usize, most: f32) -> f32 {
    let (gap, usual) = (look(ui).gap, usual(ui, width));
    let fits = ((width + gap) / count.max(1) as f32 * 2.0).floor() / 2.0 - gap;
    if fits >= usual - GIVE {
        return fits.min(most.clamp(usual, usual.max(look(ui).side * MOST)));
    }
    let (_, whole) = grid(ui, width);
    if whole >= usual - GIVE { whole.min(usual) } else { usual }
}

/// The columns of a grid as wide as the page, and the size of the covers that fill them.
pub fn grid(ui: &Ui, width: f32) -> (usize, f32) {
    let gap = look(ui).gap;
    let columns = ((width + gap) / (usual(ui, width) - GIVE + gap)).floor().max(1.0);
    (columns as usize, ((width + gap) / columns - gap).max(1.0))
}

/// How large a [`lead_card`] is with `count` cards of the usual size after it. It takes whatever they
/// leave, or a little under half the page when they scroll anyway. Its cover is as high as a card with
/// its words, or as a card's cover: never nearly as high.
pub fn lead_size(ui: &Ui, width: f32, count: usize) -> [f32; 2] {
    let (look, side) = (look(ui), usual(ui, width));
    // Never so narrow that its own cover would be smaller than those after it.
    let usual = (width * 0.46).clamp(310.0, 570.0).max(side / LEAD_COVER);
    let left = width - count as f32 * (side + look.gap);
    let w = if left >= width * 0.38 { left.clamp(320.0, 780.0) } else { usual }.min(width);
    let whole = side + look.words;
    [w, if whole <= w * LEAD_COVER || ui.prefs.card_style == CardStyle::Tint { whole } else { side.min(w * LEAD_COVER) }]
}

/// The most of its width that the cover of a [`lead_card`] takes.
const LEAD_COVER: f32 = 0.46;

impl CardActions {
    pub fn open(label: impl Into<String>, open: impl Fn(&mut Ui, &mut Tx) + 'static) -> Self {
        Self { label: label.into(), open: Box::new(open), play: None, on: false, album: false, flight: None, credit: None }
    }

    pub fn credit(mut self, credit: Option<crate::credits::Credit>) -> Self {
        self.credit = credit;
        self
    }

    /// Add the play disc over the cover.
    pub fn play(mut self, play: impl Fn(&mut Ui, &mut Tx) + 'static) -> Self {
        self.play = Some(Box::new(play));
        self
    }

    /// The name under which its cover flies to the page it opens, where the card's own key would
    /// be on the page twice.
    pub fn flight(mut self, id: impl Into<String>) -> Self {
        self.flight = Some(id.into());
        self
    }

    /// It is an album and has a record in its sleeve, which is out while the album is `on`.
    pub fn album(mut self, on: bool) -> Self {
        (self.album, self.on) = (true, on);
        self
    }
}

/// The play disc that shows while the card around it is hovered or focused.
pub fn play_disc(key: &str, title: &str, ui: &Ui, play: Press) -> El {
    card_play(key.to_owned(), title, ui, play)
}

fn card_play(key: String, title: &str, ui: &Ui, play: Press) -> El {
    // The resting disc is 0.94× and invisible. Group scale composes back to exactly 1.0 on
    // hover/focus; Reduce Motion keeps only the opacity reveal, matching motion.css. The button
    // itself stays visible to hit testing while its disc fades in, so an early click still lands.
    el().key(key.clone()).size(36.0, 36.0).child(
        el().key(format!("{key}-button"))
            .role("button")
            .label(format!("Play {title}"))
            .focusable(true)
            .cursor(Cursor::Pointer)
            .size(36.0, 36.0)
            .scale(0.94)
            .group_scale(1.0 / 0.94)
            .group_motion(motion::REVEAL_MOVE, motion::REVEAL_MOVE)
            .press_scale(0.92)
            .press_motion(motion::PRESS, motion::PRESS)
            .focus_ring(2.0, 2.0, tokens().focus_ring)
            .on_press(play)
            .child(
                el().key("disc")
                    .size(36.0, 36.0)
                    .radius(18.0)
                    .center()
                    .fill(ui.paper())
                    .box_shadow(Shadow { blur: 18.0, spread: -4.0, color: Color::BLACK.alpha(0.65), ..CARD_SHADOW })
                    .group_opacity(0.0, 1.0)
                    .group_motion(motion::REVEAL_FADE, motion::REVEAL_FADE)
                    .child(icon(Icon::Play, 17.0, ui.accent_ink()).ml(1.5)),
            ),
    )
}

/// Under a large cover, which stands off the page.
const CARD_SHADOW: Shadow =
    Shadow { x: 0.0, y: 6.0, blur: 20.0, spread: -6.0, color: Color { r: 0.0, g: 0.0, b: 0.0, a: 0.55 }, inset: false };

/// The width a card's cover is decoded for: in steps, so that a window being resized does not
/// decode every cover anew.
fn drawn(side: f32) -> f32 {
    (side / 20.0).ceil() * 20.0
}

/// The card itself, all of which opens it.
fn ground(key: &str, side: f32, corner: f32, label: String, open: Press) -> El {
    col()
        .key(format!("{key}-open"))
        .role("button")
        .label(label)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .w(side)
        .grow(1.0)
        .radius(corner)
        .press_scale(0.98)
        .press_motion(motion::PRESS, motion::PRESS)
        .focus_ring(2.0, 5.0, tokens().focus_ring)
        .on_press(open)
}

/// What stands behind the cover and its words in the styles that have a tile.
pub fn behind(ui: &Ui, artwork: Option<&ArtworkRef>, side: f32) -> Option<El> {
    let look = look(ui);
    let reach = card_look::PLATE_REACH;
    let at = |out: f32| el().key("tile").pin(Some(out), Some(out), Some(out), Some(out)).a11y_hidden();
    match ui.prefs.card_style {
        CardStyle::Tint => {
            let [top, foot] = card_look::tint(ui, artwork, drawn(side));
            let lit = el().key("lit").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(look.corner).fill(Color::WHITE.alpha(0.09));
            Some(
                at(0.0)
                    .radius(look.corner)
                    .linear_gradient(std::f32::consts::PI, [(0.0, top), (side / (side + look.words), top), (1.0, foot)])
                    .child(lit.group_opacity(0.0, 1.0).group_motion(motion::REVEAL_FADE, motion::REVEAL_FADE)),
            )
        }
        CardStyle::Plate => Some(
            at(-reach)
                .radius(look.corner + reach)
                .fill(card_look::plate(ui, artwork, drawn(side)))
                .border_gradient(1.0, Color::WHITE.alpha(0.16), Color::WHITE.alpha(0.04))
                .group_opacity(0.0, 1.0)
                .group_motion(motion::REVEAL_FADE, motion::REVEAL_FADE),
        ),
        _ => None,
    }
}

/// The record that slides out from under a sleeve while the pointer is on the card. It moves by growing
/// a little about a point far to its left, which needs no view and no work while it rests.
fn peeking(ui: &Ui, disc: f32, out: f32) -> El {
    const GROWS: f32 = 1.03;
    let far = 1.0 - (out + 4.0) / ((GROWS - 1.0) * disc);
    crate::record::pressing(ui.room.light(), disc, 9)
        .absolute(0.0, 0.0)
        .origin(far, 0.5)
        .group_scale(GROWS)
        .group_opacity(0.0, 1.0)
        .group_motion(motion::SPRING_UI, motion::SPRING_UI)
}

/// The square card used by shelves and grids: artwork `side` points square with its title and subtitle
/// below, as the listener's [`CardStyle`] shows them.
pub fn square_card(
    ui: &Ui,
    side: f32,
    key: impl Into<String>,
    artwork: Option<&ArtworkRef>,
    title: impl Into<std::rc::Rc<str>>,
    subtitle: impl Into<std::rc::Rc<str>>,
    actions: CardActions,
) -> El {
    let key = key.into();
    let title: std::rc::Rc<str> = title.into();
    let subtitle: std::rc::Rc<str> = subtitle.into();
    let t = tokens();
    let (style, look) = (ui.prefs.card_style, look(ui));
    let words = card_look::words(style);
    let tinted = style == CardStyle::Tint;
    let c = look.corner;
    let corners = if tinted { [c, c, 0.0, 0.0] } else { [c; 4] };

    let (disc, flight) = (side - 8.0, actions.flight.as_deref().unwrap_or(&key));
    // Out as far as its neighbour lets it.
    let out = (side * 0.15 - 4.0).min(look.gap - 5.0);
    let (record, at) = match actions.on {
        true => (crate::record::vinyl(ui.room.light(), disc), out + 8.0),
        false => (el().key("vinyl").size(disc, disc), 4.0),
    };
    let slides = style == CardStyle::Vinyl && actions.album && !actions.on;
    let record = record.children(slides.then(|| peeking(ui, disc, out)));
    let swell = if style == CardStyle::Vinyl && !actions.album { 1.02 } else { look.swell };
    let face = el().key("face").size(side, side).radius(c);
    let face = match card_look::shadow(style) {
        Some(shadow) => face.box_shadow(shadow).shadow_outside(),
        None => face,
    };
    let cover = art::artwork(ui, artwork, drawn(side), c).size(side, side).corners(corners);
    let rim = card_look::rim(corners);
    // Large round corners need the curve of Apple's own, or they look like a cut-off circle.
    let (cover, rim) = if style == CardStyle::Soft { (cover.continuous_corners(), rim.continuous_corners()) } else { (cover, rim) };
    let art = el()
        .key("art")
        .size(side, side)
        .child({
            let record = crate::record::inside(record, flight).motion(motion::SPRING_UI).absolute(at, 4.0);
            // What is inert does not see the pointer on its card.
            if slides { record } else { record.inert() }
        })
        .child(
            face.child(crate::record::sleeve(cover, flight))
                .child(rim)
                .group_scale(swell)
                .group_motion(motion::COVER_ZOOM, motion::COVER_ZOOM),
        );

    let centred = style == CardStyle::Soft;
    let name = text(title.clone()).font(words.title).color(t.t1);
    let name = if words.lines > 1 { name.wrap().max_lines(words.lines) } else { name.truncate() };
    let name = if centred { name.align(rune::Align::Center) } else { name };
    let line = (!subtitle.is_empty()).then(|| {
        let line = match actions.credit {
            Some(by) => by.line(&subtitle, words.line, t.t3),
            None => text(subtitle).font(words.line).color(t.t3).truncate(),
        };
        let line = if centred { row().w_full().justify_center().child(line.shrink().min_w(0.0)) } else { line };
        line.mt(words.between)
    });
    let caption = col().key("caption").w_full().pt(words.over).child(name).children(line);
    let caption = if tinted { caption.px(12.0).pb(12.0) } else { caption };
    let content = ground(&key, side, c, actions.label, actions.open).children(behind(ui, artwork, side)).child(art).child(caption);
    let inset = side - 36.0 - (c * 0.5).max(8.0);
    col()
        .key(key.clone())
        .role("group")
        .w(side)
        .hover_group()
        .child(content)
        .children(actions.play.map(|play| card_play(format!("{key}-play"), &title, ui, play).absolute(inset, inset)))
}

/// A person on a shelf: [`square_card`]'s measures around a round portrait, with the name centred.
/// A person never stands on a tile.
pub fn round_card(
    ui: &Ui,
    side: f32,
    key: impl Into<String>,
    artwork: Option<&ArtworkRef>,
    name: impl Into<std::rc::Rc<str>>,
    facts: Option<String>,
    actions: CardActions,
) -> El {
    let key = key.into();
    let t = tokens();
    let words = card_look::words(ui.prefs.card_style);
    let round = side / 2.0;
    let face = el()
        .key("art")
        .size(side, side)
        .radius(round)
        .child(art::artwork_or(ui, artwork, drawn(side), round, Icon::Artist).size(side, side))
        .child(card_look::rim([round; 4]))
        .group_scale(1.025)
        .group_motion(motion::COVER_ZOOM, motion::COVER_ZOOM);
    let content = ground(&key, side, look(ui).corner, actions.label, actions.open)
        .child(face)
        .child(text(name.into()).font(words.title).color(t.t1).align(rune::Align::Center).w(side).mt(words.over + 2.0).truncate())
        .children(
            facts.map(|facts| text(facts).font(words.line).color(t.t3).align(rune::Align::Center).w(side).mt(words.between).truncate()),
        );
    col().key(key).role("group").w(side).hover_group().child(content)
}

/// The first thing a service puts forward, or the best match of a search: a large sleeve with its name
/// beside it, ahead of what follows it in the service's own order.
pub struct Lead<'a> {
    pub key: &'a str,
    pub artwork: Option<&'a ArtworkRef>,
    /// What it is: "Playlist".
    pub kind: &'a str,
    pub title: &'a str,
    pub subtitle: &'a str,
    pub size: [f32; 2],
    pub playing: bool,
    /// It is a person, whose picture is round and has no record behind it.
    pub person: bool,
    pub actions: CardActions,
}

pub fn lead_card(ui: &Ui, lead: Lead<'_>) -> El {
    let light = ui.room.light();
    let [w, h] = lead.size;
    let t = tokens();
    let tinted = ui.prefs.card_style == CardStyle::Tint && !lead.person;
    let side = if tinted { h.min(w * 0.6) } else { h.min(w * LEAD_COVER) };
    // On a tile the words keep clear of its edges.
    let inset = if tinted { 18.0 } else { 0.0 };
    // The words stand clear of the record, out as far as it comes.
    let x = side * if lead.person || tinted { 1.0 } else { 1.17 } + 24.0;
    let room = w - x - inset;
    let title = crate::sleeve::title_size(lead.title, room, (w * 0.085).clamp(26.0, 46.0));
    let play = lead.actions.play.map(|play| {
        let (which, label) = if lead.playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
        crate::play_pill(ui, &format!("{}-play", lead.key), which, label, true, play)
            .label(format!("{label} {}", lead.title))
            .h(38.0)
            .min_w(0.0)
            .px(20.0)
            .radius(19.0)
            .absolute(x, side - inset - 38.0)
    });
    let words = col()
        .key("words")
        .absolute(x, 0.0)
        .w(room)
        .h(side - inset - if play.is_some() { 38.0 + 18.0 } else { 0.0 })
        .justify_end()
        .gap(3.0)
        .child(text(lead.kind.to_uppercase()).font(rune::TextStyle { tracking: 1.4, ..font::caps(700.0) }).color(light[2]).mb(4.0))
        .child(text(lead.title.to_owned()).font(crate::record::display(title)).color(Color::WHITE).wrap().max_lines(3))
        .child(match lead.actions.credit {
            Some(by) => by.line(lead.subtitle, font::small(500.0), t.on_media_2),
            None => text(lead.subtitle.to_owned()).font(font::small(500.0)).color(t.on_media_2).wrap().max_lines(2),
        });
    // The same shape as the cards after it, at its own size.
    let corner = if lead.person { side / 2.0 } else { look(ui).corner * (side / look(ui).side).clamp(1.0, 1.25) };
    let corner = if tinted { look(ui).corner } else { corner };
    let corners = if tinted { [corner, 0.0, 0.0, corner] } else { [corner; 4] };
    let missing = if lead.person { Icon::Artist } else { Icon::Note };
    let picture = art::artwork_or(ui, lead.artwork, side, corner, missing).corners(corners);
    let rim = card_look::rim(corners);
    let curved = ui.prefs.card_style == CardStyle::Soft && !lead.person;
    let (picture, rim) = if curved { (picture.continuous_corners(), rim.continuous_corners()) } else { (picture, rim) };
    let flight = lead.actions.flight.as_deref().unwrap_or(lead.key);
    let sleeve = el()
        .key("art")
        .absolute(0.0, 0.0)
        .size(side, side)
        .children((!lead.person).then(|| {
            let out = side
                * if tinted {
                    0.0
                } else if lead.playing {
                    0.17
                } else {
                    0.10
                };
            // A tile has no room for the record; the empty one lets the next page's come out.
            let record = if tinted { el().key("vinyl").size(side - 6.0, side - 6.0) } else { crate::record::vinyl(light, side - 6.0) };
            crate::record::inside(record, flight).motion(motion::SPRING_UI).absolute(out, 3.0).inert()
        }))
        .children((!tinted).then(|| edge_shadows(corner, [CARD_SHADOW])))
        .child(match lead.person {
            true => picture,
            false => crate::record::sleeve(picture, flight),
        })
        .child(rim);
    let tile = tinted.then(|| {
        let [top, foot] = card_look::tint(ui, lead.artwork, side);
        el().key("tile").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(corner).gradient(top, foot).a11y_hidden()
    });
    let open = el()
        .key(format!("{}-open", lead.key))
        .role("button")
        .label(lead.actions.label)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .size(w, side)
        .radius(corner.min(24.0))
        .press_scale(0.99)
        .press_motion(motion::PRESS, motion::PRESS)
        .focus_ring(2.0, 4.0, t.focus_ring)
        .children(tile)
        .child(sleeve)
        .child(words)
        .on_press(lead.actions.open);
    el().key(format!("{}-lead", lead.key)).role("group").size(w, h).child(open).children(play)
}
