//! Causal real-time audio-to-lyrics offset tracker.
//!
//! Cross-correlates vocal activity and tonality-gated spectral flux from the 48-band FFT stream
//! against the predicted phrase onsets and vocal-activity mask of word-timed lyrics. Designed for
//! cross-source lyrics (LRCLIB, NetEase, imported LRC) where different masters routinely differ by
//! 100-1500 ms. Strict confidence gating prevents false shifts on instrumentals, drums, or
//! already-aligned tracks, and smooth slewing guarantees zero visual jumps.

use std::collections::VecDeque;

use super::audio::vocal_features;
use super::lines::Line;

/// Bin width for envelope correlation (ms).
const BIN_MS: f64 = 25.0;
/// Maximum correlation window length in bins (20 seconds).
const WINDOW_BINS: usize = 800;
/// Maximum offset search radius in bins (+/- 1500 ms).
const MAX_LAG_BINS: isize = 60;
/// Minimum contiguous audio bins before estimating (6 seconds).
const MIN_BINS: usize = 240;
/// Re-evaluate offset at most every 2 seconds of audio (80 bins).
const EVAL_STEP_BINS: i64 = 80;
/// Minimum combined Pearson correlation coefficient.
const MIN_CORR: f64 = 0.40;
/// Minimum peak-to-sidelobe ratio (sigma above off-peak mean outside exclusion zone).
const MIN_PSR: f64 = 2.2;
/// Minimum margin over any competing lag outside the main lobe.
const MIN_PEAK_MARGIN: f64 = 0.14;
/// Exclusion radius around peak when measuring sidelobes and competing peaks (400 ms).
const SIDELOBE_EXCLUSION_BINS: isize = 16;
/// Two consecutive evaluations must agree within this tolerance (ms).
const AGREE_MS: f64 = 65.0;
/// Ignore offsets smaller than this deadband so we never chase noise (ms).
const DEADBAND_MS: f64 = 55.0;
/// Maximum slew rate while singing (ms/s).
const SLEW_ACTIVE_MS_PER_S: f64 = 35.0;
/// Faster slew rate during clear instrumental silence (ms/s).
const SLEW_SILENCE_MS_PER_S: f64 = 140.0;
/// Phrase breath threshold for predicted onset impulses (ms).
const PHRASE_GAP_MS: f64 = 280.0;

#[derive(Clone, Copy, Debug)]
struct ObservedBin {
    bin: i64,
    activity: f32,
    onset: f32,
}

/// Precomputed lyric vocal-activity and phrase-onset expectations for fast correlation.
#[derive(Clone, Debug, Default)]
struct LyricEnvelope {
    /// Sorted active vocal intervals `(start_ms, end_ms)`.
    intervals: Vec<(f64, f64)>,
    /// Phrase onset timestamps in ms.
    onsets: Vec<f64>,
}

impl LyricEnvelope {
    fn from_lines(lines: &[Line]) -> Self {
        let mut raw_intervals: Vec<(f64, f64)> = Vec::new();
        let mut onsets: Vec<f64> = Vec::new();
        let mut prev_end = f64::NEG_INFINITY;

        for line in lines {
            if let Some(words) = &line.words {
                for (wi, w) in words.iter().enumerate() {
                    let end = w.end.max(w.start + 40.0);
                    if wi == 0 || w.start - prev_end >= PHRASE_GAP_MS {
                        onsets.push(w.start);
                    }
                    raw_intervals.push((w.start, end));
                    prev_end = prev_end.max(w.source_end.unwrap_or(end));
                }
            } else {
                // Line-only timing: treat each line start as an onset.
                onsets.push(line.time);
                raw_intervals.push((line.time, line.time + 2200.0));
                prev_end = line.time + 2200.0;
            }
        }
        raw_intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Merge overlapping/adjacent intervals within 60ms.
        let mut intervals: Vec<(f64, f64)> = Vec::with_capacity(raw_intervals.len());
        for (s, e) in raw_intervals {
            if let Some(last) = intervals.last_mut()
                && s <= last.1 + 60.0
            {
                last.1 = last.1.max(e);
            } else {
                intervals.push((s, e));
            }
        }
        onsets.sort_by(f64::total_cmp);
        Self { intervals, onsets }
    }

    /// 1.0 when singing is expected at `t_ms`, 0.0 during instrumental rests.
    fn activity_at(&self, t_ms: f64) -> f32 {
        let idx = self.intervals.partition_point(|&(s, _)| s <= t_ms + 25.0);
        if idx > 0 {
            let (s, e) = self.intervals[idx - 1];
            if t_ms >= s - 25.0 && t_ms <= e + 25.0 {
                return 1.0;
            }
        }
        0.0
    }

