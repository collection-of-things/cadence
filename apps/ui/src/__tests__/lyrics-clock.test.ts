import { describe, expect, it } from 'vitest';
import { stepLine } from '../components/lyricLines';
import { advanceLyricsClock, type LyricsClock } from '../components/lyricsClock';

const report = (time: number, error = 0, playing = true, seekRevision = 1) => ({
  positionMs: 10_000 + time + error, playing, atMs: time, durationMs: 60_000, seekRevision,
});
const start = advanceLyricsClock(undefined, report(0), 0, 0);

describe('lyrics clock', () => {
  it('keeps the original pace through isolated late or early reports regardless of their duration', () => {
    for (const hz of [60, 120]) {
      let clock = start;
      let sample = report(0);
      for (let f = 1; f <= hz * 4; f++) {
        const time = f * 1000 / hz;
        if (f % (hz / 2) === 0) {
          sample = report(time, [0, -240, 0, 210][Math.floor(time / 500) % 4]);
        }
        clock = advanceLyricsClock(clock, sample, time, time);
        expect(clock.position).toBeCloseTo(10_000 + time);
        expect(clock.jumped).toBe(false);
      }
    }
  });

  it('never runs backwards when reports step back and forth', () => {
    let clock = start;
    for (let f = 1; f <= 600; f++) {
      const time = f * 1000 / 120;
      const error = Math.floor(time / 1000) % 2 === 0 ? 0 : -900;
      const next = advanceLyricsClock(clock, report(time, error), time, time);
      expect(next.position).toBeGreaterThan(clock.position);
      expect(next.position - clock.position).toBeLessThanOrEqual(1.04 * 1000 / 120 + 1e-8);
      clock = next;
    }
  });

  it('tracks sustained drift within four percent and ignores millisecond noise', () => {
    for (const delta of [-50, 50]) {
      let clock = start;
      for (let time = 10; time <= 3000; time += 10) {
        const next = advanceLyricsClock(clock, report(time, delta), time, time);
        expect(Math.abs(next.position - clock.position - 10)).toBeLessThanOrEqual(0.400001);
        clock = next;
      }
      expect(Math.abs(clock.position - (13_000 + delta))).toBeLessThanOrEqual(3);
    }
  });

  it('counts provider samples once, then lands on a confirmed forward skip without racing', () => {
    let clock = start;
    for (let time = 16; time <= 160; time += 16) {
      clock = advanceLyricsClock(clock, report(16, 300), time, time);
      expect(clock.position).toBe(10_000 + time);
    }
    clock = advanceLyricsClock(clock, report(176, 300), 176, 176);
    expect(clock.jumped).toBe(true);
    expect(clock.position).toBe(10_476);
  });

  it('projects delayed IPC samples onto the frame and caps playback at the duration', () => {
    const late = advanceLyricsClock(undefined, report(200), 350, 350);
    expect(late.position).toBe(10_350);
    expect(advanceLyricsClock(late, report(200), 366, 390).position).toBe(10_366);
    expect(advanceLyricsClock(undefined, report(49_900), 50_020, 50_020).position).toBe(60_000);
  });

  it('skips missed lines immediately after seeks, stalls and large jumps', () => {
    for (const [time, sample] of [
      [8, report(8, -40, true, 2)],
      [16, report(16, 30_000)],
      [1000, report(1000)],
    ] as const) {
      const clock = advanceLyricsClock(start, sample, time, time);
      expect(clock.position).toBe(sample.positionMs);
      expect(stepLine(12, 2, true, clock.jumped)).toBe(12);
    }
    expect(stepLine(4, 2, true, advanceLyricsClock(start, report(16), 16, 16).jumped)).toBe(3);
  });

  it('holds on pause, accepts paused seeks and starts cleanly after a pause', () => {
    const paused = advanceLyricsClock(start, report(8, -208, false), 8, 8);
    expect(paused.position).toBe(10_000);
    expect(advanceLyricsClock(paused, report(20, -50, false, 2), 20, 20).position).toBe(9970);
    expect(advanceLyricsClock(paused, report(20, -5020, false), 20, 20).position).toBe(5000);
    expect(advanceLyricsClock(paused, report(90, -90), 90, 90).position).toBe(10_000);
  });
});
