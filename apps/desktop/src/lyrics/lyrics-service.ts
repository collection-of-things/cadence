/**
 * Finds the best lyrics for a track across sources — pure, no Electron
 * imports. Word-timed lyrics beat line-timed ones, which beat plain text;
 * between equals the route's own provider wins, because Apple Music's
 * lyrics are timed to the exact recording being played. LRCLIB fills the
 * gaps: routes without lyrics of their own, catalog misses, and songs the
 * provider has only line timing or plain text for. NetEase is asked last,
 * only while nothing word-timed has turned up.
 */

import type { LyricLine, LyricsRequest, LyricsResult } from "@cadence/protocol";
import { parseLyricsfile } from "./lyricsfile.js";
import { fromLyricResponse, lyricUrl, searchUrl, songsFrom } from "./netease.js";

/** The route's own lyrics: raw LRC or plain text, plus word timing when it has it. */
export type ProviderLyrics = (
  route: LyricsRequest["route"],
  catalogId: string,
) => Promise<{ text: string; lines?: LyricLine[] } | undefined>;

export interface LyricsServiceDeps {
  /** Absent when no route has lyrics of its own. */
  readonly providerLyrics?: ProviderLyrics;
  readonly fetch: typeof fetch;
  /** LRCLIB asks clients to name themselves. */
  readonly userAgent: string;
  readonly log?: (line: string) => void;
}

const LRCLIB = "https://lrclib.net/api";
const LOOKUP_TIMEOUT_MS = 8_000;
/** LRCLIB's own lookup tolerance; a wider gap is usually another edit of the song. */
const DURATION_SLACK_S = 3;
const CACHE_LIMIT = 300;

interface LrclibRecord {
  trackName?: string;
  artistName?: string;
  albumName?: string;
  duration?: number;
  instrumental?: boolean;
  plainLyrics?: string | null;
  syncedLyrics?: string | null;
  hasWordSync?: boolean;
  /** YAML with each line's word timing; see lyricsfile.ts. */
  lyricsfile?: string | null;
}

/** Word-timed > line-timed > plain > nothing. */
const rank = (r: LyricsResult | null | undefined) => (!r ? 0 : r.lines?.length ? 3 : r.synced ? 2 : 1);

const isSynced = (text: string) => /^\s*\[\d+:\d{2}(?:[.:]\d{1,3})?\]/m.test(text);

/**
 * Strip what catalogs disagree on: featured artists, remaster and edition
 * tags, and punctuation. "Song (feat. X) - 2011 Remaster" -> "song".
 */
export function normalizeTitle(title: string): string {
  return title
    .toLowerCase()
    .replace(/\s*[([](?:feat|ft|with)\.?\s[^)\]]*[)\]]/g, "")
    .replace(/\s+(?:feat|ft)\.?\s.*$/g, "")
    .replace(/\s*[([][^)\]]*(?:remaster|version|edit|mix|mono|stereo|deluxe|live|explicit|clean)[^)\]]*[)\]]/g, "")
    .replace(/\s+-\s+.*(?:remaster|version|edit|mix|mono|stereo|live|explicit|clean).*$/g, "")
    .normalize("NFKD")
    .replace(/[̀-ͯ]/g, "")
    .replace(/[^\p{L}\p{N}]+/gu, " ")
    .trim();
}

const normalizeArtist = (a: string) =>
  a
    .toLowerCase()
    .normalize("NFKD")
    .replace(/[̀-ͯ]/g, "")
    .replace(/[^\p{L}\p{N}]+/gu, " ")
    .trim();

/** Split "A & B", "A, B", "A feat. B" into names. */
function artistNames(artists: string[]): string[] {
  return artists
    .flatMap((a) => a.split(/\s*(?:,|&|\bx\b|\band\b|\bfeat\.?|\bft\.?|\bwith\b)\s*/i))
    .map(normalizeArtist)
    .filter(Boolean);
}

/**
 * How far a catalog entry's length is from the request's, in seconds, or
 * null when it is another song, another artist or another edit.
 */
export function matchGap(req: LyricsRequest, title: string, artists: string[], durationS: number | undefined): number | null {
  if (normalizeTitle(title) !== normalizeTitle(req.title)) return null;
  const wanted = artistNames(req.artists);
  const got = artistNames(artists);
  if (wanted.length && !wanted.some((w) => got.includes(w))) return null;
  const gap = typeof durationS === "number" && req.durationMs > 0 ? Math.abs(durationS - req.durationMs / 1000) : 0;
  return gap > DURATION_SLACK_S ? null : gap;
}

