import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import type { Location } from '../navigation';
import { useUi } from '../hooks';
import { withoutMotion } from '../instant';
import { routeForPlatform } from '../routes';
import { ChevronIcon, CloseIcon, GearIcon, SearchIcon, SidebarIcon } from '../icons';
import { useInstantSearch } from '../search/instantSearch';
import { useRecents } from '../search/recents';
import { setSearchQuery, useFocusRequests, useSearchQuery } from '../search/query';
import { openEntry, playEntry } from '../search/actions';
import { panelRows, rowKey, selectedIndex, SearchPanel, SEARCH_LIST_ID, type PanelRow } from './search/SearchPanel';
import type { CatalogNav } from './provider/catalog';
import './shell.css';

interface TopBarProps {
  canGoBack: boolean;
  canGoForward: boolean;
  onBack(): void;
  onForward(): void;
  onNavigate(next: Location): void;
  /** Where picked search results open. */
  nav: CatalogNav;
  /** True on the full results page, which the field then drives directly. */
  onSearchPage: boolean;
  onEditSearch(query: string): void;
  /** True while the Settings page is showing; the gear then leads back out. */
  settingsOpen: boolean;
  sidebarOpen: boolean;
  onToggleSidebar(): void;
}

const isMac = typeof navigator !== 'undefined' && navigator.userAgent.includes('Mac');

/**
 * Top chrome over the stage, drawn as filled capsules: sidebar toggle and
 * joined history on the left, the search field centred, settings on the
 * right. The bar doubles as the window's drag handle.
 *
 * With a streaming platform active, the field searches as you type: results
 * hang from it in a panel over the current page (SearchPanel), or fill the
 * page itself when the full results page is showing. Local files keep the
 * submit-to-library search.
 */
