/** What picking a search result does. Every pick is remembered as a recent. */

import { stationToTrack, type CatalogEntry, type TrackRef } from '@cadence/protocol';
import { cleanIpcError } from '../ipcError';
import { api, session } from '../session';
import type { CatalogNav } from '../components/provider/catalog';
import { songsOf } from '../components/provider/catalog';
import { rememberRecent } from './recents';

const ORIGIN = { kind: 'provider', name: 'Search' } as const;

/** Songs and stations play; albums, playlists and artists open. `siblings` queue after a song. */
export function openEntry(entry: CatalogEntry, nav: CatalogNav, siblings: CatalogEntry[] = []) {
  rememberRecent(entry);
  switch (entry.kind) {
    case 'song': {
      const rest = songsOf(siblings).filter((t) => t.id !== entry.track.id);
      session.playTracks([entry.track, ...rest], 0, ORIGIN);
      return;
    }
    case 'station':
      session.playTracks([stationToTrack(entry.station)], 0, { kind: 'provider' });
      return;
    case 'album':
      nav.openAlbum(entry.album);
      return;
    case 'playlist':
      nav.openPlaylist(entry.playlist);
      return;
    case 'artist':
      nav.openArtist(entry.artist);
      return;
  }
}

/** Plays a result where it stands: an album or playlist from its first song, an artist's top songs. */
export async function playEntry(entry: CatalogEntry): Promise<void> {
  rememberRecent(entry);
  if (entry.kind === 'song') return session.playTracks([entry.track], 0, ORIGIN);
  if (entry.kind === 'station') return session.playTracks([stationToTrack(entry.station)], 0, { kind: 'provider' });
  if (!api.catalog) return;
  const route = entry.kind === 'artist' ? entry.artist.route : entry.kind === 'album' ? entry.album.route : entry.playlist.route;
  try {
    const { tracks, name } = await tracksFor(api.catalog, entry);
    if (tracks.length) session.playTracks(tracks, 0, { kind: 'provider', name });
    else session.showToast(route, 'No songs available to play', false);
  } catch (error) {
    session.showToast(route, cleanIpcError(error, 'Could not load songs'), true);
  }
}

async function tracksFor(catalog: NonNullable<typeof api.catalog>, entry: Extract<CatalogEntry, { kind: 'album' | 'artist' | 'playlist' }>) {
  let tracks: TrackRef[] = [];
  let name = '';
  if (entry.kind === 'artist') {
    const page = await catalog.query(entry.artist.route, { kind: 'artist', id: entry.artist.id });
    tracks = songsOf(page.sections.find((s) => s.id === 'artist-top-songs')?.entries ?? page.sections.flatMap((s) => s.entries));
    name = entry.artist.name;
  } else {
    const c = entry.kind === 'album' ? entry.album : entry.playlist;
    const page = await catalog.query(c.route, c.isLibraryItem
      ? { kind: 'libraryDetail', collection: c.kind === 'album' ? 'albums' : 'playlists', id: c.id }
      : { kind: c.kind, id: c.id });
    tracks = songsOf(page.sections.flatMap((s) => s.entries));
    name = c.title;
  }
  return { tracks, name };
}
