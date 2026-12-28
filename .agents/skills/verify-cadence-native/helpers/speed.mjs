/**
 * How long Cadence makes a listener wait, from the press to what they pressed for.
 *
 * The services are the made-up ones, answering as slowly as the real ones were measured to
 * (`fake-services/sidecar.cjs`, TOOK), so two builds can be compared on the same work. Give an older
 * build with `--bin` and its adapters with `--sidecar`. `--against-bin`/`--against-sidecar` name a
 * second build and the runs alternate between the two. `--live` measures the real signed-out
 * services through the sidecar.
 */

import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { App, cards, trackRows } from "./app.mjs";
import { sleep } from "./client.mjs";
import { DEFAULT_ELECTRON_BIN, DEFAULT_SIDECAR_SCRIPT, REPO_ROOT, launchSession, stopSession } from "./session.mjs";

/** The pointer rests this long on a thing before it is pressed, as a hand does. */
const REST_MS = 120;
const songCount = (tree) => {
  const said = tree.nodes.map((n) => /^([\d,]+) songs?\b/i.exec(n.name ?? "")?.[1]).find(Boolean);
  return said ? Number(said.replaceAll(",", "")) : 0;
};
const isTruncated = (tree) => tree.nodes.some((n) => /\bfirst [\d,]+ songs/i.test(n.name ?? ""));
const rows = (tree) => tree.nodes.filter((n) => /^detail-row-\d+-/.test(n.key ?? "")).length;
const anyRow = (tree) => rows(tree) > 0;
const detailComplete = (count) => (s) =>
  songCount(s) === count && !isTruncated(s) && !s.byKey("catalog-detail-rest");

const SERVICES = {
  apple: {
    name: "Apple Music",
    route: "apple-musickit",
    home: "Listen Now",
    browse: "Browse",
    radio: "Radio",
    hundred: "side-row-playlist-p.hundred",
    long: "side-row-playlist-p.everything",
    longCount: 1240,
    shortCount: 100,
    searchQuery: "Paper",
  },
  youtube: {
    name: "YouTube Music",
    route: "youtube-music",
    home: "Home",
    browse: "Explore",
    radio: null,
    hundred: "side-row-playlist-PLfake-late-night",
    long: "playlist:PLfake-endless-open",
    longCount: 1240,
    shortCount: 24,
    searchQuery: "Paper",
  },
  local: {
    name: "Local",
    route: "local",
    home: "Home",
  },
};

/** Seeds signed-in route capabilities on disk as a returning listener already has. */
function seedCapabilities(userData, route) {
  const caps = {
    version: 1,
    routes: {
      [route]: {
        route,
        state: "ready",
        playback: {
          engine: "provider-engine",
          canPlay: true,
          canPause: true,
          canSeek: true,
          canNextPrevious: true,
          gapless: "unknown",
          exclusiveOutput: "no",
        },
        audio: { pcmAccess: "unknown", eq: "unknown", replayGain: "no" },
        visuals: { kind: "ambient" },
        canSignOut: true,
        signingIn: false,
        adPlaying: false,
        notes: [],
      },
    },
  };
  writeFileSync(join(userData, "provider-capabilities.json"), JSON.stringify(caps, null, 2));
}

class Timed {
  times = {};
  constructor(app) {
    this.app = app;
  }
  /** Presses something and returns when. */
  async press(key) {
    const [x, y] = await this.app.point(key, 8000);
    await this.app.input({ type: "move", x, y });
    await sleep(REST_MS);
    const at = performance.now();
    await this.app.input({ type: "tap", x, y });
    return at;
  }
  async when(name, since, pred, timeoutMs = 20_000) {
    const seen = await this.app.until(name, pred, timeoutMs).catch(() => null);
    this.times[name] = seen ? Math.round(performance.now() - since) : null;
    return seen;
  }
}

