import { describe, expect, it, vi } from "vitest";
import type { LyricsRequest } from "@cadence/protocol";
import { LyricsService, normalizeTitle, scoreRecord } from "../src/lyrics/lyrics-service.js";

const SYNCED = "[00:01.00]I been tryna call\n[00:04.00]I've been on my own";
const PLAIN = "I been tryna call\nI've been on my own";
const LYRICSFILE = `version: '1.0'
metadata:
  title: Blinding Lights
lines:
- text: 'I been tryna call '
  start_ms: 27395
  end_ms: 28960
  words:
  - text: 'I '
    start_ms: 27395
    end_ms: 27549
  - text: 'been '
    start_ms: 27549
    end_ms: 27740
  - text: "tryna "
    start_ms: 27740
    end_ms: 28077
  - text: 'call '
    start_ms: 28077
    end_ms: 28960
- text: ''
  start_ms: 29000
- text: '''I''ve been'
  start_ms: 30189
  end_ms: 30642
  words:
  - text: '''I''ve '
    start_ms: 30189
    end_ms: 30396
  - text: been
    start_ms: 30396
    end_ms: 30642
plain: |-
  I been tryna call
`;

const request = (over: Partial<LyricsRequest> = {}): LyricsRequest => ({
  route: "spotify-web",
  title: "Blinding Lights",
  artists: ["The Weeknd"],
  album: "After Hours",
  durationMs: 200_000,
  ...over,
});

type Routes = Record<string, unknown>;

/** A fetch that answers LRCLIB paths from a table: undefined = 404. */
function fakeFetch(routes: Routes) {
  const calls: string[] = [];
  const fn = vi.fn(async (input: string | URL | Request) => {
    const url = new URL(String(input));
    calls.push(`${url.pathname}?${url.searchParams.toString()}`);
    const path = url.pathname.replace("/api/", "");
    const key = path === "search" ? `search:${url.searchParams.get("q") ?? url.searchParams.get("track_name")}` : path;
    const body = routes[key];
    if (body instanceof Response) return body;
    if (body instanceof Error) throw body;
    if (body === undefined) return new Response("{}", { status: 404 });
    return new Response(JSON.stringify(body), { status: 200 });
  });
  return { fetch: fn as unknown as typeof fetch, calls };
}

const record = (over: Record<string, unknown> = {}) => ({
  trackName: "Blinding Lights",
  artistName: "The Weeknd",
  albumName: "After Hours",
  duration: 200,
  instrumental: false,
  plainLyrics: PLAIN,
  syncedLyrics: SYNCED,
  ...over,
});

