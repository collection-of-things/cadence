import { describe, expect, it } from 'vitest';
import { pairKern } from '../components/kern';
import { CONSONANT_MS, holdWeight, isVowel, letterSweeps, lyricDurationMs, looksEnglish, silentEWord, opensPhrase, ordered, REST, soundOf, sungGroups, SungLine, swellPoses } from '../components/wordSync';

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
    // The entire ending glides smoothly into the hold, with a single release.
    expect(win[2]!.reach).toBeGreaterThan(win[1]!.reach);
    expect(win.at(-1)!.done).toBeGreaterThan(500);
    expect(win.at(-1)!.done).toBeLessThan(750);
    expect(win.every(s => s.sustain?.end === 2000)).toBe(true);
    // An unheld word (<= 700ms) keeps its full natural sweep without premature compression.
    const unheld = letterSweeps(0, 600, night, 4);
    expect(unheld.at(-1)!.done).toBeCloseTo(600);
    expect(unheld.every(s => !s.sustain)).toBe(true);
    // Even on a compressed sweep the mask doesn't spill ahead of the edge.
    expect(win[2]!.from).toBeGreaterThanOrEqual(win[2]!.reach - 90 - 1e-9);
    expect(win[1]!.to).toBeLessThanOrEqual(win[1]!.done + 90 + 1e-9);
    // the consonant before the held vowel lights in its own 70ms, not across the vowel
    expect(win[0]!.done - win[0]!.reach).toBeCloseTo(CONSONANT_MS);
    // a quick syllable keeps every letter's even share: nothing to hold
    const quick = letterSweeps(0, 200, night, 4);
    expect(quick.map((x) => x.own).every((t) => t < CONSONANT_MS)).toBe(true);
  });

  it('does not stall on the vowel and then rush through a wide ending', () => {
    const widths = [10, 6, 12, 10, 8];
    const boxes = [...'night'].map((ch, i) => ({
      x: widths.slice(0, i).reduce((sum, n) => sum + n, 0), width: widths[i]!, sound: soundOf(ch, i === 0),
    }));
    for (const duration of [450, 600, 700, 820, 1100, 2000]) {
      const sweeps = letterSweeps(0, duration, boxes, 4);
      const pace = sweeps.slice(1).map((s, i) => (s.done - s.reach) / widths[i + 1]!);
      expect(Math.max(...pace)).toBeLessThanOrEqual(2 * Math.min(...pace) + 1e-6);
      if (duration <= 700) expect(sweeps.at(-1)!.done).toBeCloseTo(duration);
    }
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
  it('never puts two different poses at the same moment, avoids vertical stretching, and never snaps on short holds', () => {
    for (let held = 160; held <= 2000; held += 5) {
      const { frames, peak } = swellPoses(1000, 1000 + held);
      for (let i = 1; i < frames.length; i++) {
        expect(frames[i]!.at).toBeGreaterThan(frames[i - 1]!.at);
      }
      // Even short sustains bloom smoothly rather than collapsing to a 1ms snap.
      expect(peak - 1000).toBeGreaterThanOrEqual(Math.min(220, held * 0.45));
      for (const k of frames) expect(String(k.transform)).not.toContain('scaleY(');
      // a mark riding beside it keeps its height but never grows
      for (const k of swellPoses(1000, 1000 + held, false).frames) {
        expect(String(k.transform)).not.toContain('scaleY(');
        expect(String(k.transform)).not.toMatch(/scale\((?!1\))/);
      }
      // the swell is gone (back on the ordinary lift) soon after the voice moves on
      expect(frames.at(-1)!.transform).toBe('translateY(0em) scale(1)');
      if (held >= 480) expect(frames.at(-1)!.at).toBeLessThanOrEqual(1000 + held + 200);
    }
    // Kerning-preserving horizontal shift and wave-carried entry stay monotonic and return to rest.
    const shifted = swellPoses(1000, 2000, true, 1, 0.5, 860);
    expect(shifted.begin).toBe(860);
    expect(shifted.frames[0]!.at).toBe(860);
    expect(String(shifted.frames[1]!.transform)).toMatch(/translateX\([\d.]+em\) scale\(1\.045\)/);
    expect(shifted.frames.at(-1)!.transform).toBe('translateY(0em) translateX(0em) scale(1)');
  });
});

