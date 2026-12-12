import { describe, expect, it } from 'vitest';
import { pairKern } from '../components/kern';
import { CONSONANT_MS, holdWeight, isVowel, letterSweeps, lyricDurationMs, looksEnglish, silentEWord, opensPhrase, ordered, soundOf, sungGroups, swellPoses, vowelRuns } from '../components/wordSync';

const w = (text: string, start: number, end: number) => ({ text, start, end });

it('uses the same glide and fade duration after CSS minification', () => {
  expect(lyricDurationMs('810ms')).toBe(810);
  expect(lyricDurationMs(' .81s ')).toBe(810);
  expect(lyricDurationMs('0s')).toBe(0);
  expect(lyricDurationMs('')).toBe(810);
});

describe('sungGroups', () => {
  it('keeps syllables of one word together and carries the space after it', () => {
    const groups = sungGroups([w('Some', 0, 200), w('thing ', 200, 500), w('here', 500, 900)]);
    expect(groups.map((g) => g.map((u) => u.body))).toEqual([['Some', 'thing'], ['here']]);
    expect(groups[0]!.at(-1)!.space).toBe(' ');
    expect(groups.flat().map((u) => u.index)).toEqual([0, 1, 2]);
  });

  it('splits words into letters, by grapheme, so each letter rises as it is sung', () => {
    const units = sungGroups([w('naïve ', 0, 1000), w('go', 1000, 1300)]).flat();
    expect(units[0]!.letters).toEqual(['n', 'a', 'ï', 'v', 'e']);
    expect(units[1]!.letters).toEqual(['g', 'o']);
    expect(sungGroups([w('👋🏽!', 0, 2000)])[0]![0]!.letters).toEqual(['👋🏽', '!']);
    expect(sungGroups([w('Привет', 0, 300)])[0]![0]!.letters).toHaveLength(6);
  });

  it('keeps words whole where splitting would change how they are drawn', () => {
    // Arabic joins its letters; Devanagari reorders and stacks them; Hebrew runs right to left
    for (const text of ['حبيبي', 'नमस्ते', 'שלום']) expect(sungGroups([w(text, 0, 300)])[0]![0]!.letters).toBeUndefined();
    expect(sungGroups([w('שלום', 0, 300)])[0]![0]!.rtl).toBe(true);
    expect(sungGroups([w('hello', 0, 300)])[0]![0]!.rtl).toBeUndefined();
    // a word that can't split rises once it has all been sung
    expect(sungGroups([w('नमस्ते', 0, 300)])[0]![0]!.joined).toBe(true);
    expect(sungGroups([w('hello', 0, 300)])[0]![0]!.joined).toBeUndefined();
  });

  it('lets Chinese and Japanese lines break between units, which have no spaces', () => {
    const groups = sungGroups([w('夜', 0, 200), w('に', 200, 400), w('駆', 400, 600), w('ける', 600, 900)]);
    expect(groups.map((g) => g.map((u) => u.body))).toEqual([['夜'], ['に'], ['駆'], ['ける']]);
    // a Han character outside the basic plane
    expect(sungGroups([w('𠮷', 0, 200), w('a', 200, 400)])).toHaveLength(2);
    expect(sungGroups([w('a', 0, 200), w('𠮷', 200, 400)])).toHaveLength(2);
  });

  it('leaves a single character whole', () => {
    expect(sungGroups([w('愛', 0, 3000)])[0]![0]!.letters).toBeUndefined();
  });
});

