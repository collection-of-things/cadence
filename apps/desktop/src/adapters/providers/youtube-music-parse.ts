/**
 * Reads the page descriptions music.youtube.com is drawn from into catalog
 * entries. They are trees of `…Renderer` nodes whose nesting changes often
 * while the leaves (a list row, a card) keep their shape, so sections and
 * rows are found by name rather than by path.
 */

import type { ArtistRef, ArtworkRef, CatalogArtist, CatalogContainer, CatalogEntry, TrackRef } from "@cadence/protocol";

export const ROUTE = "youtube-music" as const;
const PROVIDER = "youtube" as const;

export type Node = Record<string, unknown>;

export function asNode(value: unknown): Node | undefined {
  return typeof value === "object" && value !== null && !Array.isArray(value) ? (value as Node) : undefined;
}

/** `value.a.b.c`, or undefined where the path ends. */
export function at(value: unknown, ...path: (string | number)[]): unknown {
  let here = value;
  for (const step of path) {
    if (typeof here !== "object" || here === null) return undefined;
    here = (here as Record<string | number, unknown>)[step];
  }
  return here;
}

export function list(value: unknown): unknown[] {
  return Array.isArray(value) ? value : [];
}

/** Every `name` node under `value` in reading order, not looking inside a match. */
export function findAll(value: unknown, names: readonly string[], out: { name: string; node: Node }[] = []): { name: string; node: Node }[] {
  if (Array.isArray(value)) {
    for (const item of value) findAll(item, names, out);
  } else if (typeof value === "object" && value !== null) {
    for (const [key, child] of Object.entries(value)) {
      const node = names.includes(key) ? asNode(child) : undefined;
      if (node) out.push({ name: key, node });
      else findAll(child, names, out);
    }
  }
  return out;
}

export function find(value: unknown, name: string): Node | undefined {
  return findAll(value, [name])[0]?.node;
}

// Text ------------------------------------------------------------------------

interface Run {
  text: string;
  /** Where the words lead: a page id with its kind, or a song. */
  browseId?: string;
  pageType?: string;
  videoId?: string;
}

function endpoint(value: unknown): Omit<Run, "text"> {
  const browse = at(value, "browseEndpoint");
  const browseId = at(browse, "browseId");
  const pageType = at(browse, "browseEndpointContextSupportedConfigs", "browseEndpointContextMusicConfig", "pageType");
  const videoId = at(value, "watchEndpoint", "videoId");
  return {
    ...(typeof browseId === "string" ? { browseId } : {}),
    ...(typeof pageType === "string" ? { pageType: pageType.replace("MUSIC_PAGE_TYPE_", "") } : {}),
    ...(typeof videoId === "string" ? { videoId } : {}),
  };
}

function runs(text: unknown): Run[] {
  return list(at(text, "runs")).flatMap((run) => {
    const words = at(run, "text");
    return typeof words === "string" ? [{ text: words, ...endpoint(at(run, "navigationEndpoint")) }] : [];
  });
}

export function plain(text: unknown): string {
  const simple = at(text, "simpleText");
  return (typeof simple === "string" ? simple : runs(text).map((run) => run.text).join("")).trim();
}

/** A line split at its " • " separators, each part keeping its links. */
function parts(line: Run[]): Run[][] {
  const out: Run[][] = [[]];
  for (const run of line) {
    if (/^\s*•\s*$/.test(run.text)) out.push([]);
    else out.at(-1)!.push(run);
  }
  return out.filter((part) => part.length > 0);
}

const words = (part: Run[]): string => part.map((run) => run.text).join("").trim();

const TIME = /^\d+(?::\d{2}){1,2}$/;

function clock(text: string): number | undefined {
  if (!TIME.test(text)) return undefined;
  return text.split(":").reduce((sum, part) => sum * 60 + Number(part), 0) * 1000;
}

const YEAR = /^(?:19|20)\d{2}$/;
const KIND_WORD = /^(?:song|video|album|single|ep|audiobook|playlist|auto playlist|artist|profile|episode|podcast|station|mix)$/i;
const COUNT = /^([\d,.]+)([KMB]?)\s+(?:songs?|tracks?|videos?)$/i;

