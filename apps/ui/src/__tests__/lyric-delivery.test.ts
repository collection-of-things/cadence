import { expect, it } from 'vitest';
import { lyricDelivery } from '../components/lyricDelivery';

const track = (durations: number[]) => {
  let end = 0;
  return durations.map(ms => {
    const start = end;
    end += ms;
    return { text: 'word ', start, end };
  });
};

it('reads pacing across lines without mixing in the backing part', () => {
  const words = track([40, 160, 45, 150, 145, 120, 120, 180]);
  const bg = track([620, 680, 730, 600]);
  const feel = lyricDelivery([{ time: 0, text: '', words: words.slice(0, 4), bg },
    { time: 395, text: '', words: words.slice(4) }]);
  for (const w of words) expect(feel.get(w)).toEqual({ speed: 1, accent: 0 });
  for (const w of bg) expect(feel.get(w)!.speed).toBe(0);
});

it('accents relative length, without adding pulses to every word in a steady passage', () => {
  const words = track([200, 220, 240, 530, 230, 250, 210]);
  const feel = lyricDelivery([{ text: '', time: 0, words }]);
  expect(feel.get(words[3]!)!.accent).toBeGreaterThan(0.8);
  const even = track(Array(12).fill(530));
  const other = lyricDelivery([{ text: '', time: 0, words: even }]);
  expect(even.every(w => other.get(w)!.accent === 0)).toBe(true);
});

it('keeps normal singing lush and never marks an isolated short word as rapid', () => {
  const relaxed = track([390, 410, 380, 420, 400]);
  const relaxedFeel = lyricDelivery([{ time: 0, text: '', words: relaxed }]);
  for (const w of relaxed) expect(relaxedFeel.get(w)!.speed).toBe(0);

  const upbeat = track([260, 280, 270, 290, 265]);
  const upbeatFeel = lyricDelivery([{ time: 0, text: '', words: upbeat }]);
  for (const w of upbeat) {
    expect(upbeatFeel.get(w)!.speed).toBeGreaterThan(0.3);
    expect(upbeatFeel.get(w)!.speed).toBeLessThan(0.7);
  }

  const solo = [{ text: 'hey ', start: 5000, end: 5150 }];
  const soloFeel = lyricDelivery([{ time: 5000, text: 'hey', words: solo }]);
  expect(soloFeel.get(solo[0]!)!.speed).toBe(0);
});
