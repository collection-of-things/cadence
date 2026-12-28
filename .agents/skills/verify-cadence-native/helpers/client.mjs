/**
 * Clients for a running Cadence under verification.
 *
 * `NativeClient` keeps one connection to Rune's inspect socket and waits on frames and conditions,
 * never on fixed sleeps. `CdpClient` is the Electron reference app's counterpart.
 */

import { rmSync } from "node:fs";
import { connect } from "node:net";

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const CALL_TIMEOUT_MS = 70_000;

export class NativeClient {
  #socket;
  #buf = "";
  #nextId = 1;
  #pending = new Map();
  #closed = null;
  /** Pixels per point before any app zoom, from the first look at the UI: connect at 100%. */
  #displayScale;
  #zoom = 1;

  static open(sockPath) {
    return new Promise((res, rej) => {
      const socket = connect(sockPath);
      socket.once("error", rej);
      socket.once("connect", () => {
        socket.removeListener("error", rej);
        res(new this(socket));
      });
    });
  }

  constructor(socket) {
    this.#socket = socket;
    socket.setEncoding("utf8");
    socket.on("data", (chunk) => {
      this.#buf += chunk;
      let nl;
      while ((nl = this.#buf.indexOf("\n")) >= 0) {
        const line = this.#buf.slice(0, nl);
        this.#buf = this.#buf.slice(nl + 1);
        if (line.trim()) this.#receive(JSON.parse(line));
      }
    });
    const drop = (err) => {
      this.#closed ??= err ?? new Error("the app closed its inspect socket");
      for (const p of this.#pending.values()) p.rej(this.#closed);
      this.#pending.clear();
    };
    socket.on("error", drop);
    socket.on("close", () => drop());
  }

  #receive(msg) {
    const p = this.#pending.get(msg.id);
    if (!p) return;
    this.#pending.delete(msg.id);
    clearTimeout(p.timer);
    if (msg.error) p.rej(new Error(`RPC ${p.method} error (${msg.error.code}): ${msg.error.message}`));
    else p.res(msg.result);
  }

  call(method, params = {}) {
    if (this.#closed) return Promise.reject(this.#closed);
    const id = this.#nextId++;
    return new Promise((res, rej) => {
      const timer = setTimeout(() => {
        this.#pending.delete(id);
        rej(new Error(`inspect socket timeout calling ${method}`));
      }, CALL_TIMEOUT_MS);
      this.#pending.set(id, { method, res, rej, timer });
      this.#socket.write(`${JSON.stringify({ jsonrpc: "2.0", id, method, params })}\n`);
    });
  }

  close() {
    this.#socket.destroy();
  }

  // --- Reading -------------------------------------------------------------

  /** The current UI: `nodes` is the flattened accessibility tree, `elements` the laid-out boxes. */
  async tree() {
    const raw = await this.call("tree");
    const nodes = [];
    (function walk(node, inert) {
      if (!node) return;
      const hidden = inert || Boolean(node.inert);
      nodes.push({ ...node, children: undefined, inert: hidden });
      for (const child of node.children ?? []) walk(child, hidden);
    })(raw.tree?.accessibility, false);
    this.#displayScale ??= raw.tree?.scale;
    this.#zoom = raw.tree?.scale / this.#displayScale || 1;
    return new Tree(raw, nodes);
  }

  async find(query) {
    const q = typeof query === "string" ? { key: query } : query;
    const found = await this.call("find", q);
    if (!found.matched || !found.match) {
      throw new Error(`no single match for ${JSON.stringify(q)} (total=${found.total}, ambiguous=${found.ambiguous})`);
    }
    return found.match;
  }

  async rect(query) {
    return (await this.find(query)).rect;
  }

  /** Whether other windows hide this one. Rune then stops updating `Live` values; the headless host is never covered. */
  async covered() {
    return (await this.call("windows")).windows.some((w) => w.occluded);
  }

  /** Re-checks after every committed frame until `pred(tree)` is truthy. */
  async until(what, pred, timeoutMs = 10_000) {
    const deadline = Date.now() + timeoutMs;
    for (;;) {
      const tree = await this.tree();
      const value = pred(tree);
      if (value) return value;
      if (Date.now() >= deadline) throw new Error(`timed out waiting for ${what}`);
      await this.nextFrame(tree.frame);
    }
  }

  /** `until` as a yes/no answer, for checks that should report a failure instead of throwing. */
  async holds(pred, timeoutMs = 4000) {
    try {
      await this.until("condition", pred, timeoutMs);
      return true;
    } catch (err) {
      if (/timed out waiting/.test(err.message)) return false;
      throw err;
    }
  }

  /** The UI once nothing moves any more, or as it is after `timeoutMs` where something always does. */
  async settled(timeoutMs = 1500) {
    const deadline = Date.now() + timeoutMs;
    for (;;) {
      const tree = await this.tree();
      if (!tree.animating || Date.now() >= deadline) return tree;
      await this.nextFrame(tree.frame);
    }
  }

  /** Returns as soon as a newer frame is in. Asking also makes a covered real window draw one. */
  async nextFrame(after) {
    await this.waitFor({ frame: after + 1, timeout: 1 }).catch(() => {});
  }

  /**
   * Rune's `wait`, for a frame, key, text or idle. News from the backend makes a real window draw, but not a
   * headless one that has come to rest, so this asks for a frame whenever none comes by itself.
   */
  async waitFor({ timeout = 10, ...condition }) {
    const deadline = Date.now() + timeout * 1000;
    for (;;) {
      const left = (deadline - Date.now()) / 1000;
      try {
        return await this.call("wait", { ...condition, timeout: Math.max(0.01, Math.min(0.1, left)) });
      } catch (err) {
        if (!/timed out/.test(err.message)) throw err;
        if (left <= 0) throw new Error(`timed out after ${timeout} s waiting for ${JSON.stringify(condition)}`);
        // Changes nothing: 1 is the normal size, and a request without any change is refused.
        await this.call("window.appearance", { textScale: 1 });
      }
    }
  }

  // --- Acting --------------------------------------------------------------

  /** Sends events in one call; later steps already see their effect. */
  input(events, opts = {}) {
    return this.call("input", { events: [events].flat().map((e) => this.#inWindow(e)), awaitFrame: true, ...opts });
  }

  /** The tree is in the zoomed app's points, input in the window's. */
  #inWindow(event) {
    if (this.#zoom === 1) return event;
    const places = event.type === "drag" ? ["x", "y", "dx", "dy"] : ["x", "y"];
    return { ...event, ...Object.fromEntries(places.filter((k) => k in event).map((k) => [k, event[k] * this.#zoom])) };
  }

  /**
   * The middle of a target, once it is visible, live and no longer moving. The pointer goes there
   * first, since some controls only show under it.
   */
  async point(target, timeoutMs = 3000) {
    if (Array.isArray(target)) return target;
    const deadline = Date.now() + timeoutMs;
    let last = null;
    for (;;) {
      const match = await this.find(target).catch((err) => {
        if (Date.now() >= deadline) throw err;
        return null;
      });
      const tree = await this.tree();
      const el = match && tree.elements.find((e) => e.path === match.path);
      const at = el?.rect.map(Math.round).join();
      const ready = el && !el.inert && tree.opacityOf(el) > 0.5 && (at === last || !tree.animating);
      if (ready || (match && Date.now() >= deadline)) {
        const [x, y, w, h] = match.rect;
        return [x + w / 2, y + h / 2];
      }
      if (el && at !== last) {
        const [x, y, w, h] = el.rect;
        await this.input({ type: "move", x: x + w / 2, y: y + h / 2 });
      }
      last = at;
      await this.nextFrame(tree.frame);
    }
  }

  async click(target, type = "tap") {
    const [x, y] = await this.point(target);
    return this.input({ type, x, y });
  }

  async hover(target) {
    const [x, y] = await this.point(target);
    return this.input({ type: "move", x, y });
  }

  /** Clicks through the accessibility action, which also reaches rows that are scrolled away. */
  async clickSemantic(key) {
    for (let attempt = 1; ; attempt += 1) {
      const { revision } = await this.call("find", { key });
      try {
        return await this.call("action", { revision, key, action: "click", awaitFrame: true });
      } catch (err) {
        // The UI changed between the two calls, or a covered window has not drawn the change yet.
        if (!/stale tree revision/.test(err.message) || attempt === 5) throw err;
        await this.nextFrame((await this.tree()).frame);
      }
    }
  }

  key(name, mods = {}) {
    return this.input({ type: "key", name: name === "Space" ? " " : name, ...mods });
  }

  async type(target, text) {
    if (target) await this.click(target);
    return this.input({ type: "type", text });
  }

  drag([x1, y1], [x2, y2], dur = 0.15) {
    return this.input({ type: "drag", x: x1, y: y1, dx: x2 - x1, dy: y2 - y1, dur }, { paced: true });
  }

  resize(width, height) {
    return this.call("window.resize", { width, height, awaitFrame: true });
  }

  /** Saves the window as a PNG, replacing an older capture (Rune itself refuses to). */
  snap(path) {
    rmSync(path, { force: true });
    return this.call("snap", { path });
  }
}

export class Tree {
  constructor(raw, nodes) {
    this.frame = raw.frame;
    this.nodes = nodes;
    this.elements = raw.tree?.elements ?? [];
    this.viewport = raw.tree?.viewport;
    this.animating = Boolean(raw.tree?.animating);
  }
  /** First node whose key or name matches a string exactly, or a pattern. */
  byKey(want) {
    return this.nodes.find((n) => n.key && matches(n.key, want));
  }
  byName(want) {
    return this.nodes.find((n) => n.name && matches(n.name, want));
  }
  allByKey(want) {
    return this.nodes.filter((n) => n.key && matches(n.key, want));
  }
  /** How visible an element is, counting the opacity of everything it sits in. */
  opacityOf(el) {
    this.byPath ??= new Map(this.elements.map((e) => [e.path, e]));
    let opacity = 1;
    for (let path = el.path; path; path = path.slice(0, Math.max(0, path.lastIndexOf("/")))) {
      opacity = Math.min(opacity, this.byPath.get(path)?.opacity ?? 1);
    }
    return opacity;
  }
  heading() {
    return this.nodes.find((n) => n.role === "heading")?.name;
  }
  element(key) {
    return this.elements.find((e) => e.key === key);
  }
}

function matches(value, want) {
  return want instanceof RegExp ? want.test(value) : value === want;
}

export class CdpClient {
  static async open(port) {
    const list = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
    const target = list.find((t) => t.type === "page" && t.url.startsWith("cadence-app://"));
    if (!target) throw new Error("cadence-app:// CDP target not found");
    const client = new CdpClient(target.webSocketDebuggerUrl);
    await client.connect();
    return client;
  }
  constructor(wsUrl) {
    this.ws = new WebSocket(wsUrl);
    this.nextId = 1;
    this.pending = new Map();
  }
  async connect() {
    await new Promise((res, rej) => {
      this.ws.addEventListener("open", res, { once: true });
      this.ws.addEventListener("error", (e) => rej(new Error(`CDP ws error: ${e.message ?? "failed"}`)), { once: true });
    });
    this.ws.addEventListener("message", (ev) => {
      const msg = JSON.parse(String(ev.data));
      if (msg.id && this.pending.has(msg.id)) {
        const p = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        if (msg.error) p.rej(new Error(`CDP ${p.method}: ${msg.error.message}`));
        else p.res(msg.result);
      }
    });
  }
  call(method, params = {}) {
    const id = this.nextId++;
    return new Promise((res, rej) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        rej(new Error(`CDP timeout: ${method}`));
      }, 25000);
      this.pending.set(id, {
        method,
        res: (v) => { clearTimeout(timer); res(v); },
        rej: (e) => { clearTimeout(timer); rej(e); },
      });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }
  async eval(expression) {
    const out = await this.call("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (out.exceptionDetails) {
      throw new Error(out.exceptionDetails.exception?.description ?? out.exceptionDetails.text ?? "eval error");
    }
    return out.result?.value;
  }
  close() {
    this.ws.close();
  }
}
