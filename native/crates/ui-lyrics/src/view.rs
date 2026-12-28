//! Lyrics as drawn: the scroller with its lines, the states without any, and the tools under them.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use cadence_glass::Glass;
use cadence_lyrics::timing::spring;
use cadence_protocol::LyricsSource;
use cadence_ui::tokens::{FW_BOLD, FW_SEMIBOLD, font, radius};
use cadence_ui::{Ui, format, tokens};
use cadence_widgets::{ControlRing, motion};
use rune::{Align, Color, Cursor, Cx, El, GrowthSpec, Key, KeyEvent, Live, ScrollSpec, TextStyle, Tx, col, el, row, text};

use crate::layout::{Glyph, LineLayout, Row, TEXT_UNITS, style, text_style};
use crate::load::{self, MAX_OFFSET_MS, NUDGE_MS};
use crate::now_playing::{Setting, setting};
use crate::stage::{BLEED_EM, EDGE_EM, GlyphLive, LINE_S, MASK_UNITS, REST_EM, Scroll, Skin, Stage, StageKey};
use crate::{LYRICS_WAKE, Lyrics};

/// Blank space before the first line and after the last, so either can sit at the reading position.
const LEAD: f32 = 0.64;
pub(super) const READING_START: &str = "lyrics-reading-start";
/// Seconds before following resumes after a wheel or trackpad scroll, and after keys.
const WHEEL_PAUSE_S: f64 = 4.5;
const KEY_PAUSE_S: f64 = 6.0;
/// The tools under the lines, with the gap above them.
const TOOLS_CLEAR: f32 = 60.0;
/// The most room they take beside something else.
pub(super) const TOOLS_W: f32 = 228.0;
const ARROW_STEP: f32 = 64.0;
const CREDIT_GAP: f32 = 20.0;

/// The side panel's type.
const PANEL_SIZE: f32 = 20.0;

/// One place lyrics show: how it is sized, and whether it follows the song.
pub struct Place {
    pub skin: Skin,
    /// The scroller, once laid out.
    size: Cell<(f32, f32)>,
    /// What Now Playing last laid this place out for.
    setting: Cell<Setting>,
    pub stage: RefCell<Option<Stage>>,
    offset: Rc<Cell<f32>>,
    /// Window seconds until which a scroll by hand holds.
    held_until: f64,
    pub following: bool,
    /// The Follow button has to appear: Rune draws nothing new for a scroll it handled itself.
    pub let_go: bool,
    pub now: f64,
    needs_centering: Cell<bool>,
    /// Shown in the last frame.
    pub open: bool,
    /// The line glide's remaining translate, in points, on the 810 ms `--spring-lyric` curve.
    glide: Live<[f32; 2]>,
    glide_from: f32,
    glide_start: f64,
    glide_active: bool,
    clicked: Option<(usize, u64)>,
    /// Where the target line will settle in viewport coordinates.
    anchor: f32,
}

impl Place {
    pub fn new(skin: Skin) -> Self {
        Self {
            skin,
            size: Cell::default(),
            setting: Cell::default(),
            stage: RefCell::new(None),
            offset: Rc::default(),
            held_until: 0.0,
            following: true,
            let_go: false,
            now: 0.0,
            needs_centering: Cell::new(false),
            open: false,
            glide: Live::new([0.0, 0.0]),
            glide_from: 0.0,
            glide_start: 0.0,
            glide_active: false,
            clicked: None,
            anchor: 0.0,
        }
    }

    /// Start over, as a view that has just opened does.
    pub fn restart(&mut self) {
        self.held_until = 0.0;
        self.following = true;
        self.stop_glide();
        if let Some(stage) = self.stage.get_mut() {
            stage.restart();
        }
    }

    fn stop_glide(&mut self) {
        self.clicked = None;
        self.glide_active = false;
        self.glide_from = 0.0;
        self.glide.snap([0.0, 0.0]);
    }

