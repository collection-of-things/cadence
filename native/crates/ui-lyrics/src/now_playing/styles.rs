//! Choosing how Now Playing is laid out: the button in its corner, and the menu it opens with a
//! small picture of each style in the song's own colours. The menu stays open through a choice, so
//! the page behind it can be compared.

use cadence_ui::color::{TONES, Tone};
use cadence_ui::prefs::NowPlayingStyle;
use cadence_ui::tokens::font;
use cadence_ui::{Ui, tokens};
use cadence_widgets::{Icon, icon};
use rune::{Align, Anim, Color, Cursor, Cx, El, Key, KeyEvent, Mods, ScrollSpec, Side, Tx, col, el, row, text};

use crate::Lyrics;

const TRIGGER: &str = "npf-style";
const PICTURE: [f32; 2] = [112.0, 70.0];
const ROW_H: f32 = PICTURE[1] + 16.0;

fn line(style: NowPlayingStyle) -> &'static str {
    match style {
        NowPlayingStyle::Gallery => "The cover, with its player under it",
        NowPlayingStyle::Verse => "Lyrics as large as they go",
        NowPlayingStyle::Deck => "Flip through the queue by its covers",
        NowPlayingStyle::Shore => "The cover to the edges, lyrics along its shore",
        NowPlayingStyle::Atrium => "The cover fills the room, the rest is on glass",
    }
}

pub fn trigger(ui: &Ui) -> El {
    let open = ui.feature::<Lyrics>().styles_open;
    super::corner_button(TRIGGER, "Now Playing style", "Style (V)", Icon::Layout, open, |ui, tx| {
        let lyrics = ui.feature_mut::<Lyrics>();
        lyrics.styles_open = !lyrics.styles_open;
        if lyrics.styles_open {
            tx.focus_when_shown(format!("npf-style-{}", ui.prefs.now_playing_style.slug()), false);
        }
    })
    .has_popup(rune::HasPopup::Menu)
    .expanded(open)
    .press_on_down()
}

fn close(ui: &mut Ui) {
    ui.feature_mut::<Lyrics>().styles_open = false;
}

pub fn overlay(ui: &Ui, cx: &mut Cx<Ui>) -> Option<El> {
    if !ui.feature::<Lyrics>().styles_open || !ui.now_playing_open() {
        return None;
    }
    let rows = NowPlayingStyle::ALL.map(|style| choice(ui, style));
    let (w, h) = cx.window_size();
    // In a small window every style is the same plain bar, so say why nothing changes.
    let note = super::current_plan(ui, w, h).snug.then(|| {
        text("They show in a larger window.")
            .key("npf-style-note")
            .font(font::caption(450.0))
            .color(tokens().on_glass)
            .px(8.0)
            .pt(4.0)
            .pb(5.0)
    });
    let list = col()
        .key("npf-style-list")
        .w_full()
        .max_h((h - 84.0).max(ROW_H))
        .scroll(ScrollSpec::default())
        .padding(6.0)
        .gap(2.0)
        .children(rows)
        .children(note);
    let panel = cadence_widgets::menu::surface(ui, "npf-style-menu", Some(TRIGGER))
        .label("Now Playing style")
        .w(336.0)
        .child(cadence_widgets::menu::contents(ui, list))
        .focus_return(TRIGGER)
        .on_escape(|ui: &mut Ui, _| close(ui))
        .modal_tx(true, |ui: &mut Ui, tx: &mut Tx| {
            close(ui);
            tx.instant();
        })
        .anchored_fit(TRIGGER, Side::Bottom, Align::Start, 8.0)
        .anchored_round();
    Some(cadence_widgets::menu::layer(ui, "npf-style-layer", panel))
}

fn choice(ui: &Ui, style: NowPlayingStyle) -> El {
    let t = tokens();
    let on = ui.prefs.now_playing_style == style;
    let words = col()
        .key("words")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(text(style.label()).font(font::body(650.0)).color(t.t1).single_line())
        .child(text(line(style)).font(font::caption(450.0)).color(t.on_glass).wrap());
    let check = on.then(|| icon(Icon::Check, 15.0, t.t1));
    row()
        .key(format!("npf-style-{}", style.slug()))
        .role("menuitemradio")
        .label(format!("{}. {}", style.label(), line(style)))
        .checked(on)
        .focusable(true)
        .no_focus_ring()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(ROW_H)
        .px(8.0)
        .radius(11.0)
        .center_y()
        .gap(13.0)
        .hover_group()
        .hover_fill(t.glass_hover)
        .hover_motion(Anim::INSTANT, Anim::INSTANT)
        .focus_fill(t.glass_hover)
        .child(picture(ui, style, on))
        .child(words)
        .child(row().key("check").w(18.0).justify_end().children(check))
        .on_press(move |ui: &mut Ui, _: &mut Tx| choose(ui, style))
}

fn choose(ui: &mut Ui, style: NowPlayingStyle) {
    if ui.prefs.now_playing_style != style {
        ui.change_prefs(|prefs| prefs.now_playing_style = style);
    }
}

/// V goes to the next style, without motion like every key.
pub fn key(ui: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Key::Text(words) = &event.key else { return false };
    let shift = event.mods == Mods { shift: true, ..Mods::default() };
    if !words.eq_ignore_ascii_case("v") || !(event.mods == Mods::default() || shift) || tx.text_focused() {
        return false;
    }
    let all = NowPlayingStyle::ALL;
    let at = all.iter().position(|style| *style == ui.prefs.now_playing_style).unwrap_or(0);
    let step = if shift { all.len() - 1 } else { 1 };
    ui.without_motion(tx, |ui, _| choose(ui, all[(at + step) % all.len()]));
    true
}

