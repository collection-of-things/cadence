import { describe, expect, it } from 'vitest';
import { LyricEnergy } from '../components/lyricAudio';

const frame = (db: number, low = -100, high = -100) => ({
  kind: 'fft' as const, generationId: 1, peak: 0.8, atMs: 0,
  bands: Array.from({ length: 48 }, (_, i) => i < 16 ? low : i < 36 ? db : high),
});

describe('live lyric light', () => {
  it('ignores bass and high frequency transients alone', () => {
    const energy = new LyricEnergy();
    energy.sample(frame(-100, -1, -2), 0);
    expect(energy.read(0)).toBe(0);
  });

  it('follows a phrase across different mastering levels and decays gently through silence', () => {
    for (const level of [-63, -40, -25]) {
      const energy = new LyricEnergy();
      for (let t = 0; t < 1000; t += 50) energy.sample(frame(level), t);
      const calm = energy.read(950);
      energy.sample(frame(level + 17), 1000);
      expect(energy.read(1000)).toBeGreaterThan(calm);
      expect(energy.read(1000)).toBeLessThan(0.7);
      energy.sample(frame(level + 17), 1050);
      const crest = energy.read(1050);
      expect(crest).toBeGreaterThan(0.7);
      energy.sample(frame(-100), 1100);
      expect(energy.read(1100)).toBeLessThan(crest);
      expect(energy.read(1100)).toBeGreaterThan(crest * 0.8);
      expect(energy.read(1500)).toBe(0);
    }
  });

  it('lets stale frames expire and starts quietly when the route comes back', () => {
    const energy = new LyricEnergy();
    energy.sample(frame(-65), 0);
    energy.sample(frame(-10), 50);
    energy.sample(frame(NaN), 380);
    expect(energy.read(450)).toBe(0);
    energy.sample(frame(-10), 1000);
    expect(energy.read(1000)).toBeLessThan(0.2);
  });
});