    pub fn key(&self) -> &'static str {
        match self.skin {
            Skin::Panel => "lyrics-scroll-panel",
            Skin::NowPlaying => "lyrics-scroll-now",
        }
    }

    /// Text inset from the scroller's edges.
    fn insets(&self) -> (f32, f32) {
        match self.skin {
            Skin::Panel => (24.0, 22.0),
            Skin::NowPlaying => (48.0, 48.0),
        }
    }

    /// The width lines wrap at.
    fn column(&self) -> f32 {
        let (left, right) = self.insets();
        (self.size.get().0 - left - right).max(0.0)
    }

    /// Where the viewport has to be for `line` to sit at the reading position: a little above the
    /// middle, so more of the next verse shows. Very tall lines need room above as well.
    fn reading_position(&self, stage: &Stage, line: usize) -> (f32, f32) {
        let h = self.size.get().1.round();
        let (centre, line_h) = stage.centre_of(line);
        let client_height = line_h.round();
        // Captions have nothing above the sung line, and so more room for what comes.
        let share = if stage.key.centred {
            0.28
        } else if stage.key.arc > 0.0 {
            // The middle of the curve.
            0.44
        } else {
            0.36
        };
        let anchor = (h / 2.0).min((h * share).max(client_height / 2.0 + h * 0.1));
        // Chromium reports `offsetTop` and stores `scrollTop` in whole CSS pixels.
        let offset_top = (h * LEAD + centre - line_h / 2.0).round();
        let y = (offset_top + client_height / 2.0 - anchor).round().max(0.0);
        (y, h * LEAD + centre - y)
    }

    fn scroll(&mut self, tx: &mut Tx, now: f64, line: usize, how: Scroll) {
        let (y, anchor) = {
            let stage = self.stage.borrow();
            let Some(stage) = stage.as_ref().filter(|_| self.size.get().1 > 0.0) else { return };
            self.reading_position(stage, line)
        };
        self.anchor = anchor;
        self.needs_centering.set(false);
        let delta = y - self.offset.get();
        match how {
            Scroll::Jump => {
                self.stop_glide();
                self.offset.set(y);
                tx.scroll_to_instant(self.key(), 0.0, y);
            }
            Scroll::Glide if delta.abs() < 1.0 => {
                if !self.glide_active {
                    self.offset.set(y);
                    tx.scroll_to_instant(self.key(), 0.0, y);
                }
            }
            Scroll::Glide => {
                // The scroll lands at once; every line starts from where it was on screen and
                // springs there together on `--spring-lyric` for `--t-lyric`, as centreOn does.
                self.tick(now);
                let from = delta + self.glide.get()[1];
                self.glide_from = from;
                self.glide_start = now;
                self.glide_active = true;
                self.glide.snap([0.0, from]);
                self.offset.set(y);
                tx.animated();
                tx.scroll_to_instant(self.key(), 0.0, y);
            }
        }
    }

    /// The line glide's current translate in points, for tests and inspection.
    #[cfg(test)]
    pub(crate) fn glide_offset(&self) -> f32 {
        self.glide.get()[1]
    }

    /// Advance the line glide to window time `now` seconds; true while it still moves.
    pub fn tick(&mut self, now: f64) -> bool {
        if !self.glide_active {
            return false;
        }
        let progress = (now - self.glide_start) / LINE_S;
        if progress >= 1.0 {
            self.glide_active = false;
            self.clicked = None;
            self.glide.snap([0.0, 0.0]);
            return false;
        }
        let eased = spring(progress.clamp(0.0, 1.0)) as f32;
        self.glide.snap([0.0, self.glide_from * (1.0 - eased)]);
        true
    }

    /// Keep the reading anchor through a rewrap without cancelling an ongoing glide.
    pub fn recenter(&mut self, tx: &mut Tx) {
        if !self.needs_centering.replace(false) || !self.following {
            return;
        }
        let (y, anchor) = {
            let stage = self.stage.borrow();
            let Some(stage) = stage.as_ref() else { return };
            let Some(line) = self.clicked.map(|c| c.0).or_else(|| stage.reading_line()) else { return };
            self.reading_position(stage, line)
        };
        // A rewrap moves both the target line and its scroll offset. Only
        // the change of their difference is visible inside the viewport.
        if self.tick(tx.clock()) && self.anchor != anchor {
            let carried = self.glide.get()[1] + self.anchor - anchor;
            let remaining = 1.0 - spring((tx.clock() - self.glide_start) / LINE_S) as f32;
            self.glide_from = carried / remaining.max(f32::EPSILON);
            self.glide.snap([0.0, carried]);
        }
        self.anchor = anchor;
        self.offset.set(y);
        tx.scroll_to_instant(self.key(), 0.0, y);
    }

    /// The sung line changed: bring it into place unless the listener is reading elsewhere.
    /// Returns whether the Follow button has to go.
    pub fn follow(&mut self, tx: &mut Tx, now: f64, how: Scroll) -> bool {
        if tx.clock() < self.held_until {
            return false;
        }
        let Some(stage) = self.stage.get_mut().as_ref() else { return false };
        let Some(line) = stage.reading_line() else { return false };
        // Each click starts its own glide immediately. Older playhead samples
        // cannot cancel it, and a later explicit seek always takes precedence.
        if let Some((target, revision)) = self.clicked {
            let seen = stage.seek_revision();
            if seen < revision || (seen == revision && line != target && now - self.glide_start < 0.3) {
                return false;
            }
            self.clicked = None;
            if line == target {
                return false;
            }
        }
        self.scroll(tx, now, line, how);
        !std::mem::replace(&mut self.following, true)
    }

    /// A scroll by hand: leave the listener where they went for `seconds`.
    fn hold(&mut self, tx: &mut Tx, seconds: f64) {
        if self.tick(tx.clock()) {
            // Stop a glide under the pointer without moving the words on screen.
            let carried = self.glide.get()[1];
            let at = (self.offset.get() - carried).max(0.0);
            self.stop_glide();
            self.offset.set(at);
            tx.scroll_to_instant(self.key(), 0.0, at);
        }
        self.held_until = tx.clock() + seconds;
        if std::mem::replace(&mut self.following, false) {
            self.let_go = true;
            wake(tx);
        }
    }

    fn resume(&mut self) {
        self.held_until = 0.0;
        self.following = true;
    }
}

