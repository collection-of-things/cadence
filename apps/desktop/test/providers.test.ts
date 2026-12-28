import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it, vi } from "vitest";
import type { AdapterEvent, TrackRef } from "@cadence/protocol";
import { YouTubeMusicCatalog } from "../src/adapters/providers/youtube-music-catalog.js";
import { YouTubeMusicAdapter } from "../src/adapters/providers/youtube-music.js";
import { SpotifyLibrespotAdapter, type LibrespotGraph } from "../src/adapters/providers/spotify-librespot.js";

// The adapter imports ProviderSession which touches electron; the cookie
// partition is stubbed since search tests inject the catalog anyway.
vi.mock("electron", () => ({
  session: {
    fromPartition: () => ({ cookies: { get: async () => [] } }),
  },
  BrowserWindow: class {},
  webContents: {},
}));

const graph: LibrespotGraph = {
  openStream: async () => ({
    streamId: "s1",
    write: async () => {},
    end: async () => {},
    abort: async () => {},
  }),
  play: async () => {},
  pause: async () => {},
  stop: async () => {},
  setVolume: async () => {},
};

/** A song row as music.youtube.com sends it, trimmed of tracking and menus. */
const songRow = {
  musicResponsiveListItemRenderer: {
    thumbnail: {
      musicThumbnailRenderer: {
        thumbnail: {
          thumbnails: [
            { url: "https://yt3.googleusercontent.com/cover=w60-h60-l90-rj", width: 60, height: 60 },
            { url: "https://yt3.googleusercontent.com/cover=w120-h120-l90-rj", width: 120, height: 120 },
          ],
        },
      },
    },
    flexColumns: [
      [{ text: "Get Lucky", navigationEndpoint: { watchEndpoint: { videoId: "4D7u5KF7SP8" } } }],
      [
        { text: "Daft Punk", navigationEndpoint: page("UCRr1xG_2WIDs18a6cIiCxeA", "ARTIST") },
        { text: ", " },
        { text: "Pharrell Williams", navigationEndpoint: page("UCJw8VyO6e3v6S0327AsgwcQ", "ARTIST") },
        { text: " • " },
        { text: "Random Access Memories", navigationEndpoint: page("MPREb_K8qWMWVqXGi", "ALBUM") },
        { text: " • " },
        { text: "6:10" },
      ],
      [{ text: "1.9B plays" }],
    ].map((runs) => ({ musicResponsiveListItemFlexColumnRenderer: { text: { runs } } })),
    playlistItemData: { videoId: "4D7u5KF7SP8" },
  },
};

function page(browseId: string, kind: string) {
  const browseEndpointContextMusicConfig = { pageType: `MUSIC_PAGE_TYPE_${kind}` };
  return { browseEndpoint: { browseId, browseEndpointContextSupportedConfigs: { browseEndpointContextMusicConfig } } };
}

/** The real catalog over canned replies: the page's HTML, then InnerTube JSON. */
function catalogAnswering(rows: unknown[]): YouTubeMusicCatalog {
  const results = {
    contents: {
      tabbedSearchResultsRenderer: {
        tabs: [{ tabRenderer: { content: { sectionListRenderer: { contents: [{ musicShelfRenderer: { contents: rows } }] } } } }],
      },
    },
  };
  return new YouTubeMusicCatalog({
    session: {
      cookies: async () => new Map(),
      fetch: async (url) => (url.includes("/youtubei/") ? Response.json(results) : new Response("<html></html>")),
    },
  });
}

describe("youtube-music-catalog search", () => {
  it("reads the song rows of a results page", async () => {
    const [track, ...rest] = await catalogAnswering([songRow]).searchTracks("get lucky");
    expect(rest).toEqual([]);
    expect(track).toMatchObject({
      id: "youtube-music:4D7u5KF7SP8",
      title: "Get Lucky",
      artists: [{ name: "Daft Punk" }, { name: "Pharrell Williams" }],
      album: "Random Access Memories",
      durationMs: 370_000,
      artwork: { url: "https://yt3.googleusercontent.com/cover=w544-h544-l90-rj" },
      source: { providerItemId: "4D7u5KF7SP8" },
    });
  });

  it("fails rather than finding nothing when the rows have changed shape", async () => {
    const changed = { musicResponsiveListItemRenderer: { headline: { content: "Get Lucky" } } };
    await expect(catalogAnswering([changed]).searchTracks("get lucky")).rejects.toThrow("couldn't read");
    expect(await catalogAnswering([]).searchTracks("get lucky")).toEqual([]);
  });
});

