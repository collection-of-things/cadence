/**
 * How long until a time label shows its next second. `shownMs` is what the
 * label displays: time played, which counts up, or time left, which counts
 * down. The margin lands the wake-up just past the change, not just before.
 */
export function msToNextLabel(part: 'elapsed' | 'remaining', shownMs: number): number {
  const intoSecond = Math.max(0, shownMs) % 1000;
  return Math.ceil(part === 'elapsed' ? 1000 - intoSecond : intoSecond || 1000) + 5;
}