describe('sustained endings', () => {
  function phrase(text: string, duration = 1500, english = true) {
    return letterSweeps(0, duration, [...text].map((ch, i) => ({
      x: i * 10, width: 10, sound: soundOf(ch, i === 0), silentE: ch === 'e', y: ch === 'y',
    })), 4, { english, word: text });
  }

  it('keeps the prefix steady and the whole ending together, including its consonants', () => {
    for (const [text, suffix] of [['cheerleader', 'der'], ['addicted', 'ted'], ['wanted', 'ted'],
      ['you', 'you'], ['loved', 'loved'], ['times', 'times'], ['fair!', 'fair!']] as const) {
      const sweeps = phrase(text, 1800);
      const held = sweeps.slice(-suffix.length);
      expect(sweeps.slice(0, -suffix.length).every(s => !s.sustain)).toBe(true);
      expect(held[0]!.sustain?.amount).toBeGreaterThan(0);
      expect(held.every(s => s.sustain === held[0]!.sustain)).toBe(true);
      expect(held[0]!.sustain!.end).toBe(1800);
      for (const s of held) {
        if (s.sound !== 'silent') expect(s.reach).toBeLessThanOrEqual(s.sustain!.start + 1e-6);
      }
    }
  });

  it('keeps the silky rolling wave across a mildly held word like "hearts"', () => {
    const sweeps = phrase('hearts', 870);
    // Mid-word (~494ms), the edge is still gliding through the word rather than finished early.
    expect(sweeps.at(-1)!.done).toBeGreaterThan(720);
    expect(sweeps[3]!.reach).toBeGreaterThan(450);
  });

  it('shares stress across vowel pairs and preserves pronounced inflections', () => {
    expect(phrase('need', 960)[1]!.sustain!.amount).toBeCloseTo(phrase('but', 960)[1]!.sustain!.amount);
    expect(phrase('kisses')[4]!.sound).toBe('vowel');
    expect(phrase('times', 1500, false)[3]!.sound).toBe('vowel');
    expect(phrase('loved')[3]!.sound).toBe('consonant');
    expect(isVowel('й', false)).toBe(false);
    expect(isVowel('и', false)).toBe(true);
  });

  it('never guesses a stress for punctuation, unmodelled syllables or short calls', () => {
    for (const text of ['…', '愛してる', '사랑해', '!!!']) {
      expect(phrase(text).every(s => !s.sustain)).toBe(true);
    }
    expect(phrase('night', 350).every(s => !s.sustain)).toBe(true);
    expect(sungGroups([w('明日も晴れるかな', 0, 3000)])[0]![0]!.wrap).toBe(true);
  });

  it('keeps the order of the visual sweep across the transition into a hold', () => {
    for (const text of ['night', 'two', 'forever', 'time', '“echo!”', 'sky']) {
      for (const duration of [0, 7, 310, 699, 701, 950, 1400, 4093]) {
        const sweeps = phrase(text, duration);
        sweeps.forEach((s, i) => {
          if (i) expect(s.reach).toBeGreaterThanOrEqual(sweeps[i - 1]!.reach);
          expect(s.to).toBeGreaterThanOrEqual(s.from);
          expect(s.frames.every(k => Number.isFinite(k.offset ?? 0))).toBe(true);
        });
      }
    }
  });
});

