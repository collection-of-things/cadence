#!/usr/bin/env node
/**
 * Lets Bombadil use Cadence. It speaks Bombadil's external driver protocol on stdin and stdout, and
 * gives each run an app of its own: silent, off screen, with a throwaway profile and music folder.
 *
 * The driver only acts and reports what is on screen. What should be true is in `cadence.spec.ts`.
 */

import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { parseArgs } from "node:util";
import { App, trackRows } from "../app.mjs";
import { REPO_ROOT, launchSession, stopSession } from "../session.mjs";
import { audioFiles, holdStart } from "../slow-song.mjs";
import { clashingTooltips, croppedText } from "../ui-checks.mjs";

const { values: args } = parseArgs({
  options: {
    bin: { type: "string" },
    music: { type: "string", default: join(REPO_ROOT, "test/fixtures/library") },
    "run-dir": { type: "string" },
    shots: { type: "boolean", default: false },
  },
});

const SIZE = [1280, 820];

/** How long the UI may keep moving before its state is reported anyway. */
const SETTLE_MS = 700;

/** Controls that leave the isolated app. Everything else on screen is fair game. */
const OFF_LIMITS = [
  /^lib-add$|^set-add-folder$/, // the macOS folder picker
  /sign-?in/, // a provider's sign-in window
  /^switch-apple$/, // Apple Music, where the network decides what happens
  /^set-phone-sync$/, // opens a port on this computer's network
  /^set-device/, // would pick one of this computer's real outputs
  /^set-remove-|^remove$/, // takes the only music folder away, and the rest of the run with it
];
const OFF_LIMITS_NAMES = /^Add lyrics file$/; // the macOS file picker

/** Surfaces that float over the page. A click on one must not reach what lies under it. */
const SURFACES = /^(docked-playerbar|docked-more-card|floating-bar|side-panel-float|catalog-search-pop|now-playing|npf-nav|toast-\d+)$/;

const CLICKABLE = /^(button|tab|menu-item|menu-item-radio|radio-button|switch|row)$/;

const contains = ([x, y, w, h], [px, py]) => px >= x && px <= x + w && py >= y && py <= y + h;
const clip = ([ax, ay, aw, ah], [bx, by, bw, bh]) => {
  const [x, y] = [Math.max(ax, bx), Math.max(ay, by)];
  return [x, y, Math.min(ax + aw, bx + bw) - x, Math.min(ay + ah, by + bh) - y];
};
const middle = ([x, y, w, h]) => [x + w / 2, y + h / 2];
const inside = (element, surface) => element.path.startsWith(`${surface.path}/`);
const round = (value, digits = 3) => Number(value.toFixed(digits));

// --- Reading the screen --------------------------------------------------------------

/** Floating surfaces, menus included, lowest first. */
function surfaces(tree) {
  return tree.elements.filter((e) => (SURFACES.test(e.key ?? "") || e.role === "menu") && !e.inert && tree.opacityOf(e) > 0.05);
}

/** The part of an element that is on screen: inside the window and every box that clips it. */
function visibleRect(tree, element) {
  let rect = clip(element.rect, [0, 0, ...tree.viewport]);
  for (const box of (tree.clipping ??= tree.elements.filter((e) => e.clips))) {
    if (inside(element, box)) rect = clip(rect, box.rect);
  }
  return rect;
}

/** Live controls a listener could click now, each with the point to click. */
function controls(tree) {
  const over = surfaces(tree);
  // Elements are listed in the order they are drawn: a surface covers only what comes before it.
  const drawn = new Map(tree.elements.map((e, i) => [e, i]));
  const byKey = new Map();
  for (const e of tree.elements) {
    if (e.key && !e.inert && !e.disabled) byKey.set(e.key, [...(byKey.get(e.key) ?? []), e]);
  }
  const found = [];
  for (const node of tree.nodes) {
    const slider = node.role === "slider";
    const field = node.placeholder !== undefined;
    if (!node.key || node.inert || node.states?.includes("disabled") || !(slider || field || CLICKABLE.test(node.role))) continue;
    const element = byKey.get(node.key)?.shift();
    if (!element) continue;
    const rect = visibleRect(tree, element);
    if (rect[2] < 8 || rect[3] < 8) continue;
    const at = middle(rect);
    if (over.some((s) => drawn.get(s) > drawn.get(element) && contains(s.rect, at) && !inside(element, s) && !s.path.startsWith(`${element.path}/`))) continue;
    const allowed = !OFF_LIMITS.some((p) => p.test(node.key)) && !OFF_LIMITS_NAMES.test(node.name ?? "");
    const checked = node.states?.includes("checked");
    found.push({ key: node.key, name: node.name ?? "", role: field ? "field" : node.role, checked, rect, at, moving: Boolean(element.moving), allowed });
  }
  return found;
}

