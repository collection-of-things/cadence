/**
 * The full results page ("See all"). The top bar's field drives it as you
 * type. The top hit leads beside its best songs; every other section
 * follows in order of its best result, never a fixed type order.
 */

import type { RouteId } from '@cadence/protocol';
import { routeLabel } from '../../routes';
import { PlayIcon } from '../../icons';
import { EmptyState } from '../Shelf';
import { CatalogSectionView, CatalogSkeleton, SignInButton, SongList, songsOf, type CatalogNav } from '../provider/catalog';
import { needsSignIn as failedOnSignIn, type SearchResults } from '../../search/instantSearch';
import { KIND_LABEL, type Scored } from '../../search/rank';
import { openEntry, playEntry } from '../../search/actions';
import { rememberRecent, useRecents } from '../../search/recents';
import { Fit, Highlight, subOf, Thumb, useTint } from './SearchPanel';
import './search.css';

export function SearchPage({ route, text, results, nav }: { route: RouteId | null; text: string; results: SearchResults; nav: CatalogNav }) {
  const recents = useRecents(route);
  const { top, sections, query } = results;

  if (!query) {
    return (
      <div className="stage-scroll home">
        <header className="page-head"><h1>Search</h1></header>
        {recents.length > 0 ? (
          <CatalogSectionView title="Recent" entries={recents} nav={nav} onPick={rememberRecent} />
        ) : (
          <EmptyState title={route ? `Search ${routeLabel(route)}` : 'Search the catalog'} body="Songs, artists, albums, playlists and radio." />
        )}
      </div>
    );
  }

  if (!results.all.length) {
    const needsSignIn = failedOnSignIn(results.error);
    const offline = typeof navigator !== 'undefined' && !navigator.onLine;
    return (
      <div className="stage-scroll home">
        {needsSignIn && route ? (
          <EmptyState title={`Sign in to search ${routeLabel(route)}`} body="Results appear here once you're signed in.">
            <SignInButton route={route} primary />
          </EmptyState>
        ) : results.error ? (
          <EmptyState
            title={offline ? "You're offline" : `Couldn't reach ${route ? routeLabel(route) : 'the catalog'}`}
            body={offline ? "Search will try again when you're back online." : 'Check your connection, then try again.'}
          >
            <button className="btn" onClick={results.retry}>Try again</button>
          </EmptyState>
        ) : results.settled ? (
          <EmptyState title={`No results for “${text.trim()}”`} body="Check the spelling, or try an artist, song or album name." />
        ) : (
          <CatalogSkeleton label="Searching" />
        )}
      </div>
    );
  }

  const songSection = sections.find((s) => s.kind === 'song');
  const beside = (top && songSection ? songSection.items : []).filter((s) => s.item.key !== top?.item.key).slice(0, 4);
  const shown = new Set(beside.map((s) => s.item.key));
  if (top) shown.add(top.item.key);
  const origin = { kind: 'provider', name: 'Search' } as const;

  return (
    <div className="stage-scroll home">
      {top && (
        <section className="search-lead" aria-label="Top result">
          <TopCard hit={top} query={query} nav={nav} />
          {beside.length > 0 && (
            <div className="search-lead-songs">
              <h2 className="search-label">Songs</h2>
              <SongList tracks={songsOf(beside.map((s) => s.item.entry))} origin={origin} nav={nav} onPick={rememberRecent} />
            </div>
          )}
        </section>
      )}
      {sections.map((section) => {
        const rest = section.items.filter((s) => !shown.has(s.item.key));
        if (!rest.length) return null;
        const title = section.kind === 'song' && beside.length ? 'More Songs' : section.title;
        return <CatalogSectionView key={section.kind} title={title} entries={rest.map((s) => s.item.entry)} nav={nav} onPick={rememberRecent} />;
      })}
    </div>
  );
}

function TopCard({ hit, query, nav }: { hit: Scored; query: string; nav: CatalogNav }) {
  const { item } = hit;
  const style = useTint(item);
  const sub = subOf(item);
  return (
    <div className="search-card" style={style}>
      <button className="search-card-open" onClick={() => openEntry(item.entry, nav)} aria-label={`Open ${item.name}`}>
        <Thumb item={item} size={112} />
        <Fit className="search-card-name" text={item.name}><Highlight text={item.name} query={query} /></Fit>
        <span className="search-card-sub">
          <span className="search-kind">{KIND_LABEL[item.kind]}</span>
          {sub && <Fit className="search-card-detail" text={sub} />}
        </span>
      </button>
      <button className="search-play" aria-label={`Play ${item.name}`} onClick={() => void playEntry(item.entry)}>
        <PlayIcon size={18} />
      </button>
    </div>
  );
}
