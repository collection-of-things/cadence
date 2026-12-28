//! The size of the whole app, as a browser's page zoom: everything is laid out again and drawn
//! sharp at the new size, in a window that holds that many fewer points.

use rune::Tx;

use crate::Ui;

/// Percentages, the steps browsers use.
pub const STEPS: [u16; 11] = [50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200];
pub const ACTUAL: u16 = 100;
/// The smallest layout a zoom may leave, in points. A larger zoom waits for a larger window.
const LEAST_LAYOUT: (f32, f32) = (640.0, 440.0);
/// How long the percentage stays up after a change.
const SHOWN_SECONDS: f64 = 1.2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zoom {
    In,
    Out,
    Actual,
}

/// What the window shows now. The listener's own choice is `Prefs::zoom`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Zoomed {
    /// The zoom the last view was drawn at.
    percent: u16,
    /// The largest step the window has room for.
    most: u16,
}

impl Default for Zoomed {
    fn default() -> Self {
        Self { percent: ACTUAL, most: ACTUAL }
    }
}

impl Ui {
    /// The zoom in force: the chosen one, or the largest that fits the window.
    pub fn zoom_percent(&self) -> u16 {
        self.zoomed.get().percent
    }

    /// The zoom as a factor. Things that do not zoom, such as the traffic lights, take
    /// `1 / zoom` as many points.
    pub fn zoom(&self) -> f32 {
        f32::from(self.zoom_percent()) / 100.0
    }

    /// Whether a step that way changes anything.
    pub fn can_zoom(&self, to: Zoom) -> bool {
        self.zoom_target(to) != self.zoom_percent()
    }

    /// For the shell, once per view: settles the zoom for a window whose size was read at the
    /// last one, and returns that size at the new zoom.
    pub fn settle_zoom(&self, (w, h): (f32, f32)) -> (f32, f32) {
        let was = self.zoom();
        let (w, h) = (w * was, h * was);
        // Rounding must not cost a step that exactly fits.
        let room = (w / LEAST_LAYOUT.0).min(h / LEAST_LAYOUT.1) * 100.0 + 0.01;
        let most = STEPS.into_iter().rev().find(|step| f32::from(*step) <= room).unwrap_or(ACTUAL).max(ACTUAL);
        self.zoomed.set(Zoomed { percent: self.prefs.zoom.min(most), most });
        (w / self.zoom(), h / self.zoom())
    }

    /// Zoom from what the window shows now, and say so for a moment. The new size lands at once,
    /// as in a browser; only the percentage fades.
    pub fn zoom_to(&mut self, to: Zoom, tx: &mut Tx) {
        let percent = self.zoom_target(to);
        self.without_motion(tx, |ui, _| {
            // A step the window has no room for must not lose the larger zoom it is holding back.
            if percent != ui.zoom_percent() || to == Zoom::Actual && percent != ui.prefs.zoom {
                ui.change_prefs(|prefs| prefs.zoom = percent);
            }
            ui.zoom_shown = true;
        });
        self.after(tx, ("zoom-shown", 0), SHOWN_SECONDS, |ui, tx| {
            ui.zoom_shown = false;
            tx.animated();
            true
        });
    }

    /// Whether the percentage is up.
    pub fn zoom_shown(&self) -> bool {
        self.zoom_shown
    }

    fn zoom_target(&self, to: Zoom) -> u16 {
        let Zoomed { percent, most } = self.zoomed.get();
        let next = match to {
            Zoom::In => STEPS.into_iter().find(|step| *step > percent && *step <= most),
            Zoom::Out => STEPS.into_iter().rev().find(|step| *step < percent),
            Zoom::Actual => Some(ACTUAL),
        };
        next.unwrap_or(percent)
    }
}