const cpuSeconds = (pid) => {
  const raw = execFileSync("ps", ["-o", "time=", "-p", String(pid)], { encoding: "utf8" }).trim();
  const parts = raw.split(":");
  if (parts.length === 3) return Number(parts[0]) * 3600 + Number(parts[1]) * 60 + Number(parts[2]);
  return Number(parts[0]) * 60 + Number(parts[1]);
};
const residentMb = (pid) => Math.round(Number(execFileSync("ps", ["-o", "rss=", "-p", String(pid)], { encoding: "utf8" })) / 1024);

async function visitLocal(build) {
  const userData = mkdtempSync(join(tmpdir(), "cadence-speed-local-"));
  const runDir = mkdtempSync(join(tmpdir(), "cadence-speed-run-"));
  const music = join(REPO_ROOT, "test", "fixtures", "library");
  const options = { userData, runDir, offscreen: true, size: "1280x820", bin: build.bin, sidecar: build.sidecar, music };
  const times = {};
  const open = async (fn) => {
    const since = performance.now();
    const { session } = await launchSession(options);
    const app = await App.open(session.sockPath);
    app.session = session;
    const t = new Timed(app);
    t.times = times;
    try {
      await fn(t, app, since);
    } finally {
      app.close();
      await stopSession(session);
    }
  };
  try {
    await open(async (t, app, since) => {
      await t.when("launch: first frame", since, (s) => s.byKey("side-switcher"));
      await t.when("cold launch: home", since, (s) => s.heading() === "Home" && cards(s).length > 0);
      let at = await t.press("side-row-songs");
      await t.when("songs", at, (s) => s.heading() === "Songs" && trackRows(s).length > 0);
      at = await t.press("side-row-albums");
      await t.when("albums", at, (s) => s.heading() === "Albums" && cards(s).length > 0);
      at = await t.press(cards(await app.tree())[0].key);
      await t.when("album: songs", at, (s) => trackRows(s).length > 0);
      at = await t.press("topbar-back");
      await t.when("back to albums", at, (s) => s.heading() === "Albums" && cards(s).length > 0);
      at = await t.press("side-row-artists");
      await t.when("artists", at, (s) => s.heading() === "Artists" && cards(s).length > 0);
      at = await t.press(cards(await app.tree())[0].key);
      await t.when("artist: page", at, (s) => s.byKey("artist-play"));
    });
    await open(async (t, _app, since) => {
      await t.when("reopen: first frame", since, (s) => s.byKey("side-switcher"));
      await t.when("reopen: home", since, (s) => s.heading() === "Home" && cards(s).length > 0);
    });
  } finally {
    rmSync(userData, { recursive: true, force: true });
    rmSync(runDir, { recursive: true, force: true });
  }
  return times;
}