    /// Raised-cosine onset pulse (`sigma ~ 50ms`) around each phrase start.
    fn onset_at(&self, t_ms: f64) -> f32 {
        let idx = self.onsets.partition_point(|&o| o < t_ms - 100.0);
        let mut best = 0.0_f32;
        for &o in &self.onsets[idx..] {
            if o > t_ms + 100.0 {
                break;
            }
            let d = ((t_ms - o) / 60.0) as f32;
            let pulse = (-0.5 * d * d).exp();
            if pulse > best {
                best = pulse;
            }
        }
        best
    }

    fn count_onsets_in(&self, start_ms: f64, end_ms: f64) -> usize {
        let lo = self.onsets.partition_point(|&o| o < start_ms);
        let hi = self.onsets.partition_point(|&o| o <= end_ms);
        hi.saturating_sub(lo)
    }

    fn in_silence(&self, t_ms: f64) -> bool {
        let idx = self.intervals.partition_point(|&(s, _)| s <= t_ms + 500.0);
        if idx > 0 {
            let (s, e) = self.intervals[idx - 1];
            if t_ms >= s - 500.0 && t_ms <= e + 500.0 {
                return false;
            }
        }
        true
    }
}

/// Confidence-gated online offset estimator for cross-source lyrics.
#[derive(Clone, Debug)]
pub struct AudioSyncTracker {
    enabled: bool,
    envelope: LyricEnvelope,
    previous_bands: [f32; 48],
    has_previous: bool,
    noise_floor_db: f64,
    smooth_activity: f32,
    history: VecDeque<ObservedBin>,
    last_eval_bin: Option<i64>,
    pending_candidate_ms: Option<f64>,
    target_offset_ms: f64,
    current_offset_ms: f64,
    locked: bool,
    last_slew_s: Option<f64>,
}

impl Default for AudioSyncTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioSyncTracker {
    pub fn new() -> Self {
        Self {
            enabled: false,
            envelope: LyricEnvelope::default(),
            previous_bands: [-100.0; 48],
            has_previous: false,
            noise_floor_db: -65.0,
            smooth_activity: 0.0,
            history: VecDeque::with_capacity(WINDOW_BINS + 8),
            last_eval_bin: None,
            pending_candidate_ms: None,
            target_offset_ms: 0.0,
            current_offset_ms: 0.0,
            locked: false,
            last_slew_s: None,
        }
    }

    /// Configure the tracker for a new track (resets learned offset and history).
    pub fn set_track(&mut self, lines: &[Line], enabled: bool) {
        *self = Self::new();
        self.enabled = enabled && !lines.is_empty();
        if self.enabled {
            self.envelope = LyricEnvelope::from_lines(lines);
        }
    }

    /// Clear the active correlation segment (e.g. on seek or pause), while keeping any
    /// already-locked offset for the same track.
    pub fn reset_segment(&mut self) {
        self.history.clear();
        self.has_previous = false;
        self.smooth_activity = 0.0;
        self.last_eval_bin = None;
        self.pending_candidate_ms = None;
        self.last_slew_s = None;
    }

    /// Current smoothly slewed auto-offset in ms (to be added to user's manual `offset_ms`).
    pub fn offset_ms(&self) -> f64 {
        if self.enabled { self.current_offset_ms } else { 0.0 }
    }

    /// Whether the tracker has locked onto a confident offset for the current track.
    pub fn is_locked(&self) -> bool {
        self.enabled && self.locked
    }

    /// Advance the smooth slew toward `target_offset_ms` at window time `now_s`.
    pub fn advance(&mut self, now_s: f64, song_pos_ms: f64) {
        if !self.enabled {
            return;
        }
        let dt = self.last_slew_s.map_or(0.0, |prev| (now_s - prev).clamp(0.0, 0.25));
        self.last_slew_s = Some(now_s);
        let diff = self.target_offset_ms - self.current_offset_ms;
        if diff.abs() < 0.05 || dt <= 0.0 {
            return;
        }
        let rate =
            if self.envelope.in_silence(song_pos_ms - self.current_offset_ms) { SLEW_SILENCE_MS_PER_S } else { SLEW_ACTIVE_MS_PER_S };
        let step = (rate * dt).min(diff.abs());
        self.current_offset_ms += diff.signum() * step;
    }

