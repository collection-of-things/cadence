import { describe, expect, it } from 'vitest';
import { fromTimed, parseLyrics, stepLine } from '../components/lyricLines';

describe('parseLyrics', () => {
  it('keeps untimed text before the first word stamp', () => {
    expect(parseLyrics('[00:01.00]Hello <00:01.50>world')).toEqual([{ time: 1000, text: 'Hello world' }]);
  });

  it('reads plain LRC as line timing', () => {
    expect(parseLyrics('[00:01.50]One\n[00:04.00]Two')).toEqual([
      { time: 1500, text: 'One' },
      { time: 4000, text: 'Two' },
    ]);
  });

  it('reads enhanced LRC word stamps', () => {
    const lines = parseLyrics('[00:01.00]<00:01.00>Some<00:01.40>thing <00:01.90>here <00:02.50>\n[00:05.00]<00:05.00>Next <00:05.60>line');
    expect(lines[0]).toEqual({
      time: 1000,
      text: 'Something here',
      words: [
        { start: 1000, end: 1400, text: 'Some' },
        { start: 1400, end: 1900, text: 'thing ' },
        { start: 1900, end: 2500, text: 'here ' },
      ],
    });
    // No closing stamp: the last word runs until the next line (at most three
    // seconds), or a second when it ends the song.
    expect(lines[1]?.words?.[1]).toEqual({ start: 5600, end: 6600, text: 'line' });
    const held = parseLyrics('[00:01.00]<00:01.00>Hold\n[00:09.00]<00:09.00>Later')[0]?.words?.[0];
    expect(held).toEqual({ start: 1000, end: 4000, text: 'Hold' });
  });

  it('times a row with out-of-order word stamps as a whole line', () => {
    expect(parseLyrics('[00:01.00]<00:02.00>Back<00:01.50>wards <00:03.00>')).toEqual([{ time: 1000, text: 'Backwards' }]);
  });

  it('applies the [offset:] tag to word times too', () => {
    const [line] = parseLyrics('[offset:500]\n[00:01.00]<00:01.00>Hi <00:01.50>');
    expect(line?.time).toBe(500);
    expect(line?.words?.[0]).toEqual({ start: 500, end: 1000, text: 'Hi ' });
  });

  it('drops word timing unless every line has it', () => {
    const lines = parseLyrics('[00:01.00]<00:01.00>Timed <00:01.50>\n[00:03.00]Untimed');
    expect(lines.every((l) => l.words === undefined)).toBe(true);
  });
});

describe('fromTimed', () => {
  it('builds lines from a source’s word timing', () => {
    const lines = fromTimed([
      {
        startMs: 4200,
        endMs: 6000,
        words: [
          { text: "I'm ", startMs: 4200, endMs: 4500 },
          { text: 'here', startMs: 4500, endMs: 5000 },
        ],
        background: [{ text: '(here)', startMs: 5000, endMs: 6000 }],
      },
    ]);
    expect(lines).toEqual([
      {
        time: 4200,
        text: "I'm here",
        words: [
          { start: 4200, end: 4500, text: "I'm " },
          { start: 4500, end: 5000, text: 'here' },
        ],
        bg: [{ start: 5000, end: 6000, text: '(here)' }],
      },
    ]);
  });
});

describe('stepLine', () => {
  it('takes lines one a frame while playing on, so two that start together are both sung', () => {
    // lines 3 and 4 start at the same time: from 2, the next frame shows 3, then 4
    expect(stepLine(4, 2, true, false)).toBe(3);
    expect(stepLine(4, 3, true, false)).toBe(4);
  });
  it('goes straight there on a seek, when paused, or for the first line', () => {
    expect(stepLine(9, 2, true, true)).toBe(9);
    expect(stepLine(9, 2, false, false)).toBe(9);
    expect(stepLine(5, -2, true, false)).toBe(5);
    expect(stepLine(1, 4, true, false)).toBe(1);
  });
});

