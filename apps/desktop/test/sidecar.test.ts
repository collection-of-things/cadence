/**
 * Dispatcher contract tests for the DRM sidecar: every RouteAdapter method
 * maps onto one newline-delimited JSON request, responses carry either a
 * value or a {message, code, retriable} error, events flow the other way,
 * and adapters materialize lazily per route. Uses fake adapters only — no
 * Electron, no windows, no network.
 */
import { describe, expect, it } from "vitest";
import type { AdapterEvent, PlaybackLease, QueueItem, RouteId } from "@cadence/protocol";
import { SidecarDispatcher, serveSidecarInput, wireError } from "../src/sidecar/dispatcher.js";
import type { SidecarRouteAdapter } from "../src/sidecar/dispatcher.js";
import { FakeAdapter, fakeItem } from "./fake-adapter.js";
import { Readable } from "node:stream";

const ROUTES: RouteId[] = ["apple-musickit", "youtube-music", "spotify-web"];

function lease(): PlaybackLease {
  return { generationId: 3, route: "apple-musickit", queueId: "q1", issuedAtMs: 1 };
}

class FullAdapter extends FakeAdapter {
  searchTexts: string[] = [];
  signIns = 0;
  eqBands: unknown[] = [];

  override prefetch(item: QueueItem): Promise<boolean> {
    this.calls.push(`prefetch:${item.queueId}`);
    return Promise.resolve(true);
  }
  clearPrefetch(): Promise<void> {
    this.calls.push("clearPrefetch");
    return Promise.resolve();
  }
  releaseIdle(): Promise<void> {
    this.calls.push("releaseIdle");
    return Promise.resolve();
  }
  setEq(bands: readonly unknown[]): Promise<void> {
    this.calls.push("setEq");
    this.eqBands = [...bands];
    return Promise.resolve();
  }
  search(text: string) {
    this.calls.push(`search:${text}`);
    this.searchTexts.push(text);
    return Promise.resolve([]);
  }
  catalog() {
    this.calls.push("catalog");
    return Promise.resolve({ sections: [] });
  }
  signIn(): Promise<void> {
    this.calls.push("signIn");
    this.signIns += 1;
    return Promise.resolve();
  }
  signOut(): Promise<void> {
    this.calls.push("signOut");
    return Promise.resolve();
  }
}

function rig() {
  const lines: string[] = [];
  const made = new Map<RouteId, FullAdapter>();
  const factories = new Map<RouteId, () => SidecarRouteAdapter>();
  for (const route of ROUTES) {
    factories.set(route, () => {
      const adapter = new FullAdapter(route);
      made.set(route, adapter);
      return adapter;
    });
  }
  const dispatcher = new SidecarDispatcher({
    adapters: factories,
    write: (line) => lines.push(line),
    host: {
      status: () => ({ openSignIn: false }),
      memory: () => ({ totalWorkingSetBytes: 1 }),
    },
  });
  const parsed = () => lines.map((l) => JSON.parse(l) as Record<string, unknown>);
  return { lines, parsed, made, dispatcher };
}

/** Send one request through a dispatcher and return its parsed response. */
async function handle(
  rigged: ReturnType<typeof rig>,
  request: Record<string, unknown>,
): Promise<Record<string, unknown>> {
  const before = rigged.lines.length;
  await rigged.dispatcher.handleLine(JSON.stringify(request));
  const newLines = rigged.lines.slice(before);
  const responses = newLines
    .map((l) => JSON.parse(l) as Record<string, unknown>)
    .filter((value) => "id" in value);
  expect(responses.length).toBe(1);
  return responses[0]!;
}

