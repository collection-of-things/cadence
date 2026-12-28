//! Track rows for album, song and library-list layouts.
//!
//! The row is built from `Arc<TrackRef>` and borrows its strings. It allocates only for joined
//! artist names, formatted durations and Rune element keys — nothing proportional to the list
//! length beyond the rows actually on screen.

use std::borrow::Cow;
use std::sync::Arc;

use cadence_protocol::{Availability, TrackRef};
use cadence_ui::color::mix;
use cadence_ui::{Ui, format, tokens, tokens::font, tokens::radius};
use rune::{Beat, Color, Cursor, Easing, El, Sequence, Tx, col, el, row, text};

use crate::state::{UiAction, WidgetsState};
use crate::{Icon, MenuItem, MenuSpec, art, context_menu, icon, menu::menu_trigger, motion};

/// Which columns a track row draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackRowVariant {
    /// Number, title, duration. Used on album pages.
    Album,
    /// Adds cover and artist under the title.
    Song,
    /// Adds cover plus artist and album columns for library lists.
    List,
}

fn artists(track: &TrackRef) -> Cow<'_, str> {
    if track.artists.len() == 1 && !track.artists[0].name.is_empty() {
        return Cow::Borrowed(track.artists[0].name.as_str());
    }
    let line = track.artist_line();
    if line.is_empty() { Cow::Borrowed("Unknown Artist") } else { Cow::Owned(line) }
}

/// Four level bars marking the playing row: moving while it plays, a still skyline while paused.
pub fn now_bars(playing: bool, color: Color) -> El {
    const PLAYING: [&[Beat]; 4] = [&rise(0.82, 12.0), &rise(0.56, 12.0), &rise(0.70, 12.0), &rise(0.94, 12.0)];
    // CSS starts each bar part-way through its first cycle; this is the rest of that cycle.
    const DELAYS: [f64; 4] = [0.0, 0.88, 0.98, 1.76];
    let mut bars = row().key("now-bars").h(12.0).gap(2.0).a11y_hidden();
    for index in 0..4 {
        let motion = if playing { Some((PLAYING[index], DELAYS[index])) } else { None };
        let still = if playing { [0.6, 1.0, 0.45, 0.8] } else { [0.4, 0.75, 0.55, 0.3] }[index];
        bars = bars.child(level_bar(format!("bar-{index}"), [2.5, 12.0], 1.25, color, still, motion));
    }
    bars
}

/// The beats of a bar `height` points tall that swings between 22% and its full height, one way
/// in `seconds`. They slide the bar, which [`level_bar`] clips at its foot.
pub const fn rise(seconds: f64, height: f32) -> [Beat; 3] {
    [
        Beat::new(0.0).translate(0.0, height * 0.78),
        Beat::new(seconds).translate(0.0, 0.0).easing(Easing::EASE_IN_OUT),
        Beat::new(seconds * 2.0).translate(0.0, height * 0.78).easing(Easing::EASE_IN_OUT),
    ]
}