describe('SungLine motion, glow, reduced motion and release', () => {
  interface RecordedAnim {
    target: MockEl;
    frames: Keyframe[];
    options: KeyframeAnimationOptions;
    playState: AnimationPlayState;
    currentTime: number;
    playbackRate: number;
    startTime: number | null;
    id: string;
    cancelled: boolean;
    pause(): void;
    persist(): void;
    cancel(): void;
  }

  interface MockEl {
    dataset: Record<string, string | undefined>;
    classList: { add(...c: string[]): void; remove(...c: string[]): void; has(c: string): boolean };
    offsetLeft: number;
    offsetWidth: number;
    children: MockEl[];
    attrs: Set<string>;
    anims: RecordedAnim[];
    hasAttribute(name: string): boolean;
    querySelectorAll(sel: string): MockEl[];
    getAnimations(): RecordedAnim[];
    animate(frames: Keyframe[], options?: KeyframeAnimationOptions): RecordedAnim;
  }

  function makeEl(opts: { text?: string; left?: number; width?: number; attrs?: string[]; children?: MockEl[]; letter?: boolean } = {}): MockEl {
    const classes = new Set<string>();
    const attrs = new Set(opts.attrs ?? []);
    const anims: RecordedAnim[] = [];
    const el: MockEl = {
      dataset: {
        ...(opts.text !== undefined ? { t: opts.text } : {}),
        ...(opts.letter ? { c: '' } : {}),
      },
      classList: {
        add: (...c) => c.forEach((x) => classes.add(x)),
        remove: (...c) => c.forEach((x) => classes.delete(x)),
        has: (c) => classes.has(c),
      },
      offsetLeft: opts.left ?? 0,
      offsetWidth: opts.width ?? 16,
      children: opts.children ?? [],
      attrs,
      anims,
      hasAttribute: (name) => attrs.has(name),
      querySelectorAll(sel: string) {
        if (sel === '[data-w]') return el.children;
        if (sel === '[data-c]') return el.children.filter((c) => c.dataset.c !== undefined);
        return el.children.flatMap((u) => (u.children.length ? u.children : [u]));
      },
      getAnimations() {
        return [...anims, ...el.children.flatMap((c) => c.getAnimations())];
      },
      animate(frames, options = {}) {
        const rec: RecordedAnim = {
          target: el,
          frames,
          options,
          playState: 'running',
          currentTime: 0,
          playbackRate: 1,
          _startTime: 0 as number | null,
          get startTime() { return this._startTime; },
          set startTime(v: number | null) {
            this._startTime = v;
            if (v !== null) {
              rec.playState = 'running';
              rec.currentTime = Number(document.timeline.currentTime ?? 0) - v;
            }
          },
          id: '',
          cancelled: false,
          pause() { rec.playState = 'paused'; },
          persist() {},
          cancel() { rec.cancelled = true; rec.playState = 'idle'; },
        } as RecordedAnim & { _startTime: number | null };
        anims.push(rec);
        return rec;
      },
    };
    return el;
  }

  function buildLine(words: { text: string; start: number; end: number }[]) {
    let x = 0;
    const units = words.map((word) => {
      const body = word.text.trimEnd();
      const letters = [...body];
      if (letters.length === 1) {
        const unit = makeEl({ text: body, left: x, width: 16 });
        x += 24;
        return unit;
      }
      const chs = letters.map((ch) => {
        const c = makeEl({ text: ch, left: x, width: 16, letter: true });
        x += 16;
        return c;
      });
      x += 8;
      return makeEl({ children: chs });
    });
    return makeEl({ children: units });
  }

  function withDom<T>(fn: () => T): T {
    const prevStyle = globalThis.getComputedStyle;
    const prevDoc = globalThis.document;
    globalThis.getComputedStyle = (() => ({
      fontSize: '32px',
      transform: 'matrix(1.04, 0, 0, 1.04, 0, -5)',
      opacity: '0.4',
      getPropertyValue: (prop: string) => (prop === '--t-lyric' ? '810ms' : prop === '--lyric-edge' ? '0.45' : prop === '--lyric-bleed' ? '0.1' : ''),
    })) as unknown as typeof getComputedStyle;
    globalThis.document = { timeline: { currentTime: 0 } } as unknown as Document;
    try {
      return fn();
    } finally {
      globalThis.getComputedStyle = prevStyle;
      globalThis.document = prevDoc;
    }
  }

  it('keeps silky wave lift, restrained glow, and wave-carried uniform swell across held endings', () => {
    withDom(() => {
      const words = [w('Her ', 0, 260), w('love,', 260, 1660)];
      const line = buildLine(words);
      const delivery = new Map([[words[0]!, { speed: 1, accent: 0 }], [words[1]!, { speed: 0, accent: 0.9 }]]);
      const sung = new SungLine(line as unknown as HTMLElement, words, false, undefined, true, delivery);

      const anims = line.getAnimations();
      // Even at speed = 1, letter lifts stay >= 240ms so neighbours overlap as a wave.
      const rapidLifts = line.children[0]!.children.flatMap((c) => c.anims.filter((a) => !a.options.pseudoElement && a.options.composite !== 'add'));
      expect(rapidLifts.every((a) => Number(a.options.duration) >= 240)).toBe(true);

      // Glow stays subtle and legible (no washed-out 0.9+ glare).
      const glowMax = Math.max(
        ...anims
          .filter((a) => a.options.pseudoElement === '::before')
          .flatMap((a) => a.frames.map((f) => Number(f.opacity ?? 0))),
      );
      expect(glowMax).toBeLessThanOrEqual(0.55);

      // Held "love," enters swell progressively left-to-right, converges on one shared crest,
      // uses uniform scale (no scaleY), and shifts comma without scaling it.
      const loveLetters = line.children[1]!.children;
      const swells = loveLetters.map((c) => c.anims.find((a) => !a.options.pseudoElement && a.options.composite === 'add')!);
      expect(swells.every(Boolean)).toBe(true);
      const delays = swells.slice(0, 4).map((a) => Number(a.options.delay));
      for (let i = 1; i < delays.length; i++) expect(delays[i]!).toBeGreaterThanOrEqual(delays[i - 1]!);
      const peaks = swells.map((a) => Number(a.options.delay) + Number(a.options.duration) * Number(a.frames[1]!.offset));
      for (const p of peaks) expect(p).toBeCloseTo(peaks[0]!, 3);
      for (const a of swells) {
        for (const f of a.frames) expect(String(f.transform)).not.toContain('scaleY(');
      }
      // Punctuation "," rides the horizontal shift without scaling.
      expect(String(swells[4]!.frames[1]!.transform)).toMatch(/translateX\([\d.]+em\) scale\(1\)/);

      sung.release(false);
    });
  });

  it('adds subtle vertical buoyancy on accented non-held words and obeys reduced motion', () => {
    withDom(() => {
      const words = [w('glow', 0, 520)];
      const delivery = new Map([[words[0]!, { speed: 0, accent: 0.9 }]]);
      const line = buildLine(words);
      const sung = new SungLine(line as unknown as HTMLElement, words, false, 0, true, delivery);
      const floats = line.children[0]!.children.map((c) => c.anims.find((a) => !a.options.pseudoElement && a.options.composite === 'add'));
      expect(floats.every(Boolean)).toBe(true);
      for (const a of floats) {
        expect(String(a!.frames[1]!.transform)).toMatch(/^translateY\(-0\.0\d+em\)$/);
      }
      sung.release(false);

      // Reduced motion: only step fills on ::after, no movement or glow.
      const reducedLine = buildLine(words);
      const reducedSung = new SungLine(reducedLine as unknown as HTMLElement, words, true, 0, true, delivery);
      const reducedAnims = reducedLine.getAnimations();
      expect(reducedAnims.length).toBeGreaterThan(0);
      expect(reducedAnims.every((a) => a.options.pseudoElement === '::after' && a.options.easing === 'steps(1, jump-start)')).toBe(true);
      reducedSung.release(false);
    });
  });

  it('keeps the fill, lift and glow on one timeline through corrections, pauses and seeks', () => {
    withDom(() => {
      const words = [w('night', 1000, 2600)];
      const line = buildLine(words);
      const sung = new SungLine(line as unknown as HTMLElement, words, false);
      const tracks = line.getAnimations();
      expect(tracks.length).toBeGreaterThan(10);
      for (const position of [1040, 1042, 1150]) {
        sung.sync(position, true);
        for (const a of tracks) {
          expect(a.startTime).toBe(1000 - position);
          expect(a.playbackRate).toBe(1);
        }
      }
      sung.sync(1150, false);
      expect(tracks.every(a => a.playState === 'paused' && a.currentTime === 150)).toBe(true);
      sung.sync(1150, true);
      expect(tracks.every(a => a.playState === 'running')).toBe(true);
      sung.sync(1005, true, true);
      expect(tracks.every(a => a.currentTime === 5)).toBe(true);
      sung.release(false);
    });
  });

  it('hands off smoothly on release(true) without duplicating work and cancels cleanly on release(false)', () => {
    withDom(() => {
      const words = [w('night', 0, 1600)];
      const line = buildLine(words);
      const sung = new SungLine(line as unknown as HTMLElement, words, false, undefined, true);
      sung.sync(200, true, true);
      const before = new Set(line.getAnimations());
      sung.release(true);
      expect(sung.releasing).toBe(true);
      expect(line.classList.has('leaving')).toBe(true);
      // Running ::after sweeps keep the same pace during handoff.
      const runningAfter = [...before].filter((x) => x.options.pseudoElement === '::after' && x.playState === 'running');
      expect(runningAfter.length).toBeGreaterThan(0);
      for (const a of runningAfter) expect(a.playbackRate).toBe(1);
      // Second animated release is a no-op (no duplicate animations).
      const afterFirstRelease = line.getAnimations().length;
      expect(afterFirstRelease).toBeGreaterThan(before.size);
      sung.release(true);
      expect(line.getAnimations().length).toBe(afterFirstRelease);
      // Takeover animations head cleanly to REST / opacity 0.
      const added = line.getAnimations().filter((a) => !before.has(a));
      const moveOut = added.filter((a) => !a.options.pseudoElement);
      expect(moveOut.length).toBeGreaterThan(0);
      expect(moveOut.every((a) => a.frames.at(-1)!.transform === REST)).toBe(true);

      // Seek cancellation cuts immediately and clears classes.
      sung.release(false);
      expect(sung.releasing).toBe(false);
      expect(line.classList.has('sing')).toBe(false);
      expect(line.classList.has('leaving')).toBe(false);
      expect(line.getAnimations().every((a) => a.cancelled)).toBe(true);
    });
  });
});
