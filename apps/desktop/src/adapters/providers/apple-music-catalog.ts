/**
 * Apple Music catalog layer — pure functions, no Electron imports.
 *
 * Maps Cadence CatalogRequests onto amp-api.music.apple.com paths and
 * normalizes Apple Music API resources into protocol types. The adapter
 * supplies `amp(path, params, method?)` which executes inside the
 * music.apple.com page (MusicKit's own developer token + user token).
 */

import { SEARCH_TOP_SECTION_ID } from "@cadence/protocol";
import type {
  ArtistDetails,
  ArtworkRef,
  CatalogEntry,
  CatalogEntryKind,
  CatalogPage,
  CatalogRequest,
  CatalogSection,
  CatalogContainer,
  LyricLine,
  LyricWord,
  TrackRef,
} from "@cadence/protocol";

export class CatalogError extends Error {
  constructor(
    message: string,
    readonly retriable: boolean,
    readonly needsAuth = false,
  ) {
    super(message);
  }
}

/** Executes a MusicKit api call inside the provider page. */
export type AmpCall = (
  path: string,
  params?: Record<string, string | number>,
  method?: "get" | "post" | "delete",
) => Promise<unknown>;

// --- resource normalization -------------------------------------------------

interface AmArtwork {
  url?: string;
  bgColor?: string;
  height?: number;
  width?: number;
}

/** A song with Apple's analysis of it. */
interface AmAnalysed {
  attributes?: { isrc?: unknown };
  relationships?: {
    "audio-analysis"?: {
      data?: {
        attributes?: {
          bpm?: { main?: unknown };
          beats?: { beatsInMilliseconds?: unknown; barsInMilliseconds?: unknown };
          energy?: { main?: unknown };
          danceability?: { main?: unknown };
        };
      }[];
    };
  };
}

interface AmPlayParams {
  id?: string;
  kind?: string;
  catalogId?: string;
  isLibrary?: boolean;
}

interface AmAttributes {
  name?: string;
  artistName?: string;
  albumArtistName?: string;
  albumName?: string;
  curatorName?: string;
  durationInMillis?: number;
  trackNumber?: number;
  discNumber?: number;
  trackCount?: number;
  releaseDate?: string;
  genreNames?: string[];
  artwork?: AmArtwork;
  playParams?: AmPlayParams;
  contentRating?: string;
  url?: string;
  editorialNotes?: { short?: string; standard?: string };
  title?: { stringForDisplay?: string };
  reason?: { stringForDisplay?: string };
  description?: { standard?: string; short?: string };
  isLive?: boolean;
  // Artists only, and only when asked for with `extend`.
  artistBio?: string;
  bornOrFormed?: string;
  isGroup?: boolean;
  origin?: string;
  editorialArtwork?: Record<string, AmArtwork | undefined>;
}

interface AmResource {
  id: string;
  type: string;
  href?: string;
  attributes?: AmAttributes;
  relationships?: {
    tracks?: { data?: AmResource[]; next?: string; meta?: { total?: number } };
    contents?: { data?: AmResource[] };
    artists?: { data?: AmResource[] };
    albums?: { data?: AmResource[] };
    catalog?: { data?: AmResource[] };
    station?: { data?: AmResource[] };
  };
  views?: Record<string, { data?: AmResource[]; next?: string } | undefined>;
}

const ROUTE = "apple-musickit" as const;

function artwork(aw: AmArtwork | undefined, size = 600) {
  if (!aw?.url) return undefined;
  const url = aw.url.replace("{w}", String(size)).replace("{h}", String(size));
  return { url, width: size, height: size };
}

/**
 * The photograph Apple's own artist page opens with, `width` pixels across.
 * The other editorial pictures are banners four times as wide as they are
 * high, often with the artist's name or a logo set into them.
 */
function wideArtwork(art: AmAttributes["editorialArtwork"], width = 2400): ArtworkRef | undefined {
  const aw = art?.centeredFullscreenBackground;
  if (!aw?.url || !aw.width || !aw.height) return undefined;
  const w = Math.min(width, aw.width);
  const h = Math.round((w * aw.height) / aw.width);
  return { url: aw.url.replace("{w}", String(w)).replace("{h}", String(h)), width: w, height: h };
}

const MONTHS = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

/** "June 17, 1987", "June 1987" or "1987" as an ISO date of the same exactness. */
function isoDate(text: string): string | undefined {
  const m = text.trim().match(/^(?:([a-z]+)\.? (?:(\d{1,2}), )?)?(\d{4})$/i);
  if (!m) return /^\d{4}(-\d{2}){0,2}$/.test(text.trim()) ? text.trim() : undefined;
  const month = m[1] ? MONTHS.indexOf(m[1].toLowerCase()) + 1 : 0;
  if (!month) return m[3];
  return [m[3], String(month).padStart(2, "0"), ...(m[2] ? [m[2].padStart(2, "0")] : [])].join("-");
}

/** Apple marks up its biographies; the page shows plain text. */
function plainText(html: string): string {
  return decodeEntities(html.replace(/<(?:br|\/p)[^>]*>/gi, "\n").replace(/<[^>]*>/g, ""))
    .replace(/[ \t]+/g, " ")
    .replace(/ ?\n[\n ]*/g, "\n")
    .trim();
}

function artistDetails(r: AmResource): ArtistDetails {
  const a = r.attributes ?? {};
  const wide = wideArtwork(a.editorialArtwork);
  const bio = a.artistBio ? plainText(a.artistBio) : "";
  const since = a.bornOrFormed ? isoDate(a.bornOrFormed) : undefined;
  const station = entriesOf(r.relationships?.station?.data)[0];
  return {
    ...(wide ? { wideArtwork: wide } : {}),
    ...(a.genreNames?.[0] ? { genre: a.genreNames[0] } : {}),
    ...(a.origin ? { origin: a.origin } : {}),
    ...(since ? { bornOrFormed: since } : {}),
    ...(a.isGroup ? { isGroup: true } : {}),
    ...(bio ? { bio } : {}),
    ...(station?.kind === "station" ? { station: station.station } : {}),
  };
}