fn place_of(ui: &mut Ui, skin: Skin) -> &mut Place {
    ui.feature_mut::<Lyrics>().place_mut(skin)
}

fn wake(tx: &mut Tx) {
    tx.wake_after_key(LYRICS_WAKE, Duration::ZERO);
}

/// The lyrics of the playing track, filling the parent, whatever state they are in.
pub fn lyrics_view(ui: &Ui, cx: &mut Cx<Ui>, skin: Skin) -> El {
    let state = ui.feature::<Lyrics>();
    let track = &state.track;
    let root = el().key("lyrics").w_full().h_full();
    let root = if state.matte {
        root.child(el().pin(Some(-40.0), Some(0.0), Some(-40.0), Some(0.0)).fill(Color::srgb_u8(32, 32, 32)))
    } else {
        root
    };
    if state.hide {
        return root;
    }
    let set = if skin == Skin::NowPlaying { setting(ui, cx.window_width(), cx.window_height()) } else { Setting::default() };
    if track.track_id.is_none() {
        return root.child(message(skin, "Play something to see its lyrics.", cx, 0.0, set));
    }
    let aside = set.tools_aside.map(|aside| 7.0 - aside);
    let bottom = if track.is_file && aside.is_none() { TOOLS_CLEAR } else { 0.0 };
    let tools = track.is_file.then(|| tools_on(ui, skin, set.on_glass, aside.unwrap_or(if skin == Skin::Panel { 18.0 } else { 8.0 })));
    if track.is_empty() {
        let body = if track.loading {
            // A cache hit answers before the label shows, so it never flashes.
            message(skin, "Finding lyrics…", cx, bottom, set).key("lyrics-loading").role("status").live_opacity(&state.loading_opacity)
        } else if track.instrumental {
            message(skin, "This track is instrumental.", cx, bottom, set)
        } else {
            message(skin, "No lyrics available for this track.", cx, bottom, set)
        };
        return root.child(body).children(tools);
    }
    if track.lines.is_empty() {
        return root.child(plain(ui, cx, skin, bottom)).children(tools);
    }
    let place = state.place(skin);
    let mut root = root.child(scroller(ui, cx, place, bottom)).children(tools);
    if !place.following {
        root = root.child(follow_button(skin, track.is_file, ui.moves() && !cx.is_reduced_motion()));
    }
    root
}

/// The words of a state without lyrics.
fn message(skin: Skin, words: &'static str, cx: &Cx<Ui>, bottom: f32, set: Setting) -> El {
    let centred = set.centred;
    let t = tokens();
    let frame = row().key("lyrics-empty").pin(Some(0.0), Some(0.0), Some(0.0), Some(bottom)).center_y();
    match skin {
        Skin::Panel => {
            frame.justify_center().padding(24.0).child(text(words).font(font::body(400.0)).color(t.t3).wrap().align(Align::Center))
        }
        Skin::NowPlaying => {
            let set_in = if set.on_glass { font::title_3(FW_BOLD) } else { font::title_1(cx.window_width(), FW_BOLD) };
            let type_ = TextStyle { family: font::LYRICS, ..set_in };
            let words = text(words)
                .font(type_)
                .color(Color::WHITE.alpha(0.72))
                .text_shadow(0.0, 0.0, 22.0, Color::BLACK.alpha(0.45))
                .wrap()
                .shrink()
                .min_w(0.0);
            let frame = frame.px(8.0);
            if centred { frame.justify_center().child(words.align(Align::Center)) } else { frame.child(words) }
        }
    }
}

fn credit(source: LyricsSource, centred: bool) -> El {
    let name = match source {
        LyricsSource::AppleMusic => "Apple Music",
        LyricsSource::Lrclib => "LRCLIB",
        LyricsSource::Netease => "NetEase Cloud Music",
    };
    let words = moving_text(format!("Lyrics from {name}").into(), credit_style()).color(Color::WHITE.alpha(0.42));
    let line = col().key("lyrics-credit").w_full().pt(CREDIT_GAP).h(CREDIT_GAP + credit_style().line_height);
    if centred { line.items_center().child(words.origin(0.5, 0.0)) } else { line.child(words) }
}

fn credit_style() -> TextStyle {
    font::small(FW_SEMIBOLD)
}

/// Fades the lines out towards the top and bottom of the viewport. `lines` fills it.
fn faded(skin: Skin, height: f32, bottom: f32, lines: El) -> El {
    let (clear, top, end) = match skin {
        Skin::Panel => (8.0, 24.0, height * 0.08),
        Skin::NowPlaying => (0.0, height * 0.13, height * 0.16),
    };
    // Beside the artwork the scroller reaches past the column on both sides, so a line that grows
    // and the light around it are not cut off.
    let reach = if skin == Skin::NowPlaying { -40.0 } else { 0.0 };
    el().key("lyrics-mask").pin(Some(reach), Some(clear), Some(reach), Some(bottom)).clip_fade_linear(0.0, top, 0.0, end).child(lines.pin(
        Some(0.0),
        Some(-clear),
        Some(0.0),
        Some(0.0),
    ))
}

