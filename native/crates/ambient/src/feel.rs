//! Choose the subdivision once, when the clock locks. A loud hat roll alone isn't a fast groove.
//! Listen for repeated attacks across the kit, with sustained energy in both bass and treble.

use std::collections::VecDeque;

use crate::hearing::{BANDS, STEP_MS};

#[derive(Debug, Default)]
pub(super) struct Feel {
    previous: Option<[f32; BANDS]>,
    steps: VecDeque<Step>,
}

#[derive(Debug)]
struct Step {
    rise: [f32; 3],
    bass: f32,
    treble: f32,
    peak: f32,
}

impl Feel {
    pub(super) fn hear(&mut self, bands: &[f32; BANDS]) {
        let Some(before) = self.previous.replace(*bands) else { return };
        let rise = |lo, hi| (lo..hi).map(|i: usize| (bands[i] - before[i]).max(0.0)).sum::<f32>() / (hi - lo) as f32;
        let peak = |slice: &[f32]| slice.iter().copied().fold(-100.0, f32::max);
        if self.steps.len() == 400 {
            self.steps.pop_front();
        }
        self.steps.push_back(Step {
            rise: [rise(2, 13), rise(23, 38), rise(38, 48)],
            bass: peak(&bands[2..13]),
            treble: peak(&bands[38..]),
            peak: peak(bands),
        });
    }

    pub(super) fn double(&self, period_ms: f64) -> bool {
        let n = self.steps.len();
        if !(660.0..=900.0).contains(&period_ms) || n < 110 {
            return false;
        }
        let peak = self.steps.iter().map(|s| s.peak).fold(-100.0, f32::max);
        let bass = self.steps.iter().map(|s| s.bass).sum::<f32>() / n as f32 - peak;
        let treble = self.steps.iter().map(|s| s.treble).sum::<f32>() / n as f32 - peak;
        if peak < -65.0 || treble < -38.0 {
            return false;
        }
        // Count distinct attacks and measure their concentration on a common subdivision.
        // Use the resultant length so the delay of each instrument doesn't affect the result.
        let part = |band: usize| {
            let (mut hits, mut x, mut y) = (0.0_f64, 0.0, 0.0);
            for i in 1..n - 1 {
                let v = self.steps[i].rise[band];
                if v > 4.0 && v >= self.steps[i - 1].rise[band] && v > self.steps[i + 1].rise[band] {
                    let (sin, cos) = (std::f64::consts::TAU * 4.0 * i as f64 * STEP_MS / period_ms).sin_cos();
                    x += cos;
                    y += sin;
                    hits += 1.0;
                }
            }
            (hits * 1000.0 / (n as f64 * STEP_MS), x.hypot(y) / hits.max(1.0))
        };
        let (kick, k) = part(0);
        let (snap, s) = part(1);
        let (hat, h) = part(2);
        // Sustained sub-bass can hide the kick attacks. Breakbeats have the opposite
        // shape, many low transients under remarkably regular snaps.
        // A regular sixteenth-note pattern across the snare and hat bands can
        // carry the fast pulse even over a quieter bass. Compare with the eighth
        // notes so their harmonics alone do not turn a shuffle into a sprint.
        let mut x = 0.0;
        let mut y = 0.0;
        let mut sum = 0.0;
        for (i, step) in self.steps.iter().enumerate() {
            let weight = f64::from(step.rise[1] + step.rise[2]);
            let (sin, cos) = (std::f64::consts::TAU * 8.0 * i as f64 * STEP_MS / period_ms).sin_cos();
            x += weight * cos;
            y += weight * sin;
            sum += weight;
        }
        let rapid = x.hypot(y) / sum.max(1.0);
        let driving = bass > -12.0 && (bass > -6.0 || k > 0.15) && snap > 2.5 && h > 0.40;
        let breaks = kick > 5.0 && snap > 1.0 && s > 0.8 && h > 0.45;
        let bright = treble > -29.0 && (bass > -6.0 || kick > 2.5 && k > 0.5);
        let rolling = rapid > 0.30 && hat > 3.0 && snap > 1.0 && (rapid > 0.5 * h || rapid > 0.40);
        rolling || hat > 3.25 && (driving || breaks || bright)
    }
}
