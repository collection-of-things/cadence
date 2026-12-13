/**
 * Relevance ranking for catalog search. Pure functions: no React, no IPC.
 *
 * Order comes from relevance, never from a fixed type order. Every entity
 * gets one score, how well its name matches the query multiplied by how
 * prominent the provider ranked it, and sections are ordered by their best
 * entity. The best entity overall is the top hit.
 */

import type { CatalogEntry, CatalogEntryKind } from '@cadence/protocol';

/** One searchable entity, flattened from a CatalogEntry. */
export interface SearchItem {
  entry: CatalogEntry;
  /** Stable across responses: `${kind}:${id}`. */
  key: string;
  kind: CatalogEntryKind;
  /** The name a person would type. */
  name: string;
  /** Artist for songs and albums, curator for playlists. */
  secondary: string;
  /** Album for songs. */
  tertiary: string;
  /**
   * 0..1, how highly the provider ranked it: its place in the provider's top
   * results, else its place within its type. Stands in for popularity, which
   * the catalog doesn't expose.
   */
  prominence: number;
}

export function itemOf(entry: CatalogEntry, prominence: number): SearchItem {
  switch (entry.kind) {
    case 'song': {
      const { track } = entry;
      return { entry, key: `song:${track.id}`, kind: 'song', name: track.title, secondary: track.artists.map((a) => a.name).join(', '), tertiary: track.album ?? '', prominence };
    }
    case 'album':
      return { entry, key: `album:${entry.album.id}`, kind: 'album', name: entry.album.title, secondary: entry.album.subtitle ?? '', tertiary: '', prominence };
    case 'playlist':
      return { entry, key: `playlist:${entry.playlist.id}`, kind: 'playlist', name: entry.playlist.title, secondary: entry.playlist.subtitle ?? '', tertiary: '', prominence };
    case 'artist':
      return { entry, key: `artist:${entry.artist.id}`, kind: 'artist', name: entry.artist.name, secondary: '', tertiary: '', prominence };
    case 'station':
      return { entry, key: `station:${entry.station.id}`, kind: 'station', name: entry.station.name, secondary: '', tertiary: '', prominence };
  }
}

// --- normalising --------------------------------------------------------------

/** One char, folded for matching: lower case, no accents, punctuation as a space. */
function foldChar(c: string): string {
  const f = c.normalize('NFKD').replace(/[̀-ͯ]/g, '').toLowerCase();
  return /^[\p{L}\p{N}]+$/u.test(f) ? f : ' ';
}

/**
 * Folds text for matching: case, accents and punctuation don't count, so
 * "bjork" finds "Björk" and "ac dc" finds "AC/DC". A name that is all
 * punctuation ("!!!") keeps its characters, or it could never be found.
 */
export function normalize(text: string): string {
  let out = '';
  for (const c of text) out += foldChar(c);
  out = out.replace(/\s+/g, ' ').trim();
  return out || text.trim().toLowerCase();
}

interface Prepared { name: string; nameWords: string[]; joined: string; other: string[] }

/** Scripts written without spaces between words: a match can start anywhere. */
const UNSPACED = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}\p{Script=Thai}\p{Script=Lao}\p{Script=Khmer}\p{Script=Myanmar}]/u;

/** Each field's words, plus the field with its spaces removed ("AC/DC" -> "acdc"). */
function wordsOf(text: string): string[] {
  const n = normalize(text);
  if (!text.trim()) return [];
  const words = n.split(' ');
  return words.length > 1 ? [...words, words.join('')] : words;
}
const prepared = new WeakMap<SearchItem, Prepared>();
function prep(item: SearchItem): Prepared {
  let p = prepared.get(item);
  if (!p) {
    const name = normalize(item.name);
    p = {
      name,
      nameWords: name.split(' '),
      // "acdc" should still find "AC/DC".
      joined: name.replace(/ /g, ''),
      other: [...wordsOf(item.secondary), ...wordsOf(item.tertiary)],
    };
    prepared.set(item, p);
  }
  return p;
}

/**
 * True when `token` is within one edit of the start of `word` (a typo). Only
 * for words of five letters or more, and the first letter must match: below
 * that, one edit turns "brat" into "beat" and "nights" into "lights".
 */
function nearPrefix(token: string, word: string): boolean {
  if (token.length < 5 || token[0] !== word[0]) return false;
  for (const len of [token.length - 1, token.length, token.length + 1]) {
    const w = word.slice(0, len);
    if (Math.abs(w.length - token.length) > 1) continue;
    // Edit distance where swapping two neighbouring letters ("beatels") is one edit.
    let before: number[] = [];
    let prev = Array.from({ length: w.length + 1 }, (_, i) => i);
    for (let i = 1; i <= token.length; i++) {
      const cur = [i];
      for (let j = 1; j <= w.length; j++) {
        let d = Math.min(prev[j]! + 1, cur[j - 1]! + 1, prev[j - 1]! + (token[i - 1] === w[j - 1] ? 0 : 1));
        if (i > 1 && j > 1 && token[i - 1] === w[j - 2] && token[i - 2] === w[j - 1]) d = Math.min(d, before[j - 2]! + 1);
        cur.push(d);
      }
      before = prev;
      prev = cur;
    }
    if (prev[w.length]! <= 1) return true;
  }
  return false;
}

// --- scoring ------------------------------------------------------------------

