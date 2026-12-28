/**
 * YouTube Music's catalogue and the listener's library, as Cadence pages.
 * Playback always runs through the real provider page; this only reads.
 *
 * YouTube can change its replies at any time. A reply without the page asked
 * for is an error the listener can retry, never a page that looks empty.
 */

import {
  SEARCH_TOP_SECTION_ID,
  type CatalogEntry,
  type CatalogEntryKind,
  type CatalogPage,
  type CatalogRequest,
  type CatalogSection,
  type TrackRef,
} from "@cadence/protocol";
import { CatalogError, InnertubeClient, signInToYouTubeMusic, unreadable, type InnertubeSession } from "./innertube.js";
import {
  artwork,
  at,
  continuationIn,
  entriesIn,
  find,
  findAll,
  headerOf,
  linksIn,
  plain,
  type RowContext,
} from "./youtube-music-parse.js";

export { CatalogError } from "./innertube.js";

export interface YtmCatalogDeps {
  session: InnertubeSession;
  /** YouTube answered a request made with an account's cookies as signed in. */
  onSignedIn?: () => void;
  /** YouTube answered a request made with an account's cookies as signed out. */
  onSignedOut?: () => void;
}

/** Search filters, as the chips on YouTube Music's own results page send them. */
const FILTER = {
  song: "EgWKAQIIAWoMEA4QChADEAQQCRAF",
  album: "EgWKAQIYAWoMEA4QChADEAQQCRAF",
  artist: "EgWKAQIgAWoMEA4QChADEAQQCRAF",
  playlist: "EgeKAQQoAEABagwQDhAKEAMQBBAJEAU=",
} as const;

const KINDS = [
  ["song", "songs", "Songs"],
  ["album", "albums", "Albums"],
  ["artist", "artists", "Artists"],
  ["playlist", "playlists", "Playlists"],
] as const;

const LIBRARY = {
  songs: { browseId: "FEmusic_liked_videos", title: "Songs" },
  albums: { browseId: "FEmusic_liked_albums", title: "Albums" },
  artists: { browseId: "FEmusic_library_corpus_track_artists", title: "Artists" },
  playlists: { browseId: "FEmusic_liked_playlists", title: "Playlists" },
} as const;

/** Sections of an artist page Cadence lays out itself; the rest keep YouTube's titles. */
const ARTIST_SECTIONS: [RegExp, string, string][] = [
  [/^(?:top )?songs$/i, "artist-top-songs", "Top Songs"],
  [/^albums$/i, "artist-full-albums", "Albums"],
  [/^singles/i, "artist-singles", "Singles & EPs"],
  [/^featured on$/i, "artist-featured-playlists", "Featured On"],
  [/^fans might also like$/i, "artist-similar-artists", "Fans Might Also Like"],
];

/** How much of an artist's most played songs the page offers. */
const TOP_SONGS = 50;
/** Home is a feed without an end; this much of it makes a page. */
const HOME_STRETCHES = 3;
/** Lists whose place is remembered. A forgotten one is read again from the start. */
const LISTS_KEPT = 50;

/** A stretch of a list, and the ticket for the next one. */
interface Stretch {
  entries: CatalogEntry[];
  next: string | undefined;
}

export class YouTubeMusicCatalog {
  private readonly client: InnertubeClient;
  /** Tickets for the rest of lists that were opened, by list and offset. */
  private readonly tickets = new Map<string, Map<number, string>>();

  constructor(private readonly deps: YtmCatalogDeps) {
    this.client = new InnertubeClient(deps.session);
  }

  /** Ask YouTube Music afresh whether the partition's account is signed in. */
  signedIn(): Promise<boolean> {
    return this.client.signedIn();
  }

  async query(req: CatalogRequest): Promise<CatalogPage> {
    switch (req.kind) {
      case "search":
        return this.search(req);
      case "home":
        return this.shelves("FEmusic_home", "Home", req.offset);
      case "browse":
        return this.shelves("FEmusic_explore", "Explore", req.offset);
      case "album":
        return this.album(req.id);
      case "playlist":
        return this.playlist(req.id, req.offset);
      case "libraryDetail":
        return req.collection === "albums" ? this.album(req.id) : this.playlist(req.id, req.offset);
      case "artist":
        return this.artist(req.id);
      case "library":
        return this.library(req.collection, req.offset);
      case "songLinks":
        return this.songLinks(req.songId);
      case "addToLibrary":
        return this.addToLibrary(req.ids);
      case "lyrics":
      case "beats":
        return { sections: [] };
      case "radio":
        throw new CatalogError("YouTube Music has no radio page.", false);
    }
  }