async function visit(name, build) {
  if (name === "local") return visitLocal(build);
  const service = SERVICES[name];
  const userData = mkdtempSync(join(tmpdir(), "cadence-speed-"));
  const runDir = mkdtempSync(join(tmpdir(), "cadence-speed-run-"));
  seedCapabilities(userData, service.route);
  const options = { userData, runDir, offscreen: true, size: "1280x820", bin: build.bin, sidecar: build.sidecar, fake: { slow: true, accounts: { [name]: "ada" } } };
  const times = {};
  const open = async (fn) => {
    const since = performance.now();
    const { session } = await launchSession(options);
    const app = await App.open(session.sockPath);
    app.session = session;
    const t = new Timed(app);
    t.times = times;
    try {
      await fn(t, app, since);
    } finally {
      app.close();
      await stopSession(session);
    }
  };
  const home = (s) => s.heading() === service.home && cards(s).length > 1;
  const lists = (s) => s.allByKey(/^side-row-playlist-/).length > 1;
  try {
    await open(async (t, app, since) => {
      await t.when("launch: first frame", since, (s) => s.byKey("side-switcher"));
      let at = performance.now();
      await app.service(name);
      await Promise.all([t.when("first visit: home", at, home, 25_000), t.when("first visit: sidebar playlists", at, lists, 25_000)]);

      let albumCards = (await app.tree()).allByKey(/^album:.*-open$/);
      const openCard = async (key) => {
        const match = await app.find(key).catch(() => null);
        if (match && match.rect[1] >= 80 && match.rect[1] + match.rect[3] <= 730) {
          return t.press(key);
        }
        const at = performance.now();
        await app.clickSemantic(key);
        return at;
      };
      at = await openCard(albumCards[0].key);
      const firstAlbumOk = await t.when("album: songs", at, anyRow);
      if (firstAlbumOk) {
        at = await t.press("topbar-back");
        const backHomeOk = await t.when("back to home", at, home);
        if (backHomeOk && albumCards[1]) {
          await openCard(albumCards[1].key);
          const secondOk = await app.until("second album", anyRow, 15_000).catch(() => null);
          if (secondOk) {
            await t.press("topbar-back");
            await app.until("home", home, 10_000).catch(() => null);
            at = await openCard(albumCards[0].key);
            await t.when("reopen first album", at, anyRow);
            await t.press("topbar-back");
            await app.until("home", home, 10_000).catch(() => null);
          }
        }
      }

      at = await t.press(service.hundred);
      await t.when(`playlist of ${service.shortCount}: first songs`, at, anyRow);
      await t.when(`playlist of ${service.shortCount}: all`, at, detailComplete(service.shortCount));

      if (name === "youtube") {
        await t.press("topbar-back");
        await app.until("home", home);
        await app.clickSemantic(service.long).catch(() => {});
        // Pressed through the accessibility tree: the card may be below the fold.
        at = performance.now();
      } else at = await t.press(service.long);
      await t.when(`playlist of ${service.longCount}: first songs`, at, anyRow);
      const slow = [];
      const cpu = cpuSeconds(app.session.pid);
      const wheelFrom = performance.now();
      while (performance.now() - wheelFrom < 2500) {
        const sent = performance.now();
        await app.input({ type: "wheel", x: 760, y: 500, dx: 0, dy: -240 });
        slow.push(performance.now() - sent);
      }
      slow.sort((a, b) => a - b);
      times["scrolling while songs arrive: frame p50"] = +slow[Math.floor(slow.length / 2)].toFixed(1);
      times["scrolling while songs arrive: frame p99"] = +slow[Math.floor(slow.length * 0.99)].toFixed(1);
      times["scrolling while songs arrive: cpu %"] = Math.round(((cpuSeconds(app.session.pid) - cpu) / 2.5) * 100);
      await app.input({ type: "wheel", x: 760, y: 500, dx: 0, dy: 100_000 });
      await t.when(`playlist of ${service.longCount}: all`, at, detailComplete(service.longCount), 15_000);

      at = await t.press(service.hundred);
      await t.when("same playlist again", at, (s) => anyRow(s) && songCount(s) === service.shortCount);

      at = await t.press("side-row-songs");
      await t.when("library songs", at, (s) => s.heading() === "Songs" && trackRows(s).length + rows(s) > 3);
      at = await t.press("side-row-albums");
      await t.when("library albums", at, (s) => s.heading() === "Albums" && cards(s).length > 3);
      at = await t.press("side-row-songs");
      await t.when("library songs again", at, (s) => s.heading() === "Songs" && trackRows(s).length + rows(s) > 3);

      await app.click("catalog-search-input");
      at = performance.now();
      await app.input({ type: "type", text: service.searchQuery });
      const hit = await t.when("search: results", at, (s) => s.byKey(/^search-row-artist:/));
      if (hit) {
        at = await t.press(hit.key);
        await t.when("artist: songs", at, (s) => s.byKey("catalog-artist-songs"));
      }
      at = await t.press("side-row-browse");
      await t.when("browse", at, (s) => /Browse|Explore/.test(s.heading() ?? "") && cards(s).length > 1);
      if (service.radio) {
        at = await t.press("side-row-radio");
        await t.when("radio", at, (s) => s.heading() === "Radio" && s.allByKey(/^station:.*-open$/).length > 1);
      }
      await app.page("home");
      await app.until("home settled", home, 10_000);
      await sleep(1500);
      times["memory after all that: MB"] = residentMb(app.session.pid);
      const idleStart = cpuSeconds(app.session.pid);
      await sleep(2000);
      times["idle cpu %"] = Math.round(((cpuSeconds(app.session.pid) - idleStart) / 2.0) * 100);
    });
    await open(async (t, app, since) => {
      await t.when("reopen: first frame", since, (s) => s.byKey("side-switcher"));
      await Promise.all([t.when("reopen: home", since, home, 25_000), t.when("reopen: sidebar playlists", since, lists, 25_000)]);
      let at = await t.press(service.hundred);
      await t.when("reopen: playlist opened last time", at, anyRow);
      at = await t.press("side-row-songs");
      await t.when("reopen: library songs", at, (s) => s.heading() === "Songs" && trackRows(s).length + rows(s) > 3);
    });
  } finally {
    rmSync(userData, { recursive: true, force: true });
    rmSync(runDir, { recursive: true, force: true });
  }
  return times;
}

