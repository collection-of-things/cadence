/**
 * LRCLIB's `lyricsfile`: a small YAML document with each line's words and
 * their times. Only the `lines` list is read, so this handles the subset
 * LRCLIB writes (block lists, maps, plain and quoted scalars) rather than
 * pulling in a YAML library.
 *
 *   lines:
 *   - text: "I been tryna call "
 *     start_ms: 27395
 *     end_ms: 28960
 *     words:
 *     - text: "I "
 *       start_ms: 27395
 *       end_ms: 27549
 */

import type { LyricLine, LyricWord } from "@cadence/protocol";

const DOUBLE_ESCAPES: Record<string, string> = {
  "0": "\0",
  a: "\x07",
  b: "\b",
  t: "\t",
  "\t": "\t",
  n: "\n",
  v: "\v",
  f: "\f",
  r: "\r",
  e: "\x1b",
  " ": " ",
  '"': '"',
  "/": "/",
  "\\": "\\",
  N: "\u0085",
  _: " ",
  L: " ",
  P: " ",
};

/**
 * Read the scalar that starts at `rows[at]` after the key. Quoted scalars may
 * run onto later rows; returns the value and the last row it used.
 */
function readScalar(first: string, rows: string[], at: number): [string, number] {
  const v = first.trim();
  const quote = v[0];
  if (quote !== "'" && quote !== '"') return [v.replace(/\s+#.*$/, ""), at];
  let out = "";
  let src = v.slice(1);
  let row = at;
  for (;;) {
    let tight = false;
    for (let i = 0; i < src.length; i++) {
      const c = src[i]!;
      if (quote === "'" && c === "'") {
        if (src[i + 1] === "'") {
          out += "'";
          i++;
          continue;
        }
        return [out, row];
      }
      if (quote === '"' && c === '"') return [out, row];
      if (quote === '"' && c === "\\") {
        const e = src[i + 1];
        if (e === undefined) {
          // An escaped line break joins the rows with nothing between.
          tight = true;
          break;
        }
        const hex = e === "x" ? 2 : e === "u" ? 4 : e === "U" ? 8 : 0;
        if (hex) {
          const cp = parseInt(src.slice(i + 2, i + 2 + hex), 16);
          out += Number.isFinite(cp) ? String.fromCodePoint(cp) : "";
          i += 1 + hex;
        } else {
          out += DOUBLE_ESCAPES[e] ?? e;
          i++;
        }
        continue;
      }
      out += c;
    }
    // Unclosed: the scalar folds onto the next row.
    row++;
    if (row >= rows.length) return [out, row - 1];
    const next = rows[row]!.trim();
    if (!next) {
      out += "\n";
      src = "";
      continue;
    }
    if (!tight) out = out.replace(/[ \t]+$/, "") + " ";
    src = next;
  }
}

type Partial = { text?: string; startMs?: number; endMs?: number };

const ms = (v: string) => {
  const n = Number(v);
  return Number.isFinite(n) && n >= 0 ? Math.round(n) : undefined;
};

function setField(target: Partial, key: string, value: string): void {
  if (key === "text") target.text = value;
  else if (key === "start_ms") {
    const n = ms(value);
    if (n !== undefined) target.startMs = n;
  } else if (key === "end_ms") {
    const n = ms(value);
    if (n !== undefined) target.endMs = n;
  }
}

/**
 * Word-timed lines from a lyricsfile, or null unless every sung line has
 * word timing (a half word-timed song would switch styles mid-way).
 */
export function parseLyricsfile(src: string): LyricLine[] | null {
  const rows = src.split(/\r?\n/);
  const lines: (Partial & { words: Partial[] })[] = [];
  let inLines = false;
  let lineIndent = -1;
  let inWords = false;
  let line: (Partial & { words: Partial[] }) | undefined;
  let word: Partial | undefined;
  for (let i = 0; i < rows.length; i++) {
    const row = rows[i]!;
    if (!row.trim() || /^\s*#/.test(row)) continue;
    if (!/^\s/.test(row) && !row.startsWith("- ")) {
      inLines = /^lines:\s*(?:#.*)?$/.test(row);
      line = undefined;
      word = undefined;
      continue;
    }
    if (!inLines) continue;
    const m = row.match(/^(\s*)(- +)?([A-Za-z_]+):(?:\s+(.*))?$/);
    if (!m) continue;
    const indent = m[1]!.length;
    const dash = m[2] !== undefined;
    const key = m[3]!;
    const [value, last] = readScalar(m[4] ?? "", rows, i);
    i = last;
    if (dash && (lineIndent < 0 || indent <= lineIndent)) {
      lineIndent = indent;
      line = { words: [] };
      lines.push(line);
      inWords = false;
      word = undefined;
    } else if (dash) {
      if (!line || !inWords) continue;
      word = {};
      line.words.push(word);
    }
    if (!line) continue;
    // A line's own keys sit two past its dash; a word's sit deeper.
    const forWord = dash ? indent > lineIndent : indent > lineIndent + 2;
    if (forWord) {
      if (word) setField(word, key, value);
    } else {
      inWords = key === "words";
      if (!inWords) word = undefined;
      setField(line, key, value);
    }
  }

  const out: LyricLine[] = [];
  for (let li = 0; li < lines.length; li++) {
    const l = lines[li]!;
    const nextLineStart = lines[li + 1]?.startMs ?? lines[li + 1]?.words[0]?.startMs;
    const words: LyricWord[] = [];
    for (let i = 0; i < l.words.length; i++) {
      const w = l.words[i]!;
      if (w.text === undefined || w.startMs === undefined) return null;
      const endMs = w.endMs ?? l.words[i + 1]?.startMs ?? l.endMs ?? nextLineStart ?? w.startMs;
      if (!w.text.trim()) {
        const prev = words[words.length - 1];
        if (prev && !/\s$/.test(prev.text)) prev.text += " ";
        continue;
      }
      let text = w.text;
      if (/^\s/.test(text)) {
        const prev = words[words.length - 1];
        if (prev && !/\s$/.test(prev.text)) prev.text += " ";
        text = text.trimStart();
      }
      words.push({ text, startMs: w.startMs, endMs: Math.max(endMs, w.startMs) });
    }
    if (!l.text?.trim() && !words.length) continue;
    if (!words.length) return null;
    out.push({
      startMs: l.startMs ?? words[0]!.startMs,
      endMs: l.endMs ?? words[words.length - 1]!.endMs,
      words,
    });
  }
  return out.length ? out : null;
}