const isArtistLink = (run: Run): boolean =>
  run.browseId !== undefined && /^(?:ARTIST|USER_CHANNEL|LIBRARY_ARTIST|UNKNOWN)$/.test(run.pageType ?? "");

/** Library pages address an artist as "MPLAUC…"; their own page is "UC…". */
const artistId = (browseId: string): string => browseId.replace(/^MPLA(?=UC)/, "");
const playlistId = (browseId: string): string => browseId.replace(/^VL/, "");

function artistsOf(line: Run[]): ArtistRef[] {
  const linked = line.filter(isArtistLink).map((run) => ({ name: run.text.trim(), providerId: artistId(run.browseId!) }));
  if (linked.length > 0) return linked;
  // Artists without a page of their own are plain words.
  const part = parts(line).find(
    (part) => !part.some((run) => run.pageType === "ALBUM") && !KIND_WORD.test(words(part)) && !TIME.test(words(part)) && !isTally(words(part)),
  );
  return part ? [{ name: words(part) }] : [];
}

/** "1.2B plays", "269M monthly audience". */
const isTally = (text: string): boolean => /^[\d,.]+[KMB]?\s+(?:plays?|views?|monthly audience|subscribers?|likes?)$/i.test(text);

// Pictures --------------------------------------------------------------------

/** Album covers come at any size asked for; video stills only at the ones offered. */
function sized(url: string, width: number, height: number): string {
  return url.replace(/=(?:w\d+-h\d+|s\d+)([^/]*)$/, `=w${width}-h${height}$1`);
}

function sizesIn(value: unknown): unknown[] {
  if (typeof value !== "object" || value === null) return [];
  for (const [key, child] of Object.entries(value)) {
    const sizes = key === "thumbnails" ? list(child) : sizesIn(child);
    if (sizes.length > 0) return sizes;
  }
  return [];
}