/** Measures the real signed-out catalogue directly through the sidecar. */
async function liveSidecar(sidecarPath) {
  const script = sidecarPath ? resolve(sidecarPath) : DEFAULT_SIDECAR_SCRIPT;
  const userData = mkdtempSync(join(tmpdir(), "cadence-speed-live-"));
  const env = { ...process.env, CADENCE_SILENT: "1" };
  delete env.ELECTRON_RUN_AS_NODE;
  const t0 = performance.now();
  const proc = spawn(DEFAULT_ELECTRON_BIN, [script, `--cadence-user-data=${userData}`], { env, stdio: ["pipe", "pipe", "ignore"] });
  let buf = "";
  let nextId = 1;
  const pending = new Map();
  proc.stdout.on("data", (chunk) => {
    buf += chunk;
    let nl;
    while ((nl = buf.indexOf("\n")) >= 0) {
      const line = buf.slice(0, nl);
      buf = buf.slice(nl + 1);
      try {
        const msg = JSON.parse(line);
        if (pending.has(msg.id)) {
          pending.get(msg.id)(msg);
          pending.delete(msg.id);
        }
      } catch { /* ignore */ }
    }
  });
  const call = (route, method, params) =>
    new Promise((res, rej) => {
      const id = nextId++;
      const timer = setTimeout(() => {
        pending.delete(id);
        rej(new Error(`timeout ${route}.${method}`));
      }, 30_000);
      pending.set(id, (msg) => {
        clearTimeout(timer);
        res(msg);
      });
      proc.stdin.write(`${JSON.stringify({ id, route, method, params })}\n`);
    });
  const times = {};
  const timed = async (label, route, request) => {
    const start = performance.now();
    const msg = await call(route, "catalog", { request }).catch((e) => ({ error: { message: e.message } }));
    times[label] = msg.error ? null : Math.round(performance.now() - start);
    return msg.value;
  };
  const pick = (page, kind) => (page?.sections ?? []).flatMap((s) => s.entries).filter((e) => e.kind === kind);
  try {
    await call("apple-musickit", "capabilities", {});
    times["Live, sidecar startup"] = Math.round(performance.now() - t0);
    const A = "apple-musickit";
    const Y = "youtube-music";
    const ah = await timed("Live Apple, home (cold)", A, { kind: "home" });
    await timed("Live Apple, browse", A, { kind: "browse" });
    await timed("Live Apple, radio", A, { kind: "radio" });
    const as = await timed("Live Apple, search", A, { kind: "search", text: "taylor swift", limit: 20 });
    const aAlbum = pick(as, "album")[0]?.album?.id;
    if (aAlbum) await timed("Live Apple, album", A, { kind: "album", id: aAlbum, limit: 25 });
    const aPlaylist = pick(ah, "playlist")[0]?.playlist?.id;
    if (aPlaylist) await timed("Live Apple, playlist (first page)", A, { kind: "playlist", id: aPlaylist, limit: 25 });
    const aArtist = pick(as, "artist")[0]?.artist?.id;
    if (aArtist) await timed("Live Apple, artist", A, { kind: "artist", id: aArtist });

    await timed("Live YouTube, home (cold)", Y, { kind: "home" });
    await timed("Live YouTube, explore", Y, { kind: "browse" });
    const ys = await timed("Live YouTube, search", Y, { kind: "search", text: "taylor swift" });
    const yAlbum = pick(ys, "album")[0]?.album?.id;
    if (yAlbum) await timed("Live YouTube, album", Y, { kind: "album", id: yAlbum });
    const yPlaylist = pick(ys, "playlist")[0]?.playlist?.id;
    if (yPlaylist) await timed("Live YouTube, playlist (first page)", Y, { kind: "playlist", id: yPlaylist });
    const yArtist = pick(ys, "artist")[0]?.artist?.id;
    if (yArtist) await timed("Live YouTube, artist", Y, { kind: "artist", id: yArtist });
  } finally {
    proc.stdin.end();
    await new Promise((r) => {
      proc.once("exit", r);
      setTimeout(() => { proc.kill(); r(); }, 2000);
    });
    rmSync(userData, { recursive: true, force: true });
  }
  return times;
}