    /// Observe one audible-aligned 48-band FFT frame at raw song playhead `song_pos_ms`
    /// (excluding auto-offset, including any user manual offset).
    pub fn observe(&mut self, bands: &[f32], song_pos_ms: f64) {
        if !self.enabled || bands.len() != 48 || !song_pos_ms.is_finite() || song_pos_ms < 0.0 {
            return;
        }
        let prev = if self.has_previous { &self.previous_bands } else { bands };
        let Some(feat) = vocal_features(bands, prev) else { return };
        self.previous_bands.copy_from_slice(bands);
        self.has_previous = true;

        // Track an adaptive vocal-band noise floor (fast drop into silence, slow rise).
        let alpha = if feat.level_db < self.noise_floor_db { 0.08 } else { 0.008 };
        self.noise_floor_db += (feat.level_db - self.noise_floor_db) * alpha;
        let snr = (feat.level_db - self.noise_floor_db).max(0.0);

        // Tonality + SNR + vocal-vs-bass balance => vocal activity probability in 0..=1.
        let level_gate = ((feat.level_db + 76.0) / 20.0).clamp(0.0, 1.0);
        let snr_gate = (snr / 14.0).clamp(0.0, 1.0);
        let tonal_gate = ((feat.tonality - 0.12) / 0.45).clamp(0.0, 1.0);
        let bass_gate = ((feat.vocal_over_bass + 12.0) / 14.0).clamp(0.15, 1.0);
        let raw_activity = (level_gate * snr_gate * (0.35 + 0.65 * tonal_gate) * bass_gate) as f32;
        self.smooth_activity += (raw_activity - self.smooth_activity) * if raw_activity > self.smooth_activity { 0.45 } else { 0.25 };

        let bin = (song_pos_ms / BIN_MS).round() as i64;
        if let Some(last) = self.history.back().copied() {
            if bin < last.bin || bin - last.bin > 16 {
                // Seek or large discontinuity: start a fresh segment, keep locked offset.
                self.history.clear();
                self.last_eval_bin = None;
                self.pending_candidate_ms = None;
            } else if bin == last.bin {
                if let Some(back) = self.history.back_mut() {
                    back.activity = back.activity.max(self.smooth_activity);
                    back.onset = back.onset.max(feat.onset as f32);
                }
                return;
            } else if bin - last.bin > 1 {
                // Fill short 50ms-hop intermediate 25ms bin by linear interpolation.
                let gap = (bin - last.bin) as usize;
                for step in 1..gap {
                    let t = step as f32 / gap as f32;
                    let interp = ObservedBin {
                        bin: last.bin + step as i64,
                        activity: last.activity + (self.smooth_activity - last.activity) * t,
                        onset: 0.0,
                    };
                    self.push_bin(interp);
                }
            }
        }
        self.push_bin(ObservedBin { bin, activity: self.smooth_activity, onset: feat.onset as f32 });

        if self.history.len() >= MIN_BINS && self.last_eval_bin.is_none_or(|prev| bin - prev >= EVAL_STEP_BINS) {
            self.last_eval_bin = Some(bin);
            self.evaluate();
        }
    }

    fn push_bin(&mut self, entry: ObservedBin) {
        if self.history.len() >= WINDOW_BINS {
            self.history.pop_front();
        }
        self.history.push_back(entry);
    }