/** People mostly search for artists by name; stations rarely. A nudge, not a rule. */
const KIND_BIAS: Record<CatalogEntryKind, number> = { artist: 0.06, song: 0.03, album: 0.02, playlist: 0, station: -0.03 };

/** How well the name matches, 0 when it doesn't. */
function matchStrength(q: string, tokens: string[], p: Prepared): number {
  const pre = (t: string) => (w: string) => w.startsWith(t);
  if (p.name === q || p.joined === q.replace(/ /g, '')) return 1;
  if (p.name.startsWith(q) || (q.length > 1 && p.joined.startsWith(q.replace(/ /g, '')))) {
    return 0.86 + 0.08 * (q.length / p.name.length);
  }
  if (tokens.every((t) => p.nameWords.some(pre(t)))) return 0.72;
  if ((q.length > 2 || UNSPACED.test(q)) && p.name.includes(q)) return 0.5;
  const all = [...p.nameWords, ...p.other];
  const everywhere = tokens.every((t) => all.some(pre(t)));
  if (everywhere && tokens.some((t) => p.nameWords.some(pre(t)))) return 0.62; // "weeknd blinding"
  if (everywhere) return 0.34; // only the artist or album matched: their songs, lower down
  // "taylr": a typo counts only against the name itself, never the artist or
  // album, so a misspelt word can't drag in a whole discography.
  const typo = (t: string) => p.nameWords.some((w) => nearPrefix(t, w));
  if (tokens.some(typo) && tokens.every((t) => all.some(pre(t)) || typo(t))) return 0.42;
  return 0;
}

export function score(q: string, tokens: string[], item: SearchItem): number {
  const m = matchStrength(q, tokens, prep(item));
  if (!m) return 0;
  return m * (0.6 + 0.4 * item.prominence) + KIND_BIAS[item.kind] * m;
}

export interface Scored { item: SearchItem; score: number }

export function rank(query: string, items: Iterable<SearchItem>): Scored[] {
  if (!query.trim()) return [];
  const q = normalize(query);
  const tokens = q.split(' ');
  const out: Scored[] = [];
  for (const item of items) {
    const s = score(q, tokens, item);
    if (s > 0) out.push({ item, score: s });
  }
  // Ties keep the provider's order.
  return out.sort((a, b) => b.score - a.score || b.item.prominence - a.item.prominence);
}

// --- grouping -----------------------------------------------------------------

export const KIND_TITLE: Record<CatalogEntryKind, string> = {
  song: 'Songs', artist: 'Artists', album: 'Albums', playlist: 'Playlists', station: 'Radio',
};
export const KIND_LABEL: Record<CatalogEntryKind, string> = {
  song: 'Song', artist: 'Artist', album: 'Album', playlist: 'Playlist', station: 'Station',
};

export interface RankedSection { kind: CatalogEntryKind; title: string; items: Scored[]; best: number }

const PER_KIND = 10;
/** Below this, nothing stands out enough to be called the top hit. */
const TOP_HIT_MIN = 0.42;

/** One section per kind, ordered by each section's best score. */
export function group(all: Scored[]): RankedSection[] {
  const byKind = new Map<CatalogEntryKind, Scored[]>();
  for (const s of all) {
    const list = byKind.get(s.item.kind) ?? [];
    if (list.length < PER_KIND) list.push(s);
    byKind.set(s.item.kind, list);
  }
  return [...byKind]
    .map(([kind, items]) => ({ kind, title: KIND_TITLE[kind], items, best: items[0]!.score }))
    .sort((a, b) => b.best - a.best);
}

export function topHit(all: Scored[]): Scored | null {
  const first = all[0];
  return first && first.score >= TOP_HIT_MIN ? first : null;
}

/** Splits `text` into matched and unmatched runs for `query`, accent- and case-blind, at word starts. */
export function highlight(text: string, query: string): { text: string; hit: boolean }[] {
  const tokens = normalize(query).split(' ').filter(Boolean);
  if (!tokens.length) return [{ text, hit: false }];
  const chars = [...text];
  const folded = chars.map(foldChar);
  const hit = new Array<boolean>(chars.length).fill(false);
  for (const t of tokens) {
    // Unspaced scripts match anywhere, so mark every occurrence.
    if (UNSPACED.test(t)) {
      const joined = folded.join('');
      // Where each char's folded form starts in `joined`, since one char can fold to two ("ﬁ").
      const starts: number[] = [];
      folded.reduce((at, f) => (starts.push(at), at + f.length), 0);
      for (let at = joined.indexOf(t); at >= 0; at = joined.indexOf(t, at + 1)) {
        const end = at + t.length;
        starts.forEach((start, x) => { if (start >= at && start < end) hit[x] = true; });
      }
      continue;
    }
    for (let i = 0; i < chars.length; i++) {
      if (folded[i] === ' ' || (i > 0 && folded[i - 1] !== ' ')) continue;
      let j = i;
      let built = '';
      while (j < chars.length && built.length < t.length && folded[j] !== ' ') built += folded[j++];
      if (built.startsWith(t)) for (let x = i; x < j; x++) hit[x] = true;
    }
  }
  const runs: { text: string; hit: boolean }[] = [];
  chars.forEach((c, i) => {
    const last = runs[runs.length - 1];
    if (last && last.hit === hit[i]) last.text += c;
    else runs.push({ text: c, hit: hit[i]! });
  });
  return runs;
}