/** An artist page's sections in reading order, as `[view, title, most entries]`. */
const ARTIST_VIEWS: [string, string, number][] = [
  ["top-songs", "Top Songs", 20],
  ["latest-release", "Latest Release", 1],
  ["featured-albums", "Essential Albums", 10],
  ["full-albums", "Albums", 100],
  ["singles", "Singles & EPs", 100],
  ["live-albums", "Live Albums", 40],
  ["compilation-albums", "Compilations", 40],
  ["featured-playlists", "Artist Playlists", 20],
  ["appears-on-albums", "Appears On", 20],
  ["similar-artists", "Similar Artists", 20],
];

function yearOf(releaseDate?: string): number | undefined {
  const y = releaseDate ? parseInt(releaseDate.slice(0, 4), 10) : NaN;
  return Number.isFinite(y) ? y : undefined;
}

function baseType(type: string): string {
  return type.replace(/^library-/, "");
}

function isLibraryResource(r: AmResource): boolean {
  return r.type.startsWith("library-") || r.attributes?.playParams?.isLibrary === true;
}

/** An Apple song resource -> a Cadence TrackRef. */
export function songToTrack(r: AmResource): TrackRef {
  const a = r.attributes ?? {};
  const pp = a.playParams;
  const library = isLibraryResource(r);
  const catalogId = pp?.catalogId;
  const playId = catalogId ?? pp?.id ?? r.id;
  const source = library
    ? {
        kind: "provider" as const,
        providerItemId: pp?.id ?? r.id,
        uri: `am:library-song:${pp?.id ?? r.id}`,
        // The catalog twin — lyrics and catalog lookups key off this id.
        ...(catalogId ? { catalogId } : {}),
      }
    : { kind: "provider" as const, providerItemId: playId, uri: `am:song:${playId}` };
  // Apple may give one display credit for several people. Only pair names with
  // their own catalog IDs, never split a band name on punctuation.
  const related = r.relationships?.artists?.data ?? [];
  const named = related.flatMap(({ id, type, attributes }) =>
    attributes?.name ? [{ name: attributes.name, ...(id && type === "artists" ? { providerId: id } : {}) }] : [],
  );
  const only = related.length === 1 && related[0]?.type === "artists" ? related[0].id : undefined;
  const track: TrackRef = {
    id: `${ROUTE}:${r.id}`,
    route: ROUTE,
    provider: "apple",
    title: a.name ?? "Unknown title",
    artists: named.length && named.length === related.length
      ? named
      : [{ name: a.artistName ?? "Unknown artist", ...(only ? { providerId: only } : {}) }],
    durationMs: a.durationInMillis ?? 0,
    source,
    availability: pp !== undefined ? "available" : "unknown",
    ...(pp === undefined ? { availabilityDetail: "No play parameters returned" } : {}),
  };
  if (a.albumName) track.album = a.albumName;
  if (typeof a.trackNumber === "number") track.trackNumber = a.trackNumber;
  if (typeof a.discNumber === "number") track.discNumber = a.discNumber;
  const year = yearOf(a.releaseDate);
  if (year !== undefined) track.year = year;
  if (a.genreNames?.length) track.genre = a.genreNames;
  const aw = artwork(a.artwork);
  if (aw) track.artwork = aw;
  return track;
}

function containerFor(r: AmResource): CatalogContainer {
  const a = r.attributes ?? {};
  const kind = baseType(r.type) === "playlists" ? "playlist" : "album";
  const c: CatalogContainer = {
    kind,
    id: r.id,
    route: ROUTE,
    provider: "apple",
    title: a.name ?? (kind === "playlist" ? "Untitled playlist" : "Untitled album"),
    ...(isLibraryResource(r) ? { isLibraryItem: true } : {}),
  };
  const sub = a.artistName ?? a.curatorName;
  if (sub) c.subtitle = sub;
  const aw = artwork(a.artwork);
  if (aw) c.artwork = aw;
  if (typeof a.trackCount === "number") c.itemCount = a.trackCount;
  const year = yearOf(a.releaseDate);
  if (year !== undefined) c.year = year;
  if (a.releaseDate) c.releaseDate = a.releaseDate;
  return c;
}

/** Any Apple resource -> a section entry (null when unrepresentable). */
export function resourceToEntry(r: AmResource): CatalogEntry | null {
  const t = baseType(r.type);
  if (t === "songs" || t === "music-videos") return { kind: "song", track: songToTrack(r) };
  if (t === "albums") return { kind: "album", album: containerFor(r) };
  if (t === "playlists") return { kind: "playlist", playlist: containerFor(r) };
  if (t === "artists") {
    const a = r.attributes ?? {};
    const aw = artwork(a.artwork);
    return {
      kind: "artist",
      artist: {
        kind: "artist",
        id: r.id,
        route: ROUTE,
        provider: "apple",
        name: a.name ?? "Unknown artist",
        ...(aw ? { artwork: aw } : {}),
        ...(a.genreNames?.[0] ? { genre: a.genreNames[0] } : {}),
      },
    };
  }
  if (t === "stations") {
    const a = r.attributes ?? {};
    const aw = artwork(a.artwork);
    return {
      kind: "station",
      station: {
        kind: "station",
        id: r.id,
        route: ROUTE,
        provider: "apple",
        name: a.name ?? "Radio",
        ...(a.editorialNotes?.short ? { subtitle: a.editorialNotes.short } : {}),
        ...(aw ? { artwork: aw } : {}),
      },
    };
  }
  return null;
}

