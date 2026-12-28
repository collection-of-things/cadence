/// A linear slider crams nearly all its audible change into the bottom third; a cubic taper
/// (the curve PipeWire and PulseAudio use) spreads it out. 50% sits at −18 dB.
pub const VOLUME_TAPER_EXPONENT: f64 = 3.0;

/// Volume level (0..1.5) to linear gain. Above 1 it continues linearly from unity.
pub fn volume_level_to_gain(level: f64) -> f64 {
    if !level.is_finite() || level <= 0.0 {
        0.0
    } else if level >= 1.0 {
        level
    } else {
        level.powf(VOLUME_TAPER_EXPONENT)
    }
}

/// The inverse of [`volume_level_to_gain`].
pub fn volume_gain_to_level(gain: f64) -> f64 {
    if !gain.is_finite() || gain <= 0.0 {
        0.0
    } else if gain >= 1.0 {
        gain
    } else {
        gain.powf(1.0 / VOLUME_TAPER_EXPONENT)
    }
}