/// Unsynced lyrics, as they come.
fn plain(ui: &Ui, cx: &Cx<Ui>, skin: Skin, bottom: f32) -> El {
    let track = &ui.feature::<Lyrics>().track;
    let set = setting(ui, cx.window_width(), cx.window_height());
    let height = (if skin == Skin::NowPlaying { set.height } else { cx.window_height() - 66.0 } - bottom).max(0.0);
    let centred = skin == Skin::NowPlaying && set.centred;
    let (size, color, top) = match skin {
        Skin::Panel => (17.0, tokens().t2, 24.0),
        // Read rather than sung along to, so smaller than lines that follow the song.
        Skin::NowPlaying => ((set.size * 0.68).clamp(18.0, 34.0), Color::WHITE.alpha(0.82), height * 0.13),
    };
    let (left, right) = if skin == Skin::Panel { (24.0, 22.0) } else { (48.0, 48.0) };
    let type_ = TextStyle { family: font::LYRICS, line_height: size * 1.55, ..TextStyle::new(size, FW_SEMIBOLD) };
    let mut words = text(&*track.text).key("words").font(type_).color(color).wrap().wrap_anywhere().selectable(true);
    if skin == Skin::NowPlaying {
        words = words.text_shadow(0.0, 0.0, 22.0, Color::BLACK.alpha(0.45));
    }
    if centred {
        words = words.align(Align::Center).w_full();
    }
    let lines = col()
        .key("lyrics-plain")
        .role("document")
        .label("Lyrics")
        .scroll(ScrollSpec::default())
        .pl(left)
        .pr(right)
        .pt(top)
        .child(words)
        .children(track.source.map(|source| credit(source, centred)))
        .child(el().key("end").h(height * 0.12));
    faded(skin, height, bottom, lines)
}

/// Synced lyrics: they follow the song, and a click on a line seeks to it.
fn scroller(ui: &Ui, cx: &Cx<Ui>, place: &Place, bottom: f32) -> El {
    let skin = place.skin;
    let track = &ui.feature::<Lyrics>().track;
    let set = if skin == Skin::NowPlaying { setting(ui, cx.window_width(), cx.window_height()) } else { Setting::default() };
    if skin == Skin::NowPlaying && place.setting.replace(set) != set {
        // The page knows its place exactly, so nothing is laid out for the last one first. The
        // scroller reaches 40 points past it on both sides.
        place.size.set((set.width + 80.0, (set.height - bottom).max(1.0)));
        place.needs_centering.set(true);
    }
    if place.size.get().0 == 0.0 {
        // Rune reports the exact viewport after its first commit. Use the
        // shell's known dimensions until then so even the first frame has ink.
        use cadence_ui::metrics;
        let (w, h) = cx.window_size();
        let wide = metrics::docks_panel(w);
        let sidebar = if ui.shell.sidebar_open { metrics::sidebar_w(w) } else { 0.0 };
        let rail = metrics::rail_w(w);
        let width = if wide { rail } else { rail.min(w - sidebar - 2.0 * metrics::GAP - 40.0) };
        let header = if cfg!(target_os = "macos") {
            metrics::GAP + 5.0 + 38.0 + 12.0
        } else if wide {
            100.0
        } else {
            56.0
        };
        let inset = if wide { 0.0 } else { 2.0 * metrics::GAP + 50.0 + metrics::PLAYER_CLEAR };
        let height = h - header - inset;
        place.size.set((width.max(1.0), (height - bottom).max(1.0)));
    }
    let (width, height) = place.size.get();
    let mut start = None;
    // Laid out once the column's size is known, then once per track and width.
    let count = if width > 0.0 {
        let key = StageKey {
            revision: track.revision,
            width: place.column(),
            size: if skin == Skin::NowPlaying { set.size } else { PANEL_SIZE },
            centred: set.centred,
            lead: set.lead,
            arc: set.arc,
            reduced: cx.is_reduced_motion(),
        };
        let mut stage = place.stage.borrow_mut();
        match stage.as_mut() {
            Some(stage) if stage.key.revision == key.revision && stage.key.reduced == key.reduced => {
                if stage.key != key {
                    stage.reflow(track, key);
                    place.needs_centering.set(true);
                }
            }
            _ => {
                let mut initial = Stage::new(track, skin, key);
                initial.advance(place.now, ui.wall_ms(place.now), &ui.player.clock, track.offset_ms, 0.0, ui.theme.acc);
                if let Some(line) = initial.reading_line() {
                    let (y, _) = place.reading_position(&initial, line);
                    start = Some(el().key(READING_START).absolute(0.0, y).size(1.0, 1.0).inert().a11y_hidden());
                    place.needs_centering.set(true);
                }
                *stage = Some(initial);
            }
        }
        stage.as_ref().map_or(0, Stage::line_count)
    } else {
        0
    };

    // The lead, every line, the credit, and the space after it.
    let rows = col()
        .key("lines")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            if count == 0 { 0 } else { count + 3 },
            64.0,
            |_: &Ui, index| Cow::Owned(index.to_string()),
            move |ui: &Ui, index| line_row(ui, skin, index, count),
        )
        .virtual_row_heights(move |ui: &Ui, index| row_height(ui, skin, index, count));

    let offset = place.offset.clone();
    let lines = col()
        .key(place.key())
        .scroll(ScrollSpec::default())
        .on_scroll_offset(move |at| offset.set(at.offset[1]))
        .on_wheel(move |ui: &mut Ui, _, tx: &mut Tx| {
            place_of(ui, skin).hold(tx, WHEEL_PAUSE_S);
            tx.live_only();
            false
        })
        .on_layout_tx(move |ui: &mut Ui, rect, tx: &mut Tx| {
            let place = place_of(ui, skin);
            let size = (rect[2], rect[3]);
            if size == place.size.get() {
                tx.live_only();
                return;
            }
            place.size.set(size);
            place.needs_centering.set(true);
            wake(tx);
        })
        .children(start)
        .child(rows);

    el().key("lyrics-synced")
        .role("region")
        .label(if track.word_timed { "Synced lyrics, word by word" } else { "Synced lyrics" })
        .w_full()
        .h_full()
        .focusable(true)
        .radius(14.0)
        .focus_ring(2.0, -2.0, ui.theme.acc.alpha(0.7))
        .on_key(move |ui: &mut Ui, event: &KeyEvent, tx: &mut Tx| scroll_key(ui, skin, event, tx))
        .on_hover_change(move |ui: &mut Ui, over, tx: &mut Tx| {
            if over {
                point_at_near(ui, skin, tx);
            } else {
                point_at(ui, skin, None, false, tx);
            }
        })
        .child(faded(skin, height, bottom, lines))
}