describe('word timing that includes the rest before the next onset', () => {
  const calls = [23610, 24587, 26401, 30030, 32522, 33270];
  const repeated = calls.slice(1).map((endMs, i) => ({
    startMs: calls[i]!, endMs, text: i === 2 ? 'Call, ' : 'call ',
  }));
  const row = { startMs: calls[0]!, endMs: calls.at(-1)!, words: repeated };

  it('finishes repeated calls before long gaps without moving any attack', () => {
    const words = fromTimed([row], 'lrclib')[0]!.words!;
    expect(words.map(w => w.start)).toEqual(calls.slice(0, -1));
    expect(words[2]!.end - words[2]!.start).toBeLessThan(600);
    expect(repeated[2]!.endMs).toBe(30030);
    expect(words.at(-1)!.end).toBe(row.endMs);
  });

  it('leaves rapid calls, separate end stamps and other sources alone', () => {
    for (const source of ['apple-music', 'netease'] as const) {
      expect(fromTimed([row], source)[0]!.words![2]!.end).toBe(30030);
    }
    const words = repeated.map((w, i) => i === 2 ? { ...w, endMs: 29000 } : w);
    expect(fromTimed([{ ...row, words }], 'lrclib')[0]!.words![2]!.end).toBe(29000);
    const quick = repeated.map((w, i) => ({ ...w, startMs: i * 100, endMs: (i + 1) * 100 }));
    expect(fromTimed([{ startMs: 0, endMs: 500, words: quick }], 'lrclib')[0]!.words!.map(w => w.end))
      .toEqual([100, 200, 300, 400, 500]);
  });

  it('leaves a rest after a padded line ending, preserving the next line and backing voice', () => {
    const words = ['one ', 'two ', 'three ', 'stop'].map((text, i) =>
      ({ text, startMs: i * 200, endMs: i === 3 ? 2200 : (i + 1) * 200 }));
    const lines = fromTimed([
      { startMs: 0, endMs: 2200, words, background: [words[3]!] },
      { startMs: 2200, endMs: 2500, words: [{ text: 'next', startMs: 2200, endMs: 2500 }] },
    ], 'lrclib');
    expect(lines[0]!.words![3]!.end).toBeLessThan(1350);
    expect(lines[0]!.bg![0]!.end).toBe(2200);
    expect(lines[1]!.time).toBe(2200);
  });
});

describe('LRCLIB refrain alignment', () => {
  const row = (startMs: number, endMs: number, texts: string[]) => {
    const at = (i: number) => startMs + Math.round((endMs - startMs) * i / texts.length);
    return { startMs, endMs, words: texts.map((text, i) => ({ text, startMs: at(i), endMs: at(i + 1) })) };
  };
  const calls = row(14640, 19120, Array(8).fill('go '));
  const raw = [14600, 15080, 15530, 16000, 16420, 16900, 17340, 17780, 18130]
    .map(t => '[00:' + (t / 1000).toFixed(2) + ']Go').join('\n');

  it('recovers missing attacks and groups them into readable rows', () => {
    const aligned = fromTimed([calls], 'lrclib', raw);
    expect(aligned.map(l => l.time)).toEqual([14600, 16900]);
    expect(aligned.flatMap(l => l.words!.map(w => w.start)))
      .toEqual([14600, 15080, 15530, 16000, 16420, 16900, 17340, 17780, 18130]);
  });

  it('keeps the word file when cues are sparse, unrelated, or from another source', () => {
    const before = fromTimed([calls], 'lrclib');
    expect(fromTimed([calls], 'lrclib', raw.replaceAll('Go', 'No'))).toEqual(before);
    expect(fromTimed([calls], 'lrclib', raw.split('\n').slice(1).join('\n'))).toEqual(before);
    expect(fromTimed([calls], 'apple-music', raw)).toEqual(fromTimed([calls]));
  });

  it('keeps overlapping lead words and times the repeated backing voice separately', () => {
    const middle = row(2000, 4000, ['a ', 'different ', 'line']);
    const lines = fromTimed([row(0, 2000, Array(3).fill('go ')), middle, row(4000, 6000, Array(3).fill('go '))],
      'lrclib', '[00:02.00]Go\n[00:02.00](a)\n[00:02.50]Go\n[00:03.00]Go, go');
    expect(lines[1]!.text).toBe('a different line');
    expect(lines[1]!.bg?.map(w => w.start)).toEqual([2000, 2500, 3000, 3500]);
  });
});