export function artwork(value: unknown, width = 544, height = width): ArtworkRef | undefined {
  const sizes = sizesIn(value);
  let best: { url: string; width: number; height: number } | undefined;
  for (const size of sizes) {
    const url = at(size, "url");
    if (typeof url !== "string") continue;
    const candidate = { url: url.replace(/^\/\//, "https://"), width: Number(at(size, "width")) || 0, height: Number(at(size, "height")) || 0 };
    if (!best || candidate.width > best.width) best = candidate;
  }
  if (!best) return undefined;
  const url = sized(best.url, width, height);
  if (url !== best.url) return { url, width, height };
  return { url, ...(best.width ? { width: best.width } : {}), ...(best.height ? { height: best.height } : {}) };
}

// Rows and cards --------------------------------------------------------------

/** What a row inherits from the page it is on: album rows name neither cover nor artist. */
export interface RowContext {
  album?: string;
  artists?: ArtistRef[];
  artwork?: ArtworkRef;
}

/** An entry; `null` for things Cadence has no place for; undefined when the node can't be read. */
type Read = CatalogEntry | null | undefined;

function song(fields: {
  videoId: string;
  title: string;
  artists: ArtistRef[];
  album?: string | undefined;
  durationMs?: number | undefined;
  artwork?: ArtworkRef | undefined;
  trackNumber?: number | undefined;
  playable?: boolean;
}): CatalogEntry {
  const track: TrackRef = {
    id: `${ROUTE}:${fields.videoId}`,
    route: ROUTE,
    provider: PROVIDER,
    title: fields.title,
    artists: fields.artists,
    ...(fields.album ? { album: fields.album } : {}),
    durationMs: fields.durationMs ?? 0,
    ...(fields.trackNumber ? { trackNumber: fields.trackNumber } : {}),
    ...(fields.artwork ? { artwork: fields.artwork } : {}),
    source: { kind: "provider", providerItemId: fields.videoId },
    availability: fields.playable === false ? "unavailable" : "available",
    ...(fields.playable === false ? { availabilityDetail: "This song isn't available on YouTube Music." } : {}),
  };
  return { kind: "song", track };
}

function container(kind: "album" | "playlist", browseId: string, title: string, line: Run[], art: ArtworkRef | undefined): CatalogEntry {
  const said = parts(line).map(words).filter((part) => part !== "" && !KIND_WORD.test(part));
  const year = said.map((part) => (YEAR.test(part) ? Number(part) : undefined)).find((year) => year !== undefined);
  const count = said.map((part) => part.match(COUNT)).find((match) => match && !match[2])?.[1];
  const subtitle = said.filter((part) => !YEAR.test(part) && !COUNT.test(part) && !isTally(part)).join(" · ");
  const value: CatalogContainer = {
    kind,
    id: kind === "playlist" ? playlistId(browseId) : browseId,
    route: ROUTE,
    provider: PROVIDER,
    title,
    ...(subtitle ? { subtitle } : {}),
    ...(art ? { artwork: art } : {}),
    ...(count ? { itemCount: Number(count.replaceAll(",", "")) } : {}),
    ...(year ? { year } : {}),
  };
  return kind === "album" ? { kind, album: value } : { kind, playlist: value };
}

function artistEntry(browseId: string, name: string, art: ArtworkRef | undefined): CatalogEntry {
  const artist: CatalogArtist = {
    kind: "artist",
    id: artistId(browseId),
    route: ROUTE,
    provider: PROVIDER,
    name,
    ...(art ? { artwork: art } : {}),
  };
  return { kind: "artist", artist };
}

/** A page link as the entry it opens; undefined when the kind of page is a new one. */
function pageEntry(link: Omit<Run, "text">, title: string, line: Run[], art: ArtworkRef | undefined): Read {
  const { browseId, pageType } = link;
  if (browseId === undefined) return undefined;
  switch (pageType) {
    case "ALBUM":
      return container("album", browseId, title, line, art);
    case "PLAYLIST":
      // "Episodes for Later" is a list of podcasts.
      return browseId === "VLSE" ? null : container("playlist", browseId, title, line, art);
    case "ARTIST":
    case "LIBRARY_ARTIST":
      return artistEntry(browseId, title, art);
    default:
      return browseId.startsWith("MPRE")
        ? container("album", browseId, title, line, art)
        : browseId.startsWith("VL")
          ? container("playlist", browseId, title, line, art)
          : null; // podcasts, episodes, people's channels, audiobooks
  }
}

/** A row in a list: `musicResponsiveListItemRenderer`. */
function readRow(node: Node, context: RowContext): Read {
  const columns = list(node.flexColumns).map((column) => runs(at(column, "musicResponsiveListItemFlexColumnRenderer", "text")));
  const heading = columns[0] ?? [];
  const title = words(heading);
  if (!title) return undefined;
  const rest = columns.slice(1).flatMap((column, index) => (index > 0 && column.length > 0 ? [{ text: " • " }, ...column] : column));
  const art = artwork(node.thumbnail);
  const link = endpoint(node.navigationEndpoint);
  if (link.browseId !== undefined) return pageEntry(link, title, rest, art);

  const play = endpoint(at(node, "overlay", "musicItemThumbnailOverlayRenderer", "content", "musicPlayButtonRenderer", "playNavigationEndpoint"));
  const itemId = at(node, "playlistItemData", "videoId");
  const videoId = typeof itemId === "string" ? itemId : (heading.find((run) => run.videoId)?.videoId ?? play.videoId);
  const greyed = node.musicItemRendererDisplayPolicy === "MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT";
  if (videoId === undefined) return greyed ? null : undefined;
  if (heading.some((run) => run.pageType === "NON_MUSIC_AUDIO_TRACK_PAGE")) return null;

  const fixed = list(node.fixedColumns).map((column) => plain(at(column, "musicResponsiveListItemFixedColumnRenderer", "text")));
  const durationMs = [...fixed, ...rest.map((run) => run.text.trim())].map(clock).find((ms) => ms !== undefined);
  const artists = artistsOf(rest);
  return song({
    videoId,
    title,
    artists: artists.length > 0 ? artists : (context.artists ?? []),
    album: rest.find((run) => run.pageType === "ALBUM")?.text.trim() ?? context.album,
    durationMs,
    artwork: art ?? context.artwork,
    trackNumber: Number(plain(node.index)) || undefined,
    playable: !greyed,
  });
}

/** A card on a shelf or in a grid: `musicTwoRowItemRenderer`. */
function readCard(node: Node): Read {
  const title = plain(node.title);
  if (!title) return undefined;
  const line = runs(node.subtitle);
  const art = artwork(node.thumbnailRenderer);
  const link = endpoint(node.navigationEndpoint);
  if (link.browseId !== undefined) return pageEntry(link, title, line, art);
  if (link.videoId !== undefined) return song({ videoId: link.videoId, title, artists: artistsOf(line), artwork: art });
  // "New playlist" makes one; a radio mix has no page to open.
  if (at(node.navigationEndpoint, "createPlaylistEndpoint") || at(node.navigationEndpoint, "watchPlaylistEndpoint")) return null;
  return undefined;
}

/** The best match above search results: `musicCardShelfRenderer`, with a few songs of its own. */
function readTopHit(node: Node): Read {
  const heading = runs(node.title);
  const title = words(heading);
  if (!title) return undefined;
  const link = heading.find((run) => run.browseId ?? run.videoId) ?? endpoint(node.onTap);
  const line = runs(node.subtitle);
  const art = artwork(node.thumbnail);
  if (link.browseId !== undefined) return pageEntry(link, title, line, art);
  if (link.videoId === undefined) return undefined;
  const durationMs = line.map((run) => clock(run.text.trim())).find((ms) => ms !== undefined);
  return song({
    videoId: link.videoId,
    title,
    artists: artistsOf(line),
    album: line.find((run) => run.pageType === "ALBUM")?.text.trim(),
    durationMs,
    artwork: art,
  });
}

const ROW = "musicResponsiveListItemRenderer";
const CARD = "musicTwoRowItemRenderer";
const TOP_HIT = "musicCardShelfRenderer";

export interface Entries {
  entries: CatalogEntry[];
  /** There were rows, and none of them could be read: the reply changed shape. */
  unreadable: boolean;
}

/** Every row and card under `value`, in order. */
export function entriesIn(value: unknown, context: RowContext = {}): Entries {
  const entries: CatalogEntry[] = [];
  let lost = 0;
  const take = (read: Read): void => {
    if (read) entries.push(read);
    else if (read === undefined) lost++;
  };
  for (const { name, node } of findAll(value, [ROW, CARD, TOP_HIT])) {
    if (name === ROW) take(readRow(node, context));
    else if (name === CARD) take(readCard(node));
    else {
      const hit = readTopHit(node);
      take(hit);
      // The songs under an artist don't repeat whose they are.
      const more = entriesIn(node.contents, hit?.kind === "artist" ? { artists: [{ name: hit.artist.name, providerId: hit.artist.id }] } : context);
      entries.push(...more.entries);
    }
  }
  return { entries, unreadable: entries.length === 0 && lost > 0 };
}

/** The ticket for the next stretch of a list, when it has one. */
export function continuationIn(value: unknown): string | undefined {
  const old = at(find(value, "nextContinuationData"), "continuation");
  if (typeof old === "string") return old;
  const token = at(find(find(value, "continuationItemRenderer"), "continuationCommand"), "token");
  return typeof token === "string" ? token : undefined;
}

/** The artists and album a line of text links to, for "Go to …". */
export function linksIn(text: unknown): CatalogEntry[] {
  return runs(text).flatMap((run) => {
    const entry = pageEntry(run, run.text.trim(), [], undefined);
    return entry && (entry.kind === "album" || entry.kind === "artist") ? [entry] : [];
  });
}

// Page headers ----------------------------------------------------------------

export interface PageHeader {
  title: string;
  /** The artists of an album, or who made a playlist. */
  by: ArtistRef[];
  artwork?: ArtworkRef;
}

const HEADERS = ["musicResponsiveHeaderRenderer", "musicDetailHeaderRenderer"] as const;

export function headerOf(data: unknown): PageHeader | undefined {
  const node = findAll(data, HEADERS)[0]?.node;
  if (!node) return undefined;
  const title = plain(node.title);
  if (!title) return undefined;
  let by = artistsOf(runs(node.straplineTextOne));
  if (by.length === 0) {
    const owner = at(node, "facepile", "avatarStackViewModel", "text", "content");
    if (typeof owner === "string" && owner !== "") by = [{ name: owner }];
  }
  if (by.length === 0) by = runs(node.subtitle).filter(isArtistLink).map((run) => ({ name: run.text.trim(), providerId: run.browseId! }));
  const art = artwork(node.thumbnail);
  return { title, by, ...(art ? { artwork: art } : {}) };
}
