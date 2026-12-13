import { describe, expect, it } from 'vitest';
import { stepLine } from '../components/lyricLines';
import { clockJumped, nextLyricsPosition, type LyricsClock } from '../components/lyricsClock';

/** Run frames 1/120 s apart against a reported clock; returns every position shown. */
function run(report: (frame: number, time: number) => number, frames: number, start: LyricsClock = { position: 0, time: 0, revision: 1 }) {
  const shown: number[] = [];
  let clock = start;
  for (let f = 1; f <= frames; f++) {
    const time = start.time + f * (1000 / 120);
    const position = nextLyricsPosition(report(f, time), time, clock, true, 1);
    shown.push(position);
    clock = { position, time, revision: 1 };
  }
  return shown;
}

describe('lyrics clock', () => {
  it('never runs backwards when reports step back and forth', () => {
    // A clock that reads a whole second late every other second.
    const shown = run((_, time) => time - (Math.floor(time / 1000) % 2 === 0 ? 0 : 900), 600);
    for (let i = 1; i < shown.length; i++) expect(shown[i]!).toBeGreaterThan(shown[i - 1]!);
  });

  it('keeps an even pace and converges on a steady clock', () => {
    // Shown 300 ms behind a clock that is otherwise exact.
    const shown = run((_, time) => time, 240, { position: -300, time: 0, revision: 1 });
    const last = shown[shown.length - 1]!;
    expect(Math.abs(last - 2000)).toBeLessThan(5);
    // Catching up never exceeds double speed.
    for (let i = 1; i < shown.length; i++) expect(shown[i]! - shown[i - 1]!).toBeLessThanOrEqual((2 * 1000) / 120 + 1e-9);
  });

  it('jumps straight to seeks, skips and stalls', () => {
    const prev = { position: 10_000, time: 0, revision: 1 };
    expect(nextLyricsPosition(2_000, 8, prev, true, 2)).toBe(2_000); // a seek from the app
    expect(nextLyricsPosition(40_000, 8, prev, true, 1)).toBe(40_000); // far off: a skip
    expect(nextLyricsPosition(9_000, 8, prev, true, 1)).toBeGreaterThan(10_000 - 1); // near: eased, not stepped back
    expect(nextLyricsPosition(11_000, 1_000, prev, true, 1)).toBe(11_000); // frames stalled
  });

  it('skips missed lines on the first frame after a stall or a large clock correction', () => {
    const prev = { position: 10_000, time: 0, revision: 1 };
    expect(stepLine(12, 2, true, clockJumped(40_000, 30_000, prev))).toBe(12);
    expect(stepLine(12, 2, true, clockJumped(40_000, 16, prev))).toBe(12);
    expect(stepLine(4, 2, true, clockJumped(10_016, 16, prev))).toBe(3);
  });

  it('holds still on pause instead of stepping back a little', () => {
    const prev = { position: 10_200, time: 0, revision: 1 };
    expect(nextLyricsPosition(10_000, 8, prev, false, 1)).toBe(10_200);
    expect(nextLyricsPosition(5_000, 8, prev, false, 1)).toBe(5_000);
  });
});
