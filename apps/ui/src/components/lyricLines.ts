import type { LyricLine, LyricWord } from '@cadence/protocol';

/** A sung word or syllable, in milliseconds. Its text carries its own trailing space. */
export type Word = { start: number; end: number; text: string };
/** A lyric line; `words` (and `bg`, backing vocals) when it is timed word by word. */
export type Line = { time: number; text: string; words?: Word[]; bg?: Word[] };

const LINE_STAMP = /\[(\d+):(\d{2})(?:[.:](\d{1,3}))?\]/g;
const WORD_STAMP = /<(\d+):(\d{2})(?:[.:](\d{1,3}))?>/g;
const stampMs = (m: RegExpMatchArray) => Number(m[1]) * 60000 + Number(m[2]) * 1000 + Number((m[3] ?? '').padEnd(3, '0'));

/**
 * Words from an enhanced-LRC row body: `<00:12.00>Some<00:12.40>thing <00:12.90>`.
 * A stamp with no text after it marks where the word before it ends.
 */
function enhancedWords(body: string, shift: number): Word[] | undefined {
  const stamps = [...body.matchAll(WORD_STAMP)];
  if (!stamps.length || body.slice(0, stamps[0]!.index).trim()) return undefined;
  const words: Word[] = [];
  stamps.forEach((stamp, i) => {
    const from = (stamp.index ?? 0) + stamp[0].length;
    const next = stamps[i + 1];
    const text = body.slice(from, next?.index ?? body.length);
    const start = stampMs(stamp) - shift;
    const prev = words[words.length - 1];
    if (prev && !Number.isFinite(prev.end)) prev.end = start;
    if (text) words.push({ start, end: next ? Number.NaN : Number.POSITIVE_INFINITY, text });
  });
  // Out-of-order stamps: time the row as a whole line instead.
  if (words.some((w) => !(w.end >= w.start))) return undefined;
  return words.length ? words : undefined;
}

/**
 * Parse LRC text into timed lines. An `[offset:]` tag follows the LRC convention: positive shows lines sooner.
 * Enhanced LRC's `<mm:ss.xx>` word stamps become word timing.
 */
export function parseLyrics(raw: string): Line[] {
  const lines: Line[] = [];
  let offsetMs = 0;
  for (const row of raw.split(/\r?\n/)) {
    const off = row.match(/^\[offset:\s*([+-]?\d+)\s*\]$/i);
    if (off) { offsetMs = Number(off[1]); continue; }
    const stamps = [...row.matchAll(LINE_STAMP)];
    const body = row.replace(LINE_STAMP, '');
    const text = body.replace(WORD_STAMP, '').replace(/\s+/g, ' ').trim();
    if (!text) continue;
    // Word stamps are absolute, so a row sung at several times keeps line timing only.
    const words = stamps.length === 1 ? enhancedWords(body.trimStart(), offsetMs) : undefined;
    for (const stamp of stamps) {
      lines.push({ time: stampMs(stamp) - offsetMs, text, ...(words ? { words } : {}) });
    }
  }
  lines.sort((a, b) => a.time - b.time);
  // A last word with no closing stamp runs until the next line starts.
  lines.forEach((line, i) => {
    const last = line.words?.[line.words.length - 1];
    if (last && !Number.isFinite(last.end)) last.end = Math.max(last.start, Math.min(lines[i + 1]?.time ?? last.start + 1000, last.start + 3000));
  });
  // Every line must be word-timed, or none: a half word-timed song would switch styles mid-way.
  if (!lines.every((l) => l.words)) for (const l of lines) delete l.words;
  return lines;
}

const toWords = (words: LyricWord[]): Word[] => words.map((w) => ({ start: w.startMs, end: w.endMs, text: w.text }));

/** Lines from a source's word timing. */
export function fromTimed(timed: LyricLine[]): Line[] {
  return timed
    .map((l) => {
      const words = toWords(l.words);
      const bg = l.background?.length ? toWords(l.background) : undefined;
      const text = words.map((w) => w.text).join('').trim();
      return { time: l.startMs, text, words, ...(bg ? { bg } : {}) };
    })
    .filter((l) => l.text)
    .sort((a, b) => a.time - b.time);
}

/**
 * The line to show next. Playing on, lines are taken one a frame, so two
 * that start together (a duet, a backing line, a hitch) are each sung and
 * handed off in turn rather than one being skipped as if seeked past. A seek,
 * or the first line shown, goes straight there.
 */
export function stepLine(target: number, active: number, playing: boolean, jumped: boolean): number {
  if (!playing || jumped || active < -1 || target <= active + 1) return target;
  return active + 1;
}