  async searchTracks(text: string, limit = 25): Promise<TrackRef[]> {
    const { sections } = await this.search({ kind: "search", text, types: ["song"] });
    return sections.flatMap((section) => section.entries.flatMap((entry) => (entry.kind === "song" ? [entry.track] : []))).slice(0, limit);
  }

  // Requests ------------------------------------------------------------------

  private async browse(body: { browseId: string; params?: string } | { continuation: string }): Promise<unknown> {
    const { data, signedIn } = await this.client.post("browse", body);
    const hasCookie = (await this.client.account()) !== "";
    if (!signedIn && hasCookie) this.deps.onSignedOut?.();
    else if (signedIn && hasCookie) this.deps.onSignedIn?.();
    return data;
  }

  /** Reads the rows of `value`, and fails when there were some but none made sense. */
  private read(value: unknown, context?: RowContext): CatalogEntry[] {
    const { entries, unreadable: lost } = entriesIn(value, context);
    if (lost) throw unreadable();
    return entries;
  }

  private rememberTicket(list: string, offset: number, ticket: string | undefined): void {
    if (ticket === undefined) return;
    let tickets = this.tickets.get(list);
    if (!tickets) {
      if (this.tickets.size >= LISTS_KEPT) this.tickets.delete(this.tickets.keys().next().value!);
      this.tickets.set(list, (tickets = new Map()));
    }
    tickets.set(offset, ticket);
  }

  /**
   * The stretch of a list that starts at `offset`. YouTube hands out a ticket
   * per stretch rather than taking positions, so a place that is no longer
   * remembered (the sidecar rests when idle) is found by walking there.
   */
  private async stretch(
    name: string,
    offset: number,
    first: () => Promise<Stretch>,
    more: (ticket: string) => Promise<Stretch>,
  ): Promise<{ entries: CatalogEntry[]; nextOffset?: number }> {
    const list = `${await this.client.account()}|${name}`;
    const ticket = offset > 0 ? this.tickets.get(list)?.get(offset) : undefined;
    let start = ticket !== undefined ? offset : 0;
    // Each ticket is good once: a failed read starts over instead of repeating a spent one.
    if (ticket !== undefined) this.tickets.get(list)?.delete(offset);
    let part = ticket !== undefined ? await more(ticket) : await first();
    while (start + part.entries.length <= offset && part.next !== undefined && part.entries.length > 0) {
      start += part.entries.length;
      part = await more(part.next);
    }
    const end = start + part.entries.length;
    const hasMore = part.next !== undefined && part.entries.length > 0;
    if (hasMore) this.rememberTicket(list, end, part.next);
    return { entries: part.entries.slice(Math.max(0, offset - start)), ...(hasMore ? { nextOffset: end } : {}) };
  }

  /** The rest of a list opened with `browse`. */
  private more(context?: RowContext): (ticket: string) => Promise<Stretch> {
    return async (ticket) => {
      const data = await this.browse({ continuation: ticket });
      const rows = at(data, "continuationContents") ?? at(data, "onResponseReceivedActions");
      if (rows === undefined) throw unreadable();
      return { entries: this.read(rows, context), next: continuationIn(rows) };
    };
  }

  // Search --------------------------------------------------------------------

  private async search(req: Extract<CatalogRequest, { kind: "search" }>): Promise<CatalogPage> {
    const only = req.types?.length === 1 ? req.types[0]! : undefined;
    if (only !== undefined) return this.searchKind(req.text, only, req.offset ?? 0);
    // The mixed page has YouTube's own order across every kind; songs there are few.
    const [mixed, songs] = await Promise.all([this.searchPage(req.text), this.searchPage(req.text, "song")]);
    const wanted = (kind: CatalogEntryKind): boolean => !req.types || req.types.includes(kind);
    const sections: CatalogSection[] = [];
    const top = mixed.entries.filter((entry) => wanted(entry.kind)).slice(0, 10);
    if (top.length > 0) sections.push({ id: SEARCH_TOP_SECTION_ID, title: "Top Results", entries: top });
    for (const [kind, id, title] of KINDS) {
      if (!wanted(kind)) continue;
      const entries = unique([...(kind === "song" ? songs.entries : []), ...mixed.entries].filter((entry) => entry.kind === kind));
      if (entries.length > 0) sections.push({ id: `search-${id}`, title, entries });
    }
    return { sections };
  }