fn scroll_key(ui: &mut Ui, skin: Skin, event: &KeyEvent, tx: &mut Tx) -> bool {
    let place = place_of(ui, skin);
    let step = match event.key {
        Key::PageDown => place.size.get().1,
        Key::PageUp => -place.size.get().1,
        Key::Down => ARROW_STEP,
        Key::Up => -ARROW_STEP,
        _ => return false,
    };
    place.hold(tx, KEY_PAUSE_S);
    tx.scroll_to_instant(place.key(), 0.0, (place.offset.get() + step).max(0.0));
    true
}

fn point_at(ui: &mut Ui, skin: Skin, line: Option<usize>, near: bool, tx: &mut Tx) {
    let (now, accent) = (tx.clock(), ui.theme.acc);
    if let Some(stage) = place_of(ui, skin).stage.get_mut() {
        stage.point_at(line, near, now, accent);
    }
    wake(tx);
    tx.live_only();
}

fn point_at_near(ui: &mut Ui, skin: Skin, tx: &mut Tx) {
    let (now, accent) = (tx.clock(), ui.theme.acc);
    if let Some(stage) = place_of(ui, skin).stage.get_mut() {
        stage.set_near(true, now, accent);
    }
    wake(tx);
    tx.live_only();
}

fn row_height(ui: &Ui, skin: Skin, index: usize, count: usize) -> f32 {
    let state = ui.feature::<Lyrics>();
    let place = state.place(skin);
    if index == 0 || index == count + 2 {
        return place.size.get().1 * LEAD;
    }
    if index == count + 1 {
        return state.track.source.map_or(0.0, |_| CREDIT_GAP + credit_style().line_height);
    }
    place.stage.borrow().as_ref().filter(|stage| stage.line_count() == count).map_or(0.0, |stage| stage.centre_of(index - 1).1)
}

fn line_row(ui: &Ui, skin: Skin, index: usize, count: usize) -> El {
    let state = ui.feature::<Lyrics>();
    let place = state.place(skin);
    let height = row_height(ui, skin, index, count);
    let frame = el().key(index.to_string()).w_full().h(height).pl(place.insets().0);
    let stage = place.stage.borrow();
    let Some(stage) = stage.as_ref() else { return frame };
    if index == count + 1 {
        return frame
            .pixel_snap_offset(false)
            .live_offset(&place.glide)
            .pr(place.insets().1)
            .children(state.track.source.map(|source| credit(source, stage.key.centred)));
    }
    if !(1..=count).contains(&index) {
        return frame;
    }
    let at = index - 1;
    let (Some(layout), Some(line)) = (stage.layouts.get(at), state.track.lines.get(at)) else { return frame };
    let time = line.time;
    let shown = format::time((time + state.track.offset_ms).max(0.0));
    // Electron's native title is outside the captured web contents.
    let frame = if state.capture { frame } else { frame.help(format!("Jump to {shown}")) };
    frame
        .pixel_snap_offset(false)
        .live_offset(&place.glide)
        .role("button")
        .label(&*line.text)
        .cursor(Cursor::Pointer)
        .focusable(false)
        .on_hover_change(move |ui: &mut Ui, over, tx: &mut Tx| {
            let (now, accent) = (tx.clock(), ui.theme.acc);
            if let Some(stage) = place_of(ui, skin).stage.get_mut() {
                stage.hover_row(at, over, now, accent);
            }
            wake(tx);
            tx.live_only();
        })
        .on_press(move |ui: &mut Ui, tx: &mut Tx| jump_to(ui, skin, at, time, tx))
        .child(line_body(stage, at, layout, ui.theme.acc))
}

