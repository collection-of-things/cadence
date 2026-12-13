import { useEffect, useMemo, useState } from 'react';
import type { LyricLine, LyricsRequest, LyricsSource, TrackRef } from '@cadence/protocol';
import { cleanIpcError } from '../ipcError';
import { api, session } from '../session';

/** Lyrics for one track, plus the tools a local file gets. */
export interface TrackLyrics {
  /** Raw text: LRC when synced, otherwise plain. */
  text: string | undefined;
  /** Word-by-word timing from the source; it supersedes `text` for display. */
  lines?: LyricLine[];
  /** The listener's sync nudge, added to every line's time. */
  offsetMs: number;
  /** Still looking: nothing to show yet, but "no lyrics" would be premature. */
  loading: boolean;
  /** Where fetched lyrics came from; absent for a file's own or imported lyrics. */
  source?: LyricsSource;
  /** The source says the track has no vocals. */
  instrumental?: boolean;
  /** Local files only: attach a downloaded lyrics file and nudge its timing. */
  tools?: {
    importFile(): void;
    setOffset(offsetMs: number): void;
  };
}

type Loaded = {
  id: string;
  text: string | undefined;
  offsetMs: number;
  source?: LyricsSource;
  instrumental?: boolean;
  lines?: LyricLine[];
};

const loadedFrom = (track: TrackRef): Loaded => ({ id: track.id, text: track.lyrics, offsetMs: track.lyricsOffsetMs ?? 0 });

/** What the lyrics lookup needs, capped to what the desktop app accepts. */
function requestFor(track: TrackRef, catalogId: string | undefined): LyricsRequest {
  return {
    route: track.route,
    title: track.title.slice(0, 500),
    artists: track.artists.map((a) => a.name.slice(0, 500)).filter(Boolean).slice(0, 20),
    durationMs: Math.max(0, track.durationMs || 0),
    ...(track.album ? { album: track.album.slice(0, 500) } : {}),
    ...(catalogId ? { catalogId } : {}),
  };
}

/**
 * Lyrics for the given track. Provider tracks carry none on the TrackRef, so
 * they are looked up across sources (the provider's own, then LRCLIB). Local
 * files are re-read from the library, since the queue's copy predates a
 * lyrics file added or nudged after it was queued; a file with no lyrics of
 * its own is looked up too.
 */
export function useTrackLyrics(track: TrackRef | undefined): TrackLyrics {
  const [loaded, setLoaded] = useState<Loaded>();
  const id = track?.id;
  const isFile = track?.source.kind === 'file';
  // Library items carry their catalog twin for lookups keyed by catalog id.
  const catalogId = track?.source.kind === 'provider' ? (track.source.catalogId ?? track.source.providerItemId) : undefined;
  const hasOwnLyrics = Boolean(track?.lyrics);
  // Keyed by content, so a fresh TrackRef for the same song does not refetch.
  const requestKey = track ? JSON.stringify(requestFor(track, catalogId)) : '';
  const request = useMemo(() => (requestKey ? (JSON.parse(requestKey) as LyricsRequest) : undefined), [requestKey]);

  useEffect(() => {
    if (!id || !request) return;
    let live = true;
    const find = (offsetMs: number) => {
      const settle = (found: Awaited<ReturnType<NonNullable<typeof api.lyrics>['find']>> | undefined) => {
        if (!live) return;
        setLoaded((prev) =>
          // A file imported while the lookup ran wins over what it found.
          prev?.id === id && prev.text && !prev.source
            ? prev
            : {
                id,
                text: found?.text,
                offsetMs,
                ...(found ? { source: found.source } : {}),
                ...(found?.lines?.length ? { lines: found.lines } : {}),
                ...(found?.instrumental ? { instrumental: true } : {}),
              },
        );
      };
      if (!api.lyrics) return settle(undefined);
      api.lyrics.find(request).then(settle, () => settle(undefined));
    };
    if (isFile) {
      api.library
        .track(id)
        .then((fresh) => {
          if (!live) return;
          if (fresh?.lyrics) setLoaded(loadedFrom(fresh));
          else find(fresh?.lyricsOffsetMs ?? 0);
        })
        .catch(() => find(0));
    } else if (!hasOwnLyrics) {
      find(0);
    }
    return () => {
      live = false;
    };
  }, [id, isFile, hasOwnLyrics, request]);

  // A result for another track is stale; fall back to what the queue carries.
  const settled = Boolean(track && loaded?.id === track.id);
  const current = track && settled ? loaded : track ? loadedFrom(track) : undefined;
  if (!track || !current) return { text: undefined, offsetMs: 0, loading: false };
  const loading = !settled && !hasOwnLyrics;
  const found = {
    text: current.text,
    loading,
    ...(current.source ? { source: current.source } : {}),
    ...(current.instrumental ? { instrumental: true } : {}),
    ...(current.lines ? { lines: current.lines } : {}),
  };
  if (!isFile) return { ...found, offsetMs: 0 };

  const report = (e: unknown) => session.showToast('local', cleanIpcError(e, 'Lyrics could not be saved'), false);
  return {
    ...found,
    offsetMs: current.offsetMs,
    tools: {
      importFile: () => {
        api.library
          .importLyrics(track.id)
          .then((fresh) => {
            if (fresh) setLoaded(loadedFrom(fresh));
          })
          .catch(report);
      },
      setOffset: (offsetMs) => {
        // Shown at once, so repeated nudges build on each other.
        setLoaded({ ...current, offsetMs });
        api.library.setLyricsOffset(track.id, offsetMs).catch(report);
      },
    },
  };
}