export function TopBar({ canGoBack, canGoForward, onBack, onForward, onNavigate, nav, onSearchPage, onEditSearch, settingsOpen, sidebarOpen, onToggleSidebar }: TopBarProps) {
  const platform = useUi((s) => s.platform);
  const isApple = platform === 'apple';
  const route = isApple ? routeForPlatform(platform) : null;
  const inputRef = useRef<HTMLInputElement>(null);

  const text = useSearchQuery();
  const [localText, setLocalText] = useState('');
  const results = useInstantSearch(route, text);
  const recents = useRecents(route);
  const [focused, setFocused] = useState(false);
  // Escape closes the panel but keeps the text, like Spotlight.
  const [dismissed, setDismissed] = useState(false);
  const [activeKey, setActiveKey] = useState<string>();
  const rows = route ? panelRows(results, recents) : [];
  const active = selectedIndex(rows, activeKey);
  const setActive = (index: number) => setActiveKey(rowKey(rows[index]!));
  const panelOpen = route !== null && focused && !dismissed && !onSearchPage;

  // A new query starts at the top, so Enter takes the best match.
  useEffect(() => setActiveKey(undefined), [results.query]);

  // Cmd/Ctrl + K jumps to search from anywhere, without motion (a shortcut).
  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && !e.altKey && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        withoutMotion(() => {
          setDismissed(false);
          inputRef.current?.focus();
          inputRef.current?.select();
        });
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  // The results page asks for the field when it opens.
  const focusRequests = useFocusRequests();
  useEffect(() => {
    if (focusRequests) inputRef.current?.focus();
  }, [focusRequests]);

  const editQuery = (next: string) => {
    setSearchQuery(next);
    if (onSearchPage) onEditSearch(next);
  };

  const close = () => {
    setDismissed(true);
    inputRef.current?.blur();
  };

  const take = (row: PanelRow, play = false) => {
    if (row.kind === 'all') onNavigate({ page: 'search', query: text.trim() });
    else if (play) void playEntry(row.item.entry);
    else openEntry(row.item.entry, nav, results.all.map((s) => s.item.entry));
    close();
  };

  const onStreamingKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      if (panelOpen && text) setDismissed(true);
      else {
        editQuery('');
        inputRef.current?.blur();
      }
      return;
    }
    if (onSearchPage) {
      // The page is the list; Enter takes its top hit.
      if (event.key === 'Enter' && results.settled && results.top) {
        event.preventDefault();
        if (event.metaKey || event.ctrlKey) void playEntry(results.top.item.entry);
        else openEntry(results.top.item.entry, nav, results.all.map((s) => s.item.entry));
      }
      return;
    }
    if (dismissed && ['ArrowDown', 'ArrowUp', 'Enter'].includes(event.key)) {
      event.preventDefault();
      setDismissed(false);
      setActiveKey(undefined);
      return;
    }
    // A quick submit can beat the network. Open the results page for the
    // typed query instead of swallowing Return or playing a stale suggestion.
    if (event.key === 'Enter' && text.trim() && ((!rows.length && !results.settled) || event.shiftKey)) {
      event.preventDefault();
      take({ kind: 'all' });
      return;
    }
    if (!rows.length) return;
    // Recents sit in a row, so left and right move through them too.
    const next = event.key === 'ArrowDown' || (!text && event.key === 'ArrowRight');
    const prev = event.key === 'ArrowUp' || (!text && event.key === 'ArrowLeft');
    if (next) { event.preventDefault(); setActive((active + 1) % rows.length); }
    if (prev) { event.preventDefault(); setActive((active + rows.length - 1) % rows.length); }
    if (event.key === 'Enter') {
      event.preventDefault();
      take(rows[active]!, event.metaKey || event.ctrlKey);
    }
  };

  const onLocalKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === 'Escape') {
      setLocalText('');
      event.currentTarget.blur();
      return;
    }
    if (event.key !== 'Enter') return;
    const query = localText.trim();
    onNavigate({ page: 'library', tab: 'songs', ...(query ? { query } : {}) });
    setLocalText('');
    event.currentTarget.blur();
  };

  const value = route ? text : localText;

  return (
    <header className="topbar">
      <div className="topbar-group">
        <button
          className="chrome-btn"
          aria-label="Sidebar"
          aria-pressed={sidebarOpen}
          title={sidebarOpen ? 'Hide sidebar' : 'Show sidebar'}
          onClick={onToggleSidebar}
        >
          <SidebarIcon size={18} />
        </button>
        <div className="topbar-history" role="group" aria-label="History">
          <button className="chrome-btn" aria-label="Go back" title="Back" disabled={!canGoBack} onClick={onBack}>
            <ChevronIcon dir="left" size={18} />
          </button>
          <button className="chrome-btn" aria-label="Go forward" title="Forward" disabled={!canGoForward} onClick={onForward}>
            <ChevronIcon dir="right" size={18} />
          </button>
        </div>
      </div>

      <div
        className="topbar-search"
        data-open={panelOpen ? '' : undefined}
        onBlur={(e) => {
          if (!e.currentTarget.contains(e.relatedTarget)) setFocused(false);
        }}
        onKeyDown={(e) => {
          if (panelOpen && e.key === 'Escape' && e.target !== inputRef.current) {
            inputRef.current?.focus();
            setDismissed(true);
          }
        }}
      >
        <SearchIcon size={16} />
        <input
          ref={inputRef}
          type="search"
          aria-label={isApple ? 'Search Apple Music' : 'Search your music'}
          placeholder={isApple ? 'Search Apple Music' : 'Search your music'}
          autoComplete="off"
          spellCheck={false}
          value={value}
          {...(route && !onSearchPage ? {
            role: 'combobox',
            'aria-controls': SEARCH_LIST_ID,
            'aria-expanded': panelOpen,
            'aria-autocomplete': 'list' as const,
            'aria-activedescendant': panelOpen && rows.length ? `${SEARCH_LIST_ID}-${active}` : undefined,
          } : {})}
          onChange={(e) => {
            const next = e.currentTarget.value;
            if (!route) return setLocalText(next);
            editQuery(next);
            setDismissed(false);
          }}
          onFocus={() => {
            setFocused(true);
            setDismissed(false);
          }}
          onClick={() => setDismissed(false)}
          onKeyDown={route ? onStreamingKey : onLocalKey}
        />
        {route && text && !results.settled && <span className="search-spin" aria-hidden="true" />}
        {value ? (
          <button
            className="search-clear"
            aria-label="Clear search"
            // Keeps focus in the field.
            onPointerDown={(e) => e.preventDefault()}
            onClick={() => {
              setDismissed(false);
              if (route) editQuery('');
              else setLocalText('');
              inputRef.current?.focus();
            }}
          >
            <CloseIcon size={12} />
          </button>
        ) : (
          <span className="topbar-keys" aria-hidden="true">
            <span className="kbd">{isMac ? '⌘' : 'Ctrl'}</span>
            <span className="kbd">K</span>
          </span>
        )}
        {route && !onSearchPage && (
          <SearchPanel
            open={panelOpen}
            route={route}
            text={text}
            results={results}
            recents={recents}
            active={active}
            selected={rows[active]}
            onActive={setActive}
            onTake={take}
          />
        )}
      </div>

      <div className="topbar-group">
        <button
          className={`chrome-btn ${settingsOpen ? 'is-on' : ''}`}
          aria-label="Settings"
          aria-pressed={settingsOpen}
          title={settingsOpen ? 'Close settings' : 'Settings'}
          onClick={() => {
            if (!settingsOpen) onNavigate({ page: 'settings', section: 'accounts' });
            else if (canGoBack) onBack();
            else onNavigate({ page: 'home' });
          }}
        >
          <GearIcon size={19} />
        </button>
      </div>
    </header>
  );
}
