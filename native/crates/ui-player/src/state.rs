//! State behind the player controls: live playhead bindings, cached queue order and the open
//! device picker.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use cadence_protocol::{CatalogCollection, QueueState, RouteId};
use cadence_ui::Ui;
use rune::{Live, LiveText};

/// The playhead drawn on one seek bar. Its offsets are in points, so they belong to one width: a
/// bar that is leaving keeps its own while another of a different width takes its place.
#[derive(Clone)]
pub struct SeekLine {
    prefix: String,
    width: f32,
    pub fill: Live<[f32; 2]>,
    pub knob: Live<[f32; 2]>,
    /// How far something round has turned that rolled here from the start, for each point of its
    /// radius.
    pub roll: Live<f32>,
}

impl SeekLine {
    fn new(prefix: &str, width: f32) -> Self {
        Self { prefix: prefix.to_owned(), width, fill: Live::new([0.0, 0.0]), knob: Live::new([0.0, 0.0]), roll: Live::new(0.0) }
    }

    pub fn place(&self, ratio: f32) {
        self.roll.snap(ratio * self.width / ROLL_RADIUS);
        self.fill.snap([(ratio - 1.0) * self.width, 0.0]);
        self.knob.snap([ratio * self.width, 0.0]);
    }
}

/// The radius of the record that rolls along the line of the Trail player.
pub const ROLL_RADIUS: f32 = 20.0;

/// The head the pointer drags. There is one pointer, so there is one of these.
#[derive(Default)]
pub struct ScrubLine(RefCell<Option<SeekLine>>);

impl ScrubLine {
    /// The same one until the bar's width changes.
    pub fn at(&self, width: f32) -> SeekLine {
        let mut line = self.0.borrow_mut();
        match &*line {
            Some(line) if line.width == width => line.clone(),
            _ => line.insert(SeekLine::new("scrub", width)).clone(),
        }
    }
}

/// Feature installed by [`crate::install`]. Views read it; the poll hook owns the clock loop.
pub struct PlayerUi {
    /// Unit seek position, painted continuously while playing.
    pub seek_position: Live<f32>,
    /// The playheads on screen, one for each player's prefix.
    seek_lines: RefCell<Vec<SeekLine>>,
    /// Whether the pointer is scrubbing the shared slider. Playback must not fight it.
    pub seek_scrubbing: bool,
    pub scrub_line: ScrubLine,
    /// The opacity of what plays and of what is dragged: one of them is on.
    pub scrub_shown: [Live<f32>; 2],
    /// Unit volume shown by the slider. It may be the locally sent level while echoes settle.
    pub volume_position: Live<f32>,
    pub volume_stretch: cadence_widgets::Stretch,
    /// The volume bar's painted state, kept across view rebuilds so a drag never resets.
    pub volume_visuals: cadence_widgets::SliderVisuals,
    /// The queue's scroll offset, for arrow-key scrolling inside it.
    pub queue_scroll: Rc<RefCell<cadence_widgets::stage::ScrollMem>>,
    pub elapsed_text: LiveText,
    pub remaining_text: LiveText,
    /// Hover readout above the seek line.
    pub seek_tip_text: LiveText,
    pub seek_tip_x: Live<[f32; 2]>,
    pub seek_tip_opacity: Live<f32>,
    pub last_whole_second: Option<u64>,
    pub last_duration_whole: Option<u64>,
    /// The level this control last sent, kept briefly after release so stale echoes cannot drag
    /// the bar backwards.
    pub volume_sent: Option<f32>,
    pub volume_settle: u64,
    pub bar_visible: bool,
    /// Now Playing is open, or its cover is still on the way back to the bar.
    pub cover_lands: bool,
    pub cover_away: bool,
    pub controls_visible: bool,
    /// Anchor key of the open device-picker trigger; `None` closes the menu.
    pub device_open: Option<String>,
    /// What the player has no room for is open above it, and what was open beside it then.
    pub more_open: Option<(Option<cadence_ui::PanelTab>, bool)>,
    /// The device picker was opened from there, so it hangs from the same button.
    pub device_from_more: bool,
    /// Cached shuffled/unshuffled queue display order. Rebuilt only when the queue `Arc` changes.
    pub queue_order: Vec<usize>,
    /// Whether any visible queue rows need a route badge (more than one route is in the queue).
    pub queue_show_routes: bool,
    pub queue_revision: u64,
    pub(crate) queue_source: Arc<QueueState>,
    /// Focused control that opened the queue, remembered so Escape can hand focus back.
    pub queue_opener: Option<String>,
    /// Row currently showing a drop line, by queue id.
    pub drop_target: Option<Arc<str>>,
    /// Catalog songs saved through the player during this run, keyed as React keys them.
    pub library_saved: HashSet<(RouteId, CatalogCollection, String)>,
    pub library_busy: HashSet<(RouteId, CatalogCollection, String)>,
    /// Rows built by virtual layout since install. This is a diagnostic counter, not view data.
    pub rows_built: Arc<AtomicUsize>,
}