/// A click on the current line also returns from reading elsewhere.
fn jump_to(ui: &mut Ui, skin: Skin, line: usize, time: f64, tx: &mut Tx) {
    let offset_ms = ui.feature::<Lyrics>().track.offset_ms;
    let moves = ui.moves();
    ui.seek((time + offset_ms).max(0.0));
    let revision = ui.player.clock.seek_revision;
    let place = place_of(ui, skin);
    place.resume();
    let Some(stage) = place.stage.get_mut().as_ref() else { return };
    let changed = stage.active != line as isize;
    let how = if moves && !stage.key.reduced { Scroll::Glide } else { Scroll::Jump };
    place.scroll(tx, tx.clock(), line, how);
    place.clicked = (changed && place.glide_active).then_some((line, revision));
    wake(tx);
}

pub(super) fn line_body(stage: &Stage, line: usize, layout: &LineLayout, accent: Color) -> El {
    let live = &stage.lives[line];
    let size = stage.key.size;
    let mut body = el()
        .key("line")
        .absolute(stage_inset(stage.skin), stage.pad)
        .size(stage.key.width, layout.height)
        .origin(
            if stage.key.centred {
                0.5
            } else if layout.rtl {
                1.0
            } else {
                0.0
            },
            0.5,
        )
        .live_scale(&live.scale)
        .a11y_hidden();
    if stage.key.centred {
        body = body.live_opacity(&live.shown);
    }
    if stage.key.arc > 0.0 {
        body = body.live_offset(&live.shift);
    }
    let lift = if stage.rests_lifted(line) { REST_EM } else { 0.0 };
    let sung = stage.sung_line(line);
    let now_playing = stage.skin == Skin::NowPlaying;
    // Most rows can paint the halo in the same pass as the ink. A sung
    // line (or one still losing its shadow after a seek) needs independent
    // opacity for the identical halo behind its changing ink.
    let separate = now_playing && (sung.is_some() || live.shadow.get().a > 0.0);

    if now_playing {
        body = body.live_blur(&live.blur);
    }
    let content = if separate {
        body = body.children(layout.rows.iter().enumerate().map(|(i, row)| {
            let text = halo(row_text(row, size, lift)).key(format!("halo-{i}")).live_opacity(&live.halo);
            match sung {
                Some(sung) => text.live_text_color(&sung.row_ink[usize::from(row.backing)]),
                None => text.color(Color::TRANSPARENT),
            }
        }));
        // Only cast the ink, never the soft halo behind it.
        el().key("shadow")
            .absolute(0.0, 0.0)
            .size(stage.key.width, layout.height)
            .drop_shadow(0.0, 0.0, 28.0, Color::TRANSPARENT)
            .live_shadow(&live.shadow)
    } else {
        return line_ink(body, stage, line, layout, accent, now_playing);
    };
    body.child(line_ink(content, stage, line, layout, accent, false))
}

fn line_ink(body: El, stage: &Stage, line: usize, layout: &LineLayout, accent: Color, shared_halo: bool) -> El {
    let live = &stage.lives[line];
    let size = stage.key.size;
    let sung = stage.sung_line(line);
    let lift = if stage.rests_lifted(line) { REST_EM } else { 0.0 };
    if let Some(sung) = sung {
        let sung_ink = stage.skin.sung(accent);
        return body.children(
            layout
                .glyphs
                .iter()
                .zip(&sung.glyphs)
                .enumerate()
                .map(|(i, (glyph, motion))| letter(i, glyph, motion, layout, &sung.letter_ink, size, sung_ink)),
        );
    }
    body.children(layout.rows.iter().enumerate().map(|(i, row)| {
        let ink = if row.backing { &live.backing } else { &live.ink };
        let text = row_text(row, size, lift).key(format!("row-{i}")).live_text_color(ink);
        if shared_halo { halo(text) } else { text }
    }))
}

fn halo(row: El) -> El {
    row.text_shadow(0.0, 0.0, 22.0 * TEXT_UNITS, Color::BLACK.alpha(0.45))
}

fn stage_inset(skin: Skin) -> f32 {
    if skin == Skin::Panel { 24.0 } else { 48.0 }
}

// Rune rounds the baseline of unscaled, directly positioned text even
// with offset snapping off. Lay out all copies in the same larger units
// and scale back about the pen so Rune uses its subpixel glyph phases.
// At 40 pt the widest bloom still fits Rune's 32 pt text-shadow limit.
fn text_units(words: Rc<str>, font: TextStyle) -> El {
    text(words).font(text_style(font)).nowrap()
}

