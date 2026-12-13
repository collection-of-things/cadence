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