describe("LyricsService", () => {
  it("matches complete artist names, including a collaboration", () => {
    const req = request({ artists: ["Air"] });
    expect(scoreRecord(req, record({ artistName: "Air Supply" }))).toBeNull();
    expect(scoreRecord(req, record({ artistName: "Air feat. Someone" }))).not.toBeNull();
  });

  it("chooses usable word timing over an incomplete exact match", async () => {
    const { fetch } = fakeFetch({
      get: record({ hasWordSync: true, lyricsfile: "invalid" }),
      "search:Blinding Lights": [record({ hasWordSync: true, lyricsfile: LYRICSFILE })],
    });
    expect((await new LyricsService({ fetch, userAgent: "t" }).find(request()))?.lines).toHaveLength(2);
  });

  it("falls back and allows a retry if the provider never answers", async () => {
    vi.useFakeTimers();
    try {
      const { fetch } = fakeFetch({ get: record({ hasWordSync: true, lyricsfile: LYRICSFILE }) });
      const providerLyrics = vi.fn(() => new Promise<undefined>(() => {}));
      const service = new LyricsService({ fetch, providerLyrics, userAgent: "t" });
      for (let i = 0; i < 2; i++) {
        const pending = service.find(request({ route: "apple-musickit", catalogId: "123" }));
        await vi.advanceTimersByTimeAsync(8000);
        expect(fetch).toHaveBeenCalledTimes(i + 1);
        expect(await pending).toMatchObject({ source: "lrclib" });
      }
    } finally {
      vi.useRealTimers();
    }
  });

  it("prefers the provider's word-timed lyrics and skips LRCLIB", async () => {
    const { fetch, calls } = fakeFetch({ get: record() });
    const lines = [{ startMs: 2000, endMs: 3000, words: [{ text: "Apple ", startMs: 2000, endMs: 2500 }, { text: "line", startMs: 2500, endMs: 3000 }] }];
    const svc = new LyricsService({ fetch, userAgent: "t", providerLyrics: async () => ({ text: "[00:02.00]Apple line", lines }) });
    const got = await svc.find(request({ route: "apple-musickit", catalogId: "123" }));
    expect(got).toEqual({ text: "[00:02.00]Apple line", synced: true, source: "apple-music", lines });
    expect(calls).toEqual([]);
  });

  it("keeps the provider's line timing when LRCLIB has no word timing either", async () => {
    const { fetch } = fakeFetch({ get: record() });
    const svc = new LyricsService({ fetch, userAgent: "t", providerLyrics: async () => ({ text: "[00:02.00]Apple line" }) });
    const got = await svc.find(request({ route: "apple-musickit", catalogId: "123" }));
    expect(got).toEqual({ text: "[00:02.00]Apple line", synced: true, source: "apple-music" });
  });

  it("takes LRCLIB's word timing over the provider's line timing", async () => {
    const { fetch } = fakeFetch({ get: record({ hasWordSync: true, lyricsfile: LYRICSFILE }) });
    const svc = new LyricsService({ fetch, userAgent: "t", providerLyrics: async () => ({ text: "[00:02.00]Apple line" }) });
    const got = await svc.find(request({ route: "apple-musickit", catalogId: "123" }));
    expect(got?.source).toBe("lrclib");
    expect(got?.lines?.[0]?.words.map((w) => w.text)).toEqual(["I ", "been ", "tryna ", "call "]);
  });

  it("searches for a word-timed upload when the exact match has only line timing", async () => {
    const { fetch } = fakeFetch({
      get: record(),
      "search:Blinding Lights": [record({ albumName: "Hits", hasWordSync: true, lyricsfile: LYRICSFILE })],
    });
    const svc = new LyricsService({ fetch, userAgent: "t" });
    expect((await svc.find(request()))?.lines).toHaveLength(2);
  });

  it("takes LRCLIB's synced lyrics over the provider's plain text", async () => {
    const { fetch } = fakeFetch({ get: record() });
    const svc = new LyricsService({ fetch, userAgent: "t", providerLyrics: async () => ({ text: "Apple line" }) });
    const got = await svc.find(request({ route: "apple-musickit", catalogId: "123" }));
    expect(got).toMatchObject({ text: SYNCED, synced: true, source: "lrclib" });
  });

  it("keeps the provider's plain text when LRCLIB has nothing synced", async () => {
    const { fetch } = fakeFetch({ get: record({ syncedLyrics: null }) });
    const svc = new LyricsService({ fetch, userAgent: "t", providerLyrics: async () => ({ text: "Apple line" }) });
    const got = await svc.find(request({ route: "apple-musickit", catalogId: "123" }));
    expect(got).toMatchObject({ text: "Apple line", synced: false, source: "apple-music" });
  });

  it("falls back to LRCLIB when the provider has no lyrics", async () => {
    const { fetch } = fakeFetch({ get: record() });
    const svc = new LyricsService({ fetch, userAgent: "t", providerLyrics: async () => undefined });
    expect(await svc.find(request({ route: "apple-musickit", catalogId: "123" }))).toMatchObject({ source: "lrclib", synced: true });
  });

  it("searches when the exact lookup misses, matching across catalog spellings", async () => {
    const { fetch, calls } = fakeFetch({
      "search:Blinding Lights - 2020 Remaster": [
        record({ trackName: "Something Else" }),
        record({ duration: 263, albumName: "The Weeknd Videos" }),
        record({ trackName: "Blinding Lights", duration: 201, syncedLyrics: null }),
        record({ trackName: "Blinding Lights", duration: 200.4, albumName: "Essentials" }),
      ],
    });
    const svc = new LyricsService({ fetch, userAgent: "t" });
    const got = await svc.find(request({ title: "Blinding Lights - 2020 Remaster" }));
    expect(got).toMatchObject({ text: SYNCED, synced: true, source: "lrclib" });
    expect(calls[0]).toMatch(/^\/api\/get\?/);
    expect(calls[1]).toMatch(/^\/api\/search\?/);
  });

  it("reports instrumentals", async () => {
    const { fetch } = fakeFetch({ get: record({ instrumental: true, plainLyrics: null, syncedLyrics: null }) });
    const svc = new LyricsService({ fetch, userAgent: "t" });
    expect(await svc.find(request())).toEqual({ text: "", synced: false, instrumental: true, source: "lrclib" });
  });

  it("returns null when no source has lyrics, and caches that answer", async () => {
    const { fetch, calls } = fakeFetch({});
    const svc = new LyricsService({ fetch, userAgent: "t" });
    expect(await svc.find(request())).toBeNull();
    const made = calls.length;
    expect(await svc.find(request())).toBeNull();
    expect(calls.length).toBe(made);
  });

  it("does not cache a lookup that could not reach LRCLIB", async () => {
    const routes: Routes = { get: new TypeError("fetch failed") };
    const { fetch } = fakeFetch(routes);
    const svc = new LyricsService({ fetch, userAgent: "t" });
    expect(await svc.find(request())).toBeNull();
    routes.get = record();
    expect(await svc.find(request())).toMatchObject({ synced: true });
  });

  it("still searches LRCLIB after an exact lookup fails and retries that lookup later", async () => {
    const { fetch, calls } = fakeFetch({ get: new Response(null, { status: 503 }), "search:Blinding Lights": [record()] });
    const svc = new LyricsService({ fetch, userAgent: "t" });
    expect(await svc.find(request())).toMatchObject({ source: "lrclib", synced: true });
    await svc.find(request());
    expect(calls.filter((url) => url.startsWith("/api/get?"))).toHaveLength(2);
  });

  it("keeps the exact match when search cannot be reached, and retries later", async () => {
    const routes: Routes = { get: record(), "search:Blinding Lights": new TypeError("fetch failed") };
    const { fetch, calls } = fakeFetch(routes);
    const svc = new LyricsService({ fetch, userAgent: "t" });
    expect(await svc.find(request())).toMatchObject({ synced: true, source: "lrclib" });
    const before = calls.length;
    await svc.find(request());
    expect(calls.length).toBeGreaterThan(before);
  });

  const neteaseSong = (over: Record<string, unknown> = {}) => ({
    id: 7,
    name: "Blinding Lights",
    artists: [{ name: "The Weeknd" }],
    duration: 200_045,
    ...over,
  });
  const NETEASE_LYRIC = {
    lrc: { lyric: "[00:27.24]I've been tryna call" },
    yrc: { lyric: "[27360,1290](27360,240,0)I've (27600,90,0)been (27690,360,0)tryna (28050,600,0)call" },
  };

  it("asks NetEase for word timing when LRCLIB has only line timing", async () => {
    const { fetch, calls } = fakeFetch({
      get: record(),
      "search/get": { result: { songs: [neteaseSong({ id: 1, duration: 260_000 }), neteaseSong()] } },
      "song/lyric/v1": NETEASE_LYRIC,
    });
    const svc = new LyricsService({ fetch, userAgent: "t" });
    const got = await svc.find(request());
    expect(got).toMatchObject({ source: "netease", synced: true, text: "[00:27.24]I've been tryna call" });
    expect(got?.lines?.[0]?.words.map((w) => w.text)).toEqual(["I've ", "been ", "tryna ", "call"]);
    // The 260 s song is another edit; the lyrics asked for are the 200 s one's.
    expect(calls.at(-1)).toContain("id=7");
  });

  it("does not ask NetEase once LRCLIB has word timing", async () => {
    const { fetch, calls } = fakeFetch({ get: record({ hasWordSync: true, lyricsfile: LYRICSFILE }) });
    await new LyricsService({ fetch, userAgent: "t" }).find(request());
    expect(calls.some((c) => c.startsWith("/api/search/get"))).toBe(false);
  });

  it("keeps LRCLIB's lyrics when NetEase matches another song or has less", async () => {
    const other = fakeFetch({ get: record(), "search/get": { result: { songs: [neteaseSong({ name: "Blinding Lights (Remix)", artists: [{ name: "DJ" }] })] } } });
    expect(await new LyricsService({ fetch: other.fetch, userAgent: "t" }).find(request())).toMatchObject({ source: "lrclib" });
    const plain = fakeFetch({ get: record(), "search/get": { result: { songs: [neteaseSong()] } }, "song/lyric/v1": { lrc: { lyric: "Just text" } } });
    expect(await new LyricsService({ fetch: plain.fetch, userAgent: "t" }).find(request())).toMatchObject({ source: "lrclib" });
  });

  it("keeps LRCLIB's lyrics when NetEase cannot be reached, and retries later", async () => {
    const routes: Routes = { get: record(), "search/get": new TypeError("fetch failed") };
    const { fetch, calls } = fakeFetch(routes);
    const svc = new LyricsService({ fetch, userAgent: "t" });
    expect(await svc.find(request())).toMatchObject({ source: "lrclib", synced: true });
    const before = calls.length;
    await svc.find(request());
    expect(calls.length).toBeGreaterThan(before);
  });

  it("names itself to LRCLIB", async () => {
    const { fetch } = fakeFetch({ get: record() });
    const svc = new LyricsService({ fetch, userAgent: "Cadence/9" });
    await svc.find(request());
    const init = (fetch as unknown as { mock: { calls: [unknown, RequestInit][] } }).mock.calls[0]?.[1];
    expect(new Headers(init?.headers).get("User-Agent")).toBe("Cadence/9");
  });
});

describe("matching", () => {
  it("normalizes catalog title variants", () => {
    expect(normalizeTitle("Blinding Lights (feat. Someone)")).toBe("blinding lights");
    expect(normalizeTitle("Don't Stop Me Now - Remastered 2011")).toBe("don t stop me now");
    expect(normalizeTitle("Hey Jude [2015 Remaster]")).toBe("hey jude");
    expect(normalizeTitle("Café del Mar")).toBe("cafe del mar");
  });

  it("rejects another artist or a different edit of the song", () => {
    expect(scoreRecord(request(), record({ artistName: "Someone Else" }))).toBeNull();
    expect(scoreRecord(request(), record({ duration: 260 }))).toBeNull();
    expect(scoreRecord(request({ artists: ["The Weeknd", "Rosalía"] }), record())).not.toBeNull();
  });
});
