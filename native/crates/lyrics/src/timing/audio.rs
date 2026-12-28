//! Live vocal-energy and vocal-feature extraction from the 48-band FFT stream.

/// Acoustic features extracted from one 48-band log-spaced FFT frame (20 Hz - 20 kHz).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VocalFeatures {
    /// Average vocal-band (200 Hz - 3.5 kHz) level in dB.
    pub level_db: f64,
    /// Vocal spectral tonality (`1 - SFM`) in `0..=1`: high for harmonic singing, low for noise/drums.
    pub tonality: f64,
    /// Tonality-weighted positive spectral flux in the vocal band (`>= 0`).
    pub onset: f64,
    /// Vocal-band dB minus sub-bass/kick (25-130 Hz) dB, helping reject kick-only intros.
    pub vocal_over_bass: f64,
}

/// Extract vocal-band features from `bands` and the previous frame `previous` (48 log bands in dB).
/// Returns `None` if malformed or containing non-finite values.
pub fn vocal_features(bands: &[f32], previous: &[f32]) -> Option<VocalFeatures> {
    if bands.len() != 48 || previous.len() != 48 {
        return None;
    }
    let mut vocal_power = 0.0_f64;
    let mut log_power_sum = 0.0_f64;
    let mut raw_rise = 0.0_f64;
    for i in 16..36 {
        let db = f64::from(bands[i]);
        let prev_db = f64::from(previous[i]);
        if !db.is_finite() || !prev_db.is_finite() {
            return None;
        }
        let p = 10_f64.powf(db / 10.0).max(1e-12);
        vocal_power += p;
        log_power_sum += p.ln();
        raw_rise += unit((db - prev_db - 1.0) / 10.0) * unit((db + 80.0) / 25.0);
    }
    let arith_mean = (vocal_power / 20.0).max(1e-12);
    let geom_mean = (log_power_sum / 20.0).exp();
    let sfm = (geom_mean / arith_mean).clamp(0.0, 1.0);
    let tonality = (1.0 - sfm).clamp(0.0, 1.0);
    let level_db = 10.0 * arith_mean.max(1e-10).log10();

    let mut bass_power = 0.0_f64;
    for &b in &bands[2..12] {
        let db = f64::from(b);
        if !db.is_finite() {
            return None;
        }
        bass_power += 10_f64.powf(db / 10.0);
    }
    let bass_db = 10.0 * (bass_power / 10.0).max(1e-10).log10();
    let vocal_over_bass = level_db - bass_db;
    let onset = (raw_rise / 20.0) * (0.25 + 0.75 * tonality);

    Some(VocalFeatures { level_db, tonality, onset, vocal_over_bass })
}

/// Follow changes in the mix, never use them as word boundaries. Input bands are the protocol's 48
/// log-spaced FFT bands in dB. All times are caller-supplied milliseconds.
pub struct LyricEnergy {
    baseline: f64,
    last: f64,
    signal: f64,
    value: f64,
    previous: [f32; 48],
}

impl LyricEnergy {
    pub fn new() -> Self {
        Self { baseline: 0.0, last: f64::NEG_INFINITY, signal: f64::NEG_INFINITY, value: 0.0, previous: [-100.0; 48] }
    }

    /// Sample one spectrum frame at `now` milliseconds. Non-finite or malformed frames are ignored.
    pub fn sample(&mut self, bands: &[f32], now: f64) {
        if bands.len() != 48 {
            return;
        }
        let reset = now - self.last > 400.0 || now < self.last;
        let Some(feat) = vocal_features(bands, &self.previous) else {
            return;
        };
        let level = feat.level_db;
        let mut rise = feat.onset * 20.0;
        let dt = if reset { 50.0 } else { now - self.last };
        self.previous.copy_from_slice(bands);
        self.last = now;
        let audible = level > -82.0;
        if reset || now - self.signal > 550.0 {
            self.baseline = level;
            self.value = 0.0;
            rise = 0.0;
        }
        if audible {
            self.signal = now;
            self.baseline += (level - self.baseline) * (1.0 - (-dt / 1900.0).exp());
        }
        let target = unit((level + 82.0) / 16.0) * unit(0.27 + (level - self.baseline) / 23.0 + rise / 40.0);
        self.value += (target - self.value) * (1.0 - (-dt / if target > self.value { 90.0 } else { 290.0 }).exp());
    }

    /// Energy in `0..=1` for the word active at `now` milliseconds.
    pub fn read(&self, now: f64) -> f64 {
        if now - self.signal > 550.0 {
            return 0.0;
        }
        self.value * unit((400.0 - (now - self.last)) / 300.0)
    }

    /// Forget the mix, as after a seek or a pause: the next phrase starts from silence.
    pub fn reset(&mut self) {
        *self = Self::new();
    }
}

impl Default for LyricEnergy {
    fn default() -> Self {
        Self::new()
    }
}

fn unit(x: f64) -> f64 {
    x.clamp(0.0, 1.0)
}