describe('letterSweeps', () => {
  const boxes = [{ x: 0, width: 10 }, { x: 10, width: 6 }, { x: 16, width: 12 }];
  const pos = (k: Keyframe) => parseFloat(String(k.maskPosition));

  it('has the voice on the first letter as the word starts and leave the last as it ends', () => {
    const win = letterSweeps(1000, 1600, boxes, 8);
    expect(win[0]!.reach).toBe(1000);
    expect(win.at(-1)!.done).toBeCloseTo(1600);
    // the soft edge's halves come in just before and leave just after, briefly
    expect(win[0]!.from).toBeLessThan(1000);
    expect(win[0]!.from).toBeGreaterThanOrEqual(1000 - 80);
    expect(win.at(-1)!.to).toBeLessThanOrEqual(1600 + 80);
  });

  it('reaches each letter when the voice does, at an even speed across consonants, overlapping its neighbours', () => {
    const win = letterSweeps(0, 280, boxes, 8);
    // 28px of letters over 280ms: 10ms a pixel
    expect(win.map((x) => [x.reach, x.done])).toEqual([[0, 100], [100, 160], [160, 280]]);
    for (let i = 1; i < win.length; i++) expect(win[i]!.from).toBeLessThan(win[i - 1]!.to);
  });

  it('gives a held single letter the whole note from its first moment', () => {
    // a 2s "I": 10px wide under an 18px edge
    const [i] = letterSweeps(0, 2000, [{ x: 0, width: 10 }], 18, { bleed: 4 });
    expect(i!.reach).toBe(0);
    expect(i!.done).toBeCloseTo(2000);
  });

  it('keeps one edge across letter boundaries: neighbours agree on where it is', () => {
    const win = letterSweeps(0, 360, boxes, 8);
    // the mask path is dark (100%) to lit (0%), in order, ending lit
    for (const { frames } of win) {
      expect(pos(frames[0]!)).toBeCloseTo(100);
      expect(pos(frames.at(-1)!)).toBeCloseTo(0);
      for (let i = 1; i < frames.length; i++) expect(pos(frames[i]!)).toBeLessThan(pos(frames[i - 1]!));
    }
    // where each letter's mask puts the edge's centre at time t, in word coordinates
    const centre = (i: number, t: number) => {
      const { from, to, frames } = win[i]!;
      const p = (t - from) / (to - from);
      const k = frames.findIndex((f) => (f.offset ?? 0) >= p);
      const [f0, f1] = [frames[Math.max(0, k - 1)]!, frames[k]!];
      const o0 = f0.offset ?? 0;
      const o1 = f1.offset ?? 0;
      const m = o1 > o0 ? pos(f0) + ((pos(f1) - pos(f0)) * (p - o0)) / (o1 - o0) : pos(f1);
      const lo = boxes[i]!.x - 4;
      return lo + (1 - m / 100) * (boxes[i]!.width + 8);
    };
    for (let i = 1; i < win.length; i++) {
      for (let t = win[i]!.from; t <= win[i - 1]!.to; t += 5) expect(centre(i, t)).toBeCloseTo(centre(i - 1, t), 3);
    }
  });

  it('holds a long note on its vowel and crosses the consonants quickly', () => {
    // "night" held for 2s: n, i, g, h, t at 10px each
    const night = [...'night'].map((ch, i) => ({ x: i * 10, width: 10, sound: soundOf(ch, i === 0) }));
    const win = letterSweeps(0, 2000, night, 4);
    expect(win[0]!.own).toBeCloseTo(CONSONANT_MS);
    expect(win[1]!.own).toBeCloseTo(2000 - 4 * CONSONANT_MS);
    // "ght" lights in the note's last ~250ms
    expect(win[2]!.reach).toBeGreaterThan(2000 - 250);
    expect(win.at(-1)!.done).toBeCloseTo(2000);
    // the soft edge doesn't spill onto "g" while the voice holds the "i"
    expect(win[2]!.from).toBeGreaterThanOrEqual(win[2]!.reach - 90 - 1e-9);
    expect(win[1]!.to).toBeLessThanOrEqual(win[1]!.done + 90 + 1e-9);
    // the consonant before the held vowel lights in its own 70ms, not across the vowel
    expect(win[0]!.done - win[0]!.reach).toBeCloseTo(CONSONANT_MS);
    // a quick syllable keeps every letter's even share: nothing to hold
    const quick = letterSweeps(0, 200, night, 4);
    expect(quick.map((x) => x.own).every((t) => t < CONSONANT_MS)).toBe(true);
  });

  it('holds a held word on its last vowel: "foreveeer"', () => {
    const boxesOf = (word: string) => [...word].map((ch, i) => ({ x: i * 10, width: 10, sound: soundOf(ch, i === 0), silentE: ch === 'e' }));
    const forever = letterSweeps(0, 1500, boxesOf('forever'), 4);
    const lastE = forever[5]!;
    expect(lastE.own / 1500).toBeGreaterThanOrEqual(0.6);
    // long enough to swell (SWELL_MIN_OWN_MS)
    expect(lastE.own).toBeGreaterThanOrEqual(480);
    expect(forever[1]!.own).toBeLessThanOrEqual(160);
    // a run of vowels is one sound: "you" holds the "ou" together
    const you = letterSweeps(0, 1500, boxesOf('you'), 4);
    expect(you[1]!.own + you[2]!.own).toBeCloseTo(1500 - 70);
    // a held English word with a silent e holds its vowel: "loooove", "tiiiime"
    const love = letterSweeps(0, 1500, boxesOf('love'), 4);
    expect(love[1]!.own / 1500).toBeGreaterThanOrEqual(0.6);
    expect(love[1]!.own).toBeGreaterThanOrEqual(480);
    expect(love[3]!.own).toBeLessThanOrEqual(CONSONANT_MS);
    const time = letterSweeps(0, 1500, boxesOf('time'), 4);
    expect(time[1]!.own / 1500).toBeGreaterThanOrEqual(0.6);
    // a held word in another language holds its final e
    const siempre = letterSweeps(0, 1500, boxesOf('siempre'), 4, { english: false });
    expect(siempre[6]!.own).toBeGreaterThan(900);
  });

  it('never hands WAAPI an offset outside 0..1 or going back, even for a tiny word', () => {
    // a 101ms "hey!" with 10px boxes once gave 1.0000000000000002 then 1, and animate() threw
    for (const ms of [1, 7, 33, 101, 137, 260]) {
      for (const { frames } of letterSweeps(0, ms, [...'hey!'].map((ch, i) => ({ x: i * 10, width: 10, sound: soundOf(ch, i === 0) })), 18, { bleed: 4 })) {
        let last = 0;
        for (const k of frames) {
          if (typeof k.offset !== 'number') continue;
          expect(k.offset).toBeGreaterThanOrEqual(last);
          expect(k.offset).toBeLessThanOrEqual(1);
          last = k.offset;
        }
      }
    }
    expect(ordered([{ offset: 0 }, { offset: 1.0000000000000002 }, { offset: 1 }]).map((k) => k.offset)).toEqual([0, 1, 1]);
  });

  it('sings the e in "maybe", and in a line that isn\'t English', () => {
    const boxesOf = (word: string) => [...word].map((ch, i) => ({ x: i * 10, width: 10, sound: soundOf(ch, i === 0), silentE: ch === 'e', y: ch === 'y' }));
    const maybe = letterSweeps(0, 500, boxesOf('maybe'), 4);
    // the "b" starts lighting by 60% of the word: "be" is a syllable, not a tail
    expect(maybe[3]!.from).toBeLessThanOrEqual(300);
    expect(maybe[4]!.own).toBeGreaterThan(70);
    const gente = letterSweeps(0, 500, boxesOf('gente'), 4, { english: false });
    expect(gente[4]!.own).toBeGreaterThan(70);
    expect(looksEnglish([w('I ', 0, 1), w('need ', 1, 2), w('you', 2, 3)])).toBe(true);
    expect(looksEnglish([w('toda ', 0, 1), w('la ', 1, 2), w('gente', 2, 3)])).not.toBe(true);
    expect(looksEnglish([w('Don’t ', 0, 1), w('leave', 1, 2)])).toBe(true);
    // no sign either way: undecided, and only well-known words get a silent e
    expect(looksEnglish([w('Time ', 0, 1), w('after ', 1, 2), w('time', 2, 3)])).toBeNull();
    expect(silentEWord('time')).toBe(true);
    expect(silentEWord('gente')).toBe(false);
    // a "la la la" hook doesn't outvote the English around it
    expect(looksEnglish([...Array(12)].map((_, i) => w('la ', i, i + 1)).concat([w('you ', 20, 21), w('the ', 21, 22), w('die', 22, 23)]))).toBe(true);
    // words several languages share don't make a line English
    expect(looksEnglish([w('Me ', 0, 1), w('gusta ', 1, 2), w('la ', 2, 3), w('gente', 3, 4)])).not.toBe(true);
    expect(looksEnglish([w('Ich ', 0, 1), w('liebe ', 1, 2), w('dich ', 2, 3), w('in ', 3, 4), w('der ', 4, 5), w('Nacht', 5, 6)])).toBe(false);
  });

  it('glides across a mark inside a word: no letter\'s mask jumps', () => {
    for (const word of ["don't", 'co-op']) {
      const win = letterSweeps(0, 600, [...word].map((ch, i) => ({ x: i * 10, width: 10, sound: soundOf(ch, i === 0) })), 4);
      for (const { frames } of win) {
        for (let i = 1; i < frames.length; i++) {
          const step = Math.abs(parseFloat(String(frames[i]!.maskPosition)) - parseFloat(String(frames[i - 1]!.maskPosition)));
          if ((frames[i]!.offset ?? 0) === (frames[i - 1]!.offset ?? 0)) expect(step).toBeLessThan(1e-6);
        }
      }
      const mark = win[[...word].findIndex((ch) => /['-]/.test(ch))]!;
      expect(mark.own).toBeGreaterThan(0);
      expect(mark.own).toBeLessThanOrEqual(30);
    }
  });

  it('treats a final e in English as silent however long it is held ("dance", "once")', () => {
    const boxesOf = (word: string) => [...word].map((ch, i) => ({ x: i * 10, width: 10, sound: soundOf(ch, i === 0), silentE: ch === 'e', y: ch === 'y' }));
    for (const word of ['dance', 'once', 'chance']) {
      const win = letterSweeps(0, 1500, boxesOf(word), 4);
      expect(win.at(-1)!.own).toBeLessThanOrEqual(CONSONANT_MS);
    }
    // not in another language: "siempre" holds its e
    expect(letterSweeps(0, 1500, boxesOf('siempre'), 4, { english: false })[6]!.own).toBeGreaterThan(900);
  });

  it('sings the final e of words that keep it ("karaoke")', () => {
    const boxesOf = (word: string) => [...word].map((ch, i) => ({ x: i * 10, width: 10, sound: soundOf(ch, i === 0), silentE: ch === 'e', y: ch === 'y' }));
    const win = letterSweeps(0, 2000, boxesOf('karaoke'), 4, { word: 'karaoke' });
    expect(win.at(-1)!.own).toBeGreaterThan(1000);
  });

  it('grows the swell with how held the note is: no jump at the held-note mark', () => {
    const peakLift = (ms: number) => {
      const { frames } = swellPoses(0, ms, true, holdWeight(ms));
      return parseFloat(String(frames[1]!.transform).match(/-?[\d.]+/)![0]);
    };
    expect(holdWeight(700)).toBe(0);
    expect(holdWeight(1300)).toBe(1);
    for (let ms = 705; ms <= 1500; ms += 5) expect(Math.abs(peakLift(ms) - peakLift(ms - 5))).toBeLessThan(0.003);
    // barely held, it swells barely at all: the ordinary lift, almost exactly
    expect(peakLift(705)).toBeGreaterThan(-0.005);
    expect(peakLift(700)).toBeCloseTo(0);
  });

  it('paces a word continuously as it gets longer: no jump at the held-note mark', () => {
    const boxesOf = (word: string) => [...word].map((ch, i) => ({ x: i * 10, width: 10, sound: soundOf(ch, i === 0), silentE: ch === 'e', y: ch === 'y' }));
    let last: number | undefined;
    for (let ms = 600; ms <= 1500; ms += 5) {
      const onset = letterSweeps(0, ms, boxesOf('hello'), 4)[4]!.reach;
      if (last !== undefined) expect(Math.abs(onset - last)).toBeLessThan(10);
      last = onset;
    }
  });

  it('ends a kerned consonant where its own stretch ends, not under the next letter', () => {
    // "To": the T's 14px box reaches 4px under the o
    const win = letterSweeps(0, 1500, [{ x: 0, width: 14, sound: 'consonant' }, { x: 10, width: 10, sound: 'vowel' }], 4);
    expect(win[0]!.done - win[0]!.reach).toBeCloseTo(CONSONANT_MS);
  });

  it('crosses a silent final e quickly, but keeps a lone e a vowel', () => {
    const boxesOf = (word: string) => [...word].map((ch, i) => ({ x: i * 10, width: 10, sound: soundOf(ch, i === 0), silentE: ch === 'e' }));
    const make = letterSweeps(0, 600, boxesOf('make'), 4);
    expect(make[3]!.own).toBeLessThanOrEqual(CONSONANT_MS);
    expect(make[1]!.own).toBeGreaterThan(350);
    const be = letterSweeps(0, 600, boxesOf('be'), 4);
    expect(be[1]!.own).toBeGreaterThan(450);
  });

  it('rises a letter when the middle of the edge meets it, after the edge first touches its lit copy', () => {
    const [, second] = letterSweeps(0, 360, boxes, 8, { bleed: 2 });
    expect(second!.reach).toBeGreaterThan(second!.from);
    expect(second!.reach).toBeLessThan(second!.to);
  });

  it('gives punctuation none of the sung time: it lights with the letter beside it', () => {
    // “go!”
    const go = [...'“go!”'].map((ch, i) => ({ x: i * 10, width: 10, sound: soundOf(ch, i === 1) }));
    const win = letterSweeps(0, 400, go, 4);
    expect(win.map((x) => x.own)).toEqual([0, expect.any(Number), expect.any(Number), 0, 0]);
    // the voice starts on "g"; the quote is crossed on the edge's way in, before it
    expect(win[1]!.reach).toBe(0);
    expect(win[0]!.reach).toBeLessThanOrEqual(0);
    // and the edge glides over the quote and the "!": no letter's mask jumps at the word's ends
    for (const { frames } of win.slice(1, 3)) {
      for (let i = 1; i < frames.length; i++) {
        const step = Math.abs(parseFloat(String(frames[i]!.maskPosition)) - parseFloat(String(frames[i - 1]!.maskPosition)));
        if ((frames[i]!.offset ?? 0) === (frames[i - 1]!.offset ?? 0)) expect(step).toBeLessThan(1e-6);
      }
    }
    expect(win[1]!.own + win[2]!.own).toBeCloseTo(400);
    expect(soundOf('—', false)).toBe('silent');
    // a second mark crossed in no time still ends lit
    const what = letterSweeps(0, 400, [...'what?!'].map((ch, i) => ({ x: i * 10, width: 10, sound: soundOf(ch, i === 0) })), 4);
    for (const { frames } of what) expect(String(frames.at(-1)!.maskPosition)).toMatch(/^0(\.0+)?% 0$/);
  });

  it('treats vowels, accented or not, as sung vowels, and a leading y as a consonant', () => {
    expect(isVowel('a', false)).toBe(true);
    expect(isVowel('é', false)).toBe(true);
    expect(isVowel('о', false)).toBe(true);
    expect(isVowel('t', false)).toBe(false);
    expect(isVowel('y', true)).toBe(false);
    expect(isVowel('y', false)).toBe(true);
  });

  it('falls back to even slices when nothing is laid out, and fills right-to-left words from the right', () => {
    const empty = letterSweeps(0, 300, [{ x: 0, width: 0 }, { x: 0, width: 0 }, { x: 0, width: 0 }], 8);
    expect(empty.map(({ reach, done }) => [reach, done])).toEqual([[0, 100], [100, 200], [200, 300]]);
    expect(empty.map(({ from, to }) => [from, to])).toEqual([[0, 100], [100, 200], [200, 300]]);
    const [rtl] = letterSweeps(0, 300, [{ x: 0, width: 40 }], 8, { rtl: true });
    expect(pos(rtl!.frames[0]!)).toBe(0);
    expect(pos(rtl!.frames.at(-1)!)).toBe(100);
  });
});

describe('pairKern', () => {
  it('is how much closer a pair sits than its letters apart', () => {
    const widths: Record<string, number> = { T: 10, o: 8, To: 16.5 };
    expect(pairKern((t) => widths[t]!, 'T', 'o')).toBeCloseTo(-1.5);
  });
});

describe('opensPhrase', () => {
  it('opens after a breath, at the start, and when another voice comes in over the singing', () => {
    expect(opensPhrase(w('go', 1000, 1300), undefined)).toBe(true);
    expect(opensPhrase(w('go', 1000, 1300), 1000)).toBe(false);
    expect(opensPhrase(w('go', 1000, 1300), 900)).toBe(false);
    expect(opensPhrase(w('go', 1000, 1300), 700)).toBe(true);
    // a duet: the next singer's line starts 600ms before the last one's word ends
    expect(opensPhrase(w('go', 10000, 10300), 10600)).toBe(true);
    // a few ms of overlap between one singer's words is still one voice
    expect(opensPhrase(w('go', 1000, 1300), 1030)).toBe(false);
  });
});

describe('swellPoses', () => {
  it('never puts two different poses at the same moment, however long the hold', () => {
    for (let held = 480; held <= 2000; held += 5) {
      const { frames } = swellPoses(1000, 1000 + held);
      for (let i = 1; i < frames.length; i++) {
        expect(frames[i]!.at).toBeGreaterThan(frames[i - 1]!.at);
      }
      // a mark riding beside it keeps its height but never grows
      for (const k of swellPoses(1000, 1000 + held, false).frames) expect(String(k.transform)).not.toMatch(/scale\((?!1\))/);
      // the swell is gone (back on the ordinary lift) soon after the voice moves on
      expect(frames.at(-1)!.transform).toBe('translateY(0em) scale(1)');
      expect(frames.at(-1)!.at).toBeLessThanOrEqual(1000 + held + 200);
    }
  });
});

describe('vowelRuns', () => {
  const boxesOf = (word: string) => [...word].map((ch, i) => ({ x: i * 10, width: 10, sound: soundOf(ch, i === 0), silentE: ch === 'e', y: ch === 'y' }));

  it('swells a held "you" on its "ou" alone: the leading y is a consonant', () => {
    const sweeps = letterSweeps(0, 1500, boxesOf('you'), 4);
    const runs = vowelRuns(sweeps);
    expect(runs[0]).toBe(sweeps[0]);
    expect(runs[0]!.own).toBeLessThanOrEqual(70);
    // "o" and "u" each begin when the fill reaches them, and settle together
    expect(runs[1]!.reach).toBe(sweeps[1]!.reach);
    expect(runs[2]!.reach).toBe(sweeps[2]!.reach);
    expect(runs[1]!.reach).toBeGreaterThan(0);
    expect(runs[1]!.done).toBe(runs[2]!.done);
    expect(runs[1]!.own).toBeCloseTo(1500 - runs[0]!.own);
  });

  it('keeps a silent final e out of the run before it', () => {
    const runs = vowelRuns(letterSweeps(0, 1500, boxesOf('love'), 4));
    expect(runs[1]!.done).toBeLessThan(runs[3]!.reach + 1e-9);
  });
});
