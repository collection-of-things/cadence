/**
 * NetEase Cloud Music's lyrics: public, token-free JSON endpoints its own
 * web player uses. Besides LRC it carries `yrc`, word-by-word timing, for
 * many Western songs LRCLIB has only line timing for.
 *
 *   [27360,1290](27360,240,0)I've (27600,90,0)been (27690,360,0)tryna (28050,600,0)call
 *
 * Each line opens with its start and length in ms; each word with its own.
 * Credit rows ("作词: …") arrive as JSON objects mixed in with the lyrics.
 */

import type { LyricLine, LyricsResult, LyricWord } from "@cadence/protocol";

const API = "https://music.163.com/api";

export interface NeteaseSong {
  id: number;
  name: string;
  artists?: { name: string }[];
  album?: { name: string };
  /** Milliseconds. */
  duration?: number;
}

interface NeteaseLyricResponse {
  lrc?: { lyric?: string };
  yrc?: { lyric?: string };
  pureMusic?: boolean;
  nolyric?: boolean;
}

export const searchUrl = (query: string) =>
  `${API}/search/get?${new URLSearchParams({ s: query, type: "1", limit: "10" }).toString()}`;
export const lyricUrl = (id: number) => `${API}/song/lyric/v1?${new URLSearchParams({ id: String(id), lv: "-1", yv: "-1" }).toString()}`;

/** Songs from a search response; anything malformed is dropped. */
export function songsFrom(body: unknown): NeteaseSong[] {
  const songs = (body as { result?: { songs?: unknown } } | null)?.result?.songs;
  if (!Array.isArray(songs)) return [];
  return songs.filter((s): s is NeteaseSong => typeof s?.id === "number" && typeof s?.name === "string");
}

/** Who wrote, arranged or produced it: shown as lyrics, but not sung. */
const CREDIT =
  /^\s*(?:作词|作詞|作曲|编曲|編曲|制作人|製作人|监制|監製|混音|母带|母帶|和声|和聲|录音|錄音|吉他|贝斯|鼓|键盘|弦乐|出品|发行|企划|统筹|词|曲|Lyrics|Lyricist|Composer|Composed|Written|Producer|Produced|Arranger|Arranged|Mixed|Mastered)[^:：]{0,20}[:：]/i;
/** NetEase's stand-in text for an instrumental. */
const PURE_MUSIC = /纯音乐，请欣赏|純音樂，請欣賞/;

const isCredit = (text: string) => CREDIT.test(text);
const isSynced = (text: string) => /^\s*\[\d+:\d{2}(?:[.:]\d{1,3})?\]/m.test(text);

/** NetEase's LRC without the JSON credit rows and credit lines. */
export function cleanLrc(src: string): string {
  return src
    .split(/\r?\n/)
    .filter((row) => {
      const t = row.trim();
      if (!t || t.startsWith("{")) return false;
      return !isCredit(t.replace(/^(?:\[[^\]]*\])+/, ""));
    })
    .join("\n")
    .trim();
}

/** Word-timed lines from `yrc`, or null unless every sung line has words. */
export function parseYrc(src: string): LyricLine[] | null {
  const out: LyricLine[] = [];
  let offsetMs = 0;
  for (const row of src.split(/\r?\n/)) {
    const off = row.trim().match(/^\[offset:\s*([+-]?\d+)\s*\]$/i);
    if (off) {
      offsetMs = Number(off[1]) || 0;
      continue;
    }
    const head = row.match(/^\[(\d+),(\d+)\]/);
    if (!head) continue;
    const body = row.slice(head[0].length);
    if (!body.trim() || isCredit(body)) continue;
    const stamps = [...body.matchAll(/\((\d+),(\d+),\d+\)/g)];
    // Text before the first stamp would be untimed.
    if (!stamps.length || body.slice(0, stamps[0]!.index).trim()) return null;
    const words: LyricWord[] = [];
    stamps.forEach((m, i) => {
      // A word runs to the next stamp, so "(oh)" stays one word.
      const rawText = body.slice(m.index + m[0].length, stamps[i + 1]?.index ?? body.length);
      if (!rawText) return;
      if (!rawText.trim()) {
        const prev = words[words.length - 1];
        if (prev && !/\s$/.test(prev.text)) prev.text += " ";
        return;
      }
      let text = rawText;
      if (/^\s/.test(text)) {
        const prev = words[words.length - 1];
        if (prev && !/\s$/.test(prev.text)) prev.text += " ";
        text = text.trimStart();
      }
      const startMs = Math.max(0, Number(m[1]) - offsetMs);
      const length = Math.max(0, Number(m[2]));
      words.push({ text, startMs, endMs: startMs + length });
    });
    const line = words.map((w) => w.text).join("");
    if (!line.trim() || isCredit(line)) continue;
    const startMs = Math.max(0, Number(head[1]) - offsetMs);
    const length = Math.max(0, Number(head[2]));
    out.push({ startMs, endMs: startMs + length, words });
  }
  return out.length ? out : null;
}

const stamp = (ms: number) => {
  const cs = Math.round(ms / 10);
  const m = Math.floor(cs / 6000);
  const s = ((cs % 6000) / 100).toFixed(2).padStart(5, "0");
  return `[${String(m).padStart(2, "0")}:${s}]`;
};

/** The lyrics a lyric response holds, best form first. */
export function fromLyricResponse(body: unknown): LyricsResult | null {
  const res = (body ?? {}) as NeteaseLyricResponse;
  const lrc = cleanLrc(res.lrc?.lyric ?? "");
  if (res.pureMusic || PURE_MUSIC.test(lrc)) return { text: "", synced: false, instrumental: true, source: "netease" };
  const lines = res.yrc?.lyric ? parseYrc(res.yrc.lyric) : null;
  const lrcSynced = isSynced(lrc);
  // Without synced LRC alongside, the word lines supply the line times.
  const text = lrc && (lrcSynced || !lines) ? lrc : (lines ?? []).map((l) => stamp(l.startMs) + l.words.map((w) => w.text).join("").trim()).join("\n");
  if (!text) return null;
  if (!lines && !lrcSynced) return { text, synced: false, source: "netease" };
  return { text, synced: true, source: "netease", ...(lines ? { lines } : {}) };
}
