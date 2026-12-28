//! What Verse shows when there are no words to sing: the song's own name, set like a poster.

use cadence_ui::Ui;
use cadence_ui::tokens::{FW_BOLD, FW_SEMIBOLD, font};
use cadence_widgets::motion;
use rune::{Anim, Color, Curve, El, TextStyle, Transition, col, el, text};

use super::plan::Place;
use crate::Lyrics;
use crate::layout::rows_that_fit;
use crate::stage::Skin;
use crate::view::tools;

const MAX_ROWS: usize = 3;
const LEAD: f32 = 1.06;

fn face(size: f32, weight: f32) -> TextStyle {
    TextStyle { family: font::LYRICS, line_height: size * LEAD, tracking: size * -0.022, ..TextStyle::new(size, weight) }
}

pub fn poster(ui: &Ui, [x, y, width, height]: Place, largest: f32) -> El {
    let frame = el().key("npf-poster").absolute(x, y).size(width, height);
    let Some(track) = ui.player.track() else { return frame };
    let lyrics = &ui.feature::<Lyrics>().track;
    // The name may take what the lines under it leave.
    let (size, rows) = rows_that_fit(&track.title, width, (height - 150.0).max(60.0) / LEAD, largest, MAX_ROWS);
    let under = (size * 0.3).clamp(17.0, 32.0);
    let shadow = |line: El| line.text_shadow(0.0, 2.0, 26.0, Color::BLACK.alpha(0.32));
    let name = col().key("name").role("heading").level(1).label(track.title.clone()).max_w(width).ml(size * -0.045).children(
        rows.into_iter().enumerate().map(|(index, words)| {
            shadow(text(words).key(format!("name-{index}")).font(face(size, FW_BOLD)).color(Color::WHITE))
                .max_w(width)
                .truncate()
                .a11y_hidden()
        }),
    );
    let line = |key: &'static str, words: String, size: f32, ink: f32| {
        shadow(text(words).key(key).font(face(size, FW_SEMIBOLD)).color(Color::WHITE.alpha(ink))).max_w(width).truncate()
    };
    let album = track.album.as_deref().filter(|album| !album.is_empty() && *album != &*track.title);
    let missing = ui.now_playing_lyrics() && lyrics.track_id.is_some() && lyrics.is_empty() && !lyrics.loading;
    let note = missing.then_some(if lyrics.instrumental { "This track is instrumental." } else { "No lyrics available for this track." });
    let words = col()
        .key(format!("poster-{}", track.id))
        .absolute(0.0, 0.0)
        .size(width, height)
        .justify_center()
        .gap(under * 0.55)
        .child(name)
        .child(
            cadence_widgets::credits::artists(track, face(under, FW_SEMIBOLD), Color::WHITE.alpha(0.94))
                .key("poster-artists")
                .max_w(width)
                .mt(under * 0.35),
        )
        .children(album.map(|_| {
            cadence_widgets::credits::album(track, face(under * 0.72, FW_SEMIBOLD), Color::WHITE.alpha(0.8))
                .key("poster-album")
                .max_w(width)
        }))
        .children(note.map(|note| line("poster-note", note.to_owned(), 15.0, 0.8).mt(under * 0.5)))
        .children((missing && lyrics.is_file).then(|| el().key("poster-tools").size(width, 34.0).child(tools(ui, Skin::NowPlaying, 0.0))));
    let arrives = if ui.moves() { Transition::opacity().combined(Transition::offset(0.0, 14.0)) } else { Transition::none() };
    frame.child(
        words
            .transition(Transition::asymmetric(arrives, Transition::none()))
            .transition_motion(Curve::tween(0.42, motion::EASE_OUT), Anim::INSTANT)
            .transition_opacity_motion(Curve::tween(0.26, motion::EASE_OUT), Anim::INSTANT),
    )
}
