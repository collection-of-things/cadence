/**
 * Search that answers on the keystroke's own frame.
 *
 * - Every keystroke re-ranks a local pool at once: every entity any earlier
 *   response returned, plus recent picks. "tay" -> "tayl" re-ranks the "tay"
 *   results immediately, before any request.
 * - The request goes out ~40ms later (enough to coalesce key repeat, too
 *   short to feel) and lands in a cache keyed by route and normalised query,
 *   so Backspace and retyping are instant too.
 * - Once a response arrives, its own matches and ranking win. A late response
 *   to another query can seed suggestions but cannot reorder this page.
 */

import { useEffect, useMemo, useSyncExternalStore } from 'react';
import { SEARCH_TOP_SECTION_ID, type CatalogPage, type RouteId } from '@cadence/protocol';
import { routeState } from '../routes';
import { useUi } from '../hooks';
import { api } from '../session';
import { cleanIpcError } from '../ipcError';
import { group, itemOf, normalize, rank, score, topHit, type RankedSection, type Scored, type SearchItem } from './rank';
import { recentEntries } from './recents';

const CACHE_MAX = 64;
const POOL_MAX = 2000;
const FETCH_DELAY_MS = 40;
const PAGE_LIMIT = 10;

interface RouteState {
  /** Normalised query -> the ranked response for this query. */
  cache: Map<string, Scored[]>;
  /** Every entity seen, by key, newest last. */
  pool: Map<string, SearchItem>;
  inflight: Set<string>;
  /** Failed queries: why, and the text to send again. */
  errors: Map<string, { message: string; text: string }>;
}

const routes = new Map<RouteId, RouteState>();
let version = 0;
const listeners = new Set<() => void>();
const notify = () => {
  version++;
  listeners.forEach((l) => l());
};

function stateFor(route: RouteId): RouteState {
  let s = routes.get(route);
  if (!s) {
    s = { cache: new Map(), pool: new Map(), inflight: new Set(), errors: new Map() };
    routes.set(route, s);
  }
  return s;
}

/** The provider's ranking as 0..1 prominence: its top results first, then each type's own order. */
export function itemsOfPage(page: CatalogPage): SearchItem[] {
  const byKey = new Map<string, SearchItem>();
  const add = (item: SearchItem) => {
    const had = byKey.get(item.key);
    if (!had || had.prominence < item.prominence) byKey.set(item.key, item);
  };
  for (const section of page.sections) {
    const n = Math.max(section.entries.length, 1);
    const isTop = section.id === SEARCH_TOP_SECTION_ID;
    section.entries.forEach((entry, i) => add(itemOf(entry, isTop ? 1 - 0.5 * (i / n) : 0.5 - 0.4 * (i / n))));
  }
  return [...byKey.values()];
}

/** Keep the provider's cross-type choices in order, including aliases and
 * songs by the requested artist whose titles do not contain the query. */
export function rankResponse(q: string, items: SearchItem[]): Scored[] {
  const tokens = q.split(' ');
  return items.map((item) => ({
    item,
    score: item.prominence > 0.5
      ? 1 + item.prominence
      : Math.max(score(q, tokens, item), item.prominence * 0.6),
  })).sort((a, b) => b.score - a.score);
}

function remember(state: RouteState, q: string, items: SearchItem[]) {
  state.cache.delete(q);
  state.cache.set(q, rankResponse(q, items));
  if (state.cache.size > CACHE_MAX) state.cache.delete(state.cache.keys().next().value!);
  for (const item of items) {
    state.pool.delete(item.key);
    state.pool.set(item.key, item);
  }
  while (state.pool.size > POOL_MAX) state.pool.delete(state.pool.keys().next().value!);
}

function fetchQuery(route: RouteId, q: string, text: string) {
  const state = stateFor(route);
  if (state.cache.has(q) || state.inflight.has(q) || !api.catalog) return;
  state.inflight.add(q);
  if (state.errors.delete(q)) notify();
  api.catalog
    .query(route, { kind: 'search', text, limit: PAGE_LIMIT })
    // Stale responses are cached too: Backspace lands on them.
    .then((page) => remember(state, q, itemsOfPage(page)))
    .catch((e: unknown) => {
      state.errors.set(q, { message: cleanIpcError(e), text });
      if (state.errors.size > CACHE_MAX) state.errors.delete(state.errors.keys().next().value!);
    })
    .finally(() => {
      state.inflight.delete(q);
      notify();
    });
}

/** True when a failure means signing in, which retrying won't fix. */
export function needsSignIn(message: string | null): boolean {
  return message !== null && /sign\s?in|authoriz|unauth|\b40[13]\b/i.test(message);
}

/** Sends every failed query again, except the ones waiting on a sign-in. */
function retryFailed() {
  for (const [route, state] of routes) {
    for (const [q, { message, text }] of state.errors) {
      if (!needsSignIn(message)) fetchQuery(route, q, text);
    }
  }
  notify();
}

// Searches that failed while offline go again when the connection returns.
if (typeof window !== 'undefined') window.addEventListener('online', retryFailed);

const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => listeners.delete(l);
};

export interface SearchResults {
  /** The normalised query these results answer ('' when there is none). */
  query: string;
  all: Scored[];
  /** The one entity the query most likely means, when one stands out. */
  top: Scored | null;
  sections: RankedSection[];
  /** True once the response for this exact query is in (or failed). */
  settled: boolean;
  /** Why the request for this query failed, if it did. */
  error: string | null;
  /** Sends this query again after a failure. */
  retry(): void;
}

/** Ranked results for `text`, available on the same frame as the keystroke. */
export function useInstantSearch(route: RouteId | null, text: string): SearchResults {
  const authorization = useUi((s) => routeState(s, route));
  const trimmed = text.trim();
  const q = trimmed ? normalize(trimmed) : '';
  const v = useSyncExternalStore(subscribe, () => version, () => version);

  useEffect(() => {
    if (!route || !q) return;
    const t = setTimeout(() => fetchQuery(route, q, trimmed), FETCH_DELAY_MS);
    return () => clearTimeout(t);
    // `trimmed` only changes with `q` in ways the provider doesn't care about.
  }, [route, q, authorization]);

  return useMemo(() => {
    if (!route || !q) return { query: q, all: [], top: null, sections: [], settled: true, error: null, retry: () => {} };
    const state = stateFor(route);
    // Recent picks are known before any request, so they answer the first keystroke.
    const recents = recentEntries(route).map((e) => itemOf(e, 0.3));
    const error = state.errors.get(q)?.message ?? null;
    const all = error ? [] : state.cache.get(q) ?? rank(trimmed, [...recents.filter((r) => !state.pool.has(r.key)), ...state.pool.values()]);
    const retry = () => {
      fetchQuery(route, q, trimmed);
      notify();
    };
    return { query: q, all, top: topHit(all), sections: group(all), settled: state.cache.has(q) || error !== null, error, retry };
    // `v` bumps whenever a response lands.
  }, [route, q, v]);
}

/** Test seam: forget every cached response and learnt entity. */
export function resetInstantSearch() {
  routes.clear();
  notify();
}