describe("sidecar dispatcher", () => {
  it("creates a route's adapter only on first use and reuses it", async () => {
    const r = rig();
    expect(r.made.size).toBe(0);
    await handle(r, { id: 1, route: "apple-musickit", method: "capabilities", params: {} });
    expect(r.made.has("apple-musickit")).toBe(true);
    expect(r.made.has("youtube-music")).toBe(false);
    await handle(r, { id: 2, route: "apple-musickit", method: "capabilities", params: {} });
    expect(r.made.size).toBe(1);
    const response = await handle(r, { id: 3, route: "apple-musickit", method: "capabilities", params: {} });
    expect((response.value as { state: string }).state).toBe("ready");
  });

  it("dispatches every required adapter method with its params", async () => {
    const r = rig();
    const item = fakeItem("t1", "apple-musickit");
    let id = 0;
    const send = (method: string, params: unknown) =>
      handle(r, { id: ++id, route: "apple-musickit", method, params });
    await send("prepare", { item });
    await send("play", { item, lease: lease(), positionMs: 1500 });
    await send("pause", { lease: lease() });
    await send("resume", { lease: lease() });
    await send("seek", { lease: lease(), positionMs: 4200 });
    await send("stop", { lease: lease() });
    await send("setVolume", { volume: 0.4 });
    await send("dispose", {});
    const adapter = r.made.get("apple-musickit")!;
    expect(adapter.calls).toEqual([
      "prepare",
      "play:in-t1:g3",
      "pause:g3",
      "resume:g3",
      "seek:g3:4200",
      "stop:g3",
      "setVolume:0.4",
      "dispose",
    ]);
    expect(adapter.playedItems[0]?.positionMs).toBe(1500);
  });

  it("dispatches optional methods and answers their values", async () => {
    const r = rig();
    const item = fakeItem("t1", "apple-musickit");
    let id = 0;
    const send = (method: string, params: unknown) =>
      handle(r, { id: ++id, route: "apple-musickit", method, params });

    const prefetch = await send("prefetch", { item });
    expect(prefetch.value).toBe(true);
    await send("clearPrefetch", {});
    await send("releaseIdle", {});
    await send("setEq", { bands: [{ freqHz: 100, gainDb: -2 }] });
    const search = await send("search", { text: "hello" });
    expect(search.value).toEqual([]);
    const catalog = await send("catalog", { request: { kind: "home" } });
    expect((catalog.value as { sections: unknown[] }).sections).toEqual([]);
    await send("signIn", {});
    await send("signOut", {});

    const adapter = r.made.get("apple-musickit")!;
    expect(adapter.eqBands).toEqual([{ freqHz: 100, gainDb: -2 }]);
    expect(adapter.calls).toContain("signIn");
    expect(adapter.calls).toContain("signOut");
  });

  it("reports a missing optional method as a non-retriable error", async () => {
    const r = rig();
    // The bare FakeAdapter implements only the required surface.
    const factories = new Map<RouteId, () => SidecarRouteAdapter>([["youtube-music", () => new FakeAdapter("youtube-music")]]);
    const lines: string[] = [];
    const dispatcher = new SidecarDispatcher({ adapters: factories, write: (l) => lines.push(l) });
    await dispatcher.handleLine(JSON.stringify({ id: 9, route: "youtube-music", method: "setEq", params: { bands: [] } }));
    const response = JSON.parse(lines[0]!) as { error: { message: string; retriable: boolean } };
    expect(response.error.retriable).toBe(false);
    expect(response.error.message).toContain("setEq");
    expect(response.error.message).toContain("youtube-music");
  });

  it("wraps adapter failures with their retriable flag and code", async () => {
    const r = rig();
    const failure = Object.assign(new Error("sign in to continue"), { retriable: false, code: "unauthenticated" });
    r.dispatcher; // factory created below needs the failure, so use a direct rig
    const factories = new Map<RouteId, () => SidecarRouteAdapter>([
      ["apple-musickit", () => {
        const adapter = new FullAdapter("apple-musickit");
        adapter.failPrepare = failure;
        return adapter;
      }],
    ]);
    const lines: string[] = [];
    const dispatcher = new SidecarDispatcher({ adapters: factories, write: (l) => lines.push(l) });
    await dispatcher.handleLine(JSON.stringify({ id: 4, route: "apple-musickit", method: "prepare", params: {} }));
    const response = JSON.parse(lines[0]!) as { id: number; error: { message: string; retriable: boolean; code?: string } };
    expect(response.id).toBe(4);
    expect(response.error.message).toBe("sign in to continue");
    expect(response.error.retriable).toBe(false);
    expect(response.error.code).toBe("unauthenticated");
  });

  it("answers host.status and host.memory without a route", async () => {
    const r = rig();
    const status = await handle(r, { id: 1, method: "host.status", params: {} });
    expect((status.value as { openSignIn: boolean }).openSignIn).toBe(false);
    const memory = await handle(r, { id: 2, method: "host.memory", params: {} });
    expect((memory.value as { totalWorkingSetBytes: number }).totalWorkingSetBytes).toBe(1);
    expect(r.made.size).toBe(0);
  });

  it("forwards adapter events as event lines", async () => {
    const r = rig();
    await handle(r, { id: 1, route: "youtube-music", method: "capabilities", params: {} });
    const adapter = r.made.get("youtube-music")!;
    const before = r.lines.length;
    const event: AdapterEvent = { kind: "position", positionMs: 100, atMs: 200, generationId: 1 };
    adapter.emitAdapterEvent(event);
    const line = JSON.parse(r.lines[before]!) as { event: { route: string; data: AdapterEvent } };
    expect(line.event.route).toBe("youtube-music");
    expect(line.event.data).toEqual(event);
  });

  it("rejects malformed input without tearing down", async () => {
    const r = rig();
    await r.dispatcher.handleLine("not json");
    const errorResponse = JSON.parse(r.lines[0]!) as { id: unknown; error: { message: string; retriable: boolean } };
    expect(errorResponse.id).toBeNull();
    expect(errorResponse.error.retriable).toBe(false);

    const missing = await handle(r, { id: 2, route: "apple-musickit", method: "play", params: {} });
    expect((missing.error as { message: string }).message).toContain("item");

    const unknown = await handle(r, { id: 3, route: "apple-musickit", method: "explode", params: {} });
    expect((unknown.error as { message: string }).message).toContain("unknown sidecar method");

    // The dispatcher still answers afterwards.
    const ok = await handle(r, { id: 4, route: "apple-musickit", method: "capabilities", params: {} });
    expect(ok.value).toBeTruthy();
  });

  it("rejects missing route for adapter methods", async () => {
    const r = rig();
    const response = await handle(r, { id: 5, method: "capabilities", params: {} });
    expect((response.error as { message: string }).message).toContain("missing route");
  });

  it("serveSidecarInput reads newline-delimited requests and closes once", async () => {
    const r = rig();
    const input = new Readable({ read() {} });
    let closes = 0;
    const stop = serveSidecarInput(input, r.dispatcher, () => {
      closes += 1;
    });
    input.push(`${JSON.stringify({ id: 1, route: "apple-musickit", method: "capabilities", params: {} })}\n`);
    input.push(null);
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(r.lines.some((l) => l.includes('"id":1'))).toBe(true);
    expect(closes).toBe(1);
    stop();
  });

  it("wireError defaults untyped failures to retriable", () => {
    const plain = wireError(new Error("boom"));
    expect(plain).toEqual({ message: "boom", retriable: true });
    const typed = wireError(Object.assign(new Error("nope"), { retriable: false, code: "drm-unsigned" }));
    expect(typed).toEqual({ message: "nope", retriable: false, code: "drm-unsigned" });
  });
});
