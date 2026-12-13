/**
 * What the listener picked from search lately, newest first, remembered
 * between launches. Shown when the field is empty, and ranked with the
 * first keystroke before any response arrives.
 */

import { useSyncExternalStore } from 'react';
import type { CatalogEntry, RouteId } from '@cadence/protocol';

const KEY = 'cadence.search-recents.v1';
const MAX = 8;

function entryRoute(e: CatalogEntry): RouteId {
  switch (e.kind) {
    case 'song': return e.track.route;
    case 'album': return e.album.route;
    case 'playlist': return e.playlist.route;
    case 'artist': return e.artist.route;
    case 'station': return e.station.route;
  }
}

function entryKey(e: CatalogEntry): string {
  switch (e.kind) {
    case 'song': return `song:${e.track.id}`;
    case 'album': return `album:${e.album.id}`;
    case 'playlist': return `playlist:${e.playlist.id}`;
    case 'artist': return `artist:${e.artist.id}`;
    case 'station': return `station:${e.station.id}`;
  }
}

function read(): CatalogEntry[] {
  try {
    const raw = localStorage.getItem(KEY);
    const parsed: unknown = raw ? JSON.parse(raw) : [];
    return Array.isArray(parsed) ? (parsed as CatalogEntry[]) : [];
  } catch {
    return [];
  }
}

let entries: CatalogEntry[] = read();
const listeners = new Set<() => void>();

export function rememberRecent(entry: CatalogEntry) {
  const key = entryKey(entry);
  entries = [entry, ...entries.filter((e) => entryKey(e) !== key)].slice(0, MAX * 3);
  try {
    localStorage.setItem(KEY, JSON.stringify(entries));
  } catch {
    // Storage can be unavailable; recents still work for this session.
  }
  listeners.forEach((l) => l());
}

/** Recent picks on one route, newest first. */
export function recentEntries(route: RouteId | null): CatalogEntry[] {
  return route ? entries.filter((e) => entryRoute(e) === route).slice(0, MAX) : [];
}

export function useRecents(route: RouteId | null): CatalogEntry[] {
  useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => entries,
    () => entries,
  );
  return recentEntries(route);
}