/**
 * How well an LRCLIB record matches the request, or null when it is the
 * wrong song. Synced text and a closer duration score higher.
 */
export function scoreRecord(req: LyricsRequest, rec: LrclibRecord): number | null {
  if (!rec.syncedLyrics?.trim() && !rec.plainLyrics?.trim() && !rec.instrumental) return null;
  const gap = matchGap(req, rec.trackName ?? "", [rec.artistName ?? ""], rec.duration);
  if (gap === null) return null;
  let score = 10 - gap;
  if (rec.syncedLyrics?.trim()) score += 20;
  if (rec.syncedLyrics?.trim() && rec.hasWordSync && rec.lyricsfile && parseLyricsfile(rec.lyricsfile)) score += 10;
  if (req.album && normalizeTitle(rec.albumName ?? "") === normalizeTitle(req.album)) score += 2;
  return score;
}

function fromRecord(rec: LrclibRecord): LyricsResult | null {
  const synced = rec.syncedLyrics?.trim();
  if (synced) {
    const lines = rec.hasWordSync && rec.lyricsfile ? parseLyricsfile(rec.lyricsfile) : null;
    return { text: synced, synced: true, source: "lrclib", ...(lines ? { lines } : {}) };
  }
  const plain = rec.plainLyrics?.trim();
  if (plain) return { text: plain, synced: false, source: "lrclib" };
  if (rec.instrumental) return { text: "", synced: false, instrumental: true, source: "lrclib" };
  return null;
}

/** A transport failure, as opposed to "no lyrics": the answer is not cached. */
class LookupFailed extends Error {}

export class LyricsService {
  private readonly cache = new Map<string, Promise<LyricsResult | null>>();

  constructor(private readonly deps: LyricsServiceDeps) {}

  /** Best lyrics for a track, or null when no source has any. */
  find(req: LyricsRequest): Promise<LyricsResult | null> {
    const key = JSON.stringify([req.route, req.catalogId ?? "", req.title, req.artists, req.album ?? "", Math.round(req.durationMs / 1000)]);
    const hit = this.cache.get(key);
    if (hit) {
      // Refresh recency.
      this.cache.delete(key);
      this.cache.set(key, hit);
      return hit;
    }
    let failed = false;
    const pending = this.lookup(req, () => {
      failed = true;
    }).finally(() => {
      // Try again next time when a source could not be reached.
      if (failed) this.cache.delete(key);
    });
    this.cache.set(key, pending);
    if (this.cache.size > CACHE_LIMIT) this.cache.delete(this.cache.keys().next().value as string);
    return pending;
  }

  private async lookup(req: LyricsRequest, markFailed: () => void): Promise<LyricsResult | null> {
    const own = await this.fromProvider(req).catch((e: unknown) => {
      markFailed();
      this.deps.log?.(`provider lyrics failed: ${e instanceof Error ? e.message : String(e)}`);
      return null;
    });
    if (rank(own) === 3) return own;
    const open = await this.fromLrclib(req, markFailed).catch((e: unknown) => {
      markFailed();
      this.deps.log?.(`LRCLIB lookup failed: ${e instanceof Error ? e.message : String(e)}`);
      return null;
    });
    // On a tie the provider's lyrics are for this exact recording.
    const best = rank(open) > rank(own) ? open : own;
    if (rank(best) === 3 || best?.instrumental) return best;
    const netease = await this.fromNetease(req).catch((e: unknown) => {
      markFailed();
      this.deps.log?.(`NetEase lookup failed: ${e instanceof Error ? e.message : String(e)}`);
      return null;
    });
    return rank(netease) > rank(best) ? netease : best;
  }