  private async searchKind(text: string, kind: CatalogEntryKind, offset: number): Promise<CatalogPage> {
    const known = KINDS.find(([name]) => name === kind);
    if (!known) return { sections: [] };
    const { entries, nextOffset } = await this.stretch(
      `search|${kind}|${text}`,
      offset,
      () => this.searchPage(text, known[0]),
      async (ticket) => {
        const { data } = await this.client.post("search", { continuation: ticket });
        const rows = at(data, "continuationContents");
        if (rows === undefined) throw unreadable();
        return { entries: this.read(rows), next: continuationIn(rows) };
      },
    );
    return {
      sections: [{ id: `search-${known[1]}`, title: known[2], entries: entries.filter((entry) => entry.kind === kind) }],
      ...(nextOffset !== undefined ? { nextOffset } : {}),
    };
  }

  private async searchPage(query: string, kind?: keyof typeof FILTER): Promise<Stretch> {
    const { data } = await this.client.post("search", { query, ...(kind ? { params: FILTER[kind] } : {}) });
    const results = find(data, "sectionListRenderer");
    if (!results) throw unreadable();
    return { entries: this.read(results.contents), next: continuationIn(results.contents) };
  }

  // Shelves -------------------------------------------------------------------

  /** Home and Explore: titled shelves, one under another. When `offset` is set, returns one stretch at a time. */
  private async shelves(browseId: string, title: string, offset?: number): Promise<CatalogPage> {
    if (offset !== undefined) {
      const list = `${await this.client.account()}|shelves|${browseId}`;
      if (offset === 0) {
        const data = await this.browse({ browseId });
        const stretch: unknown = find(data, "sectionListRenderer");
        if (stretch === undefined) throw unreadable();
        const sections = this.sectionsOf(stretch, 0);
        if (sections.length === 0) throw unreadable();
        const ticket = at(stretch, "continuations", 0, "nextContinuationData", "continuation");
        const hasMore = typeof ticket === "string" && HOME_STRETCHES > 1;
        if (hasMore) this.rememberTicket(list, 1, ticket);
        return { title, sections, ...(hasMore ? { nextOffset: 1 } : {}) };
      }
      if (offset >= HOME_STRETCHES) return { title, sections: [] };
      const ticket = this.tickets.get(list)?.get(offset);
      this.tickets.get(list)?.delete(offset);
      if (typeof ticket !== "string") return { title, sections: [] };
      const more = await this.browse({ continuation: ticket }).catch(() => undefined);
      const stretch = at(more, "continuationContents", "sectionListContinuation");
      if (stretch === undefined) return { title, sections: [] };
      const sections = this.sectionsOf(stretch, offset * 10);
      const nextTicket = at(stretch, "continuations", 0, "nextContinuationData", "continuation");
      const hasMore = typeof nextTicket === "string" && offset + 1 < HOME_STRETCHES && sections.length > 0;
      if (hasMore) this.rememberTicket(list, offset + 1, nextTicket);
      return { title, sections, ...(hasMore ? { nextOffset: offset + 1 } : {}) };
    }

    const data = await this.browse({ browseId });
    let stretch: unknown = find(data, "sectionListRenderer");
    if (stretch === undefined) throw unreadable();
    const sections = this.sectionsOf(stretch, 0);
    for (let read = 1; read < HOME_STRETCHES; read++) {
      const ticket = at(stretch, "continuations", 0, "nextContinuationData", "continuation");
      if (typeof ticket !== "string") break;
      // What is already here makes a page; more of the feed is a bonus.
      const more = await this.browse({ continuation: ticket }).catch(() => undefined);
      stretch = at(more, "continuationContents", "sectionListContinuation");
      if (stretch === undefined) break;
      sections.push(...this.sectionsOf(stretch, sections.length));
    }
    if (sections.length === 0) throw unreadable();
    return { title, sections };
  }

  private sectionsOf(stretch: unknown, already: number): CatalogSection[] {
    const sections: CatalogSection[] = [];
    for (const { node } of findAll(at(stretch, "contents"), ["musicCarouselShelfRenderer", "musicShelfRenderer", "gridRenderer"])) {
      const { entries } = entriesIn(node.contents ?? node.items);
      const header = find(node.header, "musicCarouselShelfBasicHeaderRenderer") ?? find(node.header, "gridHeaderRenderer") ?? node;
      const title = plain(header.title);
      if (entries.length === 0 || title === "") continue;
      const strapline = plain(header.strapline);
      sections.push({
        id: `shelf-${already + sections.length}`,
        title,
        ...(strapline ? { subtitle: strapline } : {}),
        entries,
      });
    }
    return sections;
  }