/// One bar standing on its bottom edge. `still` is the part of its height it shows at rest and
/// under Reduce Motion; `motion` is the [`rise`] it follows and its delay.
pub fn level_bar(
    key: impl Into<String>,
    [width, height]: [f32; 2],
    radius: f32,
    color: Color,
    still: f32,
    motion: Option<(&'static [Beat], f64)>,
) -> El {
    let frame = el().key(key.into()).size(width, height).clip_rounded(radius);
    let bar = el().key("level").size(width, height).radius(radius).fill(color);
    frame.child(match motion {
        // A marker this small needs no more than 30 frames a second.
        Some((beats, delay)) => bar.sequence(Sequence::new(beats).delay(delay).repeating().fps(30.0)),
        None => bar.offset(0.0, height * (1.0 - still)),
    })
}

/// The standard track context-menu rows. Callers can append navigation or service-specific rows
/// before opening the menu.
///
/// ```rust,ignore
/// let mut items = track_menu_items(track.clone(), favorite);
/// items.push(MenuItem::new("Go to Album").on_select(...));
/// ```
pub fn track_menu_items(track: Arc<TrackRef>, favorite: bool) -> Vec<MenuItem> {
    let next_track = track.clone();
    let queue_track = track.clone();
    let favorite_track = track;
    vec![
        MenuItem::new("Play next").on_select(move |ui: &mut Ui, _| ui.insert_next(std::slice::from_ref(&next_track))),
        MenuItem::new("Add to queue").on_select(move |ui: &mut Ui, _| ui.append(std::slice::from_ref(&queue_track))),
        MenuItem::new(if favorite { "Remove from Favourite Songs" } else { "Add to Favourite Songs" })
            .on_select(move |ui: &mut Ui, _| ui.toggle_favorite(&favorite_track)),
    ]
}

/// Builder for one row. See [`TrackRowVariant`] for the column layouts.
pub struct TrackRow {
    track: Arc<TrackRef>,
    index: usize,
    variant: TrackRowVariant,
    current: bool,
    playing: bool,
    favorite: bool,
    height: f32,
    narrow: bool,
    cover_plays: bool,
    album_artist: Option<String>,
    second_line: Option<std::rc::Rc<str>>,
    on_play: Option<UiAction>,
    menu_items: Vec<MenuItem>,
    light: Option<cadence_ui::Light>,
    row_hover: Option<Color>,
}

impl TrackRowVariant {
    pub fn list(ui: &Ui, cx: &rune::Cx<Ui>) -> Self {
        if ui.stage_w(cx.window_size().0) < 640.0 { Self::Song } else { Self::List }
    }
}

impl TrackRow {
    /// Start a row. `index` is zero-based and draws as `index + 1`.
    pub fn new(track: Arc<TrackRef>, index: usize) -> Self {
        Self {
            track,
            index,
            variant: TrackRowVariant::Song,
            current: false,
            playing: false,
            favorite: false,
            height: 58.0,
            narrow: false,
            cover_plays: false,
            album_artist: None,
            second_line: None,
            on_play: None,
            menu_items: Vec::new(),
            light: None,
            row_hover: None,
        }
    }

    /// Select the column layout.
    pub fn variant(mut self, variant: TrackRowVariant) -> Self {
        self.variant = variant;
        self
    }
    /// Mark as the loaded track; `playing` animates the marker rather than the static paused one.
    pub fn current(mut self, current: bool, playing: bool) -> Self {
        self.current = current;
        self.playing = playing;
        self
    }
    /// Keep the star in the left gutter visible at rest.
    pub fn favorite(mut self, favorite: bool) -> Self {
        self.favorite = favorite;
        self
    }
    /// Row height: 58 unless set. The library's virtual lists use 51.
    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }
    /// Without a number, for a shelf that isn't in any order: the cover is the play button.
    pub fn cover_plays(mut self) -> Self {
        self.cover_plays = true;
        self
    }
    /// The [`TrackRowVariant::List`] columns of a narrow stage: no album, a slimmer time column.
    pub fn narrow(mut self, narrow: bool) -> Self {
        self.narrow = narrow;
        self
    }
    /// Hide redundant artist text when it repeats this album artist.
    pub fn album_artist(mut self, artist: impl Into<String>) -> Self {
        self.album_artist = Some(artist.into());
        self
    }
    /// What a [`TrackRowVariant::Song`] says under the title in place of the artist, as on the
    /// artist's own page.
    pub fn second_line(mut self, line: impl Into<std::rc::Rc<str>>) -> Self {
        self.second_line = Some(line.into());
        self
    }
    /// Primary row action. Pressing anywhere on the row or its number cell runs it.
    pub fn on_play(mut self, action: impl Fn(&mut Ui, &mut Tx) + 'static) -> Self {
        self.on_play = Some(std::rc::Rc::new(action));
        self
    }
    /// Extra rows appended after the standard Play next / Queue / Favourite menu items.
    pub fn menu_items(mut self, items: Vec<MenuItem>) -> Self {
        self.menu_items = items;
        self
    }

    /// The light of the page the row is on, where that page has its own: the row that plays, its
    /// bars and its star are then in the cover's colour and not the room's.
    pub fn light(mut self, light: cadence_ui::Light) -> Self {
        self.light = Some(light);
        self
    }

    /// Row hover fill override.
    pub fn row_hover(mut self, color: Color) -> Self {
        self.row_hover = Some(color);
        self
    }

    /// Build the row. `ui` supplies the artwork cache and accent theme.
    pub fn build(self, ui: &Ui) -> El {
        let t = tokens();
        let acc = self.light.unwrap_or_else(|| ui.light())[1];
        let artists: std::rc::Rc<str> = std::rc::Rc::from(artists(&self.track).as_ref());
        let title: std::rc::Rc<str> = std::rc::Rc::from(self.track.title.as_str());
        let unavailable = self.track.availability == Availability::Unavailable;
        let title_color = if unavailable {
            t.t4
        } else if self.current {
            mix(Color::WHITE, acc, 0.45)
        } else {
            t.t1
        };
        let dim = if unavailable { t.t4 } else { t.t3 };
        let mut spec = MenuSpec::new();
        for item in track_menu_items(self.track.clone(), self.favorite) {
            spec.push(item);
        }
        for item in self.menu_items {
            spec.push(item);
        }
        let key = format!("track-{}", self.track.id);
        let menu_key = format!("{key}-menu");

        let context_key = format!("{key}-context");
        let menu_open = ui.feature::<WidgetsState>().is_open(&menu_key);
        let context_open = ui.feature::<WidgetsState>().is_open(&context_key);
        let row_hovered = menu_open || context_open;
        let cover = || {
            let art =
                art::artwork(ui, self.track.artwork.as_ref(), 42.0, radius::XS).opacity(if unavailable { 0.45 } else { 1.0 }).a11y_hidden();
            // Leave the picture in the row, releasing the old node to fly to the bar.
            if self.current {
                el().key("current-sleeve").size(42.0, 42.0).child(art)
            } else {
                art.animated_changes()
                    .matched(format!("song-{}-{}", self.index, self.track.id))
                    .matched_motion(rune::Anim::INSTANT)
                    .transition(rune::Transition::none())
            }
        };
        let index = self.index;
        let on_play = self.on_play.clone().map(|press| {
            let track = self.track.clone();
            move |ui: &mut Ui, tx: &mut Tx| {
                ui.feature_mut::<WidgetsState>().play_source = (!tx.focus_visible()).then(|| (track.id.clone(), index));
                press(ui, tx)
            }
        });
        let number_content = if self.cover_plays {
            let shown = self.current || row_hovered;
            let mark = if self.current { now_bars(self.playing && ui.moves(), Color::WHITE) } else { icon(Icon::Play, 17.0, Color::WHITE) };
            el().size(42.0, 42.0).child(cover()).child(
                el().key("mark")
                    .absolute(0.0, 0.0)
                    .size(42.0, 42.0)
                    .radius(radius::XS)
                    .center()
                    .fill(Color::BLACK.alpha(0.5))
                    .group_opacity(if shown { 1.0 } else { 0.0 }, 1.0)
                    .group_motion(motion::ROW, motion::ROW)
                    .child(mark),
            )
        } else if self.current {
            now_bars(self.playing && ui.moves(), mix(Color::WHITE, acc, 0.6))
        } else {
            el().key("index-stack")
                .center()
                .child(
                    text(format!("{}", self.index + 1))
                        .font(font::tabular(font::small(400.0)))
                        .color(t.t4)
                        .group_opacity(if row_hovered { 0.0 } else { 1.0 }, 0.0)
                        .group_motion(rune::Anim::INSTANT, rune::Anim::INSTANT),
                )
                .child(
                    icon(Icon::Play, 15.0, t.t1)
                        .absolute(0.0, 0.0)
                        .group_opacity(if row_hovered { 1.0 } else { 0.0 }, 1.0)
                        .group_motion(rune::Anim::INSTANT, rune::Anim::INSTANT),
                )
        };
        let number = el()
            .key(format!("{key}-play"))
            .role("button")
            .label(format!("Play {} by {}", title, artists))
            .focusable(true)
            .no_focus_ring()
            .size(if self.cover_plays { 42.0 } else { 36.0 }, self.height)
            .pr(if self.cover_plays { 0.0 } else { 4.0 })
            .center_y()
            .justify_end()
            .child(number_content);
        let number =
            if let Some(on_play) = on_play.clone() { number.on_press(move |ui: &mut Ui, tx: &mut Tx| on_play(ui, tx)) } else { number };

        let main_grow = if self.variant == TrackRowVariant::List && !self.narrow { 1.4 } else { 1.0 };
        let mut main = col().key("main").w(0.0).grow(main_grow).shrink().min_w(0.0);
        let title_line = row()
            .key("title")
            .center_y()
            .gap(6.0)
            .child(text(title.clone()).font(font::body(550.0)).color(title_color).shrink().min_w(0.0).truncate());
        main = main.child(title_line);
        let repeated_artist = self.album_artist.as_deref() == Some(&*artists);
        if self.variant == TrackRowVariant::Song || (self.variant == TrackRowVariant::Album && !repeated_artist) {
            let face = font::caption(400.0);
            let by = if self.second_line.as_deref().is_some_and(|s| !s.is_empty() && Some(s) == self.track.album.as_deref()) {
                crate::credits::album(&self.track, face, dim)
            } else {
                crate::credits::artists(&self.track, face, dim)
            };
            main = main.child(by.mt(1.0));
        }

        let fav = self.favorite;
        let song = self.track.clone();
        let hint = if fav { "Remove from Favourite Songs" } else { "Favourite" };
        let star = el()
            .key(format!("{key}-favourite"))
            .role("button")
            .label(format!("{hint} · {title}"))
            .help(hint)
            .absolute(0.0, (self.height - 28.0) / 2.0)
            .size(26.0, 28.0)
            .center()
            .radius(10.0)
            .focusable(true)
            .cursor(Cursor::Pointer)
            .focus_ring(2.0, -1.0, t.focus_ring)
            .hover_fill(t.well_hi)
            .group_opacity(if fav || row_hovered { 1.0 } else { 0.0 }, 1.0)
            .group_motion(motion::ROW_REVEAL, motion::ROW_REVEAL)
            .child(icon(if fav { Icon::StarFilled } else { Icon::Star }, 15.0, if fav { acc } else { t.t2 }))
            .on_press(move |ui: &mut Ui, _: &mut Tx| ui.toggle_favorite(&song));

        let hover_fill = self.row_hover.unwrap_or(t.row_hover);
        let mut row_el = row()
            .key(key.clone())
            .role("row")
            .label(format!("{} by {}", title, artists))
            .w_full()
            .h(self.height)
            .center_y()
            .gap(14.0)
            .pl(if self.cover_plays { 32.0 } else { 28.0 })
            .pr(10.0)
            .radius(10.0)
            .hover_group()
            .child(
                el().key("highlight")
                    .pin(Some(28.0), Some(0.0), Some(0.0), Some(0.0))
                    .radius(10.0)
                    .fill(if row_hovered { hover_fill } else { Color::TRANSPARENT })
                    .group_fill(hover_fill)
                    .group_motion(motion::ROW, motion::ROW)
                    .inert(),
            )
            .child(star)
            .focus_ring_for(format!("{key}-play"), 2.0, -2.0, acc.alpha(0.7))
            .focus_ring_radius(10.0)
            .cursor(Cursor::Default)
            .child(number);
        if self.current {
            row_el = row_el.current(rune::Current::True);
        }

        if self.variant != TrackRowVariant::Album && !self.cover_plays {
            row_el = row_el.child(cover());
        }
        row_el = row_el.child(main);
        if self.variant == TrackRowVariant::List {
            let column = |key: &str, content: El, grow: f32| row().key(key).w(0.0).grow(grow).shrink().min_w(0.0).child(content);
            let face = font::small(400.0);
            row_el = row_el.child(column("artist", crate::credits::artists(&self.track, face, dim), if self.narrow { 0.8 } else { 1.0 }));
            if !self.narrow {
                row_el = row_el.child(column("album", crate::credits::album(&self.track, face, dim), 1.0));
            }
        }

        let more = el()
            .key(menu_key.clone())
            .role("button")
            .label(format!("More actions for {}", title))
            .expanded(menu_open)
            .focusable(true)
            .cursor(Cursor::Pointer)
            .size(28.0, 28.0)
            .radius(8.0)
            .center()
            .hover_group()
            .fill(if menu_open { t.well_hi } else { Color::TRANSPARENT })
            .hover_fill(t.well_hi)
            .hover_motion(motion::CONTROL, motion::CONTROL)
            .focus_ring(2.0, 2.0, t.focus_ring)
            .group_opacity(if row_hovered { 1.0 } else { 0.2 }, 1.0)
            .group_motion(motion::ROW_REVEAL, motion::ROW_REVEAL)
            .child(icon(Icon::More, 18.0, if menu_open { t.t1 } else { t.t2 }).group_color(t.t1));
        let more = menu_trigger(menu_key.clone(), more, spec.clone());

        let time_w = if self.narrow { 56.0 } else { 64.0 };
        // YouTube Music leaves the length out of the songs on its shelves.
        if self.track.duration_ms > 0.0 {
            let time = text(format::time(self.track.duration_ms)).font(font::tabular(font::small(400.0))).color(dim).single_line();
            row_el = row_el.child(row().key("time").w(time_w).justify_end().child(time));
        } else if self.variant == TrackRowVariant::List {
            row_el = row_el.child(el().key("time").w(time_w));
        }
        row_el = row_el.child(row().key(format!("{key}-actions")).w(40.0).justify_end().child(more));
        if let Some(on_play) = on_play.clone() {
            row_el = row_el.on_press(move |ui: &mut Ui, tx: &mut Tx| on_play(ui, tx));
        }
        let row_el = context_menu(context_key, row_el, spec);
        if unavailable { row_el.help(self.track.availability_detail.clone().unwrap_or_else(|| "Unavailable".into())) } else { row_el }
    }
}