    fn evaluate(&mut self) {
        let len = self.history.len();
        if len < MIN_BINS {
            return;
        }
        let first_ms = self.history.front().map_or(0.0, |b| b.bin as f64 * BIN_MS);
        let last_ms = self.history.back().map_or(0.0, |b| b.bin as f64 * BIN_MS);
        if self.envelope.count_onsets_in(first_ms - 1500.0, last_ms + 1500.0) < 3 {
            return;
        }

        // Compute observed means & variances once.
        let mut obs_act_sum = 0.0_f64;
        let mut obs_ons_sum = 0.0_f64;
        for b in &self.history {
            obs_act_sum += f64::from(b.activity);
            obs_ons_sum += f64::from(b.onset);
        }
        let n = len as f64;
        let obs_act_mean = obs_act_sum / n;
        let obs_ons_mean = obs_ons_sum / n;
        let mut obs_act_var = 0.0_f64;
        let mut obs_ons_var = 0.0_f64;
        for b in &self.history {
            let da = f64::from(b.activity) - obs_act_mean;
            let do_ = f64::from(b.onset) - obs_ons_mean;
            obs_act_var += da * da;
            obs_ons_var += do_ * do_;
        }
        // Require real audio contrast (rejects flat silence or unmodulated noise).
        if obs_act_var < 1e-3 * n && obs_ons_var < 1e-3 * n {
            return;
        }

        let mut scores = [0.0_f64; (2 * MAX_LAG_BINS as usize) + 1];
        let mut best_idx = 0usize;
        let mut best_score = f64::NEG_INFINITY;

        for lag in -MAX_LAG_BINS..=MAX_LAG_BINS {
            let delta_ms = lag as f64 * BIN_MS;
            let mut pred_act_sum = 0.0_f64;
            let mut pred_ons_sum = 0.0_f64;
            for b in &self.history {
                let lyric_t = b.bin as f64 * BIN_MS - delta_ms;
                pred_act_sum += f64::from(self.envelope.activity_at(lyric_t));
                pred_ons_sum += f64::from(self.envelope.onset_at(lyric_t));
            }
            let pred_act_mean = pred_act_sum / n;
            let pred_ons_mean = pred_ons_sum / n;

            let mut cov_act = 0.0_f64;
            let mut pred_act_var = 0.0_f64;
            let mut cov_ons = 0.0_f64;
            let mut pred_ons_var = 0.0_f64;
            for b in &self.history {
                let lyric_t = b.bin as f64 * BIN_MS - delta_ms;
                let pa = f64::from(self.envelope.activity_at(lyric_t)) - pred_act_mean;
                let po = f64::from(self.envelope.onset_at(lyric_t)) - pred_ons_mean;
                let oa = f64::from(b.activity) - obs_act_mean;
                let oo = f64::from(b.onset) - obs_ons_mean;
                cov_act += oa * pa;
                pred_act_var += pa * pa;
                cov_ons += oo * po;
                pred_ons_var += po * po;
            }
            let r_act = if obs_act_var > 1e-6 && pred_act_var > 1e-6 { cov_act / (obs_act_var * pred_act_var).sqrt() } else { 0.0 };
            let r_ons = if obs_ons_var > 1e-6 && pred_ons_var > 1e-6 { cov_ons / (obs_ons_var * pred_ons_var).sqrt() } else { 0.0 };
            let score = if pred_act_var > 1e-6 && pred_ons_var > 1e-6 {
                0.45 * r_act + 0.55 * r_ons
            } else if pred_ons_var > 1e-6 {
                r_ons
            } else {
                r_act
            };
            let idx = (lag + MAX_LAG_BINS) as usize;
            scores[idx] = score;
            if score > best_score {
                best_score = score;
                best_idx = idx;
            }
        }

        if best_score < MIN_CORR {
            return;
        }

        // Compute sidelobe mean, std, and strongest competing peak outside the main lobe.
        let mut side_sum = 0.0_f64;
        let mut side_max = f64::NEG_INFINITY;
        let mut side_count = 0usize;
        for (idx, &s) in scores.iter().enumerate() {
            if (idx as isize - best_idx as isize).abs() > SIDELOBE_EXCLUSION_BINS {
                side_sum += s;
                if s > side_max {
                    side_max = s;
                }
                side_count += 1;
            }
        }
        if side_count < 10 || best_score - side_max < MIN_PEAK_MARGIN {
            return;
        }
        let side_mean = side_sum / side_count as f64;
        let mut side_var = 0.0_f64;
        for (idx, &s) in scores.iter().enumerate() {
            if (idx as isize - best_idx as isize).abs() > SIDELOBE_EXCLUSION_BINS {
                let d = s - side_mean;
                side_var += d * d;
            }
        }
        let side_std = (side_var / side_count as f64).sqrt().max(1e-4);
        let psr = (best_score - side_mean) / side_std;
        if psr < MIN_PSR {
            return;
        }

        // Parabolic sub-bin interpolation around `best_idx`.
        let sub_bin = if best_idx > 0 && best_idx + 1 < scores.len() {
            let y_l = scores[best_idx - 1];
            let y_c = scores[best_idx];
            let y_r = scores[best_idx + 1];
            let denom = y_l - 2.0 * y_c + y_r;
            if denom.abs() > 1e-6 { (0.5 * (y_l - y_r) / denom).clamp(-0.5, 0.5) } else { 0.0 }
        } else {
            0.0
        };
        let estimated_ms = ((best_idx as isize - MAX_LAG_BINS) as f64 + sub_bin) * BIN_MS;

        // Require two consecutive agreeing evaluations before committing.
        if let Some(prev) = self.pending_candidate_ms {
            if (estimated_ms - prev).abs() <= AGREE_MS {
                let refined = 0.5 * (prev + estimated_ms);
                if self.locked {
                    if (refined - self.target_offset_ms).abs() >= DEADBAND_MS * 0.6 {
                        self.target_offset_ms = 0.6 * self.target_offset_ms + 0.4 * refined;
                    }
                } else if refined.abs() >= DEADBAND_MS {
                    self.target_offset_ms = refined;
                    self.locked = true;
                }
                self.pending_candidate_ms = Some(refined);
            } else {
                self.pending_candidate_ms = Some(estimated_ms);
            }
        } else {
            self.pending_candidate_ms = Some(estimated_ms);
        }
    }
}