  // Albums, playlists, artists ------------------------------------------------

  private async album(id: string): Promise<CatalogPage> {
    const data = await this.browse({ browseId: id });
    const header = headerOf(data);
    if (!header) throw missing("album", data);
    const shelf = find(data, "musicShelfRenderer") ?? find(data, "musicPlaylistShelfRenderer");
    if (!shelf) throw unreadable();
    const context: RowContext = {
      album: header.title,
      artists: header.by,
      ...(header.artwork ? { artwork: header.artwork } : {}),
    };
    const entries = this.read(shelf.contents, context);
    let ticket = continuationIn(shelf);
    while (ticket !== undefined && entries.length < 500) {
      const more = await this.more(context)(ticket);
      if (more.entries.length === 0) break;
      entries.push(...more.entries);
      ticket = more.next;
    }
    return {
      title: header.title,
      ...(header.by.length > 0 ? { subtitle: header.by.map((artist) => artist.name).join(", ") } : {}),
      ...(header.artwork ? { artwork: header.artwork } : {}),
      sections: [{ id: "tracks", title: "Tracks", entries }],
    };
  }

  private async playlist(id: string, offset = 0): Promise<CatalogPage> {
    let page: CatalogPage = { sections: [] };
    const { entries, nextOffset } = await this.stretch(
      `playlist|${id}`,
      offset,
      async () => {
        const data = await this.browse({ browseId: `VL${id}` });
        const header = headerOf(data);
        if (!header) throw missing("playlist", data);
        page = {
          title: header.title,
          ...(header.by.length > 0 ? { subtitle: header.by.map((owner) => owner.name).join(", ") } : {}),
          ...(header.artwork ? { artwork: header.artwork } : {}),
          sections: [],
        };
        // Suggestions under the listener's own playlists are shelves of another kind.
        const shelf = find(data, "musicPlaylistShelfRenderer");
        if (!shelf && !find(data, "messageRenderer") && !find(data, "sectionListRenderer")) throw unreadable();
        return { entries: this.read(shelf?.contents), next: continuationIn(shelf) };
      },
      this.more(),
    );
    return {
      ...page,
      sections: [{ id: "tracks", title: "Tracks", entries }],
      ...(nextOffset !== undefined ? { nextOffset } : {}),
    };
  }

  private async artist(id: string): Promise<CatalogPage> {
    const data = await this.browse({ browseId: id });
    // Channels YouTube has no photograph for get the plainer header.
    const immersive = find(data, "musicImmersiveHeaderRenderer");
    const header = immersive ?? find(data, "musicVisualHeaderRenderer");
    if (!header) throw missing("artist", data);
    const name = plain(header.title);
    const context: RowContext = { artists: [{ name, providerId: id }] };
    const shelves = findAll(at(find(data, "sectionListRenderer"), "contents"), ["musicShelfRenderer", "musicCarouselShelfRenderer"]);
    const sections = await Promise.all(shelves.map(async ({ node }, index): Promise<CatalogSection> => {
      const basic = find(node.header, "musicCarouselShelfBasicHeaderRenderer") ?? node;
      const said = plain(basic.title);
      const [, section, title] = ARTIST_SECTIONS.find(([pattern]) => pattern.test(said)) ?? [null, `artist-shelf-${index}`, said];
      let entries = this.read(node.contents, context);
      // The page shows a taste of the songs and records; the rest is one link away.
      const all = at(basic, "title", "runs", 0, "navigationEndpoint", "browseEndpoint");
      const browseId = at(all, "browseId");
      const params = at(all, "params");
      if (typeof browseId === "string" && ["artist-top-songs", "artist-full-albums", "artist-singles"].includes(section)) {
        const whole = await this.browse({ browseId, ...(typeof params === "string" ? { params } : {}) })
          .then((page) => entriesIn(find(page, "musicPlaylistShelfRenderer") ?? find(page, "gridRenderer"), context).entries)
          .catch(() => []);
        if (whole.length > entries.length) entries = whole.slice(0, section === "artist-top-songs" ? TOP_SONGS : undefined);
      }
      return { id: section, title, entries };
    }));
    if (sections.length === 0) throw unreadable();
    const picture = artwork(header.thumbnail);
    const wide = immersive && artwork(header.thumbnail, 2160, 900);
    const bio = plain(header.description);
    const audience = plain(header.monthlyListenerCount);
    return {
      title: name,
      ...(picture ? { artwork: picture } : {}),
      artist: {
        ...(wide ? { wideArtwork: wide } : {}),
        ...(bio ? { bio } : {}),
        ...(audience ? { audience } : {}),
      },
      sections: sections.filter((section) => section.entries.length > 0),
    };
  }

