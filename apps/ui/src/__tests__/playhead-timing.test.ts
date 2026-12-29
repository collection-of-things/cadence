import { describe, expect, it } from 'vitest';
import { msToNextLabel } from '../components/playheadTiming';
import { formatTime } from '../format';

describe('msToNextLabel', () => {
  it.each([0, 1, 499.6, 999, 1000, 61_250])('wakes just after the elapsed label changes from %d ms', (ms) => {
    const wait = msToNextLabel('elapsed', ms);
    expect(formatTime(ms + wait)).not.toBe(formatTime(ms));
    expect(formatTime(ms + wait - 7)).toBe(formatTime(ms));
  });

  it.each([1000, 1001, 1499.6, 1999, 61_250])('wakes just after the remaining label changes from %d ms', (ms) => {
    const wait = msToNextLabel('remaining', ms);
    expect(formatTime(ms - wait)).not.toBe(formatTime(ms));
    expect(wait).toBeLessThanOrEqual(1005);
  });
});