const titleOf = (name) => name?.match(/^(?:Play|Pause) (.+) by .+$/)?.[1] ?? null;

class Cadence {
  #data = mkdtempSync(join(tmpdir(), "cadence-explore-data-"));
  #music = mkdtempSync(join(tmpdir(), "cadence-explore-music-"));
  #runDir = args["run-dir"]
    ? mkdtempSync(join(resolve(args["run-dir"]), "app-"))
    : mkdtempSync(join(tmpdir(), "cadence-explore-run-"));
  #session = null;
  #app = null;
  #died = null;
  #library = [];
  #letGo = null;
  #slow = null;
  /** The song last let go, and when. */
  #freed = { title: null, at: 0 };
  /** Presses waiting to go out together with the next one. */
  #waiting = [];
  #did = [];
  /** Counts everything that was asked of playback, so a property can tell "nobody asked". */
  #asked = { count: 0, song: null, what: null, at: 0 };
  #settled = true;
  #answeredInMs = 0;

  async launch(music) {
    const { session } = await launchSession({
      bin: args.bin,
      offscreen: true,
      size: SIZE.join("x"),
      userData: this.#data,
      music,
      fake: {},
      runDir: this.#runDir,
    });
    this.#session = session;
    this.#app = await App.open(session.sockPath);
  }

