import { describe, expect, it } from "vitest";
import { volumeGainToLevel, volumeLevelToGain } from "../src/volume.js";

const db = (gain: number) => 20 * Math.log10(gain);

describe("volume taper", () => {
  it("keeps the ends fixed: silence at 0, unity at 1", () => {
    expect(volumeLevelToGain(0)).toBe(0);
    expect(volumeLevelToGain(1)).toBe(1);
    expect(volumeLevelToGain(-1)).toBe(0);
    expect(volumeLevelToGain(Number.NaN)).toBe(0);
  });

  it("makes a 5% step near the top audible (over 1 dB, not linear's 0.45 dB)", () => {
    const step = db(volumeLevelToGain(1)) - db(volumeLevelToGain(0.95));
    expect(step).toBeGreaterThan(1);
    expect(step).toBeLessThan(1.5);
  });

  it("puts the slider midpoint well below half amplitude", () => {
    expect(db(volumeLevelToGain(0.5))).toBeCloseTo(-18.06, 1);
  });

  it("is monotonic and inverts cleanly", () => {
    let prev = -1;
    for (let i = 0; i <= 150; i++) {
      const level = i / 100;
      const gain = volumeLevelToGain(level);
      expect(gain).toBeGreaterThan(prev);
      expect(volumeGainToLevel(gain)).toBeCloseTo(level, 9);
      prev = gain;
    }
  });
});