fn moving_text(words: Rc<str>, font: TextStyle) -> El {
    text_units(words, font).origin(0.0, 0.0).scale(1.0 / TEXT_UNITS).pixel_snap_offset(false)
}

fn row_text(row: &Row, size: f32, lift_em: f32) -> El {
    let font = crate::layout::for_script(&row.text, style(size, row.backing));
    moving_text(row.text.clone(), font).absolute(row.x, row.y + lift_em * font.size)
}

/// One letter of a line being sung: its light, its waiting copy, and the bright copy the fill
/// uncovers. The uncovering is a soft-edged clip, so a letter costs no layer of its own.
fn letter(index: usize, glyph: &Glyph, motion: &GlyphLive, layout: &LineLayout, ink: &[Live<Color>; 2], size: f32, sung: Color) -> El {
    let row = &layout.rows[glyph.row];
    let type_ = crate::layout::for_script(&glyph.text, style(size, row.backing));
    let em = type_.size;
    let (edge, bleed) = (EDGE_EM * em, BLEED_EM * em);
    // Rune rounds absolute layout origins before the scale is applied.
    // The text inset keeps the original fractional pen of the shaped row.
    let fraction = glyph.x.fract();
    let inset = fraction * TEXT_UNITS;
    let copy = || moving_text(glyph.text.clone(), type_).pl(inset);
    let rtl = glyph.rtl;
    // As wide as the letter with its bleed and the whole soft edge, so the light starts outside it.
    let width = glyph.w + 2.0 * bleed + edge;
    let left = fraction + if rtl { glyph.w + bleed - width } else { -bleed };
    // CSS `opacity` on `::before` is one group opacity over its four text shadows. Each shadow
    // is its own layer whose opacity is its `--lyric-energy` alpha, and the four sit under one
    // live group opacity; Rune isolates a live-opacity element with children, compositing the
    // shadows first and fading the result once, as CSS does.
    // The widest bloom reaches 3σ + 0.05em = 1.01em. Leave a little
    // space for ink outside the advance, without isolating a 3em square.
    let pad = (em * 1.15).ceil();
    let (bw, bh) = (glyph.w + 2.0 * pad, type_.line_height + 2.0 * pad);
    let shadow_layer = |i: usize, dy: f32, blur: f32| {
        copy().key(format!("shadow-{i}")).absolute(pad, pad).color(Color::TRANSPARENT).text_shadow(
            0.0,
            dy * TEXT_UNITS,
            blur * TEXT_UNITS,
            Color::WHITE,
        )
    };
    let light = || {
        el().key("light")
            .transition(rune::Transition::none())
            .absolute(0.0, 0.0)
            .size(bw, bh)
            .live_opacity(&motion.glow)
            .child(shadow_layer(0, 0.0, 0.04 * em).opacity(0.95))
            .child(shadow_layer(1, 0.0, 0.14 * em).live_opacity(&motion.shadow[0]))
            .child(shadow_layer(2, 0.0, 0.30 * em).live_opacity(&motion.shadow[1]))
            .child(shadow_layer(3, 0.05 * em, 0.64 * em).live_opacity(&motion.shadow[2]))
    };
    let waiting = copy().key("waiting").absolute(pad, pad).live_text_color(&ink[usize::from(row.backing)]);
    // A directly updated width fraction rounds the clip to whole pixels.
    // Slide a fixed ramp instead, cancelling its travel on the ink. Giving the
    // ink its own scale keeps its raster phase locked to the waiting copy.
    let lit = el()
        .key("lit")
        .absolute(pad + left, pad)
        .size(width * MASK_UNITS, type_.line_height * MASK_UNITS)
        .origin(0.0, 0.0)
        .scale(1.0 / MASK_UNITS)
        .pixel_snap_offset(false)
        .live_offset(&motion.mask_offset)
        .clip_fade_x_linear(if rtl { edge * MASK_UNITS } else { 0.0 }, if rtl { 0.0 } else { edge * MASK_UNITS })
        .child(
            text_units(glyph.text.clone(), type_)
                .pl(inset)
                .key("ink")
                .origin(0.0, 0.0)
                .scale(MASK_UNITS / TEXT_UNITS)
                .absolute(-left * MASK_UNITS, 0.0)
                .pixel_snap_offset(false)
                .live_offset(&motion.ink_offset)
                .color(sung)
                .live_opacity(&motion.lit_opacity),
        );
    let (w0, h0) = (glyph.w, type_.line_height);
    el().key(index.to_string())
        .absolute(glyph.x.floor() - pad, row.y - pad)
        .size(w0 + 2.0 * pad, h0 + 2.0 * pad)
        .origin((pad + fraction + 0.5 * w0) / (w0 + 2.0 * pad), (pad + 0.9 * h0) / (h0 + 2.0 * pad))
        .pixel_snap_offset(false)
        .live_offset(&motion.offset)
        .live_scale(&motion.scale)
        .children(motion.light.then(light))
        .child(waiting)
        .child(lit)
}