  private async fromProvider(req: LyricsRequest): Promise<LyricsResult | null> {
    if (!req.catalogId || !this.deps.providerLyrics) return null;
    // Loading the provider page can stall before its own API timeouts start.
    let timer: ReturnType<typeof setTimeout> | undefined;
    const got = await Promise.race([
      this.deps.providerLyrics(req.route, req.catalogId),
      new Promise<never>((_, reject) => {
        timer = setTimeout(() => reject(new LookupFailed("provider timed out")), LOOKUP_TIMEOUT_MS);
      }),
    ]).finally(() => clearTimeout(timer));
    const text = got?.text.trim();
    if (!text) return null;
    const synced = isSynced(text);
    return { text, synced, source: "apple-music", ...(synced && got?.lines?.length ? { lines: got.lines } : {}) };
  }

  private async fromLrclib(req: LyricsRequest, markFailed: () => void): Promise<LyricsResult | null> {
    const artist = req.artists.join(", ");
    if (!req.title.trim() || !artist.trim()) return null;
    const best: { score: number; rec: LrclibRecord | null } = { score: -Infinity, rec: null };
    const consider = (rec: LrclibRecord | null) => {
      const score = rec ? scoreRecord(req, rec) : null;
      if (rec && score !== null && score > best.score) Object.assign(best, { score, rec });
    };
    const result = () => (best.rec ? fromRecord(best.rec) : null);
    const done = () => {
      const r = result();
      return rank(r) === 3 || Boolean(r?.instrumental);
    };
    // Exact lookup first: LRCLIB matches the duration within two seconds.
    if (req.durationMs > 0) {
      consider(
        await this.lrclib<LrclibRecord>("get", {
          track_name: req.title,
          artist_name: artist,
          ...(req.album ? { album_name: req.album } : {}),
          duration: String(Math.round(req.durationMs / 1000)),
        }).catch((e: unknown) => {
          markFailed();
          this.deps.log?.(`LRCLIB exact lookup failed: ${e instanceof Error ? e.message : String(e)}`);
          return null;
        }),
      );
      if (done()) return result();
    }
    // Then search: catalogs spell titles and credits differently, and another
    // upload of the same recording may carry word timing.
    try {
      for (const query of [
        { track_name: req.title, artist_name: req.artists[0] ?? artist },
        { q: `${normalizeTitle(req.title)} ${normalizeArtist(req.artists[0] ?? artist)}` },
      ]) {
        const list = await this.lrclib<LrclibRecord[]>("search", query);
        for (const rec of Array.isArray(list) ? list : []) consider(rec);
        // The looser query is only worth it while nothing synced has turned up.
        if (done() || best.rec?.syncedLyrics) break;
      }
    } catch (e) {
      // Keep what the exact lookup found; the failure still makes it retryable.
      if (!best.rec) throw e;
      markFailed();
      this.deps.log?.(`LRCLIB search failed: ${e instanceof Error ? e.message : String(e)}`);
    }
    return result();
  }

  /** NetEase's lyrics for its closest match to the request. */
  private async fromNetease(req: LyricsRequest): Promise<LyricsResult | null> {
    const artist = req.artists[0] ?? "";
    if (!req.title.trim() || !artist.trim()) return null;
    const songs = songsFrom(await this.json(searchUrl(`${normalizeTitle(req.title)} ${artist}`)));
    let best: { gap: number; id: number } | undefined;
    for (const song of songs) {
      const gap = matchGap(req, song.name, (song.artists ?? []).map((a) => a.name), song.duration === undefined ? undefined : song.duration / 1000);
      if (gap !== null && (!best || gap < best.gap)) best = { gap, id: song.id };
    }
    return best ? fromLyricResponse(await this.json(lyricUrl(best.id))) : null;
  }

  /** One LRCLIB call. Null on 404; throws LookupFailed when unreachable. */
  private lrclib<T>(path: string, params: Record<string, string>): Promise<T | null> {
    return this.json<T>(`${LRCLIB}/${path}?${new URLSearchParams(params).toString()}`);
  }

  /** One JSON GET. Null on 404; throws LookupFailed when unreachable. */
  private async json<T>(url: string): Promise<T | null> {
    let res: Response;
    try {
      res = await this.deps.fetch(url, {
        headers: { "User-Agent": this.deps.userAgent, Accept: "application/json" },
        signal: AbortSignal.timeout(LOOKUP_TIMEOUT_MS),
      });
    } catch (e) {
      throw new LookupFailed(e instanceof Error ? e.message : String(e));
    }
    if (res.status === 404) return null;
    if (!res.ok) throw new LookupFailed(`HTTP ${res.status}`);
    return (await res.json()) as T;
  }
}
