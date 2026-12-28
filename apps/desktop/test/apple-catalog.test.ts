import { describe, expect, it } from "vitest";
import { SEARCH_TOP_SECTION_ID } from "@cadence/protocol";
import {
  AppleMusicCatalog,
  resourceToEntry,
  songToTrack,
  parseTtmlLines,
  ttmlTimeToSeconds,
  ttmlToLrc,
  ttmlWordLines,
  type AmpCall,
} from "../src/adapters/providers/apple-music-catalog.js";

const catalogSong = {
  id: "1638456789",
  type: "songs",
  attributes: {
    name: "Get Lucky",
    artistName: "Daft Punk",
    albumName: "Random Access Memories",
    durationInMillis: 369629,
    trackNumber: 5,
    genreNames: ["Electronic"],
    releaseDate: "2013-05-17",
    artwork: { url: "https://is1.example/{w}x{h}bb.jpg", width: 3000, height: 3000 },
    playParams: { id: "1638456789", kind: "song" },
  },
};

const librarySong = {
  id: "i.dlvqVzpfzp9qmoW",
  type: "library-songs",
  attributes: {
    name: "Dark Beach",
    artistName: "Billx",
    albumName: "Abyss",
    durationInMillis: 222000,
    playParams: {
      id: "i.dlvqVzpfzp9qmoW",
      catalogId: "1765232514",
      isLibrary: true,
      kind: "song",
    },
  },
};

describe("songToTrack", () => {
  it("converts a catalog song", () => {
    const t = songToTrack(catalogSong);
    expect(t.id).toBe("apple-musickit:1638456789");
    expect(t.title).toBe("Get Lucky");
    expect(t.artists[0]?.name).toBe("Daft Punk");
    expect(t.album).toBe("Random Access Memories");
    expect(t.durationMs).toBe(369629);
    expect(t.source.kind === "provider" ? t.source.uri : null).toBe("am:song:1638456789");
    expect(t.source.kind === "provider" ? t.source.providerItemId : null).toBe("1638456789");
    expect(t.availability).toBe("available");
    expect(t.artwork?.url).toBe("https://is1.example/600x600bb.jpg");
  });

  it("keeps library ids for library songs", () => {
    const t = songToTrack(librarySong);
    expect(t.source.kind === "provider" ? t.source.uri : null).toBe("am:library-song:i.dlvqVzpfzp9qmoW");
    expect(t.source.kind === "provider" ? t.source.providerItemId : null).toBe("i.dlvqVzpfzp9qmoW");
  });
});