fn pill_text(words: impl Into<Rc<str>>, color: Color) -> El {
    text(words.into()).font(font::small(FW_SEMIBOLD)).color(color).single_line()
}

fn follow_button(skin: Skin, above_tools: bool, moves: bool) -> El {
    let fade = rune::Transition::opacity();
    let transition = if moves { fade.combined(rune::Transition::offset(0.0, 6.0)) } else { fade };
    let edge = if skin == Skin::Panel { 18.0 } else { 8.0 };
    // Above the tools rather than over their right end.
    let bottom = if above_tools { 62.0 } else { edge };
    row()
        .key("lyrics-follow")
        .transition(transition)
        .transition_motion(motion::CONTROL, motion::CONTROL)
        .role("button")
        .label("Follow lyrics")
        .pin(None, None, Some(edge), Some(bottom))
        .px(16.0)
        .py(8.0)
        .radius(radius::XL)
        .fill(Color::WHITE.alpha(0.14))
        .hover_fill(Color::WHITE.alpha(0.26))
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .press_scale(0.96)
        .press_motion(motion::PRESS, motion::PRESS)
        .focus_ring(2.0, 2.0, tokens().focus_ring)
        .child(pill_text("Follow lyrics", Color::WHITE))
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            let glide = ui.moves();
            let place = place_of(ui, skin);
            place.resume();
            let reduced = place.stage.get_mut().as_ref().is_none_or(|stage| stage.key.reduced);
            place.follow(tx, tx.clock(), if glide && !reduced { Scroll::Glide } else { Scroll::Jump });
        })
}

/// `+0.25s`, with a true minus sign.
fn offset_text(ms: f64) -> String {
    format!("{}{:.2}s", if ms > 0.0 { '+' } else { '\u{2212}' }, ms.abs() / 1000.0)
}

/// What a local track gets under its lyrics: attach a lyrics file, and for synced lyrics shift
/// every line earlier or later.
pub(super) fn tools(ui: &Ui, skin: Skin, left: f32) -> El {
    tools_on(ui, skin, false, left)
}

fn tools_on(ui: &Ui, skin: Skin, on_glass: bool, left: f32) -> El {
    let track = &ui.feature::<Lyrics>().track;
    let offset = track.offset_ms;
    let mut bar = row()
        .key("lyrics-tools")
        .role("group")
        .label("Lyrics file and timing")
        .pin(Some(left), None, None, Some(left.clamp(0.0, 18.0)))
        .center_y()
        .gap(2.0)
        .padding(3.0)
        .radius(17.0);
    // Over the moving colours it is glass of its own. The side panel may be glass already.
    bar = match skin {
        Skin::NowPlaying if !on_glass => Glass::THIN.on(bar, "lyrics-tools"),
        _ => bar.fill(Color::WHITE.alpha(0.08)).border(1.0, Color::WHITE.alpha(0.06)),
    };
    if !track.lines.is_empty() {
        let words = if offset == 0.0 { "Sync".to_owned() } else { offset_text(offset) };
        bar = bar
            .child(tool("\u{2212}".to_owned(), "Show lyrics earlier", "Lyrics earlier", offset <= -MAX_OFFSET_MS, move |ui, tx| {
                load::set_offset(ui, tx, offset - NUDGE_MS);
            }))
            .child(tool(words, "Reset lyrics timing", "Reset timing", offset == 0.0, |ui, tx| load::set_offset(ui, tx, 0.0)).min_w(62.0))
            .child(tool("+".to_owned(), "Show lyrics later", "Lyrics later", offset >= MAX_OFFSET_MS, move |ui, tx| {
                load::set_offset(ui, tx, offset + NUDGE_MS);
            }));
    }
    let file = if track.is_empty() { "Add lyrics file" } else { "Replace file" };
    bar.child(tool(file.to_owned(), file, "", false, load::import_file))
}

fn tool(words: String, label: &'static str, help: &'static str, disabled: bool, action: impl Fn(&mut Ui, &mut Tx) + 'static) -> El {
    let mut button = row()
        .key(label)
        .role("button")
        .label(label)
        .center()
        .min_w(28.0)
        .h(28.0)
        .px(10.0)
        .radius(14.0)
        .disabled(disabled)
        .focusable(!disabled)
        .cursor(if disabled { Cursor::Default } else { Cursor::Pointer })
        .control_ring(!disabled, 2.0, 2.0, tokens().focus_ring)
        .child(
            text(words)
                .key("words")
                .font(font::tabular(font::small(FW_SEMIBOLD)))
                .color(Color::WHITE.alpha(if disabled { 0.76 } else { 1.0 }))
                .single_line(),
        )
        .on_press(action);
    if !disabled {
        button = button
            .hover_fill(Color::WHITE.alpha(0.16))
            .hover_motion(motion::CONTROL, motion::CONTROL)
            .press_scale(0.96)
            .press_motion(motion::PRESS, motion::PRESS);
    }
    if help.is_empty() { button } else { button.help(help) }
}
