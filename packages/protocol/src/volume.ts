/**
 * Volume taper: maps the user's volume level (the slider position, the value
 * stored in snapshots and persisted state) to the linear amplitude gain an
 * engine multiplies samples by.
 *
 * Loudness is heard on a log scale, so a linear slider crams nearly all of
 * its audible change into the bottom third: 70% → 100% is only ~3 dB. A cubic
 * taper — the curve PipeWire and PulseAudio use for their own volume — spreads
 * it out. Every 5% step near the top moves ~1.3 dB, 50% sits at −18 dB, and
 * 0 is still true silence.
 *
 * Levels above 1 (preamp headroom up to 1.5) continue linearly from unity so
 * the boost doesn't explode to 3.4×.
 */
export const VOLUME_TAPER_EXPONENT = 3;

/** Volume level (0..1.5) → linear amplitude gain. */
export function volumeLevelToGain(level: number): number {
  if (!Number.isFinite(level) || level <= 0) return 0;
  if (level >= 1) return level;
  return level ** VOLUME_TAPER_EXPONENT;
}

/** Linear amplitude gain → volume level; the inverse of {@link volumeLevelToGain}. */
export function volumeGainToLevel(gain: number): number {
  if (!Number.isFinite(gain) || gain <= 0) return 0;
  if (gain >= 1) return gain;
  return gain ** (1 / VOLUME_TAPER_EXPONENT);
}
