/**
 * The search panel that hangs from the top bar's field: search happens in
 * place, over whatever page is showing.
 *
 * Colour comes from the music: the top hit is washed in its cover's colour
 * with a Play button in that colour, and the row under the keyboard or
 * pointer takes a faint tint of its own artwork. The field widens into the
 * panel, so they read as one sheet of glass (search.css).
 */

import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import type { ArtworkRef, CatalogEntry, RouteId } from '@cadence/protocol';
import { extractPalette, type Rgb } from '../../palette';
import { useUi } from '../../hooks';
import { routeLabel } from '../../routes';
import { session } from '../../session';
import { AlbumsIcon, ArtistIcon, NoteIcon, PlayIcon, RadioIcon, SearchIcon, SongIcon } from '../../icons';
import { NowBars } from '../TrackRow';
import { Cover } from '../Shelf';
import { highlight, itemOf, KIND_LABEL, type SearchItem } from '../../search/rank';
import { needsSignIn as failedOnSignIn, type SearchResults } from '../../search/instantSearch';
import './search.css';

export const SEARCH_LIST_ID = 'search-results';
/** Rows per type in the panel; the top hit's type gets one more. */
const ROWS = { song: 3, artist: 2, album: 2, playlist: 2, station: 1 } as const;

const KIND_ICON: Record<SearchItem['kind'], (p: { size?: number }) => ReactNode> = {
  song: SongIcon, artist: ArtistIcon, album: AlbumsIcon, playlist: NoteIcon, station: RadioIcon,
};

export type PanelRow = { kind: 'item'; item: SearchItem; top?: boolean } | { kind: 'all' };
export const rowKey = (row: PanelRow) => row.kind === 'all' ? 'all' : row.item.key;

/** Keep a deliberate choice when the catalog replaces the local suggestions.
 * If it disappeared, offer all results instead of playing another song. */
export function selectedIndex(rows: PanelRow[], key: string | undefined): number {
  if (!key) return 0;
  const index = rows.findIndex((row) => rowKey(row) === key);
  return index < 0 ? Math.max(0, rows.findIndex((row) => row.kind === 'all')) : index;
}

interface Group { kind: SearchItem['kind'] | 'top'; title: string; rows: PanelRow[] }

/** The panel's groups for a query: the top hit, then a few rows per type in relevance order. */
export function panelGroups(results: SearchResults): Group[] {
  if (!results.query) return [];
  const groups: Group[] = [];
  const top = results.top?.item;
  if (top) groups.push({ kind: 'top', title: 'Top Hit', rows: [{ kind: 'item', item: top, top: true }] });
  for (const s of results.sections) {
    const items = s.items.filter((x) => x.item.key !== top?.key).slice(0, ROWS[s.kind] + (top?.kind === s.kind ? 1 : 0));
    if (items.length) groups.push({ kind: s.kind, title: s.title, rows: items.map((x) => ({ kind: 'item', item: x.item })) });
  }
  return groups;
}

/** Every row in keyboard order. */
export function panelRows(results: SearchResults, recents: CatalogEntry[]): PanelRow[] {
  if (!results.query) return recents.map((e) => ({ kind: 'item', item: itemOf(e, 0) }));
  const rows = panelGroups(results).flatMap((g) => g.rows);
  return results.all.length ? [...rows, { kind: 'all' }] : rows;
}

export function artOf(entry: CatalogEntry): ArtworkRef | undefined {
  switch (entry.kind) {
    case 'song': return entry.track.artwork;
    case 'album': return entry.album.artwork;
    case 'playlist': return entry.playlist.artwork;
    case 'artist': return entry.artist.artwork;
    case 'station': return entry.station.artwork;
  }
}

/** The line under a result's name. */
export function subOf(item: SearchItem): string {
  const e = item.entry;
  switch (e.kind) {
    case 'song': return [item.secondary, item.tertiary].filter(Boolean).join(' · ');
    case 'album': return [item.secondary, e.album.year].filter(Boolean).join(' · ');
    case 'playlist': return item.secondary;
    // The genre tells apart artists who share a name.
    case 'artist': return e.artist.genre ?? '';
    case 'station': return e.station.subtitle ?? '';
  }
}

export function Highlight({ text, query }: { text: string; query: string }) {
  return <>{highlight(text, query).map((r, i) => (r.hit ? <mark key={i} className="search-hit">{r.text}</mark> : <span key={i}>{r.text}</span>))}</>;
}

/**
 * Text that may be cut off: it keeps its own reading direction (Arabic,
 * Hebrew) and shows the whole text on hover when it doesn't fit.
 */
export function Fit({ className, text, children }: { className: string; text: string; children?: ReactNode }) {
  return (
    <span
      className={className}
      dir="auto"
      onPointerEnter={(e) => {
        const el = e.currentTarget;
        el.title = el.scrollWidth > el.clientWidth ? text : '';
      }}
    >
      {children ?? text}
    </span>
  );
}