impl PlayerUi {
    pub fn new(queue: Arc<QueueState>) -> Self {
        let queue_order = queue.display_order();
        let queue_show_routes =
            queue.items.first().is_some_and(|first| queue.items.iter().any(|item| item.track.route != first.track.route));
        Self {
            seek_position: Live::new(0.0),
            seek_lines: RefCell::new(Vec::new()),
            seek_scrubbing: false,
            scrub_line: ScrubLine::default(),
            scrub_shown: [Live::new(1.0), Live::new(0.0)],
            volume_position: Live::new(0.8),
            volume_stretch: cadence_widgets::Stretch::default(),
            volume_visuals: cadence_widgets::SliderVisuals::new(),
            queue_scroll: Rc::new(RefCell::new(cadence_widgets::stage::ScrollMem::default())),
            elapsed_text: LiveText::new("0:00"),
            remaining_text: LiveText::new("−0:00"),
            seek_tip_text: LiveText::new("0:00"),
            seek_tip_x: Live::new([0.0, 0.0]),
            seek_tip_opacity: Live::new(0.0),
            last_whole_second: None,
            last_duration_whole: None,
            volume_sent: None,
            volume_settle: 0,
            bar_visible: false,
            cover_lands: false,
            cover_away: false,
            controls_visible: false,
            device_open: None,
            more_open: None,
            device_from_more: false,
            queue_order,
            queue_show_routes,
            queue_revision: 0,
            queue_source: queue,
            queue_opener: None,
            drop_target: None,
            library_saved: HashSet::new(),
            library_busy: HashSet::new(),
            rows_built: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// The playhead for the seek bar of `prefix` at `width`, standing at `ratio`.
    pub fn seek_line(&self, prefix: &str, width: f32, ratio: f32) -> SeekLine {
        let mut lines = self.seek_lines.borrow_mut();
        let at = lines.iter().position(|line| line.prefix == prefix);
        if let Some(at) = at.filter(|at| lines[*at].width == width) {
            return lines[at].clone();
        }
        let line = SeekLine::new(prefix, width);
        line.place(ratio);
        match at {
            Some(at) => lines[at] = line.clone(),
            None => lines.push(line.clone()),
        }
        line
    }

    /// Move every playhead at once, exactly.
    pub fn place_seek(&self, ratio: f32) {
        self.seek_position.snap(ratio);
        self.seek_lines.borrow().iter().for_each(|line| line.place(ratio));
    }

    /// The width of the widest seek bar, where the playhead moves the fastest.
    pub fn seek_width(&self) -> f32 {
        self.seek_lines.borrow().iter().fold(0.0, |widest, line| line.width.max(widest))
    }

    /// Refresh the derived queue order when the queue object changes. Returns whether it did.
    pub fn sync_queue(&mut self, queue: &Arc<QueueState>) -> bool {
        if Arc::ptr_eq(&self.queue_source, queue) {
            return false;
        }
        self.queue_source = queue.clone();
        self.queue_order = queue.display_order();
        self.queue_show_routes =
            queue.items.first().is_some_and(|first| queue.items.iter().any(|item| item.track.route != first.track.route));
        self.queue_revision = self.queue_revision.wrapping_add(1);
        true
    }
}

pub fn feature(ui: &Ui) -> &PlayerUi {
    ui.feature::<PlayerUi>()
}

pub fn feature_mut(ui: &mut Ui) -> &mut PlayerUi {
    ui.feature_mut::<PlayerUi>()
}
