import type { LyricLine, LyricWord, LyricsSource } from '@cadence/protocol';

/** A sung word or syllable, in milliseconds. Its text carries its own trailing space. */
export type Word = {
  start: number;
  end: number;
  text: string;
  /** Original end when the sweep was shortened. An inferred rest is not a known breath. */
  sourceEnd?: number;
};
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

/**
 * Some LRCLIB files use the next onset for every word end, including
 * pauses. A long gap then holds the last vowel until just before the next
 * onset. Only infer a shorter sweep for those continuous transcriptions.
 * Keep every onset and leave independently timed endings alone.
 */
function trimPadding(lines: Line[]) {
  const words = lines.flatMap(line => line.words ?? []);
  const transitions = words.slice(1).filter((w, i) => w.start === words[i]!.end).length;
  const continuous = words.length >= 4 && transitions >= (words.length - 1) * 0.85;
  const labels = words.map(w => labelOf(w.text));
  const shorten = (w: Word, duration: number) => {
    const end = w.start + Math.round(duration);
    if (end < w.end) {
      w.sourceEnd = w.end;
      w.end = end;
    }
  };
  let index = 0;
  for (const [lineIndex, line] of lines.entries()) {
    const row = line.words ?? [];
    const pace = endingPace(row);
    const phrases = phraseEndings(row, lines[lineIndex + 1]?.time);
    for (const w of row) {
      const i = index++;
      const next = words[i + 1];
      const label = labels[i]!;
      if (!label || (next && next.start < w.end)) continue;
      const repeated = label === labels[i - 1] || label === labels[i + 1];
      const last = w === row.at(-1);
      const gap = next ? next.start - w.end : Infinity;
      const length = [...label].length;
      const phrase = phrases.get(w);
      const duration = w.end - w.start;
      if (duration < 60 && next && next.start - w.start >= 90) {
        w.end = w.start + 90;
        continue;
      }
      if (phrase !== undefined && !repeated) {
        const beats = vowelGroups(label);
        if (beats === 1) shorten(w, phrase * wordWeight(length));
        else if (beats === 2 && duration >= phrase * 2.5) shorten(w, phrase * 2);
        continue;
      }
      if (last && pace !== undefined && !repeated && (!next || gap <= 250)) {
        // Leave room for real holds in slow passages. In faster ones,
        // ease toward the estimate instead of jumping at a cutoff.
        if (pace >= 320) continue;
        const weight = Math.max(wordWeight(length), vowelGroups(label) * 0.85);
        const estimate = Math.max(160, pace * weight);
        const excess = duration - estimate;
        if (excess > 0) {
          const knee = estimate * 0.42;
          const limit = estimate + knee * (1 - Math.exp(-excess / knee));
          const blend = Math.min(1, (320 - pace) / 65);
          shorten(w, duration + (limit - duration) * blend);
        }
        continue;
      }
      if (!continuous || gap > 80 || (!repeated && !last)) continue;
      const budget = Math.min(1100, (repeated ? 160 : 300) + 65 * length);
      const excess = w.end - w.start - budget;
      if (excess > 0) shorten(w, budget + 100 * (1 - Math.exp(-excess / 100)));
    }
  }
}

// Letter count matters less than delivery speed. Give a long word a little
// more time without assuming twice as many letters take twice as long.
export const wordWeight = (length: number) => 0.7 + 0.075 * Math.min(length, 10);

// A conservative lower bound for how many sounds a longer word needs.
// Don't infer interior rests in scripts where this count is meaningless.
const vowelGroups = (label: string) => {
  if (!/^[a-z]+$/.test(label)) return 0;
  return Math.max(1, label.replace(/[^aeiouy]e$/, '').match(/[aeiouy]+/g)?.length ?? 0);
};

// A run of short phrases can alternate quick attacks with much longer
// intervals that include the rest. Require another similar pair nearby so
// an isolated sustained vowel doesn't get mistaken for a pause.
function phraseEndings(row: Word[], nextLine?: number): Map<Word, number> {
  const endings = new Map<Word, number>();
  let previous: { index: number; duration: number; attack: number } | undefined;
  for (let i = 1; i < row.length; i++) {
    const before = row[i - 1]!;
    const word = row[i]!;
    if (before.end !== word.start) {
      previous = undefined;
      continue;
    }
    const attack = before.end - before.start;
    const duration = word.end - word.start;
    if (attack < 80 || attack > 400 || duration < Math.max(480, attack * 1.6) || duration > 1200) continue;
    // Interior ends must be inferred from the next onset. Allow only a
    // small timestamp rounding gap at a line break.
    const next = row[i + 1];
    if (next ? word.end !== next.start : nextLine === undefined || Math.abs(nextLine - word.end) > 80) continue;
    if (previous && i - previous.index <= 4 && Math.abs(previous.duration - duration) <= 200) {
      const pace = Math.max(175, Math.min(250, Math.min(previous.attack, attack) * 1.15));
      endings.set(row[previous.index]!, pace);
      endings.set(word, pace);
    }
    previous = { index: i, duration, attack };
  }
  return endings;
}

