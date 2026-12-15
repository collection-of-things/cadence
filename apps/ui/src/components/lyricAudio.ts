import type { CoordinatorEvent } from '@cadence/protocol';

type Spectrum = Extract<CoordinatorEvent, { kind: 'fft' }>;
const unit = (x: number) => Math.min(1, Math.max(0, x));

/**
 * Follow changes in the mix, never use them as word boundaries. The middle
 * bands contain much of the voice but can include other instruments too.
 * Adapt to each recording's level so mastering and volume aren't accents.
 */
export class LyricEnergy {
  private baseline = 0;
  private last = -Infinity;
  private signal = -Infinity;
  private value = 0;
  private previous = new Float32Array(48).fill(-100);

  sample({ bands }: Spectrum, now: number) {
    if (bands.length !== 48) return;
    const reset = now - this.last > 400 || now < this.last;
    let power = 0;
    let rise = 0;
    // 200 Hz to 3.5 kHz. Ignore kicks, sub-bass and hi-hats. Limit
    // single-band transients so one spike can't flash the whole phrase.
    for (let i = 16; i < 36; i++) {
      const db = bands[i]!;
      if (!Number.isFinite(db)) return;
      power += 10 ** (db / 10);
      rise += unit((db - this.previous[i]! - 1) / 10) * unit((db + 80) / 25);
    }
    const level = 10 * Math.log10(Math.max(1e-10, power / 20));
    const dt = reset ? 50 : now - this.last;
    this.previous.set(bands);
    this.last = now;
    const audible = level > -82;
    if (reset || now - this.signal > 550) {
      this.baseline = level;
      this.value = 0;
      rise = 0;
    }
    if (audible) {
      this.signal = now;
      this.baseline += (level - this.baseline) * (1 - Math.exp(-dt / 1900));
    }
    const target = unit((level + 82) / 16) * unit(0.27 + (level - this.baseline) / 23 + rise / 40);
    this.value += (target - this.value) * (1 - Math.exp(-dt / (target > this.value ? 90 : 290)));
  }

  read(now: number): number {
    if (now - this.signal > 550) return 0;
    return this.value * unit((400 - (now - this.last)) / 300);
  }
}