export function Thumb({ item, size }: { item: SearchItem; size: number }) {
  return (
    <span className={`search-thumb ${item.kind === 'artist' ? 'is-round' : ''}`} style={{ width: size, height: size }}>
      <Cover art={artOf(item.entry)} eager />
    </span>
  );
}

/** For covers with no colour to take (white, black, grey) or none at all. */
const NEUTRAL: Rgb = [128, 130, 138];

/** The cover's leading colour, and a legible ink for anything drawn on it. */
export function useTint(item: SearchItem): CSSProperties {
  const url = artOf(item.entry)?.url;
  const [[r, g, b], setRgb] = useState<Rgb>(NEUTRAL);
  useEffect(() => {
    let live = true;
    if (!url) {
      setRgb(NEUTRAL);
      return;
    }
    void extractPalette(url).then((palette) => {
      if (live) setRgb(palette?.[0] ?? NEUTRAL);
    });
    return () => {
      live = false;
    };
  }, [url]);
  const linear = (v: number) => v <= 10 ? v / 3294.6 : ((v / 255 + 0.055) / 1.055) ** 2.4;
  const light = 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b) > 0.19;
  return { '--tint': `rgb(${r} ${g} ${b})`, '--tint-ink': light ? 'rgb(10 12 24)' : '#fff' } as CSSProperties;
}

function usePlaying(item: SearchItem): boolean {
  const currentId = useUi((s) => s.snapshot.current?.track.id);
  const playing = useUi((s) => s.snapshot.status === 'playing');
  return playing && item.entry.kind === 'song' && currentId === item.entry.track.id;
}

interface RowProps {
  item: SearchItem;
  index: number;
  active: boolean;
  query: string;
  onActive(i: number): void;
  onTake(row: PanelRow, play?: boolean): void;
}

function optionProps({ index, active, onActive, onTake }: RowProps, row: PanelRow) {
  return {
    id: `${SEARCH_LIST_ID}-${index}`,
    role: 'option' as const,
    'aria-selected': active,
    onPointerMove: () => { if (!active) onActive(index); },
    onClick: () => onTake(row),
  };
}

function TopRow(props: RowProps) {
  const { item, active, query, onTake } = props;
  const sub = subOf(item);
  return (
    <div {...optionProps(props, { kind: 'item', item, top: true })} className={`search-top ${active ? 'is-active' : ''}`} style={useTint(item)}>
      <Thumb item={item} size={64} />
      <span className="search-top-text">
        <span className="search-eyebrow">{KIND_LABEL[item.kind]}</span>
        <Fit className="search-top-name" text={item.name}><Highlight text={item.name} query={query} /></Fit>
        {sub && <Fit className="search-sub" text={sub} />}
      </span>
      <button
        className="search-play"
        aria-label={`Play ${item.name}`}
        tabIndex={-1}
        onClick={(e) => { e.stopPropagation(); onTake({ kind: 'item', item }, true); }}
      >
        <PlayIcon size={18} />
      </button>
    </div>
  );
}

function ItemRow(props: RowProps) {
  const { item, active, query } = props;
  const playing = usePlaying(item);
  const sub = subOf(item);
  // Artists say what they are, then their genre: "Artist · Grunge".
  const line = item.kind === 'artist' ? [KIND_LABEL.artist, sub].filter(Boolean).join(' · ') : sub || KIND_LABEL[item.kind];
  const plays = item.kind === 'song' || item.kind === 'station';
  return (
    <div {...optionProps(props, { kind: 'item', item })} className={`search-row ${active ? 'is-active' : ''}`} style={useTint(item)}>
      <Thumb item={item} size={36} />
      <span className="search-text">
        <Fit className="search-name" text={item.name}><Highlight text={item.name} query={query} /></Fit>
        <Fit className="search-sub" text={line} />
      </span>
      {playing && <NowBars playing />}
      {active && <span className="search-enter" aria-hidden="true">{plays ? 'Play' : 'Open'}<span className="kbd">↩</span></span>}
    </div>
  );
}

function RecentTile(props: RowProps) {
  const { item, active } = props;
  return (
    <div {...optionProps(props, { kind: 'item', item })} className={`search-tile ${active ? 'is-active' : ''}`} style={useTint(item)}>
      <Thumb item={item} size={72} />
      <span className="search-tile-name" dir="auto" title={item.name}>{item.name}</span>
      <span className="search-tile-kind">{KIND_LABEL[item.kind]}</span>
    </div>
  );
}

const isMac = typeof navigator !== 'undefined' && navigator.userAgent.includes('Mac');

