/**
 * AppleMusicKitAdapter event/queue logic with a faked ProviderSession —
 * covers the council-flagged paths without a live music.apple.com.
 */
import { describe, it, expect, afterEach, beforeEach, vi } from "vitest";
import { AppleMusicKitAdapter, parseContextRate, sampledAt } from "../src/adapters/providers/apple-musickit.js";
import { ProviderEvalTimeout } from "../src/adapters/providers/provider-session.js";
import type { AdapterEvent, QueueItem } from "@cadence/protocol";

// The adapter reaches ProviderSession, which imports electron. The fake session
// below stands in for it, so keep the real package (and its binary download) out.
vi.mock("electron", () => ({ session: {}, BrowserWindow: class {}, webContents: {} }));

/** Minimal fake — captures evals, lets the test fire page events. */
class FakeSession {
  evals: string[] = [];
  onEvent?: (e: { name: string; data: unknown }) => void;
  constructor(public alive = true) {}
  timeouts = new Map<string, number | undefined>();
  async eval(expr: string, timeoutMs?: number): Promise<unknown> {
    this.evals.push(expr);
    this.timeouts.set(expr, timeoutMs);
    if (expr.includes("clearPlayLater()")) return { removed: true };
    return true;
  }
  async prepare(): Promise<void> {}
  setAudioMuted(): void {}
  async reset(): Promise<void> {
    this.alive = false;
  }
  async clearData(): Promise<void> {}
  async hasSessionCookies(): Promise<boolean> {
    return false;
  }
  promotions: string[] = [];
  async promoteCookie(name: string): Promise<boolean> {
    this.promotions.push(name);
    return false;
  }
  hide(): void {}
  reveal(): void {}
  popupCloseHandlers: Array<() => void> = [];
  popupOpenHandlers: Array<() => void> = [];
  onPopupClosed(cb: () => void): () => void {
    this.popupCloseHandlers.push(cb);
    return () => {
      this.popupCloseHandlers = this.popupCloseHandlers.filter((h) => h !== cb);
    };
  }
  onPopupOpened(cb: () => void): () => void {
    this.popupOpenHandlers.push(cb);
    return () => {
      this.popupOpenHandlers = this.popupOpenHandlers.filter((h) => h !== cb);
    };
  }
  /** Test hook: pretend the sign-in popup window just closed. */
  closePopup(): void {
    for (const h of [...this.popupCloseHandlers]) h();
  }
  openPopup(): void {
    this.hasOpenPopups = true;
    for (const h of [...this.popupOpenHandlers]) h();
  }
  hasOpenPopups = false;
  focusPopup(): boolean {
    return this.hasOpenPopups;
  }
  emit(name: string, data: unknown): void {
    this.onEvent?.({ name, data });
  }
}

function makeAdapter() {
  const adapter = new AppleMusicKitAdapter();
  const sess = new FakeSession();
  const events: AdapterEvent[] = [];
  // Wire the fake: replace session + record emitted events.
  (adapter as any).session = sess;
  (adapter as any).installed = true;
  (adapter as any).activePlaybackAttempt = 0;
  sess.onEvent = (e) => (adapter as any).onPageEvent(e.name, e.data);
  adapter.onEvent((e) => events.push(e));
  return { adapter, sess, events };
}

/** signIn() with authorize() left pending: skips the 5s it gets to fail fast. Needs fake timers. */
async function signInPastSettleWindow(adapter: AppleMusicKitAdapter): Promise<void> {
  const signIn = adapter.signIn();
  await vi.advanceTimersByTimeAsync(5_000);
  await signIn;
}

function mirrored(queueId: string, providerId: string) {
  return { queueId, providerId, requestedId: providerId, station: false, armed: true };
}

function playerState(overrides: Record<string, unknown> = {}) {
  return { playbackAttempt: 0, state: "playing", isAuthorized: true, nowPlayingId: "s1",
    queuePos: 0, positionMs: 0, durationMs: 180_000, ended: false, ...overrides };
}

const track = (id: string, uri?: string) =>
  ({
    id: `apple-musickit:${id}`,
    route: "apple-musickit",
    provider: "apple",
    title: id,
    artists: [],
    durationMs: 200_000,
    source: { kind: "provider", providerItemId: id, uri },
    availability: "available",
  }) as unknown as QueueItem["track"];

const item = (queueId: string, id: string, uri?: string): QueueItem =>
  ({ queueId, track: track(id, uri) }) as QueueItem;