const median = (all) => all.toSorted((a, b) => a - b)[Math.floor(all.length / 2)];
const said = (all) => {
  const got = all.filter((v) => v !== null && v !== undefined);
  if (got.length === 0) return "never";
  const range = got.length > 1 ? ` (${Math.min(...got)}–${Math.max(...got)})` : "";
  return `${median(got)}${range}${got.length < all.length ? ` ${all.length - got.length} never` : ""}`;
};

export async function speed(flags) {
  const builds = [{ name: "this", bin: flags.bin, sidecar: flags.sidecar }];
  if (flags["against-bin"] || flags["against-sidecar"]) {
    builds.unshift({ name: "against", bin: flags["against-bin"], sidecar: flags["against-sidecar"] });
  }
  const runs = Number(flags.runs ?? (flags.live ? 3 : 5));
  const all = {};
  if (flags.live) {
    for (let run = 0; run < runs; run++) {
      for (const build of run % 2 ? builds.toReversed() : builds) {
        const times = await liveSidecar(build.sidecar);
        for (const [what, ms] of Object.entries(times)) ((all[what] ??= {})[build.name] ??= []).push(ms);
        console.error(`live run ${run + 1}/${runs} ${build.name} done`);
      }
    }
  } else {
    const services = flags.service ? [String(flags.service)] : Object.keys(SERVICES);
    for (const service of services) {
      for (let run = 0; run < runs; run++) {
        for (const build of run % 2 ? builds.toReversed() : builds) {
          const times = await visit(service, build);
          for (const [what, ms] of Object.entries(times)) ((all[`${SERVICES[service].name}, ${what}`] ??= {})[build.name] ??= []).push(ms);
          console.error(`${service} run ${run + 1}/${runs} ${build.name} done`);
        }
      }
    }
  }
  const names = builds.map((b) => b.name);
  console.log(`| | ${names.join(" | ")} |\n|---|${names.map(() => "---:|").join("")}`);
  for (const [what, by] of Object.entries(all)) console.log(`| ${what} | ${names.map((n) => said(by[n] ?? [null])).join(" | ")} |`);
  if (flags.out) writeFileSync(resolve(String(flags.out)), JSON.stringify(all, null, 2));
}