describe("youtube-music adapter", () => {
  const hit: TrackRef = {
    id: "youtube-music:abc123",
    route: "youtube-music",
    provider: "youtube",
    title: "Song Title",
    artists: [{ name: "Artist One" }],
    durationMs: 213_000,
    source: { kind: "provider", providerItemId: "abc123" },
    availability: "unknown",
  };

  /** The parts of a catalog a search never touches. */
  const unused = { query: async () => ({ sections: [] }), signedIn: async () => false };

  it("delegates to the injected catalog and returns TrackRefs", async () => {
    const calls: string[] = [];
    const adapter = new YouTubeMusicAdapter({
      catalog: {
        ...unused,
        searchTracks: async (q) => {
          calls.push(q);
          return [hit];
        },
      },
    });
    const out = await adapter.search("  tessellate  ");
    expect(calls).toEqual(["tessellate"]);
    expect(out).toEqual([hit]);
    await adapter.dispose();
  });

  it("reports a catalog failure as it is", async () => {
    const adapter = new YouTubeMusicAdapter({
      catalog: {
        ...unused,
        searchTracks: async () => {
          throw new Error("Can't reach YouTube Music.");
        },
      },
    });
    await expect(adapter.search("x")).rejects.toThrow("Can't reach YouTube Music.");
    await adapter.dispose();
  });

  it("returns [] for blank queries without touching the catalog", async () => {
    let called = false;
    const adapter = new YouTubeMusicAdapter({
      catalog: {
        ...unused,
        searchTracks: async () => {
          called = true;
          return [];
        },
      },
    });
    expect(await adapter.search("   ")).toEqual([]);
    expect(called).toBe(false);
    await adapter.dispose();
  });

  it("starts the reloaded view at the saved volume, and the song only after its pre-roll", async () => {
    const adapter = new YouTubeMusicAdapter();
    const events: AdapterEvent[] = [];
    const attempts: { muted: boolean; command: string }[] = [];
    let bootId = "first";
    let muted = false;
    Object.assign(adapter, {
      session: {
        prepare: async () => {},
        dispose: async () => {},
        setAudioMuted: (value: boolean) => { muted = value; },
        eval: async (command: string) => {
          if (command.includes("isSignedIn()")) return true;
          if (command.includes("bootId")) return bootId;
          if (!command.startsWith("window.__cadenceCtl.play(")) return undefined;
          attempts.push({ muted, command });
          if (bootId === "first") {
            bootId = "reloaded";
            return "reloading";
          }
          return { bootId, generationId: 2, state: "buffering", ad: true, positionMs: 0, durationMs: 0 };
        },
      },
    });
    adapter.onEvent((event) => events.push(event));
    await adapter.setVolume(0);
    await adapter.play({ track: hit, queueId: "q" }, {
      route: "youtube-music", queueId: "q", generationId: 2, issuedAtMs: 0,
    }, {});

    expect(attempts).toEqual(Array.from({ length: 2 }, () => ({
      muted: true,
      command: 'window.__cadenceCtl.play(...["abc123",0,2,0])',
    })));
    expect(muted).toBe(false);
    const steps = () => events.filter((event) => event.kind === "started" || event.kind === "state");
    expect(steps()).toEqual([{ kind: "state", generationId: 2, status: "buffering" }]);
    (adapter as unknown as { onPageEvent(name: string, data: unknown): void }).onPageEvent("playerState", {
      bootId, generationId: 2, state: "playing", ad: false, positionMs: 0, durationMs: 214_000,
    });
    expect(steps().slice(1)).toEqual([
      { kind: "started", generationId: 2, durationMs: 213_000 },
      { kind: "state", generationId: 2, status: "playing" },
    ]);
    await adapter.dispose();
  });

  it("does not report a playback error after stopping a pending play", async () => {
    const adapter = new YouTubeMusicAdapter();
    const events: AdapterEvent[] = [];
    let signalPlay = () => {};
    const playing = new Promise<void>((resolve) => { signalPlay = resolve; });
    let rejectPlay = (_error: Error) => {};
    Object.assign(adapter, {
      session: {
        prepare: async () => {},
        dispose: async () => {},
        setAudioMuted: () => {},
        eval: async (command: string) => {
          if (command.includes("isSignedIn()")) return true;
          if (command.includes("bootId")) return "page";
          if (command.startsWith("window.__cadenceCtl.play(")) {
            return new Promise((_resolve, reject) => {
              rejectPlay = reject;
              signalPlay();
            });
          }
          if (command.endsWith(".stop()")) rejectPlay(new DOMException("Playback interrupted", "AbortError"));
          return undefined;
        },
      },
    });
    adapter.onEvent((event) => events.push(event));
    const lease = { route: "youtube-music" as const, queueId: "q", generationId: 1, issuedAtMs: 0 };
    const attempt = adapter.play({ track: hit, queueId: "q" }, lease, {});
    await playing;
    await adapter.stop(lease);

    const outcome = await attempt.then(() => "stopped", () => "failed");
    expect(outcome).toBe("stopped");
    expect(events.some((event) => event.kind === "error" || event.kind === "started")).toBe(false);
    await adapter.dispose();
  });
});

describe("spotify-librespot capabilities", () => {
  it("reports unavailable when binary is missing", async () => {
    const a = new SpotifyLibrespotAdapter({ graph, binaryPath: "/nonexistent/librespot" });
    const caps = await a.capabilities();
    expect(caps.route).toBe("spotify-librespot");
    expect(caps.state).toBe("unavailable");
    expect(caps.playback.engine).toBe("none");
    expect(caps.notes.length).toBeGreaterThan(0);
  });

  it("reports unauthenticated when binary exists but no credentials", async () => {
    // A real executable file stands in for the librespot binary.
    const dir = mkdtempSync(join(tmpdir(), "cadence-lsp-"));
    const bin = join(dir, "librespot");
    writeFileSync(bin, "#!/bin/sh\nexit 0\n", { mode: 0o755 });
    try {
      const a = new SpotifyLibrespotAdapter({
        graph,
        binaryPath: bin,
        getCredentials: async () => null,
      });
      const caps = await a.capabilities();
      if (process.platform === "win32") {
        expect(caps.state).toBe("unavailable");
      } else {
        expect(caps.state).toBe("unauthenticated");
        expect(caps.audio.pcmAccess).toBe("yes");
        expect(caps.visuals.kind).toBe("pcm-fft");
      }
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});