fn tone([l, a, b, _]: Tone) -> Color {
    rune::oklch_mapped(l, a.hypot(b), b.atan2(a).to_degrees().rem_euclid(360.0))
}

/// The style's composition on the song's colours.
fn picture(ui: &Ui, style: NowPlayingStyle, on: bool) -> El {
    let [w, h] = PICTURE;
    let tones: [Color; TONES] = ui.theme.tones.map(tone);
    let block = |x: f32, y: f32, bw: f32, bh: f32, radius: f32, alpha: f32| {
        el().absolute(x, y).size(bw, bh).radius(radius).fill(Color::WHITE.alpha(alpha))
    };
    let parts: Vec<El> = match style {
        NowPlayingStyle::Gallery => vec![
            block(12.0, 9.0, 32.0, 32.0, 4.0, 0.94),
            block(12.0, 46.0, 32.0, 15.0, 4.5, 0.26),
            block(16.0, 50.0, 24.0, 2.0, 1.0, 0.7),
            block(26.0, 54.5, 4.0, 4.0, 2.0, 0.96),
            block(54.0, 13.0, 36.0, 5.5, 2.75, 0.36),
            block(54.0, 25.0, 46.0, 7.0, 3.5, 0.96),
            block(54.0, 38.5, 30.0, 5.5, 2.75, 0.36),
            block(54.0, 50.5, 40.0, 5.5, 2.75, 0.24),
        ],
        NowPlayingStyle::Verse => vec![
            block(12.0, 9.0, 62.0, 7.5, 3.75, 0.36),
            block(12.0, 22.0, 84.0, 9.0, 4.5, 0.96),
            block(12.0, 37.0, 50.0, 7.5, 3.75, 0.36),
            block(16.0, 53.0, 80.0, 11.0, 5.5, 0.26),
            block(18.0, 55.0, 7.0, 7.0, 3.5, 0.96),
        ],
        NowPlayingStyle::Deck => vec![
            block(8.0, 16.0, 18.0, 18.0, 3.0, 0.3),
            block(86.0, 16.0, 18.0, 18.0, 3.0, 0.3),
            block(23.0, 12.5, 25.0, 25.0, 3.5, 0.55),
            block(64.0, 12.5, 25.0, 25.0, 3.5, 0.55),
            block(40.0, 9.0, 32.0, 32.0, 4.0, 0.97),
            block(37.0, 46.0, 38.0, 4.0, 2.0, 0.7),
            block(8.0, 57.0, 96.0, 2.5, 1.25, 0.5),
        ],
        NowPlayingStyle::Shore => vec![
            block(0.0, 0.0, 60.0, h, 0.0, 0.94)
                .corners([9.0, 0.0, 0.0, 9.0])
                .mask_linear(std::f32::consts::FRAC_PI_2, [(0.4, 1.0), (0.7, 0.45), (1.0, 0.0)]),
            block(9.0, 50.0, 32.0, 11.0, 4.0, 1.0).fill(Color::BLACK.alpha(0.42)),
            block(13.0, 54.5, 20.0, 2.0, 1.0, 0.9),
            block(69.0, 13.0, 30.0, 4.5, 2.25, 0.3),
            block(64.0, 22.5, 26.0, 4.5, 2.25, 0.42),
            block(62.0, 32.0, 40.0, 5.5, 2.75, 0.96),
            block(64.0, 42.5, 32.0, 4.5, 2.25, 0.42),
            block(69.0, 52.0, 24.0, 4.5, 2.25, 0.3),
        ],
        NowPlayingStyle::Atrium => vec![
            block(4.0, 0.0, 80.0, h, 0.0, 0.94)
                .mask_linear(std::f32::consts::FRAC_PI_2, [(0.0, 0.0), (0.14, 0.45), (0.28, 1.0), (0.72, 1.0), (0.86, 0.45), (1.0, 0.0)]),
            block(67.0, 6.0, 39.0, 58.0, 5.0, 1.0).fill(Color::BLACK.alpha(0.46)),
            block(72.0, 13.0, 20.0, 3.5, 1.75, 0.42),
            block(72.0, 20.5, 28.0, 4.0, 2.0, 0.96),
            block(72.0, 28.5, 23.0, 3.5, 1.75, 0.42),
            block(72.0, 43.0, 29.0, 2.0, 1.0, 0.6),
            block(83.0, 50.0, 7.5, 7.5, 3.75, 0.96),
        ],
    };
    let ring = if on { Color::WHITE.alpha(0.9) } else { Color::WHITE.alpha(0.14) };
    el().key("picture")
        .size(w, h)
        .radius(9.0)
        .linear_gradient(2.3, [(0.0, tones[4]), (0.45, tones[2]), (1.0, tones[0])])
        .border(if on { 2.0 } else { 1.0 }, ring)
        .a11y_hidden()
        .child(el().key("light").absolute(0.0, 0.0).size(w, h).radius(9.0).radial_gradient(
            [0.3, 0.25],
            [w * 0.7, h * 0.9],
            [(0.0, tones[5].alpha(0.75)), (1.0, tones[5].alpha(0.0))],
        ))
        .children(parts)
}