  // Library -------------------------------------------------------------------

  private async library(collection: keyof typeof LIBRARY, offset = 0): Promise<CatalogPage> {
    const { browseId, title } = LIBRARY[collection];
    const signIn = signInToYouTubeMusic("to see your library");
    if ((await this.client.account()) === "") throw signIn;
    const { entries, nextOffset } = await this.stretch(
      `library|${collection}`,
      offset,
      async () => {
        const { data, signedIn } = await this.client.post("browse", { browseId });
        if (!signedIn) {
          this.deps.onSignedOut?.();
          throw signIn;
        }
        const rows = find(data, "gridRenderer") ?? find(data, "musicShelfRenderer");
        // An empty library says so in words.
        if (!rows && !find(data, "messageRenderer")) throw unreadable();
        return { entries: this.read(rows), next: continuationIn(rows) };
      },
      this.more(),
    );
    const kind = collection.slice(0, -1);
    return {
      title: `Library — ${title}`,
      sections: [{ id: `library-${collection}`, title, entries: entries.filter((entry) => entry.kind === kind).map(saved) }],
      ...(nextOffset !== undefined ? { nextOffset } : {}),
    };
  }

  private async songLinks(videoId: string): Promise<CatalogPage> {
    const { data } = await this.client.post("next", { videoId, isAudioOnly: true });
    const songs = findAll(data, ["playlistPanelVideoRenderer"]).map(({ node }) => node);
    const playing = songs.find((song) => song.videoId === videoId) ?? songs[0];
    if (!playing) throw unreadable();
    return { sections: [{ id: "song-links", title: "", entries: linksIn(playing.longBylineText) }] };
  }

  /** YouTube Music keeps what is liked: songs in Liked Music, records and playlists in the library. */
  private async addToLibrary(ids: Extract<CatalogRequest, { kind: "addToLibrary" }>["ids"]): Promise<CatalogPage> {
    if ((await this.client.account()) === "") throw signInToYouTubeMusic("to add to your library");
    const like = async (target: Record<string, string>): Promise<void> => {
      const { signedIn } = await this.client.post("like/like", { target });
      if (!signedIn) {
        this.deps.onSignedOut?.();
        throw signInToYouTubeMusic("to add to your library");
      }
    };
    for (const videoId of ids.songs ?? []) await like({ videoId });
    for (const playlistId of ids.playlists ?? []) await like({ playlistId });
    for (const browseId of ids.albums ?? []) {
      // An album is saved by the playlist that plays it.
      const link = at(find(await this.browse({ browseId }), "microformatDataRenderer"), "urlCanonical");
      const playlistId = typeof link === "string" ? new URL(link).searchParams.get("list") : null;
      if (!playlistId) throw unreadable();
      await like({ playlistId });
    }
    return { sections: [] };
  }
}

function unique(entries: CatalogEntry[]): CatalogEntry[] {
  const seen = new Set<string>();
  return entries.filter((entry) => {
    const id = entry.kind === "song" ? entry.track.id : entry.kind === "album" ? entry.album.id : entry.kind === "playlist" ? entry.playlist.id : entry.kind === "artist" ? entry.artist.id : entry.station.id;
    return !seen.has(id) && !!seen.add(id);
  });
}

/** What the listener keeps is marked as theirs. */
function saved(entry: CatalogEntry): CatalogEntry {
  if (entry.kind === "album") return { kind: "album", album: { ...entry.album, isLibraryItem: true } };
  if (entry.kind === "playlist") return { kind: "playlist", playlist: { ...entry.playlist, isLibraryItem: true } };
  return entry;
}

/** A page YouTube answered without: it is gone, private, or not for this country. */
function missing(what: string, data: unknown): CatalogError {
  return at(data, "contents") === undefined && at(data, "header") === undefined
    ? new CatalogError(`This ${what} isn't available on YouTube Music.`, true)
    : unreadable();
}