describe("apple adapter page events", () => {
  let adapter: AppleMusicKitAdapter;
  let sess: FakeSession;
  let events: AdapterEvent[];

  beforeEach(() => {
    const m = makeAdapter();
    adapter = m.adapter;
    sess = m.sess;
    events = m.events;
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("accepts only current, bounded spectrum frames and never changes playback for them", () => {
    Object.assign(adapter, { current: mirrored("q1", "s1"), generation: 7 });
    const frame = { nowPlayingId: "s1", playbackAttempt: 0, bands: Array(48).fill(-35), peak: 0.5 };
    for (const invalid of [{ nowPlayingId: "s2" }, { playbackAttempt: 1 }, { bands: [] },
      { bands: Array(48) }, { bands: Array(48).fill(-101) }, { peak: NaN }]) {
      sess.emit("spectrum", { ...frame, ...invalid });
    }
    sess.emit("spectrum", frame);
    expect(events).toEqual([{ kind: "fft", atMs: expect.any(Number), generationId: 7, bands: frame.bands, peak: 0.5 }]);
  });

  it("offers sign-out for a saved session before the provider view opens", async () => {
    Object.assign(adapter, { installed: false });
    sess.alive = false;
    sess.hasSessionCookies = async () => true;
    expect(await adapter.capabilities()).toMatchObject({ state: "ready", canSignOut: true });
    expect(sess.evals).toEqual([]);
  });

  it("discards a cold cookie read that finishes after sign-out", async () => {
    Object.assign(adapter, { installed: false });
    sess.alive = false;
    let finishCookieRead = (_present: boolean) => {};
    sess.hasSessionCookies = () => new Promise(resolve => { finishCookieRead = resolve; });
    const pending = adapter.capabilities();

    await adapter.signOut();
    finishCookieRead(true);
    expect(await pending).toMatchObject({ state: "unauthenticated", canSignOut: false });
  });

  it("publishes ready after authorization arrives during controller installation", async () => {
    (adapter as any).installed = false;
    const states: string[] = [];
    const pending: Promise<void>[] = [];
    adapter.onEvent((event) => {
      if (event.kind === "capabilitiesChanged") {
        pending.push(adapter.capabilities().then((caps) => { states.push(caps.state); }));
      }
    });
    sess.eval = async () => {
      sess.emit("playerState", { state: "idle", isAuthorized: true, positionMs: 0, durationMs: 0 });
      return true;
    };
    await adapter.prepare();
    await Promise.all(pending);
    expect(states.at(-1)).toBe("ready");
  });

  it("ignores station ended/nowPlaying changes inside a stream", () => {
    (adapter as any).current = { queueId: "q1", providerId: "st1", station: true };
    sess.emit("playerState", playerState({ state: "ended", ended: true, nowPlayingId: "song-in-stream-1" }));
    sess.emit("playerState", playerState({ nowPlayingId: "song-in-stream-2" }));
    expect(events.filter((e) => e.kind === "ended")).toHaveLength(0);
    expect(events.filter((e) => e.kind === "started")).toHaveLength(0);
  });

  it("ended on a real track emits ended; transient stopped does not", () => {
    (adapter as any).current = { queueId: "q1", providerId: "s1", station: false };
    sess.emit("playerState", playerState({ state: "stopped" }));
    expect(events.filter((e) => e.kind === "ended")).toHaveLength(0);
    const completion = playerState({ state: "ended", ended: true, positionMs: 180_000 });
    sess.emit("playerState", { ...completion, playbackAttempt: -1 });
    expect(events.filter((e) => e.kind === "ended")).toHaveLength(0);
    sess.emit("playerState", completion);
    sess.emit("playerState", completion);
    const ended = events.filter((e) => e.kind === "ended");
    expect(ended).toHaveLength(1);
    expect((ended[0] as { queueId?: string }).queueId).toBe("q1");
  });

  it("an unfamiliar ID never turns into end or pause for the current slot", () => {
    (adapter as any).current = { queueId: "q1", providerId: "s1", station: false };
    (adapter as any).successor = mirrored("q2", "s2");
    const unknown = playerState({ nowPlayingId: "ghost-item", positionMs: 178_000 });
    sess.emit("playerState", unknown);
    sess.emit("playerState", unknown);
    expect(events.some((e) => e.kind === "ended")).toBe(false);
    expect(sess.evals.some((e) => e.includes("pause()"))).toBe(false);
  });

  it("mirrored successor promotion emits ended+started", () => {
    (adapter as any).current = { queueId: "q1", providerId: "s1", station: false };
    (adapter as any).successor = mirrored("q2", "s2");
    sess.emit("playerState", playerState());
    sess.emit("playerState", playerState({ state: "buffering", nowPlayingId: "s2", queuePos: 1 }));
    expect(events.some((e) => e.kind === "ended" || e.kind === "started")).toBe(false);
    sess.emit("playerState", playerState({ nowPlayingId: "s2", queuePos: 1 }));
    const kinds = events.map((e) => e.kind);
    expect(kinds).toContain("ended");
    expect(kinds).toContain("started");
    const started = events.find((e) => e.kind === "started") as { queueId?: string };
    expect(started.queueId).toBe("q2");
    expect((adapter as any).current.queueId).toBe("q2");
  });

  it("forged/malformed events are dropped", () => {
    (adapter as any).current = { queueId: "q1", providerId: "s1", station: false };
    sess.emit("playerState", null);
    sess.emit("nowPlaying", null);
    sess.emit("playerState", { ended: true }); // no state field — not a real playerState
    expect(events.filter((e) => e.kind === "ended")).toHaveLength(0);
    sess.emit("evilEvent", { id: "x" });
    expect(events.filter((e) => e.kind === "ended")).toHaveLength(0);
  });

  it("same song at a new queue position promotes the duplicate mirror", () => {
    (adapter as any).current = { queueId: "q1", providerId: "s1", station: false };
    (adapter as any).successor = mirrored("q2", "s1");
    sess.emit("playerState", playerState());
    sess.emit("playerState", playerState());
    expect(events.some((e) => e.kind === "started")).toBe(false);
    sess.emit("playerState", playerState({ queuePos: 1 }));
    const started = events.find((e) => e.kind === "started") as { queueId?: string };
    expect(started?.queueId).toBe("q2");
    sess.emit("playerState", playerState({ state: "ended", ended: true, queuePos: 0 }));
    expect(events.filter((e) => e.kind === "ended")).toHaveLength(1);
    // Without queuePos there's no way to tell a replay from a promotion.
    (adapter as any).successor = mirrored("q3", "s1");
    sess.emit("playerState", playerState({ queuePos: -1 }));
    expect(events.filter((e) => e.kind === "started")).toHaveLength(1);
  });

  it("adopts a successor by the ID MusicKit assigned to its queue entry", async () => {
    (adapter as any).current = { queueId: "q1", providerId: "s1", station: false };
    const evalPage = sess.eval.bind(sess);
    sess.eval = (expr: string) => expr.includes("playLater(") ? Promise.resolve("catalog-id") : evalPage(expr);
    sess.emit("playerState", playerState());
    await adapter.prefetch(item("q2", "library-id", "am:library-song:library-id"));
    sess.emit("playerState", playerState({ nowPlayingId: "catalog-id", queuePos: 1 }));
    expect(events).toContainEqual(expect.objectContaining({ kind: "started", queueId: "q2", promoted: true }));
  });

  it("keeps tracking a successor that reaches MusicKit's playhead during cancellation", async () => {
    (adapter as any).current = { queueId: "q1", providerId: "s1", station: false };
    (adapter as any).successor = mirrored("q2", "s2");
    sess.emit("playerState", playerState());
    sess.eval = async () => ({ removed: false, state: playerState({ state: "buffering", nowPlayingId: "s2", queuePos: 1 }) });
    await adapter.clearPrefetch();
    expect(events.filter((event) => event.kind === "started")).toHaveLength(0);

    sess.emit("playerState", playerState({ nowPlayingId: "s2", queuePos: 1 }));
    sess.emit("playerState", playerState({ state: "ended", ended: true, nowPlayingId: "s2", queuePos: 1 }));
    expect(events).toContainEqual(expect.objectContaining({ kind: "started", queueId: "q2", promoted: true }));
    expect(events).toContainEqual(expect.objectContaining({ kind: "ended", queueId: "q2" }));
  });

  it("prefetch never mirrors stations", async () => {
    await adapter.prefetch(item("q2", "ra1", "am:station:ra1"));
    expect(sess.evals.some((e) => e.includes("playLater"))).toBe(false);
    expect((adapter as any).successor).toBeNull();
  });

  it("prefetch clears a replaced successor before mirroring", async () => {
    (adapter as any).successor = mirrored("qA", "sA");
    await adapter.prefetch(item("qB", "sB"));
    expect(sess.evals.some((e) => e.includes("clearPlayLater()"))).toBe(true);
    expect((adapter as any).successor?.providerId).toBe("sB");
  });

  it("prefetch re-points a same-song mirror at the new queueId", async () => {
    (adapter as any).successor = mirrored("q1", "sB");
    await adapter.prefetch(item("q2", "sB"));
    expect(sess.evals.some((e) => e.includes("playLater"))).toBe(false);
    expect((adapter as any).successor?.queueId).toBe("q2");
  });

  it("prefetch skips mirroring while a station is playing", async () => {
    (adapter as any).current = { queueId: "qSt", providerId: "ra1", station: true };
    await adapter.prefetch(item("q2", "sB"));
    expect(sess.evals.some((e) => e.includes("playLater"))).toBe(false);
    expect((adapter as any).successor).toBeNull();
  });

  it("prefetch to a station still clears the previous mirror", async () => {
    (adapter as any).successor = mirrored("qA", "sA");
    await adapter.prefetch(item("qSt", "ra1", "am:station:ra1"));
    expect(sess.evals.some((e) => e.includes("clearPlayLater()"))).toBe(true);
    expect(sess.evals.some((e) => e.includes("playLater"))).toBe(false);
    expect((adapter as any).successor).toBeNull();
  });

  it("a mirrored next uses skipTo, not a stream reload", async () => {
    (adapter as any).current = { queueId: "q1", providerId: "sA", station: false };
    (adapter as any).successor = mirrored("q2", "sB");
    await adapter.play(item("q2", "sB"), { generationId: 3, route: "apple-musickit", queueId: "q2", issuedAtMs: 0 }, { positionMs: 0 });
    expect(sess.evals.some((e) => e.includes("skipTo"))).toBe(true);
    expect(sess.evals.some((e) => e.includes("__cadenceCtl.play("))).toBe(false);
    expect(events.some((e) => e.kind === "started")).toBe(true);
  });

  it("classifies a license refusal without waiting on the sign-in probe", async () => {
    let played = false;
    sess.eval = async (expr: string) => {
      if (expr.includes("__cadenceCtl.play(")) {
        played = true;
        throw new Error("MEDIA_LICENSE: Apple Music refused the playback license.");
      }
      // The page stalls after the refusal: a probe then would never answer.
      if (played && expr.includes("isAuthorized()")) return new Promise(() => {});
      if (played && expr.includes("typeof window.__cadenceCtl")) return new Promise(() => {});
      return true;
    };
    const err = await adapter
      .play(item("q1", "sA"), { generationId: 3, route: "apple-musickit", queueId: "q1", issuedAtMs: 0 }, { positionMs: 0 })
      .then(() => null, (e: { code?: string; retriable?: boolean }) => e);
    expect(err).toMatchObject({ code: "drm-license", retriable: false });
  });

  it("gives start evals room for the page's 6s playback confirmation", async () => {
    await adapter.play(item("q1", "sA"), { generationId: 3, route: "apple-musickit", queueId: "q1", issuedAtMs: 0 }, { positionMs: 0 });
    const play = sess.evals.find((e) => e.includes("__cadenceCtl.play("))!;
    // Above the page's 6s confirmation, inside the coordinator's 20s play deadline.
    expect(sess.timeouts.get(play)).toBeGreaterThan(6_000);
    expect(sess.timeouts.get(play)).toBeLessThan(20_000);
  });

  it("reuses the prefetched song when a manual selection creates fresh queue ids", async () => {
    (adapter as unknown as { current: unknown }).current = { queueId: "old-a", providerId: "sA", station: false };
    (adapter as any).successor = mirrored("old-b", "sB");
    await adapter.play(item("new-b", "sB"), { generationId: 3, route: "apple-musickit", queueId: "new-b", issuedAtMs: 0 }, {});
    expect(sess.evals.some(e => e.includes("skipTo"))).toBe(true);
    expect(sess.evals.some(e => e.includes("__cadenceCtl.play("))).toBe(false);
  });

  it("a prefetch queued behind play() lands after it", async () => {
    (adapter as any).current = { queueId: "q1", providerId: "sA", station: false };
    const play = adapter.play(item("q2", "sB"), { generationId: 3, route: "apple-musickit", queueId: "q2", issuedAtMs: 0 }, { positionMs: 0 });
    const pre = adapter.prefetch(item("q3", "sC"));
    await Promise.all([play, pre]);
    // play's eval must precede prefetch's playLater.
    const playIdx = sess.evals.findIndex((e) => e.includes("__cadenceCtl.play(") || e.includes("skipTo"));
    const plIdx = sess.evals.findIndex((e) => e.includes("playLater"));
    expect(playIdx).toBeGreaterThanOrEqual(0);
    expect(plIdx).toBeGreaterThan(playIdx);
  });

  it("sign-out drops a queued play and emits stopped", async () => {
    (adapter as any).current = { queueId: "q1", providerId: "sA", station: false };
    // Hold the chain with a slow prefetch, queue a play behind it, then sign out.
    const origEval = sess.eval.bind(sess);
    let release!: () => void;
    (sess as any).eval = (expr: string) => {
      sess.evals.push(expr);
      return expr.includes("clearPlayLater")
        ? new Promise((r) => { release = () => r(true); })
        : Promise.resolve(true);
    };
    (adapter as any).successor = mirrored("qB", "sB");
    const pre = adapter.prefetch(item("q3", "sC")); // slow clearPlayLater holds the chain
    const play = adapter.play(item("q2", "sB"), { generationId: 3, route: "apple-musickit", queueId: "q2", issuedAtMs: 0 }, { positionMs: 0 });
    await adapter.signOut();
    expect(events.some((e) => e.kind === "stopped")).toBe(true);
    release();
    await expect(play).rejects.toThrow(/signed out/);
    (sess as any).eval = origEval;
    await pre.catch(() => {});
    expect(sess.evals.some((e) => e.includes("skipTo") || e.includes("__cadenceCtl.play("))).toBe(false);
  });

  it("signIn calls MusicKit authorize() and hides when already authorized", async () => {
    (adapter as any).authorized = true;
    await adapter.signIn();
    expect(sess.evals.some((e) => e.includes("cadenceCtl.authorize()"))).toBe(false);
    (adapter as any).authorized = false;
    await adapter.signIn();
    expect(sess.evals.some((e) => e.includes("cadenceCtl.authorize()"))).toBe(true);
  });

  it("signIn falls back to the DOM click when authorize() rejects", async () => {
    const orig = sess.eval.bind(sess);
    (sess as any).eval = (expr: string) => {
      sess.evals.push(expr);
      return expr.includes("cadenceCtl.authorize()") ? Promise.reject(new Error("nope")) : Promise.resolve(true);
    };
    await adapter.signIn();
    expect(sess.evals.some((e) => e.includes("clickSignIn()"))).toBe(true);
    (sess as any).eval = orig;
  });

  it("capabilities() reports unauthenticated when not installed, ready after authorization", async () => {
    const caps = await adapter.capabilities();
    expect(caps.state).toBe("unauthenticated");
    (adapter as any).installed = true;
    (adapter as any).authorized = true;
    const caps2 = await adapter.capabilities();
    expect(caps2.state).toBe("ready");
  });

  it("signIn throws when neither authorize() nor the fallback can open auth", async () => {
    const orig = sess.eval.bind(sess);
    (sess as any).eval = (expr: string) => {
      sess.evals.push(expr);
      if (expr.includes("cadenceCtl.authorize()")) return Promise.reject(new Error("dead"));
      if (expr.includes("clickSignIn()")) return Promise.resolve(false);
      return Promise.resolve(true);
    };
    await expect(adapter.signIn()).rejects.toThrow(/couldn't open/);
    (sess as any).eval = orig;
  });

  it("a timed-out authorize() does not hide the window (popup may still be open)", async () => {
    const orig = sess.eval.bind(sess);
    let hideCount = 0;
    (sess as any).hide = () => { hideCount++; };
    (sess as any).eval = (expr: string) => {
      sess.evals.push(expr);
      return expr.includes("cadenceCtl.authorize()") ? Promise.reject(new ProviderEvalTimeout("test")) : Promise.resolve(true);
    };
    await adapter.signIn();
    await new Promise((r) => setTimeout(r, 20));
    expect(hideCount).toBe(0);
    (sess as any).eval = orig;
  });

  it("sign-in leaves the web player hidden and retries focus the popup", async () => {
    vi.useFakeTimers();
    const reveal = vi.spyOn(sess, "reveal");
    const focusPopup = vi.spyOn(sess, "focusPopup");
    const orig = sess.eval.bind(sess);
    (sess as any).eval = (expr: string) => {
      sess.evals.push(expr);
      // authorize() stays pending — the popup is open, user typing.
      return expr.includes("cadenceCtl.authorize()") ? new Promise<boolean>(() => {}) : Promise.resolve(true);
    };
    await signInPastSettleWindow(adapter);
    const authCalls = sess.evals.filter((e) => e.includes("cadenceCtl.authorize()")).length;
    await adapter.signIn(); // second click — must not stack another authorize()
    expect(sess.evals.filter((e) => e.includes("cadenceCtl.authorize()")).length).toBe(authCalls);
    expect(reveal).not.toHaveBeenCalled();
    expect(focusPopup).toHaveBeenCalledOnce();
    (sess as any).eval = orig;
  });

  it("popup close without auth ends the attempt and hides the window", async () => {
    vi.useFakeTimers();
    const orig = sess.eval.bind(sess);
    let hides = 0;
    (sess as any).hide = () => hides++;
    (sess as any).eval = (expr: string) => {
      sess.evals.push(expr);
      return expr.includes("cadenceCtl.authorize()") ? new Promise<boolean>(() => {}) : Promise.resolve(true);
    };
    await signInPastSettleWindow(adapter);
    sess.openPopup();
    sess.hasOpenPopups = false;
    sess.closePopup();
    // Grace period for a successful auth to land — hide happens ~2.5s later.
    await vi.advanceTimersByTimeAsync(2_499);
    expect(hides).toBe(0);
    await vi.advanceTimersByTimeAsync(1);
    expect(hides).toBe(1);
    expect((adapter as any).signInPending).toBe(false);
    (sess as any).eval = orig;
  });

  it("sign-out while a sign-in is pending releases the attempt", async () => {
    vi.useFakeTimers();
    const orig = sess.eval.bind(sess);
    (sess as any).eval = (expr: string) => {
      sess.evals.push(expr);
      return expr.includes("cadenceCtl.authorize()") ? new Promise<boolean>(() => {}) : Promise.resolve(true);
    };
    await signInPastSettleWindow(adapter);
    expect((adapter as any).signInPending).toBe(true);
    await adapter.signOut();
    expect((adapter as any).signInPending).toBe(false);
    (sess as any).eval = orig;
  });

  it("a timed-out authorize() with no popup releases the attempt", async () => {
    const orig = sess.eval.bind(sess);
    (sess as any).eval = (expr: string) => {
      sess.evals.push(expr);
      return expr.includes("cadenceCtl.authorize()") ? Promise.reject(new ProviderEvalTimeout("test")) : Promise.resolve(true);
    };
    await adapter.signIn();
    await new Promise((r) => setTimeout(r, 20));
    expect((adapter as any).signInPending).toBe(false);
    (sess as any).eval = orig;
  });

  it("fallback click that opens no popup reports an error at the deadline", async () => {
    vi.useFakeTimers();
    const orig = sess.eval.bind(sess);
    (sess as any).eval = (expr: string) => {
      sess.evals.push(expr);
      if (expr.includes("cadenceCtl.authorize()")) return Promise.reject(new Error("dead"));
      return Promise.resolve(true); // clickSignIn 'worked' — but no popup appears
    };
    await adapter.signIn();
    await vi.advanceTimersByTimeAsync(7_999);
    expect((adapter as any).signInPending).toBe(true);
    await vi.advanceTimersByTimeAsync(1);
    expect((adapter as any).signInPending).toBe(false);
    expect(events.some((e) => e.kind === "error" && /couldn't open/.test(e.message ?? ""))).toBe(true);
    (sess as any).eval = orig;
  });

  it("a stale authorize() rejection can't release a newer attempt", async () => {
    vi.useFakeTimers();
    const orig = sess.eval.bind(sess);
    const resolvers: Array<(v: boolean) => void> = [];
    (sess as any).eval = (expr: string) => {
      sess.evals.push(expr);
      return expr.includes("cadenceCtl.authorize()")
        ? new Promise<boolean>((res) => resolvers.push(res))
        : Promise.resolve(true);
    };
    await signInPastSettleWindow(adapter); // attempt 1 — authed pending
    await adapter.signOut(); // invalidates attempt 1
    await signInPastSettleWindow(adapter); // attempt 2 — pending again
    expect((adapter as any).signInPending).toBe(true);
    resolvers[0]!(false); // attempt 1's eval settles late — must not touch attempt 2
    await vi.advanceTimersByTimeAsync(20);
    expect((adapter as any).signInPending).toBe(true);
    (sess as any).eval = orig;
  });

  it("a new popup inside the close-grace cancels the dismissal", async () => {
    vi.useFakeTimers();
    const orig = sess.eval.bind(sess);
    let hides = 0;
    (sess as any).hide = () => hides++;
    (sess as any).eval = (expr: string) => {
      sess.evals.push(expr);
      return expr.includes("cadenceCtl.authorize()") ? new Promise<boolean>(() => {}) : Promise.resolve(true);
    };
    await signInPastSettleWindow(adapter);
    sess.openPopup();
    sess.hasOpenPopups = false;
    sess.closePopup(); // grace armed
    sess.openPopup(); // new popup inside the grace window — cancel it
    await vi.advanceTimersByTimeAsync(2_700);
    expect(hides).toBe(0);
    expect((adapter as any).signInPending).toBe(true);
    (sess as any).eval = orig;
  });

  it("a stale early rejection never invokes the fallback click", async () => {
    const orig = sess.eval.bind(sess);
    const resolvers: Array<(v: boolean) => void> = [];
    let clicks = 0;
    (sess as any).eval = (expr: string) => {
      sess.evals.push(expr);
      if (expr.includes("cadenceCtl.authorize()"))
        return new Promise<boolean>((res) => resolvers.push(res));
      if (expr.includes("clickSignIn()")) clicks++;
      return Promise.resolve(true);
    };
    const p = adapter.signIn(); // attempt 1 — waiting the settle window
    while (resolvers.length === 0) await new Promise((r) => setImmediate(r));
    await adapter.signOut(); // invalidates attempt 1 mid-wait
    resolvers[0]!(false); // stale rejection lands inside the old flow
    await p;
    expect(clicks).toBe(0);
    (sess as any).eval = orig;
  });

  it("sign-out during prepare() stops the attempt before authorize()", async () => {
    const origPrep = sess.prepare.bind(sess);
    const origEval = sess.eval.bind(sess);
    const waiters: Array<() => void> = [];
    (sess as any).prepare = () => new Promise<void>((r) => waiters.push(r));
    const p = adapter.signIn();
    await new Promise((r) => setImmediate(r));
    const out = adapter.signOut(); // lands while signIn still awaits prepare()
    for (const r of waiters) r(); // release every pending prepare()
    await p;
    await out;
    expect(sess.evals.some((e) => e.includes("cadenceCtl.authorize()"))).toBe(false);
    expect((adapter as any).signInPending).toBe(false);
    (sess as any).prepare = origPrep;
    (sess as any).eval = origEval;
  });

  it("a stale prepare() failure can't release a newer attempt", async () => {
    const origPrep = sess.prepare.bind(sess);
    const origEval = sess.eval.bind(sess);
    let calls = 0;
    let rejectFirst: ((e: Error) => void) | null = null;
    (sess as any).prepare = () => {
      calls++;
      return calls === 1
        ? new Promise<void>((_, rej) => (rejectFirst = rej))
        : Promise.resolve();
    };
    const a = adapter.signIn(); // attempt A — prepare pending
    await new Promise((r) => setImmediate(r));
    await adapter.signOut(); // invalidates A
    const b = adapter.signIn(); // attempt B — prepare resolves fast
    await new Promise((r) => setTimeout(r, 30));
    rejectFirst!(new Error("dead")); // A's prepare rejects late
    await a; // superseded attempt exits quietly — no leak, no throw
    expect((adapter as any).signInPending).toBe(true); // B keeps its attempt
    await b;
    (sess as any).prepare = origPrep;
    (sess as any).eval = origEval;
  });

  it("signIn waits behind an in-flight signOut before touching the session", async () => {
    const orig = sess.eval.bind(sess);
    let releaseUnauth: ((v: boolean) => void) | null = null;
    (sess as any).eval = (expr: string) => {
      sess.evals.push(expr);
      return expr === "window.__cadenceCtl.unauthorize()"
        ? new Promise<boolean>((res) => (releaseUnauth = res))
        : Promise.resolve(true);
    };
    const out = adapter.signOut(); // hangs in unauthorize()
    await new Promise((r) => setTimeout(r, 10));
    const p = adapter.signIn(); // must queue behind sign-out
    await new Promise((r) => setTimeout(r, 30));
    // No eval of any kind may run until teardown finishes.
    expect(sess.evals.filter((e) => e.includes("cadenceCtl.authorize()")).length).toBe(0);
    releaseUnauth!(true);
    await out;
    await p;
    expect(sess.evals.some((e) => e.includes("cadenceCtl.authorize()"))).toBe(true);
    (sess as any).eval = orig;
  });

  it("a signOut started in signIn's first yield still invalidates the attempt", async () => {
    const orig = sess.eval.bind(sess);
    (sess as any).eval = (expr: string) => {
      sess.evals.push(expr);
      return Promise.resolve(true);
    };
    const p = adapter.signIn(); // claims attempt, yields on signOutInFlight
    await adapter.signOut(); // runs inside that yield — must invalidate it
    await p;
    expect(sess.evals.some((e) => e.includes("cadenceCtl.authorize()"))).toBe(false);
    expect((adapter as any).signInPending).toBe(false);
    (sess as any).eval = orig;
  });

  it("catalog() during sign-out teardown can't boot a fresh view", async () => {
    (adapter as any).installed = true;
    const origClear = sess.clearData.bind(sess);
    let releaseClear: (() => void) | null = null;
    (sess as any).clearData = () => new Promise<void>((res) => (releaseClear = res));
    const out = adapter.signOut();
    await new Promise((r) => setTimeout(r, 20));
    const evalsBefore = sess.evals.length;
    const c = adapter.catalog({ kind: "search", text: "x" } as any).catch((e: unknown) => e);
    await new Promise((r) => setTimeout(r, 30));
    expect(sess.evals.length).toBe(evalsBefore); // no view boot mid-teardown
    releaseClear!();
    await out;
    await c; // signed-out → prepare rejects, catalog errors out
    (sess as any).clearData = origClear;
  });

  it("a second signOut cancels a signIn queued behind the first teardown", async () => {
    (adapter as any).installed = true;
    const origEval = sess.eval.bind(sess);
    let releaseUnauth: ((v: boolean) => void) | null = null;
    (sess as any).eval = (expr: string) => {
      sess.evals.push(expr);
      return expr === "window.__cadenceCtl.unauthorize()"
        ? new Promise<boolean>((res) => (releaseUnauth = res))
        : Promise.resolve(true);
    };
    const out1 = adapter.signOut(); // hangs in unauthorize()
    await new Promise((r) => setTimeout(r, 10));
    const p = adapter.signIn(); // queued behind teardown
    await new Promise((r) => setTimeout(r, 10));
    const out2 = adapter.signOut(); // joins, but must still invalidate the queue
    releaseUnauth!(true);
    await Promise.all([out1, out2]);
    await p;
    expect(sess.evals.some((e) => e.includes("cadenceCtl.authorize()"))).toBe(false);
    (sess as any).eval = origEval;
  });

  it("does not replay a missing-controller call after sign-out", async () => {
    vi.useFakeTimers();
    try {
      const origEval = sess.eval.bind(sess);
      const storefront = "window.__cadenceCtl.storefront()";
      sess.eval = async (expr) => {
        if (expr === storefront && !sess.evals.includes(storefront)) {
          sess.evals.push(expr);
          throw new Error("controller missing");
        }
        if (expr === "typeof window.__cadenceCtl") {
          sess.evals.push(expr);
          return "undefined";
        }
        return origEval(expr);
      };

      const result = adapter.catalog({ kind: "search", text: "x" }).catch((e: unknown) => e);
      await vi.advanceTimersByTimeAsync(0);
      expect(sess.evals).toEqual([storefront, "typeof window.__cadenceCtl"]);
      await adapter.signOut();
      await vi.advanceTimersByTimeAsync(800);

      expect(await result).toMatchObject({ code: "unauthenticated", message: expect.stringContaining("signed out") });
      expect(sess.evals.filter((expr) => expr === storefront)).toHaveLength(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("an operation mid-prepare when sign-out starts can't reach the controller", async () => {
    const origPrep = sess.prepare.bind(sess);
    const origEval = sess.eval.bind(sess);
    const waiters: Array<() => void> = [];
    (sess as any).prepare = () => new Promise<void>((r) => waiters.push(r));
    const c = adapter.catalog({ kind: "search", text: "x" } as any).catch((e: unknown) => e);
    await new Promise((r) => setImmediate(r));
    const out = adapter.signOut(); // begins while catalog is inside prepare()
    await new Promise((r) => setTimeout(r, 10));
    for (const r of waiters) r(); // let the paused prepare() resume
    const result = await c;
    expect(result instanceof Error && /signed out/.test(result.message)).toBe(true);
    // No controller eval may have run — the only page call allowed is
    // sign-out's own unauthorize().
    expect(
      sess.evals.every((e) => e === "window.__cadenceCtl.unauthorize()"),
    ).toBe(true);
    await out;
    (sess as any).prepare = origPrep;
    (sess as any).eval = origEval;
  });
});

describe("apple adapter EQ and audio graph", () => {
  const bands = [{ freqHz: 60, gainDb: 4 }, { freqHz: 1000, gainDb: -2 }];

  it("sends EQ to the installed page and carries it into every later install", async () => {
    const { adapter, sess } = makeAdapter();
    await adapter.setEq(bands);
    expect(sess.evals.at(-1)).toBe(`window.__cadenceCtl.setEq(${JSON.stringify(bands)})`);
    const script = (adapter as any).injectScript() as string;
    expect(script.startsWith(`window.__cadenceAudioConfig = ${JSON.stringify({ contextRate: null, eqBands: bands, lyricAudio: true })};`)).toBe(true);
  });

  it("holds EQ for the next install when the page is not loaded", async () => {
    const { adapter, sess } = makeAdapter();
    (adapter as any).installed = false;
    await adapter.setEq(bands);
    expect(sess.evals).toEqual([]);
    expect((adapter as any).injectScript()).toContain(JSON.stringify(bands));
  });

  it("passes the configured context rate into the page", () => {
    const adapter = new AppleMusicKitAdapter({ contextRate: 96000 });
    expect((adapter as any).injectScript()).toContain('"contextRate":96000');
  });

  it("reports EQ support and the context rate from the page's graph state", async () => {
    const { adapter, sess, events } = makeAdapter();
    expect((await adapter.capabilities()).audio.eq).toBe("yes");
    sess.emit("playerState", { state: "playing", isAuthorized: true, positionMs: 0, durationMs: 0,
      audioGraph: "attached", contextSampleRateHz: 96000, audioGraphError: null });
    const caps = await adapter.capabilities();
    expect(caps.notes).toContain("Audio graph: attached, context 96000 Hz.");
    expect(events.filter((e) => e.kind === "capabilitiesChanged").length).toBeGreaterThan(0);
    sess.emit("playerState", { state: "playing", isAuthorized: true, positionMs: 0, durationMs: 0,
      audioGraph: "failed", contextSampleRateHz: null, audioGraphError: "no audio device" });
    expect((await adapter.capabilities()).audio.eq).toBe("no");
    sess.emit("playerState", { state: "playing", isAuthorized: true, positionMs: 0, durationMs: 0,
      audioGraph: "waiting", contextSampleRateHz: 48000, audioGraphError: "could not reach player" });
    expect((await adapter.capabilities()).audio.eq).toBe("no");
  });

  it("reports a rejected EQ change to its caller", async () => {
    const { adapter, sess } = makeAdapter();
    sess.eval = async () => false;
    await expect(adapter.setEq(bands)).rejects.toThrow();
  });

  it("accepts only a plain integer rate from the environment", () => {
    expect(parseContextRate(undefined)).toBeNull();
    expect(parseContextRate("")).toBeNull();
    expect(parseContextRate("96000")).toBe(96000);
    expect(parseContextRate("96k")).toBeNull();
    expect(parseContextRate("44100.5")).toBeNull();
    expect(parseContextRate("1000000")).toBeNull();
  });
});

describe("sampledAt", () => {
  it("uses the page's sample time when it is plausible", () => {
    expect(sampledAt(9_900, 10_000)).toBe(9_900);
    expect(sampledAt(undefined, 10_000)).toBe(10_000);
    expect(sampledAt(10_050, 10_000)).toBe(10_000); // in the future
    expect(sampledAt(5_000, 10_000)).toBe(10_000); // too old to trust
    expect(sampledAt(Number.NaN, 10_000)).toBe(10_000);
  });
});