export function SearchPanel({ open, route, text, results, recents, active, selected, onActive, onTake }: {
  open: boolean;
  /** What the field shows, for messages that quote it. */
  text: string;
  route: RouteId;
  results: SearchResults;
  recents: CatalogEntry[];
  selected: PanelRow | undefined;
  active: number;
  onActive(i: number): void;
  onTake(row: PanelRow, play?: boolean): void;
}) {
  const listRef = useRef<HTMLDivElement>(null);
  // Keep the keyboard row in view inside the panel's own scroll.
  useEffect(() => {
    if (!open) return;
    listRef.current?.querySelector(`#${SEARCH_LIST_ID}-${active}`)?.scrollIntoView({ block: 'nearest' });
  }, [active, open, results.query, results.settled]);

  const { query } = results;
  const kind = selected?.kind === 'item' ? selected.item.kind : undefined;
  const plays = kind === 'song' || kind === 'station';
  const groups = panelGroups(results);
  let n = 0;
  const base = (item: SearchItem) => {
    const index = n++;
    return { item, index, active: index === active, query, onActive, onTake };
  };
  const needsSignIn = failedOnSignIn(results.error);
  const offline = typeof navigator !== 'undefined' && !navigator.onLine;

  return (
    <div className="search-pop" data-open={open ? '' : undefined} inert={!open} onPointerDown={(e) => e.preventDefault()}>
      <div className="search-list" ref={listRef} id={SEARCH_LIST_ID} role="listbox" aria-label={query ? `Results for ${query}` : 'Recent searches'}>
        <div className="search-scroll">
          {!query && recents.length > 0 && (
            <div className="search-group" role="group" aria-label="Recent">
              <div className="search-group-title">Recent</div>
              <div className="search-tiles">
                {recents.map((e) => {
                  const item = itemOf(e, 0);
                  return <RecentTile key={item.key} {...base(item)} />;
                })}
              </div>
            </div>
          )}
          {!query && recents.length === 0 && (
            <div className="search-empty">
              <strong>Search {routeLabel(route)}</strong>
              <span>Songs, artists, albums, playlists and radio.</span>
            </div>
          )}
          {query && groups.map((g) => {
            const Icon = g.kind === 'top' ? null : KIND_ICON[g.kind];
            return (
              <div className="search-group" key={g.title} role="group" aria-label={g.title}>
                {Icon && <div className="search-group-title"><Icon size={13} />{g.title}</div>}
                {g.rows.map((row) => (row.kind === 'item'
                  ? (row.top ? <TopRow key={row.item.key} {...base(row.item)} /> : <ItemRow key={row.item.key} {...base(row.item)} />)
                  : null))}
              </div>
            );
          })}
          {query && !results.all.length && (
            <div className="search-empty" role="status">
              {needsSignIn ? (
                <>
                  <strong>Sign in to search {routeLabel(route)}</strong>
                  <span>Results appear here once you're signed in.</span>
                  <button className="btn btn-primary search-action" onClick={() => session.signInRoute(route)}>Sign in</button>
                </>
              ) : results.error ? (
                <>
                  <strong>{offline ? "You're offline" : `Couldn't reach ${routeLabel(route)}`}</strong>
                  <span>{offline ? "Search will try again when you're back online." : 'Check your connection, then try again.'}</span>
                  <button className="btn search-action" onClick={results.retry}>Try again</button>
                </>
              ) : results.settled ? (
                <><strong>No results for “<span dir="auto">{text.trim()}</span>”</strong><span>Check the spelling, or try an artist, song or album name.</span></>
              ) : (
                <span>Searching {routeLabel(route)}…</span>
              )}
            </div>
          )}
        </div>
        {query && results.all.length > 0 && (() => {
          const index = n++;
          const on = index === active;
          return (
            <div
              id={`${SEARCH_LIST_ID}-${index}`}
              role="option"
              aria-selected={on}
              className={`search-row search-all ${on ? 'is-active' : ''}`}
              onPointerMove={() => { if (!on) onActive(index); }}
              onClick={() => onTake({ kind: 'all' })}
            >
              <span className="search-all-icon"><SearchIcon size={15} /></span>
              <Fit className="search-name" text={`See all results for “${text.trim()}”`}>See all results for “<span dir="auto">{text.trim()}</span>”</Fit>
            </div>
          );
        })()}
      </div>
      {selected && (
        <div className="search-foot" aria-hidden="true">
          <span><span className="kbd">{query ? '↑' : '←'}</span><span className="kbd">{query ? '↓' : '→'}</span>Move</span>
          <span><span className="kbd">↩</span>{plays ? 'Play' : 'Open'}</span>
          {kind && !plays && <span><span className="kbd">{isMac ? '⌘' : 'Ctrl'}</span><span className="kbd">↩</span>Play</span>}
          <span className="search-foot-end"><span className="kbd">esc</span>Close</span>
        </div>
      )}
    </div>
  );
}
