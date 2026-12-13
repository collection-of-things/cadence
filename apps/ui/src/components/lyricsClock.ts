/** One frame of the lyrics playhead. */
export interface LyricsClock {
  position: number;
  /** requestAnimationFrame time of the frame. */
  time: number;
  /** The playback clock's seek revision when this frame was taken. */
  revision: number;
}

/** A gap this large is a jump (a seek or a skip), not drift: go straight there. */
const SNAP_MS = 1500;
/** Drift is closed with this time constant, so corrections never show as a jerk. */
const CATCH_UP_MS = 250;
/** While catching up or easing back, the lyrics run between these speeds. */
const MIN_RATE = 0.5;
const MAX_RATE = 2;
/** A frame gap this long means rendering stalled (a hidden window): resync. */
const STALL_MS = 250;
/** On pause, a playhead this far ahead holds still instead of stepping back. */
const PAUSE_HOLD_MS = 400;

// A clock jump must also skip the line-by-line handoff used for overlapping vocals.
export function clockJumped(target: number, time: number, previous: LyricsClock): boolean {
  const elapsed = time - previous.time;
  return elapsed > STALL_MS || Math.abs(target - (previous.position + elapsed)) > SNAP_MS;
}

/**
 * The lyrics' playhead for this frame. Position reports arrive in coarse,
 * slightly late steps, and following them directly made the lyrics jump
 * back and forth. During playback this never runs backwards: it eases toward
 * the reported clock at half to double speed. Seeks, skips, stalls and large
 * drift go straight to the reported position.
 */
export function nextLyricsPosition(
  target: number,
  time: number,
  previous: LyricsClock | undefined,
  playing: boolean,
  revision: number,
): number {
  if (!previous || revision !== previous.revision) return target;
  if (!playing) {
    // Pausing a moment after the playhead ran ahead: stay, rather than step back a line.
    const ahead = previous.position - target;
    return ahead > 0 && ahead < PAUSE_HOLD_MS ? previous.position : target;
  }
  const elapsed = time - previous.time;
  if (elapsed <= 0) return previous.position;
  if (clockJumped(target, time, previous)) return target;
  const error = target - (previous.position + elapsed);
  const correction = error * (1 - Math.exp(-elapsed / CATCH_UP_MS));
  const step = Math.min(elapsed * MAX_RATE, Math.max(elapsed * MIN_RATE, elapsed + correction));
  return previous.position + step;
}
