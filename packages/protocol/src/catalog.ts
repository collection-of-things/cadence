/**
 * Catalog surface — the provider-neutral browsing model.
 *
 * Cadence is a client for ONE streaming platform at a time: when Apple Music
 * (or later YouTube Music / Spotify) is the active platform, every shelf and
 * page the UI renders comes through this one request/response shape. Each
 * route adapter may implement `catalog(req)`; adapters that don't simply
 * leave it undefined and the UI reports "not available" honestly.
 */

import type { ArtworkRef, ProviderId, RouteId, TrackRef } from "./index.js";
import type { LyricLine } from "./lyrics.js";

/** The active streaming platform. "local" = local files only. */
export type PlatformId = ProviderId;

/** Kinds of content a section can hold. */
export type CatalogEntryKind = "song" | "album" | "playlist" | "artist" | "station";

/**
 * One request against a route's catalog. Responses are always a CatalogPage —
 * even mutations (addToLibrary) reply with an (empty) page so IPC stays unary.
 */
export type CatalogRequest =
  | { kind: "search"; text: string; types?: CatalogEntryKind[]; limit?: number; offset?: number }
  /** Personalized home — Apple "Listen Now" (falls back to browse when signed out). */
  | { kind: "home"; offset?: number }
  /** Editorial browse sections. */
  | { kind: "browse"; offset?: number }
  /** Radio stations. */
  | { kind: "radio" }
  /** A catalog album page (header + track section); long ones continue at `nextOffset`. */
  | { kind: "album"; id: string; offset?: number; limit?: number }
  /** A catalog playlist page; long ones continue at `nextOffset`. */
  | { kind: "playlist"; id: string; offset?: number; limit?: number }
  /** An artist page (top songs, albums, similar). */
  | { kind: "artist"; id: string }
  /** The user's library, one type at a time, paginated. */
  | {
      kind: "library";
      collection: "songs" | "albums" | "artists" | "playlists";
      offset?: number;
      limit?: number;
    }
  /** A user-library album or playlist detail page (uses the library id). */
  | { kind: "libraryDetail"; collection: "albums" | "playlists"; id: string; offset?: number; limit?: number }
  /** Lyrics for a catalog song, as LRC text when synced lines exist. */
  | { kind: "lyrics"; songId: string }
  /** The album and artist entries a catalog song belongs to, for "Go to …". */
  | { kind: "songLinks"; songId: string }
  /** Where a song's beats lie, as its service has worked out. Only Apple Music has that. */
  | { kind: "beats"; songId: string }
  /** Add items to the user's library. */
  | {
      kind: "addToLibrary";
      ids: Partial<Record<"songs" | "albums" | "playlists" | "music-videos", string[]>>;
    };

/** A container (album/playlist) reference inside a section. */
export interface CatalogContainer {
  kind: "album" | "playlist";
  id: string;
  route: RouteId;
  provider: ProviderId;
  title: string;
  /** Artist name for albums, curator for playlists. */
  subtitle?: string;
  artwork?: ArtworkRef;
  itemCount?: number;
  year?: number;
  /** ISO date, as exact as the provider knows it: "2013", "2013-05" or "2013-05-17". */
  releaseDate?: string;
  /** True when the id addresses the user's library, not the catalog. */
  isLibraryItem?: boolean;
}

export interface CatalogArtist {
  kind: "artist";
  id: string;
  route: RouteId;
  provider: ProviderId;
  name: string;
  artwork?: ArtworkRef;
  /** Leading genre ("Grunge"): tells apart artists who share a name. */
  genre?: string;
}

export interface CatalogStation {
  kind: "station";
  id: string;
  route: RouteId;
  provider: ProviderId;
  name: string;
  subtitle?: string;
  artwork?: ArtworkRef;
}

export type CatalogEntry =
  | { kind: "song"; track: TrackRef }
  | { kind: "album"; album: CatalogContainer }
  | { kind: "playlist"; playlist: CatalogContainer }
  | { kind: "artist"; artist: CatalogArtist }
  | { kind: "station"; station: CatalogStation };

/**
 * On a search page, the section holding the provider's own relevance-ordered
 * results across every type (Apple's `topResults`). Its entries repeat ones
 * in the per-type sections, so consumers that list every section skip it.
 */
export const SEARCH_TOP_SECTION_ID = "search-top";

/** One shelf/section on a catalog page. */
export interface CatalogSection {
  id: string;
  title: string;
  /** Provider-supplied subtitle, e.g. "Because you listened to X". */
  subtitle?: string;
  entries: CatalogEntry[];
}

/** What an artist page says about the artist, next to its sections. */
export interface ArtistDetails {
  /** A photograph wider than it is high, to run across the top of the page. */
  wideArtwork?: ArtworkRef;
  genre?: string;
  /** Where they are from, as in "Paris, France". */
  origin?: string;
  /** ISO date a person was born or a group formed; often only the year. */
  bornOrFormed?: string;
  isGroup?: boolean;
  /** How many people listen to them, as the provider says it: "75.7M monthly audience". */
  audience?: string;
  /** Plain text; paragraphs are separated by newlines. */
  bio?: string;
  /** The endless station of this artist and similar ones. */
  station?: CatalogStation;
}

/** A page of catalog content — the single response shape for every request. */
/** How a song goes, as its service has worked out. Everything but `isrc` is missing when it has not. */
export interface SongBeats {
  isrc?: string;
  bpm?: number;
  /** The places of the beats, and of those that start a bar. */
  beatsMs?: number[];
  barsMs?: number[];
  /** From 0 to 1. */
  energy?: number;
  danceability?: number;
}

export interface CatalogPage {
  /** Page-level header (album/playlist/artist detail). */
  title?: string;
  subtitle?: string;
  artwork?: ArtworkRef;
  /** Only on artist pages. */
  artist?: ArtistDetails;
  sections: CatalogSection[];
  /** Present when more content is available via the same request + offset. */
  nextOffset?: number;
  /** Total number of items in the list, when known before every page arrives. */
  totalCount?: number;
  /** Lyrics payload for {kind:'lyrics'} — LRC text, or plain text. */
  lyrics?: string;
  /** Word-by-word timing for {kind:'lyrics'}, when the provider has it. */
  lyricsLines?: LyricLine[];
  /** Payload for {kind:'beats'}. */
  beats?: SongBeats;
  /** True when entries were cut at an internal cap — the list is partial. */
  truncated?: boolean;
}

/**
 * A station entry -> a playable pseudo-track. Stations stream continuously;
 * the provider adapter decodes the `am:station:` URI on play.
 */
export function stationToTrack(station: CatalogStation): TrackRef {
  const track: TrackRef = {
    id: `${station.route}:station:${station.id}`,
    route: station.route,
    provider: station.provider,
    title: station.name,
    artists: [{ name: "Radio" }],
    durationMs: 0,
    source: {
      kind: "provider",
      providerItemId: station.id,
      uri: `am:station:${station.id}`,
    },
    availability: "available",
  };
  if (station.artwork) track.artwork = station.artwork;
  if (station.subtitle) track.availabilityDetail = station.subtitle;
  return track;
}