describe("ttmlToLrc", () => {
  it("separates backing vocals that inherit lead timing and skips XML comments", () => {
    const ttml = `<p begin = '4' end='6'><span begin='4' end = '6'>Si<!-- note -->ng<span ttm:role='x-bg'>echo</span></span></p>`;
    expect(parseTtmlLines(ttml)).toEqual([{
      at: 4, end: 6, text: "Sing (echo)",
      words: [{ text: "Sing", startMs: 4000, endMs: 6000 }],
      background: [{ text: "echo", startMs: 4000, endMs: 6000 }],
    }]);
  });

  it("maps TTML lines to LRC stamps", () => {
    const ttml = `<?xml version="1.0"?><tt xmlns="http://www.w3.org/ns/ttml"><body><div>
      <p begin="00:01.5" end="00:04.0">Signal on the wire</p>
      <p begin="01:10.000" end="01:12.000"><span>Words</span> inside</p>
    </div></body></tt>`;
    const lrc = ttmlToLrc(ttml);
    expect(lrc).toContain("[00:01.50]Signal on the wire");
    expect(lrc).toContain("[01:10.00]Words inside");
  });

  it("keeps lines under a minute, which Apple times in bare seconds", () => {
    const ttml = `<tt xmlns="http://www.w3.org/ns/ttml" itunes:timing="Line"><body><div begin="13.735" end="1:20.100">
      <p begin="13.735" end="17.243" itunes:key="L1">First line</p>
      <p begin="59.9" end="1:02.0" itunes:key="L2">Second line</p>
      <p begin="1:02.430" end="1:20.100" itunes:key="L3">Third line</p>
    </div></body></tt>`;
    expect(ttmlToLrc(ttml).split("\n")).toEqual([
      "[00:13.73]First line",
      "[00:59.90]Second line",
      "[01:02.43]Third line",
    ]);
  });

  it("reads word-timed lines, background vocals and entities", () => {
    const ttml = `<tt xmlns="http://www.w3.org/ns/ttml" itunes:timing="Word"><head><metadata><iTunesMetadata>
      <translations><translation lang="fr"><text for="L1"><span>Ne pas lire</span></text></translation></translations>
      </iTunesMetadata></metadata></head><body><div>
      <p begin="4.2" end="6.0" itunes:key="L1"><span begin="4.2" end="4.5">I&#39;m</span> <span begin="4.5" end="4.9">the</span> <span begin="4.9" end="5.2">one</span><span ttm:role="x-bg"><span begin="5.3" end="5.6">(the</span> <span begin="5.6" end="6.0">one)</span></span></p>
      <p itunes:key="L2"><span begin="7.1" end="7.6">Some</span><span begin="7.6" end="8.0">thing</span> <span begin="8.0" end="8.4">&amp;</span> <span begin="8.4" end="9.0">more</span><span ttm:role="x-bg"><span begin="9.1" end="9.5">ooh</span></span></p>
    </div></body></tt>`;
    expect(ttmlToLrc(ttml).split("\n")).toEqual(["[00:04.20]I'm the one (the one)", "[00:07.10]Something & more (ooh)"]);
  });

  it("keeps word timing, with backing vocals apart from the lead", () => {
    const ttml = `<tt itunes:timing="Word"><body><div>
      <p begin="4.2" end="6.0"><span begin="4.2" end="4.5">I&#39;m</span> <span begin="4.5" end="4.9">the</span> <span begin="4.9" end="5.2">on</span><span begin="5.2" end="5.4">e</span><span ttm:role="x-bg" begin="5.3" end="6.0"><span begin="5.3" end="5.6">(the</span> <span begin="5.6" end="6.0">one)</span></span></p>
    </div></body></tt>`;
    expect(ttmlWordLines(parseTtmlLines(ttml))).toEqual([
      {
        startMs: 4200,
        endMs: 6000,
        words: [
          { text: "I'm ", startMs: 4200, endMs: 4500 },
          { text: "the ", startMs: 4500, endMs: 4900 },
          { text: "on", startMs: 4900, endMs: 5200 },
          { text: "e", startMs: 5200, endMs: 5400 },
        ],
        background: [
          { text: "(the ", startMs: 5300, endMs: 5600 },
          { text: "one)", startMs: 5600, endMs: 6000 },
        ],
      },
    ]);
  });

  it("preserves word timing across x-bg parentheses, backing-only lines, and inline translations", () => {
    const ttml = `<tt itunes:timing="Syllable"><body><div>
      <p begin="1.0" end="4.0"><span begin="1.0" end="2.0">Hel</span><span begin="2.0" end="2.5">lo</span><span ttm:role="x-bg">(<span begin="2.6" end="3.1">yeah</span> <span begin="3.1" end="3.8">oh</span>)</span><span ttm:role="x-translation">Bonjour</span></p>
      <p begin="4.5" end="6.0"><span ttm:role="x-bg" begin="4.5" end="6.0">(<span begin="4.5" end="5.2">ooh</span> <span begin="5.2" end="6.0">ah</span>)</span></p>
    </div></body></tt>`;
    const words = ttmlWordLines(parseTtmlLines(ttml));
    expect(words).toBeDefined();
    expect(words).toHaveLength(2);
    expect(words![0]!.background).toEqual([
      { text: "(yeah ", startMs: 2600, endMs: 3100 },
      { text: "oh)", startMs: 3100, endMs: 3800 },
    ]);
    expect(words![1]!.words).toEqual([]);
    expect(words![1]!.background).toEqual([
      { text: "(ooh ", startMs: 4500, endMs: 5200 },
      { text: "ah)", startMs: 5200, endMs: 6000 },
    ]);
  });

  it("gives no word timing to line-timed lyrics", () => {
    const ttml = `<tt><body><div><p begin="1.0" end="2.0">Line</p></div></body></tt>`;
    expect(ttmlWordLines(parseTtmlLines(ttml))).toBeUndefined();
  });

  it("returns unsynced lyrics as plain lines", () => {
    const ttml = `<tt itunes:timing="None"><body><div><p>One</p><p>Two<br/>lines</p></div></body></tt>`;
    expect(ttmlToLrc(ttml)).toBe("One\nTwo lines");
  });

  it("parses every TTML clock form", () => {
    expect(ttmlTimeToSeconds("13.735")).toBeCloseTo(13.735);
    expect(ttmlTimeToSeconds("1:02.5")).toBeCloseTo(62.5);
    expect(ttmlTimeToSeconds("01:01:02.5")).toBeCloseTo(3662.5);
    expect(ttmlTimeToSeconds("12.5s")).toBeCloseTo(12.5);
    expect(ttmlTimeToSeconds("1500ms")).toBeCloseTo(1.5);
    expect(ttmlTimeToSeconds("soon")).toBeNull();
  });
});

