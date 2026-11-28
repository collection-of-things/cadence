import { describe, expect, it } from 'vitest';
import { HELD_MS, sungGroups } from '../components/wordSync';

const w = (text: string, start: number, end: number) => ({ text, start, end });

describe('sungGroups', () => {
  it('keeps syllables of one word together and carries the space after it', () => {
    const groups = sungGroups([w('Some', 0, 200), w('thing ', 200, 500), w('here', 500, 900)]);
    expect(groups.map((g) => g.map((u) => u.body))).toEqual([['Some', 'thing'], ['here']]);
    expect(groups[0]!.at(-1)!.space).toBe(' ');
    expect(groups.flat().map((u) => u.index)).toEqual([0, 1, 2]);
  });

  it('splits held notes into letters, by grapheme', () => {
    const units = sungGroups([w('naïve ', 0, HELD_MS), w('go', HELD_MS, HELD_MS + 300)]).flat();
    expect(units[0]!.letters).toEqual(['n', 'a', 'ï', 'v', 'e']);
    expect(units[1]!.letters).toBeUndefined();
    expect(sungGroups([w('👋🏽!', 0, 2000)])[0]![0]!.letters).toEqual(['👋🏽', '!']);
  });

  it('lets Chinese and Japanese lines break between units, which have no spaces', () => {
    const groups = sungGroups([w('夜', 0, 200), w('に', 200, 400), w('駆', 400, 600), w('ける', 600, 900)]);
    expect(groups.map((g) => g.map((u) => u.body))).toEqual([['夜'], ['に'], ['駆'], ['ける']]);
    // a Han character outside the basic plane
    expect(sungGroups([w('𠮷', 0, 200), w('a', 200, 400)])).toHaveLength(2);
    expect(sungGroups([w('a', 0, 200), w('𠮷', 200, 400)])).toHaveLength(2);
  });

  it('leaves a held single character whole', () => {
    expect(sungGroups([w('愛', 0, 3000)])[0]![0]!.letters).toBeUndefined();
  });
});