describe('line-ending delivery speed', () => {
  const verse = (pace: number, tail: number, gap: number) => {
    const words = ['one ', 'more ', 'quick ', 'step ', 'back'].map((text, i) => ({
      text, startMs: i * pace, endMs: i * pace + (i === 4 ? tail : pace),
    }));
    const endMs = words[4]!.endMs;
    const startMs = endMs + gap;
    return [{ startMs: 0, endMs, words },
      { startMs, endMs: startMs + 300, words: [{ startMs, endMs: startMs + 300, text: 'next' }] }];
  };

  it('follows quick words even across a small row gap or at the end of a track', () => {
    for (const rows of [verse(200, 1640, 120), verse(200, 1640, 0).slice(0, 1)]) {
      const last = fromTimed(rows, 'lrclib')[0]!.words!.at(-1)!;
      expect(last.start).toBe(800);
      expect(last.end - last.start).toBeLessThan(300);
    }
  });

  it('keeps a slow delivery, independently timed rest, and provider end stamps', () => {
    expect(fromTimed(verse(500, 600, 0), 'lrclib')[0]!.words!.at(-1)!.end).toBe(2600);
    expect(fromTimed(verse(200, 1600, 900), 'lrclib')[0]!.words!.at(-1)!.end).toBe(2400);
    expect(fromTimed(verse(200, 1600, 0), 'apple-music')[0]!.words!.at(-1)!.end).toBe(2400);
  });
});

describe('pauses inside a line', () => {
  const bursts = (times: number[]) => ({
    startMs: times[0]!,
    endMs: times.at(-1)!,
    words: times.slice(1).map((endMs, i) => ({
      startMs: times[i]!, endMs, text: ['one ', 'step ', 'two ', 'steps ', 'go ', 'back ', 'a ', 'beat'][i]!,
    })),
  });

  it('finishes short phrases inside the rest without advancing the next attack', () => {
    const row = bursts([113860, 114200, 114860, 115020, 115680, 115880, 116560, 116760, 117340]);
    const next = bursts([117370, 117587]);
    const words = fromTimed([row, next], 'lrclib')[0]!.words!;
    expect(words.map(w => w.start)).toEqual(row.words.map(w => w.startMs));
    for (const [i, w] of words.entries()) {
      if (i % 2) expect(w.end - w.start).toBeLessThan(300);
      else expect(w.end).toBe(row.words[i]!.endMs);
    }
    expect(fromTimed([row, next], 'apple-music')[0]!.words![1]!.end).toBe(114860);
  });

  it('preserves isolated holds, explicit gaps and slow sustained words', () => {
    const row = bursts([0, 200, 860, 1060, 1720, 1910]);
    row.words[1]!.endMs = 720;
    expect(fromTimed([row], 'lrclib')[0]!.words!.map(w => w.end)).toEqual([200, 720, 1060, 1720, 1910]);
    const slow = bursts([0, 500, 1160, 1670, 2320, 2820]);
    expect(fromTimed([slow], 'lrclib')[0]!.words!.map(w => w.end)).toEqual([500, 1160, 1670, 2320, 2820]);
  });
});

it('protects slow sustains and long words inside a fast phrase', () => {
  const row = (durations: number[], words: string[]) => {
    let endMs = 0;
    const timed = durations.map((ms, i) => {
      const startMs = endMs;
      endMs += ms;
      return { text: words[i]! + ' ', startMs, endMs };
    });
    return fromTimed([{ startMs: 0, endMs, words: timed }], 'lrclib')[0]!.words!;
  };
  const slow = row([500, 500, 500, 2400], ['slow', 'and', 'stay', 'here']);
  expect(slow.at(-1)!.end).toBe(3900);
  const quick = row([190, 680, 210, 630, 200], ['a', 'celebration', 'a', 'melody', 'now']);
  expect(quick[1]!.end).toBe(870);
  expect(quick[3]!.end).toBe(1710);
});