function entriesOf(list: AmResource[] | undefined): CatalogEntry[] {
  const out: CatalogEntry[] = [];
  for (const r of list ?? []) {
    const e = resourceToEntry(r);
    if (e) out.push(e);
  }
  return out;
}

// --- TTML -> LRC ---------------------------------------------------------------


const TIME_UNITS: Record<string, number> = { h: 3600, m: 60, s: 1, ms: 0.001 };

/**
 * A TTML clock value in seconds. Apple writes times under a minute as bare
 * seconds ("13.735") and later ones as "1:02.345"; offset forms ("12.5s")
 * and full "hh:mm:ss.fff" also parse.
 */
export function ttmlTimeToSeconds(v: string): number | null {
  const t = v.trim();
  const offset = t.match(/^(\d+(?:\.\d+)?)(h|ms|m|s)$/);
  if (offset) return parseFloat(offset[1] ?? "0") * (TIME_UNITS[offset[2] ?? "s"] ?? 1);
  const clock = t.match(/^(?:(\d+):)?(?:(\d+):)?(\d+(?:\.\d+)?)$/);
  if (!clock) return null;
  const whole = [clock[1], clock[2]].filter((x): x is string => x !== undefined).reduce((acc, x) => acc * 60 + parseInt(x, 10), 0);
  return whole * 60 + parseFloat(clock[3] ?? "0");
}

const NAMED_ENTITIES: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", nbsp: " " };

function decodeEntities(s: string): string {
  return s.replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);/gi, (whole, e: string) => {
    if (e.startsWith("#")) {
      const cp = e[1] === "x" || e[1] === "X" ? parseInt(e.slice(2), 16) : parseInt(e.slice(1), 10);
      return Number.isFinite(cp) && cp > 0 && cp <= 0x10ffff ? String.fromCodePoint(cp) : whole;
    }
    return NAMED_ENTITIES[e.toLowerCase()] ?? whole;
  });
}

const tidy = (s: string) => s.replace(/\s+/g, " ").trim();

function attrOf(attrs: string, name: string): string | undefined {
  const m = attrs.match(new RegExp(`(?:^|\\s)${name}\\s*=\\s*(["'])(.*?)\\1`));
  return m?.[2];
}

export interface TtmlLine {
  /** Seconds, or null when the line carries no timing. */
  at: number | null;
  /** Seconds, or null when unknown. */
  end: number | null;
  text: string;
  /** Word timing (Apple's syllable lyrics); absent when any part is untimed. */
  words?: LyricWord[];
  background?: LyricWord[];
}

interface OpenSpan {
  isBg: boolean;
  ignore: boolean;
  timing: { startMs: number; endMs: number } | null;
  word: LyricWord | null;
}

function spanTiming(attrs: string): OpenSpan["timing"] {
  const begin = attrOf(attrs, "begin");
  const end = attrOf(attrs, "end");
  const dur = attrOf(attrs, "dur");
  const b = begin === undefined ? null : ttmlTimeToSeconds(begin);
  const e =
    end !== undefined
      ? ttmlTimeToSeconds(end)
      : b !== null && dur !== undefined
        ? (() => {
            const d = ttmlTimeToSeconds(dur);
            return d === null ? null : b + d;
          })()
        : null;
  if (b === null || e === null) return null;
  const startMs = Math.round(b * 1000);
  const endMs = Math.max(startMs, Math.round(e * 1000));
  return { startMs, endMs };
}

/** Collapse runs of whitespace in a word list, moving leading spaces onto the previous word. */
function tidyWords(words: LyricWord[]): LyricWord[] {
  const out: LyricWord[] = [];
  for (const w of words) {
    let text = w.text.replace(/\s+/g, " ");
    if (!text.trim()) {
      if (out.length && !out[out.length - 1]!.text.endsWith(" ")) {
        out[out.length - 1]!.text += " ";
      }
      continue;
    }
    if (text.startsWith(" ")) {
      if (out.length && !out[out.length - 1]!.text.endsWith(" ")) {
        out[out.length - 1]!.text += " ";
      }
      text = text.trimStart();
    }
    out.push({ ...w, text });
  }
  return out;
}

