import type { RouteId } from "./index.js";

/** Where a set of lyrics came from, shown to the listener as credit. */
export type LyricsSource = "apple-music" | "lrclib" | "netease";

/** What a lyrics lookup needs to know about a track. */
export interface LyricsRequest {
  route: RouteId;
  /** The provider's catalog id, when the route has its own lyrics. */
  catalogId?: string;
  title: string;
  /** Every credited artist, lead first. */
  artists: string[];
  album?: string;
  durationMs: number;
}

/** One sung word or syllable. Its text carries its own trailing space. */
export interface LyricWord {
  text: string;
  startMs: number;
  endMs: number;
}

/** A line timed word by word. */
export interface LyricLine {
  startMs: number;
  endMs: number;
  words: LyricWord[];
  /** Backing vocals sung under the line, shown beneath it. */
  background?: LyricWord[];
}

export interface LyricsResult {
  /** LRC when synced, otherwise plain lines. Empty for an instrumental. */
  text: string;
  synced: boolean;
  /** Word-by-word timing, when the source has it. `text` still holds the lines. */
  lines?: LyricLine[];
  /** The source says the track has no vocals. */
  instrumental?: boolean;
  source: LyricsSource;
}