function endingPace(row: Word[]): number | undefined {
  const samples: number[] = [];
  for (let i = row.length - 2; i >= 0 && samples.length < 6; i--) {
    const w = row[i]!;
    if (w.end !== row[i + 1]!.start) break;
    const length = [...labelOf(w.text)].length;
    if (length && w.end > w.start) samples.push((w.end - w.start) / wordWeight(length));
  }
  if (samples.length < 3) return;
  samples.sort((a, b) => a - b);
  const middle = Math.floor(samples.length / 2);
  return (samples[middle]! + samples[samples.length - 1 - middle]!) / 2;
}

const labelOf = (text: string) => text.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');

/**
 * LRCLIB sometimes has one LRC timestamp per call but groups or skips calls
 * in the word file. Use the finer transcript only for a matching refrain.
 * Keep rows short without scrolling the entire view on every beat.
 */
function alignRepeats(lines: Line[], raw: string): Line[] {
  const cues = parseLyrics(raw);
  const result: Line[] = [];
  const refrain = (line?: Line) => {
    const words = line?.words;
    if (!words || words.length < 3 || line?.bg) return;
    const label = labelOf(words[0]!.text);
    if (label && words.every(w => labelOf(w.text) === label)) return label;
  };
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]!;
    const label = refrain(line);
    // A second voice can continue the refrain during a different lead line.
    const backing = !label && !line.bg && refrain(lines[i - 1]);
    const target = label || (backing && backing === refrain(lines[i + 1]) ? backing : undefined);
    if (!target) {
      result.push(line);
      continue;
    }
    const first = i;
    while (label && refrain(lines[i + 1]) === label) i++;
    const block = lines.slice(first, i + 1);
    const original = block.flatMap(l => l.words!);
    const end = Math.min(original.at(-1)!.end, lines[i + 1]?.time ?? Infinity);
    const calls: { time: number; parts: string[] }[] = [];
    const lower = Math.max(line.time - 200, (lines[first - 1]?.time ?? -Infinity) + 1);
    // Adjacent blocks share the same boundary so no call is used twice.
    const upper = lines[i + 1] ? Math.min(end, lines[i + 1]!.time - 200) : end;
    for (const cue of cues) {
      if (cue.time < lower || cue.time >= upper) continue;
      const parts = cue.text.split(/\s+/);
      if (!parts.every(p => labelOf(p) === target)) continue;
      if (cue.time !== calls.at(-1)?.time) calls.push({ time: cue.time, parts });
    }
    const count = calls.reduce((n, c) => n + c.parts.length, 0);
    const last = calls.at(-1);
    if (!last || calls.length < 3 || Math.abs(calls[0]!.time - line.time) > 200 ||
        end - last.time > 1500 || (label ? count <= original.length : calls[0]!.time !== line.time)) {
      result.push(...block);
      continue;
    }
    const words = calls.flatMap(({ time, parts }, j) => {
      // When a single cue contains two calls, only the first onset is known.
      const span = (calls[j + 1]?.time ?? end) - time;
      const at = (k: number) => time + Math.round(span * k / parts.length);
      return parts.map((part, k) => ({ text: part + ' ', start: at(k), end: at(k + 1) }));
    });
    if (!label) {
      result.push({ ...line, bg: words });
      continue;
    }
    const size = Math.ceil(words.length / Math.ceil(words.length / 8));
    for (let j = 0; j < words.length; j += size) {
      const row = words.slice(j, j + size);
      result.push({ time: row[0]!.start, text: row.map(w => w.text).join('').trim(), words: row });
    }
  }
  return result;
}

/** Lines from a source's word timing. */
export function fromTimed(timed: LyricLine[], source?: LyricsSource, raw?: string): Line[] {
  const lines = timed
    .map((l) => {
      const words = toWords(l.words);
      const bg = l.background?.length ? toWords(l.background) : undefined;
      const text = words.map((w) => w.text).join('').trim();
      return { time: l.startMs, text, words, ...(bg ? { bg } : {}) };
    })
    .filter((l) => l.text)
    .sort((a, b) => a.time - b.time);
  if (source === 'lrclib') {
    const aligned = raw ? alignRepeats(lines, raw) : lines;
    trimPadding(aligned);
    return aligned;
  }
  return lines;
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