const PUNCT_ONLY = /^[\p{P}\p{S}\s]+$/u;
const OPENING_PUNCT = /^[\s(\[{«“‘¡¿"']+$/u;

/**
 * Read the lines of an Apple TTML document. Only `<body>` is read, so the
 * translations and songwriter credits in `<head>` stay out. Background
 * vocals (`ttm:role="x-bg"`) follow the lead line in parentheses rather than
 * running into it, and a line with no time of its own takes its first word's.
 * In word-timed documents each line also carries its words.
 */
export function parseTtmlLines(ttml: string): TtmlLine[] {
  ttml = ttml.replace(/<!--[\s\S]*?-->/g, "");
  const bodyAt = ttml.search(/<(?:[\w-]+:)?body[\s>]/);
  const src = bodyAt >= 0 ? ttml.slice(bodyAt) : ttml;
  const lines: TtmlLine[] = [];
  let inLine = false;
  let at: number | null = null;
  let end: number | null = null;
  let lead = "";
  let backing = "";
  let leadWords: LyricWord[] = [];
  let bgWords: LyricWord[] = [];
  let pendingLeadPrefix = "";
  let pendingBgPrefix = "";
  let untimed = false;
  let spans: OpenSpan[] = [];
  const token = /<(\/?)(?:[\w-]+:)?([\w-]+)([^>]*?)(\/?)>|([^<]+)/g;
  for (const m of src.matchAll(token)) {
    const raw = m[5];
    if (raw !== undefined) {
      if (!inLine || spans.some((x) => x.ignore)) continue;
      const text = decodeEntities(raw);
      const inBg = spans.some((x) => x.isBg);
      if (inBg) backing += text;
      else lead += text;
      const list = inBg ? bgWords : leadWords;
      if (!text.trim()) {
        // Space between words belongs to the word before it.
        const last = list[list.length - 1];
        if (last) last.text += text;
        continue;
      }
      const owner = [...spans].reverse().find((x) => x.timing !== null);
      // Punctuation outside a timed span (or on a container span wrapping timed inner spans,
      // such as `<span ttm:role="x-bg">(<span ...>yeah</span>)</span>`) attaches to the
      // neighbouring timed word rather than invalidating the whole track's syllable timing.
      if (
        PUNCT_ONLY.test(text) &&
        (!owner?.timing || owner.isBg || (owner.word && list[list.length - 1] !== owner.word))
      ) {
        const last = list[list.length - 1];
        if (OPENING_PUNCT.test(text) || !last) {
          if (inBg) pendingBgPrefix += text;
          else pendingLeadPrefix += text;
        } else {
          last.text += text;
        }
        continue;
      }
      if (!owner?.timing) {
        untimed = true;
        continue;
      }
      if (!owner.word || list[list.length - 1] !== owner.word) {
        const prefix = inBg ? pendingBgPrefix : pendingLeadPrefix;
        if (inBg) pendingBgPrefix = "";
        else pendingLeadPrefix = "";
        owner.word = { text: prefix, ...owner.timing };
        list.push(owner.word);
      }
      owner.word.text += text;
      continue;
    }
    const closing = m[1] === "/";
    const name = m[2];
    const attrs = m[3] ?? "";
    const selfClosing = m[4] === "/";
    if (name === "p") {
      if (!closing) {
        inLine = !selfClosing;
        const begin = attrOf(attrs, "begin");
        const finish = attrOf(attrs, "end");
        const dur = attrOf(attrs, "dur");
        at = begin === undefined ? null : ttmlTimeToSeconds(begin);
        end =
          finish !== undefined
            ? ttmlTimeToSeconds(finish)
            : at !== null && dur !== undefined
              ? (() => {
                  const d = ttmlTimeToSeconds(dur);
                  return d === null ? null : at + d;
                })()
              : null;
        lead = "";
        backing = "";
        leadWords = [];
        bgWords = [];
        pendingLeadPrefix = "";
        pendingBgPrefix = "";
        untimed = false;
        spans = [];
      } else if (inLine) {
        inLine = false;
        if (pendingLeadPrefix && leadWords.length) leadWords[leadWords.length - 1]!.text += pendingLeadPrefix;
        if (pendingBgPrefix && bgWords.length) bgWords[bgWords.length - 1]!.text += pendingBgPrefix;
        const main = tidy(lead);
        const bg = tidy(backing);
        const shownBg = bg && !/^\(.*\)$/.test(bg) ? `(${bg})` : bg;
        const text = [main, shownBg].filter(Boolean).join(" ");
        if (!text) continue;
        const line: TtmlLine = { at, end, text };
        const words = tidyWords(leadWords);
        const background = tidyWords(bgWords);
        if (!untimed && (words.length || background.length)) {
          line.words = words;
          if (background.length) line.background = background;
          const all = [...words, ...background];
          line.at ??= Math.min(...all.map((w) => w.startMs)) / 1000;
          line.end ??= Math.max(...all.map((w) => w.endMs)) / 1000;
        }
        lines.push(line);
      }
    } else if (!inLine) {
      continue;
    } else if (name === "span") {
      if (closing) spans.pop();
      else {
        const role = attrOf(attrs, "ttm:role");
        const isBg = role === "x-bg";
        const ignore = role === "x-translation" || role === "x-roman" || role === "x-translit";
        // Separate one background phrase from the next.
        if (isBg && !spans.some((x) => x.isBg) && backing.trim()) {
          backing += " ";
          const last = bgWords[bgWords.length - 1];
          if (last) last.text += " ";
        }
        // Inherit the clock, but give the backing phrase its own word.
        const timing = spanTiming(attrs) ?? (isBg ? [...spans].reverse().find((s) => s.timing)?.timing ?? null : null);
        if (at === null && timing && !ignore) at = timing.startMs / 1000;
        if (!selfClosing) spans.push({ isBg, ignore, timing, word: null });
      }
    } else if (name === "br") {
      if (spans.some((x) => x.ignore)) continue;
      if (spans.some((x) => x.isBg)) backing += " ";
      else lead += " ";
      const list = spans.some((x) => x.isBg) ? bgWords : leadWords;
      const last = list[list.length - 1];
      if (last) last.text += " ";
    }
  }
  return lines;
}

/**
 * Word timing for a whole document, or undefined unless every line has it
 * (a half word-timed song would switch styles mid-way).
 */
export function ttmlWordLines(lines: TtmlLine[]): LyricLine[] | undefined {
  if (!lines.length || !lines.every((l) => (l.words?.length ?? 0) > 0 || (l.background?.length ?? 0) > 0)) return undefined;
  return lines.map((l) => {
    const words = l.words ?? [];
    const bg = l.background ?? [];
    const all = [...words, ...bg];
    const maxEnd = all.reduce((acc, w) => Math.max(acc, w.endMs), 0);
    return {
      startMs: Math.round((l.at ?? 0) * 1000),
      endMs: Math.round((l.end ?? 0) * 1000) || maxEnd,
      words,
      ...(bg.length ? { background: bg } : {}),
    };
  });
}

function lrcStamp(seconds: number): string {
  const s = Math.max(0, seconds);
  const m = Math.floor(s / 60);
  const rem = (s - m * 60).toFixed(2);
  if (rem === "60.00") {
    return `[${String(m + 1).padStart(2, "0")}:00.00]`;
  }
  return `[${String(m).padStart(2, "0")}:${rem.padStart(5, "0")}]`;
}

/**
 * Convert Apple TTML lyrics to LRC. Unsynced lyrics come back as plain
 * lines. In synced lyrics, an untimed line keeps the previous line's time so
 * it still shows instead of being dropped.
 */
export function ttmlToLrc(ttml: string | TtmlLine[]): string {
  const lines = typeof ttml === "string" ? parseTtmlLines(ttml) : ttml;
  if (lines.length === 0) return "";
  if (lines.every((l) => l.at === null)) return lines.map((l) => l.text).join("\n");
  let last = 0;
  return lines
    .map((l) => {
      last = l.at ?? last;
      return `${lrcStamp(last)}${l.text}`;
    })
    .join("\n");
}

// --- request plumbing ---------------------------------------------------------

export interface AppleCatalogDeps {
  amp: AmpCall;
  storefront(): Promise<string>;
  /** When known false, skip authenticated `/v1/me/*` calls that would 403. */
  isAuthorized?: () => boolean;
}

interface PagedBlock {
  data?: AmResource[];
  next?: string;
  href?: string;
  meta?: { total?: number };
}

function offsetFromNext(next: unknown): number | undefined {
  if (typeof next !== "string") return undefined;
  const m = next.match(/offset=(\d+)/);
  return m ? parseInt(m[1] ?? "0", 10) : undefined;
}

const ALL_SEARCH_TYPES: CatalogEntryKind[] = ["song", "album", "playlist", "artist", "station"];

const TYPE_PARAM: Record<string, string> = {
  song: "songs",
  album: "albums",
  playlist: "playlists",
  artist: "artists",
  station: "stations",
};

export class AppleMusicCatalog {
  /** Remembered total track counts for recently opened library playlists (bounded). */
  private readonly playlistTotals = new Map<string, number>();

  constructor(private deps: AppleCatalogDeps) {}

  private rememberTotal(path: string, total: number | undefined): void {
    if (typeof total !== "number" || !Number.isFinite(total)) return;
    if (this.playlistTotals.size >= 32 && !this.playlistTotals.has(path)) {
      const oldest = this.playlistTotals.keys().next().value;
      if (oldest !== undefined) this.playlistTotals.delete(oldest);
    }
    this.playlistTotals.set(path, total);
  }

  async query(req: CatalogRequest): Promise<CatalogPage> {
    switch (req.kind) {
      case "search":
        return this.search(req);
      case "home":
        return this.home();
      case "browse":
        return this.browse();
      case "radio":
        return this.radio();
      case "album":
        return this.detail("albums", req.id, false, req.offset, req.limit);
      case "playlist":
        return this.detail("playlists", req.id, false, req.offset, req.limit);
      case "artist":
        return this.artist(req.id);
      case "library":
        return this.library(req);
      case "libraryDetail":
        return this.detail(req.collection, req.id, true, req.offset, req.limit);
      case "lyrics":
        return this.lyrics(req.songId);
      case "songLinks":
        return this.songLinks(req.songId);
      case "beats":
        return this.beats(req.songId);
      case "addToLibrary":
        return this.addToLibrary(req.ids);
    }
  }

  private async sf(): Promise<string> {
    return (await this.deps.storefront()) || "us";
  }

  private async amp(path: string, params?: Record<string, string | number>, method?: "get" | "post" | "delete") {
    try {
      return await this.deps.amp(path, params, method);
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      const needsAuth = /\b401\b|\b403\b|unauthor/i.test(message);
      throw new CatalogError(`Apple Music API: ${message}`, true, needsAuth);
    }
  }

  private async search(req: Extract<CatalogRequest, { kind: "search" }>): Promise<CatalogPage> {
    const sf = await this.sf();
    const types = (req.types ?? ALL_SEARCH_TYPES)
      .map((t) => TYPE_PARAM[t])
      .filter(Boolean)
      .join(",");
    const params: Record<string, string | number> = {
      term: req.text,
      types,
      limit: req.limit ?? 10,
    };
    if (req.offset) params.offset = req.offset;
    // An unfiltered first page also asks for Apple's own cross-type ranking,
    // which the UI blends into its relevance order.
    const wantsTop = !req.types && !req.offset;
    if (wantsTop) params.with = "topResults";
    const res = (await this.amp(`/v1/catalog/${sf}/search`, params)) as {
      results?: Record<string, PagedBlock>;
    };
    const titles: Record<string, string> = {
      songs: "Songs",
      albums: "Albums",
      playlists: "Playlists",
      artists: "Artists",
      stations: "Radio stations",
      "music-videos": "Music videos",
    };
    const sections: CatalogSection[] = [];
    let nextOffset: number | undefined;
    const top = wantsTop ? entriesOf(res.results?.topResults?.data ?? res.results?.top?.data) : [];
    if (top.length) sections.push({ id: SEARCH_TOP_SECTION_ID, title: "Top Results", entries: top });
    for (const [key, block] of Object.entries(res.results ?? {})) {
      if (key === "topResults" || key === "top") continue;
      const entries = entriesOf(block.data);
      if (!entries.length) continue;
      sections.push({ id: `search-${key}`, title: titles[key] ?? key, entries });
      const n = offsetFromNext(block.next);
      if (n !== undefined) nextOffset = n;
    }
    return { title: `Search: ${req.text}`, sections, ...(nextOffset !== undefined ? { nextOffset } : {}) };
  }

  private async home(): Promise<CatalogPage> {
    if (this.deps.isAuthorized?.() === false) {
      return this.browse("Listen Now");
    }
    // Listen Now — fetch personalized recommendations and recently played in parallel.
    const [recsResult, recentResult] = await Promise.allSettled([
      this.amp("/v1/me/recommendations") as Promise<{ data?: AmResource[] }>,
      this.amp("/v1/me/recent/played", { limit: "20" }) as Promise<{ data?: AmResource[] }>,
    ]);
    const sections: CatalogSection[] = [];
    if (recsResult.status === "fulfilled") {
      for (const rec of recsResult.value.data ?? []) {
        const a = rec.attributes ?? {};
        const title = a.title?.stringForDisplay ?? "For You";
        const entries = entriesOf(rec.relationships?.contents?.data);
        if (entries.length) {
          sections.push({
            id: rec.id,
            title,
            ...(a.reason?.stringForDisplay ? { subtitle: a.reason.stringForDisplay } : {}),
            entries,
          });
        }
      }
    }
    if (recentResult.status === "fulfilled") {
      const entries = entriesOf(recentResult.value.data);
      if (entries.length) {
        sections.push({ id: "recently-played", title: "Recently Played", entries });
      }
    }
    if (sections.length === 0) return this.browse("Listen Now");
    return { title: "Listen Now", sections };
  }

  private async browse(title = "Browse"): Promise<CatalogPage> {
    const sf = await this.sf();
    // Fetch editorial groupings and charts in parallel so an empty or failed
    // editorial feed never adds a sequential round-trip.
    const [groupingsResult, chartsResult] = await Promise.allSettled([
      this.amp(`/v1/editorial/${sf}/groupings`, {
        platform: "web",
        name: "browse",
        limit: "30",
      }) as Promise<{ data?: Record<string, { children?: AmResource[] } | AmResource[]> }>,
      this.amp(`/v1/catalog/${sf}/charts`, {
        types: "songs,albums,playlists",
        limit: "20",
      }) as Promise<{ results?: Record<string, { chart?: string; name?: string; data?: AmResource[] }[]> }>,
    ]);
    if (groupingsResult.status === "fulfilled") {
      const sections = sectionsFromGroupings(groupingsResult.value.data);
      if (sections.length) return { title, sections };
    }
    if (chartsResult.status === "rejected") {
      throw chartsResult.reason;
    }
    const sections: CatalogSection[] = [];
    for (const [key, blocks] of Object.entries(chartsResult.value.results ?? {})) {
      for (const block of blocks ?? []) {
        const entries = entriesOf(block.data);
        if (!entries.length) continue;
        sections.push({ id: `chart-${key}-${block.chart ?? sections.length}`, title: block.name ?? `Top ${key}`, entries });
      }
    }
    return { title, sections };
  }

  private async radio(): Promise<CatalogPage> {
    const sf = await this.sf();
    const wantRecent = this.deps.isAuthorized?.() !== false;
    const [recentResult, groupingsResult, searchResult] = await Promise.allSettled([
      wantRecent
        ? (this.amp("/v1/me/recent/played", { limit: "25" }) as Promise<{ data?: AmResource[] }>)
        : Promise.resolve({ data: [] as AmResource[] }),
      this.amp(`/v1/editorial/${sf}/groupings`, {
        platform: "web",
        name: "radio",
        limit: "30",
      }) as Promise<{ data?: Record<string, { children?: AmResource[] } | AmResource[]> }>,
      this.amp(`/v1/catalog/${sf}/search`, {
        term: "apple music",
        types: "stations",
        limit: "20",
      }) as Promise<{ results?: Record<string, PagedBlock> }>,
    ]);
    const sections: CatalogSection[] = [];
    if (recentResult.status === "fulfilled") {
      const stations = entriesOf((recentResult.value.data ?? []).filter((r) => baseType(r.type) === "stations"));
      if (stations.length) {
        sections.push({ id: "recent-stations", title: "Recently Played", entries: stations });
      }
    }
    let featured: CatalogEntry[] = [];
    if (groupingsResult.status === "fulfilled") {
      const grouped = sectionsFromGroupings(groupingsResult.value.data);
      for (const s of grouped) {
        const st = s.entries.filter((e) => e.kind === "station");
        if (st.length) featured.push(...st);
      }
    }
    if (featured.length === 0 && searchResult.status === "fulfilled") {
      featured = entriesOf(searchResult.value.results?.stations?.data);
    }
    if (featured.length) sections.push({ id: "stations", title: "Stations", entries: featured });
    return { title: "Radio", sections };
  }

  private async detail(
    collection: "albums" | "playlists",
    id: string,
    library: boolean,
    offset?: number,
    limit?: number,
  ): Promise<CatalogPage> {
    const sf = library ? "us" : await this.sf();
    const path = library
      ? `/v1/me/library/${collection}/${encodeURIComponent(id)}`
      : `/v1/catalog/${sf}/${collection}/${encodeURIComponent(id)}`;
    const paged = offset !== undefined || limit !== undefined;
    const maxPageLimit = library ? 100 : 300;

    // Continuation page: the caller already has the header, so fetch tracks only.
    if (paged && (offset ?? 0) > 0) {
      const start = offset!;
      const pageLimit = Math.min(limit ?? maxPageLimit, maxPageLimit);
      const fetchTracks = async (at: number): Promise<PagedBlock> => {
        try {
          return (await this.amp(`${path}/tracks`, { limit: pageLimit, offset: at })) as PagedBlock;
        } catch (e) {
          const msg = e instanceof Error ? e.message : String(e);
          if (/\b404\b|not found/i.test(msg)) return { data: [] };
          throw e;
        }
      };
      // Library playlists cap limit at 100; when the caller asked for a larger chunk and we know
      // another page exists, fetch 2 pages concurrently to halve total streaming time gently.
      const knownTotal = library ? this.playlistTotals.get(path) : undefined;
      const wantSecond =
        library &&
        collection === "playlists" &&
        (limit ?? 0) > maxPageLimit &&
        knownTotal !== undefined &&
        start + maxPageLimit < knownTotal;
      const blocks = wantSecond
        ? await Promise.all([fetchTracks(start), fetchTracks(start + maxPageLimit)])
        : [await fetchTracks(start)];
      const allResources: AmResource[] = [];
      let lastNext: string | undefined;
      let totalCount: number | undefined;
      for (const b of blocks) {
        const items = b.data ?? [];
        if (typeof b.meta?.total === "number") totalCount = b.meta.total;
        if (items.length === 0) {
          lastNext = undefined;
          break;
        }
        allResources.push(...items);
        lastNext = b.next;
        if (!lastNext) break;
      }
      this.rememberTotal(path, totalCount);
      const tracks = entriesOf(allResources).filter(
        (e): e is Extract<CatalogEntry, { kind: "song" }> => e.kind === "song",
      );
      const rawNext = offsetFromNext(lastNext);
      const nextOffset = rawNext !== undefined && rawNext > start && tracks.length > 0 ? rawNext : undefined;
      return {
        sections: [{ id: "tracks", title: "Tracks", entries: tracks }],
        ...(nextOffset !== undefined ? { nextOffset } : {}),
        ...(totalCount !== undefined ? { totalCount } : {}),
      };
    }

    const firstLimit = paged ? Math.min(limit ?? 25, maxPageLimit) : 100;
    let r: AmResource | undefined;
    let prefetchedTracks: PagedBlock | undefined;

    if (library && collection === "playlists") {
      // Library playlists store tracks on /tracks — fetch header and first page in parallel.
      const [metaRes, tracksRes] = await Promise.all([
        this.amp(path) as Promise<{ data?: AmResource[] }>,
        this.amp(`${path}/tracks`, { limit: firstLimit, offset: 0 }).catch((e) => {
          // Apple Music returns 404 on /tracks for an empty library playlist.
          const msg = e instanceof Error ? e.message : String(e);
          if (/\b404\b|not found/i.test(msg)) return { data: [] };
          throw e;
        }) as Promise<PagedBlock>,
      ]);
      r = metaRes.data?.[0];
      prefetchedTracks = tracksRes;
    } else {
      const params = paged && collection === "playlists" ? { "limit[tracks]": firstLimit } : undefined;
      const res = (await this.amp(path, params)) as { data?: AmResource[] };
      r = res.data?.[0];
    }

    if (!r) throw new CatalogError(`${collection.slice(0, -1)} ${id} not found`, false);
    const a = r.attributes ?? {};
    let trackResources: AmResource[] = [];
    let next: string | undefined;
    let totalCount: number | undefined = typeof a.trackCount === "number" ? a.trackCount : undefined;
    const take = (block: PagedBlock) => {
      trackResources.push(...(block.data ?? []));
      next = block.next;
      if (typeof block.meta?.total === "number") totalCount = block.meta.total;
    };

    const trackRel = r.relationships?.tracks;
    if (prefetchedTracks !== undefined && !trackRel?.data?.length) {
      take(prefetchedTracks);
    } else if (trackRel) {
      take(trackRel);
    }
    if (library && collection === "playlists") {
      this.rememberTotal(path, totalCount);
    }

    let truncated = false;
    let nextOffset: number | undefined;
    if (paged) {
      const rawNext = offsetFromNext(next);
      if (rawNext !== undefined && rawNext > 0 && trackResources.length > 0) {
        nextOffset = rawNext;
      }
    } else {
      // Unpaged callers (Electron UI) expect the full track list up to MAX_TRACKS.
      const MAX_TRACKS = 500;
      for (let pages = 0; next && trackResources.length < MAX_TRACKS && pages < 6; pages++) {
        const before = trackResources.length;
        const page = (await this.amp(next)) as PagedBlock;
        take(page);
        if (trackResources.length === before) break;
      }
      if (next) {
        trackResources = trackResources.slice(0, MAX_TRACKS);
        truncated = true;
      }
    }

    const tracks = entriesOf(trackResources).filter(
      (e): e is Extract<CatalogEntry, { kind: "song" }> => e.kind === "song",
    );
    const aw = artwork(a.artwork);
    const page: CatalogPage = {
      title: a.name ?? "Untitled",
      ...(a.artistName ?? a.curatorName ? { subtitle: a.artistName ?? a.curatorName } : {}),
      ...(aw ? { artwork: aw } : {}),
      ...(nextOffset !== undefined ? { nextOffset } : {}),
      ...(totalCount !== undefined ? { totalCount } : {}),
      ...(truncated ? { truncated: true } : {}),
      sections: [{ id: "tracks", title: "Tracks", entries: tracks }],
    };
    if (a.description?.standard ?? a.editorialNotes?.standard) {
      page.sections.push({
        id: "about",
        title: "About",
        entries: [],
      });
    }
    return page;
  }

  private async artist(id: string): Promise<CatalogPage> {
    const sf = await this.sf();
    const params: Record<string, string> = {
      views: ARTIST_VIEWS.map(([view]) => view).join(","),
      extend: "artistBio,bornOrFormed,editorialArtwork,isGroup,origin",
      include: "station",
    };
    for (const [view, , limit] of ARTIST_VIEWS) params[`limit[artists:${view}]`] = String(limit);
    const res = (await this.amp(`/v1/catalog/${sf}/artists/${encodeURIComponent(id)}`, params)) as { data?: AmResource[] };
    const r = res.data?.[0];
    if (!r) throw new CatalogError(`artist ${id} not found`, false);
    const aw = artwork(r.attributes?.artwork, 1200);
    const sections: CatalogSection[] = [];
    for (const [view, title] of ARTIST_VIEWS) {
      const entries = entriesOf(r.views?.[view]?.data);
      if (entries.length) sections.push({ id: `artist-${view}`, title, entries });
    }
    return {
      title: r.attributes?.name ?? "Artist",
      ...(aw ? { artwork: aw } : {}),
      artist: artistDetails(r),
      sections,
    };
  }

  private async library(req: Extract<CatalogRequest, { kind: "library" }>): Promise<CatalogPage> {
    const params: Record<string, string | number> = {
      limit: req.limit ?? 25,
      offset: req.offset ?? 0,
    };
    // Include catalog metadata for richer display where Apple supports it.
    if (req.collection === "albums" || req.collection === "songs") {
      params["include[library-albums]"] = "catalog";
      params["include[library-songs]"] = "catalog";
    }
    const res = (await this.amp(`/v1/me/library/${req.collection}`, params)) as PagedBlock;
    const entries = entriesOf(res.data);
    const titles = { songs: "Songs", albums: "Albums", artists: "Artists", playlists: "Playlists" };
    const nextOffset = offsetFromNext(res.next);
    return {
      title: `Library — ${titles[req.collection]}`,
      sections: [{ id: `library-${req.collection}`, title: titles[req.collection], entries }],
      ...(nextOffset !== undefined ? { nextOffset } : {}),
    };
  }

  /**
   * Lyrics for a catalog song. Apple's syllable lyrics carry word timing; a
   * song without them (or an account that cannot read them) falls back to
   * the line-timed lyrics endpoint.
   */
  private async lyrics(songId: string): Promise<CatalogPage> {
    const sf = await this.sf();
    const id = encodeURIComponent(songId);
    const ttmlFrom = (res: unknown) => {
      const value = (res as { data?: { attributes?: { ttml?: unknown } }[] } | undefined)?.data?.[0]?.attributes?.ttml;
      return typeof value === "string" ? value : undefined;
    };
    let ttml: string | undefined;
    try {
      ttml = ttmlFrom(await this.amp(`/v1/catalog/${sf}/songs/${id}/syllable-lyrics`));
    } catch {
      ttml = undefined;
    }
    let lines = ttml ? parseTtmlLines(ttml) : [];
    if (!lines.length) {
      ttml = ttmlFrom(await this.amp(`/v1/catalog/${sf}/songs/${id}/lyrics`));
      lines = ttml ? parseTtmlLines(ttml) : [];
    }
    if (!lines.length) return { sections: [] };
    const lyricsLines = ttmlWordLines(lines);
    return { sections: [], lyrics: ttmlToLrc(lines), ...(lyricsLines ? { lyricsLines } : {}) };
  }

  private async songLinks(songId: string): Promise<CatalogPage> {
    const sf = await this.sf();
    const res = (await this.amp(`/v1/catalog/${sf}/songs/${encodeURIComponent(songId)}`, {
      include: "albums,artists",
    })) as { data?: AmResource[] };
    const rel = res.data?.[0]?.relationships;
    return {
      sections: [{ id: "song-links", title: "", entries: entriesOf([...(rel?.albums?.data ?? []), ...(rel?.artists?.data ?? [])]) }],
    };
  }

  /** Apple's own analysis of a song, which its apps mix songs by. Not every song has one. */
  private async beats(songId: string): Promise<CatalogPage> {
    const sf = await this.sf();
    const res = (await this.amp(`/v1/catalog/${sf}/songs/${encodeURIComponent(songId)}`, {
      include: "audio-analysis",
    })) as { data?: AmResource[] };
    const song = res.data?.[0] as unknown as AmAnalysed | undefined;
    const said = song?.relationships?.["audio-analysis"]?.data?.[0]?.attributes;
    const number = (value: unknown) => (typeof value === "number" && Number.isFinite(value) ? value : undefined);
    const places = (list: unknown) => (Array.isArray(list) ? list.filter((at): at is number => number(at) !== undefined).slice(0, 6000) : []);
    const isrc = song?.attributes?.isrc;
    const bpm = number(said?.bpm?.main);
    const energy = number(said?.energy?.main);
    const danceability = number(said?.danceability?.main);
    return {
      sections: [],
      beats: {
        ...(typeof isrc === "string" ? { isrc } : {}),
        ...(bpm !== undefined ? { bpm } : {}),
        beatsMs: places(said?.beats?.beatsInMilliseconds),
        barsMs: places(said?.beats?.barsInMilliseconds),
        ...(energy !== undefined ? { energy } : {}),
        ...(danceability !== undefined ? { danceability } : {}),
      },
    };
  }

  private async addToLibrary(
    ids: Partial<Record<"songs" | "albums" | "playlists" | "music-videos", string[]>>,
  ): Promise<CatalogPage> {
    const params: Record<string, string> = {};
    for (const [kind, list] of Object.entries(ids)) {
      if (list?.length) params[`ids[${kind}]`] = list.join(",");
    }
    if (Object.keys(params).length === 0) return { sections: [] };
    await this.amp("/v1/me/library", params, "post");
    return { sections: [] };
  }
}

/**
 * The editorial groupings feed nests real resources under
 * `relationships.tabs.data[].relationships.children.data[].relationships.contents.data`
 * (editorial-elements wrapping editorial-elements). Walk the structure and
 * emit a section wherever a node holds contents.
 */
function sectionsFromGroupings(data: unknown): CatalogSection[] {
  const sections: CatalogSection[] = [];
  const walk = (u: unknown, depth: number): void => {
    if (depth > 6 || u === null || typeof u !== "object") return;
    if (Array.isArray(u)) {
      for (const x of u) walk(x, depth + 1);
      return;
    }
    const o = u as Record<string, unknown>;
    const rel = o.relationships as
      | { contents?: { data?: unknown[] }; children?: { data?: unknown[] }; tabs?: { data?: unknown[] } }
      | undefined;
    const contents = rel?.contents?.data;
    if (Array.isArray(contents)) {
      const entries = entriesOf(contents as AmResource[]);
      if (entries.length) {
        const attrs = o.attributes as AmAttributes | undefined;
        const title =
          attrs?.title?.stringForDisplay ?? attrs?.name ?? `Section ${sections.length + 1}`;
        sections.push({ id: String(o.id ?? `g${sections.length}`), title, entries });
      }
      return;
    }
    // Descend into known relationship branches (tabs, children) and any
    // object values — the feed shape shifts between endpoints.
    for (const v of Object.values(o)) {
      walk(v, depth + 1);
    }
  };
  walk(data, 0);
  return sections;
}