describe("resourceToEntry", () => {
  it("marks library containers", () => {
    const e = resourceToEntry(
      {
        id: "p.MoGJ",
        type: "library-playlists",
        attributes: { name: "BALLIN", playParams: { id: "p.MoGJ", isLibrary: true } },
      },
    );
    expect(e?.kind).toBe("playlist");
    if (e?.kind === "playlist") {
      expect(e.playlist.isLibraryItem).toBe(true);
      expect(e.playlist.title).toBe("BALLIN");
    }
  });

  it("converts stations", () => {
    const e = resourceToEntry(
      {
        id: "ra.978194965",
        type: "stations",
        attributes: { name: "Apple Music 1", editorialNotes: { short: "Live" } },
      },
    );
    expect(e?.kind).toBe("station");
    if (e?.kind === "station") {
      expect(e.station.id).toBe("ra.978194965");
      expect(e.station.name).toBe("Apple Music 1");
    }
  });
});

describe("AppleMusicCatalog", () => {
  function makeCatalog(responses: Record<string, unknown>) {
    const calls: { path: string; params?: unknown }[] = [];
    const amp: AmpCall = async (path, params) => {
      calls.push({ path, params });
      const keys = Object.keys(responses).sort((a, b) => b.length - a.length);
      for (const key of keys) {
        if (path.startsWith(key)) return responses[key];
      }
      return { data: [] };
    };
    return { catalog: new AppleMusicCatalog({ amp, storefront: async () => "us" }), calls };
  }

  it("tries regular lyrics after malformed syllable data", async () => {
    const { catalog } = makeCatalog({
      "/v1/catalog/us/songs/42/syllable-lyrics": { data: [{ attributes: { ttml: {} } }] },
      "/v1/catalog/us/songs/42/lyrics": { data: [{ attributes: { ttml: "<p>Hello</p>" } }] },
    });
    expect((await catalog.query({ kind: "lyrics", songId: "42" })).lyrics).toBe("Hello");
  });

  it("maps search results to sections", async () => {
    const { catalog } = makeCatalog({
      "/v1/catalog/us/search": {
        results: {
          songs: { data: [catalogSong] },
          albums: {
            data: [
              {
                id: "1440880481",
                type: "albums",
                attributes: {
                  name: "Random Access Memories",
                  artistName: "Daft Punk",
                  releaseDate: "2013-05-17",
                  playParams: { id: "1440880481", kind: "album" },
                },
              },
            ],
          },
        },
      },
    });
    const page = await catalog.query({ kind: "search", text: "get lucky" });
    const kinds = page.sections.map((s) => s.entries[0]?.kind);
    expect(kinds).toContain("song");
    expect(kinds).toContain("album");
    const songs = page.sections.find((s) => s.id === "search-songs");
    expect(songs?.entries[0]?.kind === "song" && songs.entries[0].track.durationMs).toBe(369629);
  });

  it("keeps an artist's leading genre, to tell same-named artists apart", () => {
    const e = resourceToEntry({ id: "112018", type: "artists", attributes: { name: "Nirvana", genreNames: ["Alternative", "Rock"] } });
    expect(e?.kind === "artist" && e.artist.genre).toBe("Alternative");
  });

  it("leads search with Apple's top results and asks for them only on unfiltered searches", async () => {
    const { catalog, calls } = makeCatalog({
      "/v1/catalog/us/search": {
        results: {
          topResults: { data: [catalogSong] },
          songs: { data: [catalogSong] },
        },
      },
    });
    const page = await catalog.query({ kind: "search", text: "get lucky" });
    expect(page.sections[0]?.id).toBe(SEARCH_TOP_SECTION_ID);
    expect(page.sections.filter((s) => s.id === SEARCH_TOP_SECTION_ID)).toHaveLength(1);
    expect(page.sections.some((s) => s.title === "top")).toBe(false);
    const paramsOf = (i: number) => calls[i]?.params as Record<string, unknown> | undefined;
    expect(paramsOf(0)?.with).toBe("topResults");

    await catalog.query({ kind: "search", text: "get lucky", types: ["song"] });
    expect(paramsOf(1)?.with).toBeUndefined();
  });

  it("fetches library playlist tracks via the /tracks sub-endpoint", async () => {
    const { catalog, calls } = makeCatalog({
      "/v1/me/library/playlists/p.x": {
        data: [
          {
            id: "p.x",
            type: "library-playlists",
            attributes: { name: "BALLIN" },
            // no relationships.tracks — must hit /tracks
          },
        ],
      },
      "/v1/me/library/playlists/p.x/tracks": { data: [librarySong, librarySong] },
    });
    const page = await catalog.query({ kind: "libraryDetail", collection: "playlists", id: "p.x" });
    expect(calls.some((c) => c.path === "/v1/me/library/playlists/p.x/tracks")).toBe(true);
    expect(page.title).toBe("BALLIN");
    expect(page.sections[0]?.entries).toHaveLength(2);
  });

  it("returns an empty track list when Apple returns 404 for an empty library playlist's /tracks", async () => {
    const amp: AmpCall = async (path) => {
      if (path === "/v1/me/library/playlists/p.empty") {
        return { data: [{ id: "p.empty", type: "library-playlists", attributes: { name: "Empty Mix" } }] };
      }
      if (path === "/v1/me/library/playlists/p.empty/tracks") {
        throw new Error("Request failed with status code 404");
      }
      return { data: [] };
    };
    const catalog = new AppleMusicCatalog({ amp, storefront: async () => "us" });
    const page = await catalog.query({ kind: "libraryDetail", collection: "playlists", id: "p.empty" });
    expect(page.title).toBe("Empty Mix");
    expect(page.sections[0]?.entries).toEqual([]);
  });

  it("groups library albums+songs under headings", async () => {
    const { catalog } = makeCatalog({
      "/v1/me/library/albums": {
        data: [
          { id: "l.a1", type: "library-albums", attributes: { name: "Abyss", artistName: "Billx" } },
        ],
      },
      "/v1/me/library/songs": { data: [librarySong] },
    });
    const page = await catalog.query({ kind: "library", collection: "albums", limit: 10 });
    const albums = page.sections.flatMap((s) => s.entries).filter((e) => e.kind === "album");
    expect(albums.length).toBe(1);
    const songs = await catalog.query({ kind: "library", collection: "songs", limit: 10 });
    expect(songs.sections[0]?.entries[0]?.kind).toBe("song");
  });
});