  /**
   * Track ids are made from the file's path, which is new for every run. Songs are named by title
   * instead, so a run can be replayed and shrunk.
   */
  #named(text, back = false) {
    for (const { id, title } of this.#library) {
      const name = `local:${title.toLowerCase().replace(/[^a-z0-9]+/g, "-")}`;
      text = back ? text.replaceAll(name, id) : text.replaceAll(id, name);
    }
    return text;
  }

  shown(state) {
    return JSON.parse(this.#named(JSON.stringify(state)));
  }

  real(action) {
    return JSON.parse(this.#named(JSON.stringify(action), true));
  }

  async start() {
    cpSync(resolve(args.music), this.#music, { recursive: true });
    await this.launch(this.#music);
    const files = audioFiles(this.#music);
    await this.#app.songs(files.length);
    const tree = await this.#app.settled();
    this.#library = trackRows(tree).map((row) => {
      const element = tree.element(row.key);
      const text = (key) => tree.elements.find((e) => e.key === key && inside(e, element));
      const words = (key) => {
        const box = text(key);
        return box?.text ?? tree.elements.find((e) => e.text && box && inside(e, box))?.text ?? "";
      };
      const title = words("title");
      return { id: row.key.slice("track-".length), title, artist: words("artist"), album: words("album"), file: files.find((f) => f.includes(title)) };
    });
    if (this.#library.length !== files.length || this.#library.some((s) => !s.title || !s.file)) {
      throw new Error(`could not read the library: ${JSON.stringify(this.#library)}`);
    }
  }

  async stop() {
    this.#app?.close();
    if (this.#session) await stopSession(this.#session);
    this.#letGo?.();
    this.#letGo = null;
    this.#session = null;
    for (const dir of [this.#data, this.#music]) rmSync(dir, { recursive: true, force: true });
    if (!args["run-dir"]) rmSync(this.#runDir, { recursive: true, force: true });
  }

  /** Panics in background threads leave the app running, so the log is read for them. */
  #panics() {
    const path = this.#session?.logPath;
    if (!path || !existsSync(path)) return [];
    const lines = readFileSync(path, "utf8").split("\n");
    return lines.flatMap((line, i) => (/panicked at/.test(line) ? [`${line.trim()} ${lines[i + 1]?.trim() ?? ""}`] : []));
  }

  async state() {
    if (this.#died) return { alive: false, why: this.#died, panics: this.#panics(), did: this.#did };
    const tree = await this.#app.tree();
    const all = controls(tree);
    const live = (pattern) => tree.nodes.find((n) => !n.inert && pattern.test(n.key ?? ""));
    const play = live(/^(docked|floating)-play$/);
    const seek = live(/^(docked|floating)-seek$/);
    const volume = live(/^(docked|floating)-volume$/);
    const names = tree.elements.find((e) => !e.inert && /^(docked|floating)-open-/.test(e.key ?? ""));
    const open = names?.key.replace(/^(docked|floating)-open-/, "");
    // What the player says, not what the library would: a streamed song is not in there.
    const title = tree.elements.find((e) => names && e.key === "title" && !e.inert && e.path.startsWith(`${names.path}/`))?.text;
    const there = (key) => tree.elements.some((e) => e.key === key && tree.opacityOf(e) > 0.05);
    const rows = tree.nodes.filter((n) => !n.inert && /^q-row-/.test(n.key ?? ""));
    const focused = tree.elements.find((e) => e.focused);
    const search = tree.nodes.find((n) => !n.inert && n.key === "lib-search-input");
    const length = tree.elements.filter((e) => /^(docked|floating)-(elapsed|remaining)$/.test(e.key ?? "") && !e.inert).reduce((total, e) => total + clock(e.text), 0);
    return {
      alive: true,
      panics: this.#panics(),
      settled: this.#settled,
      now: Date.now(),
      answeredInMs: Math.round(this.#answeredInMs),
      did: this.#did,
      asked: this.#asked,
      slow: this.#slow,
      size: tree.viewport,
      heading: tree.heading() ?? null,
      nowPlaying: there("npf-back"),
      library: this.#library.map(({ id, title, artist, album }) => ({ id, title, artist, album })),
      // An open menu hides the page behind it from assistive technology, and so from here.
      player: play
        ? {
            song: open && open !== "none" ? (title ?? open) : null,
            button: play.name,
            at: seek ? round(seek.range[0], 4) : null,
            length,
            volume: volume ? round(volume.range[0]) : null,
            muted: live(/^(docked|floating)-mute$/)?.name === "Unmute",
            repeat: live(/^(docked|floating)-repeat$/)?.name.replace("Repeat: ", "") ?? null,
            shuffle: live(/^(docked|floating)-shuffle$/)?.states?.includes("checked") ?? null,
            favourite: /^Remove/.test(live(/^(docked|floating)-favourite$/)?.name ?? ""),
          }
        : null,
      queue: rows.length
        ? rows.map((n) => ({ key: n.key.slice("q-row-".length), title: n.name.split(", ")[0], current: n.current !== undefined }))
        : null,
      panelOpen: there("panel-tabs"),
      menu: tree.nodes.some((n) => !n.inert && /^menu-item/.test(n.role)),
      songs: tree.heading() === "Songs" && search ? { filter: search.value ?? "", titles: trackRows(tree).map((r) => this.#library.find((s) => s.id === r.key.slice("track-".length))?.title ?? r.name) } : null,
      focus: focused ? { key: focused.key ?? "", role: all.find((c) => c.key === focused.key)?.role ?? focused.role } : null,
      controls: all.filter((c) => c.allowed).map(({ key, name, role }) => ({ key, name, role })),
      notices: tree.elements.filter((e) => e.text && /\/toast-\d/.test(e.path)).map((e) => e.text),
      // Words are measured where they come to rest, and a page on its way out is not read.
      cropped: this.#settled ? croppedText(tree) : [],
      clashing: this.#settled ? clashingTooltips(tree) : [],
    };
  }

  // --- Acting ------------------------------------------------------------------------

  /** Performs one action. Returns why not, when it could not. */
  async apply(action) {
    this.#did = [];
    if (this.#died) return "the app is gone";
    this.#answeredInMs = 0;
    try {
      const refused = await this.#perform(action);
      const pace = Object.values(action ?? {})[0]?.pace;
      this.#settled = pace === "hurried" ? false : !(await this.#app.settled(SETTLE_MS)).animating;
      return refused;
    } catch (err) {
      if (!/closed its inspect socket|EPIPE|ECONNRESET|inspect socket timeout/.test(err.message)) throw err;
      this.#died = err.message;
      return undefined;
    }
  }

  /** Where a control is once it holds still, as someone aiming at it would wait for. */
  async #aim(key) {
    const deadline = performance.now() + 600;
    let last = null;
    for (;;) {
      const tree = await this.#app.tree();
      const control = controls(tree).find((c) => c.key === key);
      const at = control?.at.map(Math.round).join();
      if (control && at === last && !control.moving) return control;
      if (performance.now() > deadline) return null;
      if (control && at !== last) await this.#app.input({ type: "move", x: control.at[0], y: control.at[1] });
      last = at;
      if (!control) await this.#app.nextFrame(tree.frame);
    }
  }

  async #perform(action) {
    const [[kind, how]] = Object.entries(action);
    switch (kind) {
      case "Tap":
      case "DoubleTap":
      case "RightClick": {
        const control = await this.#aim(how.on);
        if (!control) return `${how.on} is not there to click`;
        const type = { Tap: "tap", DoubleTap: "double-click", RightClick: "secondary-click" }[kind];
        const asks = kind === "RightClick" ? null : asksOf(control, kind === "DoubleTap");
        if (asks?.what === "toggle") asks.was = control.name;
        const did = { what: kind, on: control.key, name: control.name, ...(control.checked === undefined ? {} : { checked: control.checked }), asks };
        return this.#send({ type, x: control.at[0], y: control.at[1] }, did, how);
      }
      case "TapAt": {
        const tree = await this.#app.tree();
        const at = [(tree.viewport[0] * how.x) / 100, (tree.viewport[1] * how.y) / 100];
        const top = surfaces(tree).findLast((s) => contains(s.rect, at));
        const hit = controls(tree).findLast((c) => contains(c.rect, at));
        if (hit && !hit.allowed) return `${hit.key} is off limits`;
        return this.#send({ type: "tap", x: at[0], y: at[1] }, { what: kind, on: hit?.key ?? null, name: hit?.name ?? null, bare: hit ? null : (top?.key ?? null), asks: hit ? asksOf(hit, false) : "something" }, how);
      }
      case "Press": {
        const state = await this.state();
        const { key, pace: _, ...mods } = how;
        const focus = state.controls.find((c) => c.key === state.focus?.key);
        const owned = state.focus && (state.focus.role === "field" || state.focus.role === "switch");
        let asks = null;
        if (key === " ") asks = owned ? null : { song: null, what: "toggle", was: state.player?.button };
        else if (key === "Enter" && focus) asks = asksOf(focus, false);
        else if (/^(Enter|Arrow|Home|End|Page)/.test(key)) asks = { song: null, what: "something" };
        return this.#send({ type: "key", name: key, ...mods }, { what: kind, key, ...mods, asks }, how);
      }
      case "Type":
        return this.#send({ type: "type", text: how.text }, { what: kind, text: how.text, asks: null }, how);
      case "Slide": {
        const control = await this.#aim(how.on);
        if (!control) return `${how.on} is not there to drag`;
        const [x, y, w, h] = control.rect;
        // The knob's middle stays half its width inside the track, as a pointer on it would be.
        const at = (percent) => x + (w * percent) / 100;
        const mid = y + h / 2;
        const events = [{ type: "move", x: at(how.from), y: mid }, { type: "down", x: at(how.from), y: mid }];
        for (const part of [0.25, 0.5, 0.75, 1]) events.push({ type: "move", x: at(how.from + (how.to - how.from) * part), y: mid });
        events.push({ type: "up", x: at(how.to), y: mid });
        return this.#send(events, { what: kind, on: control.key, to: how.to, asks: /seek$/.test(control.key) ? { song: null, what: "seek" } : null }, how);
      }
      case "Drag": {
        const [from, to] = [await this.#aim(how.from), await this.#aim(how.to)];
        if (!from || !to) return "a row is not there to drag";
        // By the art, clear of the row's own buttons.
        const [x, gap] = [from.rect[0] + 40, to.at[1] - from.at[1]];
        const events = [{ type: "move", x, y: from.at[1] }, { type: "down", x, y: from.at[1] }];
        for (let i = 1; i <= 6; i += 1) events.push({ type: "move", x, y: from.at[1] + (gap * i) / 6 });
        events.push({ type: "up", x, y: to.at[1] });
        return this.#send(events, { what: kind, on: from.key, to: to.key, asks: { song: null, what: "something" } }, how);
      }
      case "Wheel": {
        const [w, h] = (await this.#app.tree()).viewport;
        return this.#send({ type: "wheel", x: (w * how.x) / 100, y: (h * how.y) / 100, dx: 0, dy: how.by }, { what: kind, by: how.by, asks: null }, how);
      }
      case "Resize":
        await this.#flush();
        await this.#app.resize(how.width, how.height);
        this.#did.push({ what: kind, asks: null });
        return undefined;
      case "Wait":
        await this.#flush();
        await new Promise((r) => setTimeout(r, how.ms));
        this.#did.push({ what: kind, ms: how.ms, asks: null });
        return undefined;
      case "SlowSong": {
        if (this.#slow) return "a song is slow already";
        // A start that was waiting on the pipe got an empty file and opens it again by name. Holding
        // it again at once would catch that second open as well, which no real disk does.
        if (this.#freed.title === how.title && Date.now() - this.#freed.at < 2000) return "that song was let go a moment ago";
        const song = this.#library.find((s) => s.title === how.title);
        this.#letGo = holdStart(song.file);
        this.#slow = song.title;
        this.#did.push({ what: kind, title: song.title, asks: null });
        return undefined;
      }
      case "LetGo":
        this.#release();
        this.#did.push({ what: kind, asks: null });
        return undefined;
      case "Restart": {
        await this.#flush();
        this.#release();
        this.#app.close();
        await stopSession(this.#session);
        await this.launch(null);
        await this.#app.until("the app to come back", (t) => t.byKey(/^(docked-play|side-row-songs)$/));
        this.#ask({ song: null, what: "something" });
        this.#did.push({ what: kind, asks: { song: null, what: "restart" } });
        return undefined;
      }
      default:
        throw new Error(`unknown action ${kind}`);
    }
  }

  #release() {
    if (this.#slow) this.#freed = { title: this.#slow, at: Date.now() };
    this.#letGo?.();
    this.#letGo = null;
    this.#slow = null;
  }

  #ask(asks) {
    this.#asked = { count: this.#asked.count + 1, song: asks.song ?? null, what: asks.what, at: Date.now() };
  }

  /** Sends input now, or keeps it to go out in the same instant as the next one. */
  async #send(events, did, { pace }) {
    this.#waiting.push({ events: [events].flat(), did });
    if (pace !== "with the next") await this.#flush();
    return undefined;
  }

  async #flush() {
    if (this.#waiting.length === 0) return;
    const sent = this.#waiting;
    this.#waiting = [];
    for (const { did } of sent) {
      if (did.asks) this.#ask(did.asks);
      this.#did.push(did);
    }
    const started = performance.now();
    await this.#app.input(sent.flatMap((s) => s.events));
    this.#answeredInMs = performance.now() - started;
  }

  async screenshot() {
    if (!args.shots || this.#died) return null;
    const path = join(this.#runDir, "state.png");
    await this.#app.snap(path);
    return readFileSync(path);
  }
}

const clock = (text) => (text ?? "0:00").replace("−", "").split(":").reduce((total, part) => total * 60 + Number(part), 0);

/** What clicking a control asks of playback, or null when it leaves playback alone. */
function asksOf(control, twice) {
  const { key, name, role } = control;
  if (/^(docked|floating)-play$/.test(key)) return twice ? { song: null, what: "something" } : { song: null, what: "toggle" };
  if (/^(docked|floating)-(next|previous)$/.test(key)) return { song: null, what: twice ? "something" : key.split("-")[1] };
  if (/^(docked|floating)-(seek|shuffle|repeat)$/.test(key)) return { song: null, what: key.split("-")[1] };
  if (/^q-row-/.test(key)) return { song: name.split(", ")[0], what: "song" };
  if (/^q-/.test(key)) return { song: null, what: "queue" };
  // Pressing the song that is already on toggles it instead.
  if (/^track-.*-play$/.test(key)) return /^Play /.test(name) ? { song: titleOf(name), what: "song" } : { song: null, what: "something" };
  if (role === "row" || role === "menu-item" || /play|seek|shuffle/i.test(`${key} ${name}`)) return { song: null, what: "something" };
  return null;
}

// --- The protocol ------------------------------------------------------------------------

const say = (message, blob) =>
  new Promise((done) => {
    const line = Buffer.from(`${JSON.stringify(message)}\n`);
    process.stdout.write(blob ? Buffer.concat([line, blob]) : line, done);
  });

const cadence = new Cadence();
let leaving = null;
const leave = (code) => (leaving ??= cadence.stop().catch(() => {}).then(() => process.exit(code)));
for (const signal of ["SIGTERM", "SIGINT", "SIGHUP"]) process.on(signal, () => leave(1));

async function report(refused) {
  const [state, shot] = [cadence.shown(await cadence.state()), await cadence.screenshot()];
  await say(
    {
      type: "state",
      state,
      settled: state.settled ?? true,
      ...(refused ? { not_applied: refused } : {}),
      timestamp_us: Date.now() * 1000,
      ...(shot ? { blobs: [{ name: "screenshot", media_type: "image/png", bytes: shot.length }] } : {}),
    },
    shot,
  );
}

try {
  await cadence.start();
  await say({ type: "initialized", protocol: 0, name: "cadence", stall_timeout_ms: 60_000 });
  await report();
  for await (const line of createInterface({ input: process.stdin })) {
    const message = JSON.parse(line);
    if (message.type === "terminate") await leave(0);
    if (message.type === "apply_action") await report(await cadence.apply(cadence.real(message.action)));
  }
  await leave(0);
} catch (err) {
  await say({ type: "error", message: err.stack ?? err.message });
  await leave(1);
}
