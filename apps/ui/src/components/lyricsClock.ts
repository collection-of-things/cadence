/** One frame of the lyrics playhead. */
export interface LyricsClock {
  position: number;
  time: number;
  revision: number;
  playing: boolean;
  jumped: boolean;
  /** Last distinct provider sample and its offset from the display timeline. */
  sampledAt: number;
  reported: number;
  offset: number;
  /** Offset supported by consecutive reports. */
  confirmed: number;
}

interface PlaybackClock {
  playing: boolean;
  positionMs: number;
  atMs: number;
  durationMs: number;
  seekRevision: number;
}

const STALL_MS = 250;
const SNAP_MS = 1500;
const PAUSE_HOLD_MS = 400;
const MAX_CORRECTION = 0.04;
const JITTER_MS = 3;

/**
 * Run at display time between provider samples. Project each new sample onto
 * that same timeline once, so a late callback or an IPC delay can't change
 * the pace. A single bad report gets only one vote, even at 120 Hz.
 */
export function advanceLyricsClock(
  previous: LyricsClock | undefined,
  sample: PlaybackClock,
  time: number,
  /** Wall time at the display frame, in the same units as sample.atMs. */
  wallTime: number,
): LyricsClock {
  const { playing, seekRevision: revision, atMs: sampledAt, durationMs } = sample;
  const elapsed = previous ? time - previous.time : 0;
  const newReport = !previous || sampledAt !== previous.sampledAt || sample.positionMs !== previous.reported;
  const explicit = previous !== undefined && revision !== previous.revision;
  const stalled = elapsed > STALL_MS;
  const reset = !previous || explicit || stalled || playing !== previous.playing;
  const offset = !playing || reset || newReport
    ? sample.positionMs + (playing ? wallTime - sampledAt : 0) - time
    : previous.offset;
  const clamp = (ms: number) => Math.max(0, durationMs > 0 ? Math.min(durationMs, ms) : ms);
  const target = clamp(time + offset);
  const expected = previous ? previous.position + Math.max(0, elapsed) : target;
  let jumped = explicit || (playing && (stalled || Math.abs(target - expected) > SNAP_MS));
  let confirmed = offset;
  let position = target;

  if (previous && !playing && !explicit) {
    const ahead = previous.position - target;
    if (ahead > 0 && ahead < PAUSE_HOLD_MS) position = previous.position;
  } else if (previous && !reset && !jumped) {
    // Median of the last two observations and the accepted offset. Reject a
    // one-off excursion in either direction without averaging in its error.
    const lo = Math.min(previous.offset, offset);
    const hi = Math.max(previous.offset, offset);
    confirmed = newReport ? Math.max(lo, Math.min(hi, previous.confirmed)) : previous.confirmed;
    const error = time + confirmed - expected;
    // A confirmed forward skip should land immediately, never race through
    // missed words. Late samples mustn't replay an already sung syllable.
    if (error > 180 && newReport && Math.abs(offset - previous.offset) < 40) {
      jumped = true;
      position = target;
      confirmed = offset;
    } else {
      const limit = Math.max(0, elapsed) * MAX_CORRECTION;
      const correction = Math.abs(error) <= JITTER_MS ? 0 : error * (1 - Math.exp(-elapsed / 350));
      position = clamp(expected + Math.max(-limit, Math.min(limit, correction)));
    }
  }
  return { position, time, revision, playing, jumped, sampledAt, reported: sample.positionMs, offset, confirmed };
}
