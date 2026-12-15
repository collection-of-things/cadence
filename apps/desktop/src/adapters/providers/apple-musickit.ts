/**
 * Apple Music route adapter.
 *
 * Runs MusicKit JS inside music.apple.com in a hidden ECS view (Sidra
 * precedent). The page ships its own developer token and configures its own
 * MusicKit instance, so no paid Apple Developer Program key is involved
 * anywhere: `MusicKit.getInstance()` gives us the SDK for free, and the user
 * authorizes it through Apple’s account popup.
 *
 * Queue model: the coordinator owns queue truth; the adapter mirrors only the
 * immediate successor into MusicKit's own queue via playLater so track
 * boundaries can advance inside the provider engine (gapless-style). When
 * MusicKit promotes a mirrored item itself, the adapter reports it through
 * `ended` + promoted `started` events — the coordinator's promotion path
 * adopts the already-playing track.
 */

import type {
  CatalogPage,
  CatalogRequest,
  PlaybackLease,
  QueueItem,
  RouteCapabilities,
  TrackRef,
} from "@cadence/protocol";
import { SEARCH_TOP_SECTION_ID } from "@cadence/protocol";
import { ProviderViewAdapter } from "./provider-adapter-base.js";
import { ProviderEvalTimeout, ProviderSession } from "./provider-session.js";
import { musickitInjectScript } from "./inject/musickit-controller.js";
import { AppleMusicCatalog } from "./apple-music-catalog.js";
import { RouteError, signInRequired } from "../route-error.js";
import type { EqCapable } from "../types.js";

interface QueueSpec {
  type: "song" | "library-song" | "station" | "album" | "playlist";
  id: string;
}

const APPLE_PLAYBACK: RouteCapabilities["playback"] = {
  engine: "provider-engine",
  canPlay: true,
  canPause: true,
  canSeek: true,
  canNextPrevious: true,
  gapless: "unknown",
  exclusiveOutput: "no",
};

/** Hosts where Apple's sign-in leaves the user token, most durable first. */
const APPLE_AUTH_COOKIE_HOSTS = [".authorize.music.apple.com", ".mediaauth.apple.com"];

/** What the listener sees when Apple Music playback needs an account. */
const SIGN_IN_TO_PLAY = "Sign in to Apple Music to play full songs.";
/** Page-side starts wait up to 6s for playback to be confirmed after the
 * queue loads. Each eval deadline leaves room for that and still ends inside
 * the coordinator's (play 20s, resume 10s), so a refusal arrives as the
 * start's own rejection rather than a generic timeout. */
const START_EVAL_MS = 18_000;
const RESUME_EVAL_MS = 9_000;
/** Apple's license server refused this build's DRM (Widevine) — on macOS
 * and Windows that means Electron lacks a production VMP signature. */
export const CANT_REACH_APPLE_MUSIC = "Can't reach Apple Music. Check your internet connection.";
/**
 * Asked of the page after a failed start: is Apple Music reachable from the
 * player's own network session? Only a definite answer counts — the browser
 * reporting no network, or the request failing outright (no connection, DNS
 * failure). A slow answer is "unknown", so a sluggish network is never
 * blamed for an unrelated failure.
 */
export const REACHABILITY_PROBE = `(async () => {
  if (navigator.onLine === false) return "offline";
  const timeout = new Promise((resolve) => setTimeout(() => resolve("unknown"), 700));
  const probe = fetch("https://amp-api.music.apple.com/", { method: "HEAD", mode: "no-cors", cache: "no-store" })
    .then(() => "online", () => "offline");
  return Promise.race([probe, timeout]);
})()`;

const DRM_LICENSE_REFUSED =
  "Apple Music refused the playback license for this Cadence build. On macOS, Electron must be VMP-signed with Castlabs EVS (see README: Apple Music on macOS).";

/** After an explicit sign-out: the session is closed for all use. */
const SIGNED_OUT = "Apple Music is signed out — sign in to use it.";

/** Event names the injected controller is allowed to push through the bridge. */
const PAGE_EVENT_NAMES = new Set([
  "spectrum",
  "playerState",
  "viewGone",
  "error",
  "needDeveloperToken",
]);

/** Decode the item's source into a MusicKit queue spec. */
function specFor(track: TrackRef): QueueSpec {
  const uri = track.source.kind === "provider" ? track.source.uri : undefined;
  if (uri?.startsWith("am:station:")) return { type: "station", id: uri.slice("am:station:".length) };
  if (uri?.startsWith("am:library-song:")) {
    return { type: "library-song", id: uri.slice("am:library-song:".length) };
  }
  if (track.source.kind !== "provider") throw new Error("not a provider track");
  return { type: "song", id: track.source.providerItemId };
}

/** Parse CADENCE_APPLE_CONTEXT_RATE; anything but a plain rate means default. */
export function parseContextRate(raw: string | undefined): number | null {
  if (raw === undefined || raw.trim() === "") return null;
  const rate = Number(raw);
  return Number.isInteger(rate) && rate >= 8000 && rate <= 384000 ? rate : null;
}

export interface AppleMusicKitOptions {
  /** Web Audio context rate for the page's EQ graph; null = browser default. */
  readonly contextRate?: number | null;
  readonly lyricAudio?: boolean;
}

type EqBand = { freqHz: number; gainDb: number };

/** Bridge delay this long or longer means the page clock is not to be trusted. */
const MAX_SAMPLE_AGE_MS = 2_000;

/**
 * When a page position was true: the page's sample time, unless it is
 * missing or implausible (in the future, or older than the bridge allows).
 */
export function sampledAt(sampledAtMs: number | undefined, now: number): number {
  if (typeof sampledAtMs !== "number" || !Number.isFinite(sampledAtMs)) return now;
  return sampledAtMs <= now && now - sampledAtMs < MAX_SAMPLE_AGE_MS ? sampledAtMs : now;
}

interface PagePlayerState {
  state: string;
  positionMs: number;
  /** Page wall-clock time the position was read; same clock as Date.now() here. */
  sampledAtMs?: number;
  durationMs: number;
  playbackAttempt: number;
  isAuthorized: boolean;
  nowPlayingId: string | null;
  queuePos: number;
  ended: boolean;
  audioGraph?: string;
  audioGraphError?: string | null;
  contextSampleRateHz?: number | null;
}

interface AppleQueueEntry {
  queueId: string;
  providerId: string;
  station: boolean;
}

interface MirroredSuccessor extends AppleQueueEntry {
  requestedId: string;
  armed: boolean;
}

export class AppleMusicKitAdapter extends ProviderViewAdapter implements EqCapable {
  readonly route = "apple-musickit" as const;
  private readonly session: ProviderSession;
  private readonly contextRate: number | null;
  private readonly lyricAudio: boolean;
  private lastSpectrumAt = 0;
  /** Last EQ sent; every (re)install carries it into the page. */
  private eqBands: EqBand[] = [];
  /** What the page last reported about its Web Audio graph. */
  private graph: { state: string; rateHz: number | null; error: string | null } | null = null;
  private readonly catalogService = new AppleMusicCatalog({
    amp: (path, params, method) => this.amp(path, params, method),
    storefront: async () => this.evalCtl<string>("storefront()"),
  });
  private generation = 0;
  /** Invalidates late play completions after a stop or account teardown. */
  private playAttempt = 0;
  private authorized = false;
  private installed = false;
  private destroyed = false;
  /** queueId+provider id of the item we told MusicKit to play. */
  private current: AppleQueueEntry | null = null;
  private currentQueuePosition = -1;
  private activePlaybackAttempt: number | null = null;
  private endedCurrent = false;
  private successor: MirroredSuccessor | null = null;

  constructor(opts: AppleMusicKitOptions = {}) {
    super();
    this.contextRate = opts.contextRate ?? null;
    this.lyricAudio = opts.lyricAudio ?? true;
    this.session = new ProviderSession({
      partition: "persist:provider-apple",
      url: "https://music.apple.com/us/browse",
      injectScript: () => this.injectScript(),
      onEvent: (e) => this.onPageEvent(e.name, e.data),
    });
  }

  /** Back off re-installation after a failed attempt so capabilities()
   * doesn't spin a 30s wait on every poll. */
  private installBackoffUntil = 0;

  /** Boot the hidden MusicKit session for catalog, previews, or full playback. */
  async prepare(item?: QueueItem): Promise<void> {
    // Signed-out listeners can preview songs, but stations need an account.
    // Check the live page before the coordinator silences the outgoing route.
    if (item?.track.source.kind === "provider" && specFor(item.track).type === "station") {
      if (!(await this.evalCtl<boolean>("isAuthorized()"))) throw signInRequired(SIGN_IN_TO_PLAY);
      return;
    }
    await this.ensureSession();
  }

  /** Wait for sign-out to finish before booting a clean session. */
  private async ensureSession(): Promise<void> {
    const signOutVersion = this.signOutVersion;
    await this.signOutInFlight;
    if (signOutVersion !== this.signOutVersion) throw signInRequired(SIGNED_OUT);
    if (!this.session.alive) {
      // A fresh view (first use, or the old window is gone): its page must
      // be able to restore the login, and needs the controller installed.
      this.installed = false;
      await this.restoreLogin();
    }
    if (signOutVersion !== this.signOutVersion) throw signInRequired(SIGNED_OUT);
    await this.session.prepare();
    // Sign-out may have started while session.prepare() was pending —
    // recheck before any controller eval touches the view.
    if (signOutVersion !== this.signOutVersion) throw signInRequired(SIGNED_OUT);
    if (this.installed) return;
    if (Date.now() < this.installBackoffUntil) {
      throw new Error("Apple Music provider is still starting");
    }
    // The controller waits for MusicKit to appear — bounded well under the
    // 30s catalog IPC wait in the normal case.
    let ok: boolean;
    try {
      ok = await this.session.eval<boolean>(this.injectScript(), 30_000);
    } catch (e) {
      this.installBackoffUntil = Date.now() + 15_000;
      throw e;
    }
    if (signOutVersion !== this.signOutVersion) throw signInRequired(SIGNED_OUT);
    if (ok) {
      this.installed = true;
      // The controller posts authorization while its installation eval is
      // still pending. Publish again now that capabilities() can report it.
      this.emit({ kind: "capabilitiesChanged" });
    } else {
      this.installBackoffUntil = Date.now() + 15_000;
    }
  }

  private injectScript(): string {
    return musickitInjectScript({ contextRate: this.contextRate, eqBands: this.eqBands, lyricAudio: this.lyricAudio });
  }

  /** Run a controller call inside the page. Navigations wipe injected state;
   * the session re-installs on did-finish-load, so retry a transient miss.
   * Non-idempotent calls (POSTs, mutations) are never retried. */
  private async evalCtl<T>(call: string, opts: { retry?: boolean; timeoutMs?: number } = {}): Promise<T> {
    const signOutVersion = this.signOutVersion;
    await this.ensureSession();
    if (signOutVersion !== this.signOutVersion) throw signInRequired(SIGNED_OUT);
    try {
      return await this.session.eval<T>(`window.__cadenceCtl.${call}`, opts.timeoutMs);
    } catch (e) {
      if (opts.retry === false) throw e;
      if (signOutVersion !== this.signOutVersion) throw signInRequired(SIGNED_OUT);
      // A timed-out page gets no retry — probing it costs another timeout.
      if (/timed out/i.test((e as Error).message)) throw e;
      // A license refusal came from a live controller — nothing to retry.
      if (/MEDIA_LICENSE|-42585/.test((e as Error).message)) throw e;
      // Retry only when the controller is actually missing — never on a call
      // that merely failed (a retried POST would run twice).
      const present = await this.session
        .eval<string>(`typeof window.__cadenceCtl`)
        .catch(() => "missing");
      if (present === "object" || present === "function") throw e;
      await new Promise((r) => setTimeout(r, 800));
      if (signOutVersion !== this.signOutVersion) throw signInRequired(SIGNED_OUT);
      this.installed = false;
      await this.ensureSession();
      if (signOutVersion !== this.signOutVersion) throw signInRequired(SIGNED_OUT);
      return this.session.eval<T>(`window.__cadenceCtl.${call}`, opts.timeoutMs);
    }
  }

  private async amp(
    path: string,
    params?: Record<string, string | number>,
    method?: "get" | "post" | "delete",
  ): Promise<unknown> {
    return this.evalCtl(
      `amp(${JSON.stringify(path)}, ${JSON.stringify(params ?? {})}, ${JSON.stringify(method ?? "get")})`,
      // Mutations are not idempotent — a timed-out POST may still land.
      { retry: method === undefined || method === "get" },
    );
  }

  async catalog(req: CatalogRequest): Promise<CatalogPage> {
    await this.ensureSession();
    return this.catalogService.query(req);
  }

  async search(text: string): Promise<TrackRef[]> {
    const page = await this.catalog({
      kind: "search",
      text,
      types: ["song"],
      limit: 25,
    });
    const tracks: TrackRef[] = [];
    for (const section of page.sections) {
      // Top results repeat entries from the typed sections.
      if (section.id === SEARCH_TOP_SECTION_ID) continue;
      for (const entry of section.entries) {
        if (entry.kind === "song") tracks.push(entry.track);
      }
    }
    return tracks;
  }

  /**
   * Keep the login where MusicKit restores it. MusicKit's authorize() leaves
   * the user token on Apple's auth hosts and in the open page's memory only;
   * a fresh music.apple.com page restores sign-in solely from its own
   * `media-user-token` cookie. Without this every reload (restart, a closed
   * sign-in window) came back signed out, and Play looped into sign-in.
   */
  private async restoreLogin(): Promise<void> {
    if (this.skipLoginRestore) return;
    await this.session
      .promoteCookie("media-user-token", APPLE_AUTH_COOKIE_HOSTS, ".music.apple.com")
      .catch(() => false);
  }

  /** Set by signOut so leftover cookies aren't treated as a live session. */
  private skipLoginRestore = false;

  async capabilities(): Promise<RouteCapabilities> {
    // capabilities() must not boot the hidden view — the UI asks on every
    // launch and most launches never touch Apple Music. Cookies alone decide
    // the reported state; the view starts on first use, and its real auth
    // state then arrives via capabilitiesChanged.
    if (!this.installed && !this.skipLoginRestore) await this.restoreLogin();
    const savedSession =
      !this.installed && !this.skipLoginRestore && (await this.session.hasSessionCookies().catch(() => false));
    // The view can install or sign out while the cookie read is pending.
    if (!this.installed) {
      const hasSession = savedSession && !this.skipLoginRestore;
      return this.baseCapabilities({
        route: this.route,
        state: hasSession ? "ready" : "unauthenticated",
        stateDetail: "Session not loaded yet — it activates on first use.",
        canSignOut: hasSession,
        playback: APPLE_PLAYBACK,
      });
    }
    return this.baseCapabilities({
      route: this.route,
      state: this.authorized ? "ready" : "unauthenticated",
      ...(this.authorized
        ? {}
        : {
            stateDetail:
              "Play song previews or sign in to Apple Music for full songs.",
          }),
      playback: APPLE_PLAYBACK,
      audio: {
        // Decrypted audio reaches the page's Web Audio graph (Cider 1 runs
        // its EQ this way), but never the Rust engine.
        pcmAccess: "no",
        eq: this.graph?.error || this.graph?.state === "failed" || this.graph?.state === "unsupported" ? "no" : "yes",
        replayGain: "no",
        qualityCeiling: "AAC per MusicKit web (no lossless/Atmos on web)",
      },
      visuals: { kind: "ambient" },
      canSignOut: this.authorized,
      notes: [
        "MusicKit JS in a music.apple.com ECS view (Sidra-style).",
        "Uses the site's own developer token — no paid Apple key.",
        "Full-track playback needs an Apple Music subscription.",
        "Radio stations can't seek or scrub — seek is ignored on stations.",
        "EQ runs in a Web Audio graph inside the page; no lossless on web.",
        ...(this.graph === null ? [] : [this.graphNote(this.graph)]),
      ],
    });
  }

  async play(item: QueueItem, lease: PlaybackLease, opts: { positionMs?: number }): Promise<void> {
    // Silence the old item before waiting for queue mirroring or page work.
    // MusicKit can keep the old stream alive while setQueue/play are loading.
    this.session.setAudioMuted(true);
    const attempt = ++this.playAttempt;
    const signOutVersion = this.signOutVersion;
    this.activePlaybackAttempt = null;
    this.generation = lease.generationId;
    this.installBackoffUntil = 0; // a real play request waits for install
    if (this.signOutInFlight) throw signInRequired(SIGNED_OUT);
    // Run on the mirror chain — a pending playLater must land before the new
    // queue, and a prefetch queued during this play must wait for it. The
    // A sign-out invalidates the attempt even if teardown completes while
    // this play waits behind a mirror operation.
    return this.enqueueMirror(async () => {
      if (signOutVersion !== this.signOutVersion) throw signInRequired(SIGNED_OUT);
      if (attempt !== this.playAttempt || this.destroyed) return;
      const spec = specFor(item.track);
      // Read the mirror BEFORE clearing — the fast path skips inside
      // MusicKit's own queue when the coordinator's next lands on the
      // prefetched successor, instead of reloading the stream.
      const mirror = this.successor;
      const useMirror =
        (opts.positionMs ?? 0) === 0 &&
        spec.type !== "station" && mirror?.requestedId === spec.id && mirror.armed;
      this.successor = null;
      await this.ensureSession();
      if (signOutVersion !== this.signOutVersion) throw signInRequired(SIGNED_OUT);
      if (attempt !== this.playAttempt || this.destroyed) return;
      try {
        const start = useMirror
          ? `skipTo(${JSON.stringify(spec)}, ${attempt}, ${JSON.stringify(mirror.providerId)})`
          : `play(${JSON.stringify(spec)}, ${Math.max(0, Math.round(opts.positionMs ?? 0))}, ${attempt})`;
        const state = await this.evalCtl<PagePlayerState>(start, { timeoutMs: START_EVAL_MS });
        if (attempt !== this.playAttempt || this.signOutInFlight || this.destroyed) return;
        this.current = {
          queueId: item.queueId,
          providerId: state?.nowPlayingId ?? spec.id,
          station: spec.type === "station",
        };
        this.currentQueuePosition = state?.queuePos ?? -1;
        this.endedCurrent = false;
        this.activePlaybackAttempt = attempt;
        this.session.setAudioMuted(false);
        this.emit({
          kind: "started",
          generationId: lease.generationId,
          durationMs: state?.durationMs || item.track.durationMs,
        });
      } catch (e) {
        // Reject only — the coordinator reports the failure (once).
        throw await this.playbackFailure(e);
      }
    });
  }

  /** Type a MusicKit play/resume rejection so the listener gets the right
   * action: reconnect, sign in, subscribe, or try again. */
  private async playbackFailure(e: unknown): Promise<Error> {
    if (e instanceof RouteError) return e;
    const message = e instanceof Error ? e.message : String(e);
    // An explicit refusal needs no probe — the probe could outlast the
    // coordinator's deadline and turn it into a generic timeout.
    if (/MEDIA_LICENSE|-42585/.test(message)) {
      return new RouteError(DRM_LICENSE_REFUSED, { retriable: false, code: "drm-license" });
    }
    // MusicKit may report a generic start failure when the network is down.
    const reachable = await this.session.eval<string>(REACHABILITY_PROBE, 800).catch(() => "unknown");
    if (reachable === "offline") return new RouteError(CANT_REACH_APPLE_MUSIC, { retriable: true, code: "offline" });
    if (message.includes(SIGN_IN_TO_PLAY)) return signInRequired(SIGN_IN_TO_PLAY);
    if (/subscription is required/i.test(message)) {
      return new RouteError(message, { retriable: false, code: "no-subscription" });
    }
    return new RouteError(`Apple Music play failed: ${message}`, { retriable: true });
  }

  /** Mirror operations are serialized — an in-flight playLater must not
   * land after a later clear, or the stale item re-enters the queue. */
  private mirrorChain: Promise<void> = Promise.resolve();

  private enqueueMirror<T>(work: () => Promise<T>): Promise<T> {
    const next = this.mirrorChain.then(work, work);
    this.mirrorChain = next.then(() => {}, () => {});
    return next;
  }

  /** Mirror the coordinator's successor into the provider queue for gapless. */
  async prefetch(item: QueueItem): Promise<boolean> {
    if (!this.installed) return false;
    const spec = specFor(item.track);
    return this.enqueueMirror(async () => {
      if (this.successor?.requestedId === spec.id) {
        this.successor.queueId = item.queueId;
        return this.successor.armed;
      }
      if (!await this.cancelSuccessor()) return false;
      // A station has no track boundary — mirroring gains nothing and
      // MusicKit would report the stream's song id (not the station id).
      // While a station is current, the provider queue is the stream —
      // a mirrored song would play INSIDE it invisibly.
      if (spec.type === "station" || this.current?.station) return false;
      // A second copy of the currently-playing song: don't append — if the
      // provider queue already holds one (it was in the loaded set) the
      // position-change promotion path adopts it; if not, the coordinator's
      // end-fallback plays it. Appending would add a third copy.
      const successor = { queueId: item.queueId, requestedId: spec.id, providerId: spec.id, station: false, armed: false };
      this.successor = successor;
      if (spec.id === this.current?.providerId) return false;
      try {
        const providerId = await this.session.eval<string>(
          `window.__cadenceCtl.playLater(${JSON.stringify(spec)})`,
        );
        if (typeof providerId === "string") successor.providerId = providerId;
        successor.armed = true;
      } catch (cause) {
        if (this.successor === successor) this.successor = null;
        throw cause;
      }
      return true;
    });
  }

  async clearPrefetch(): Promise<void> {
    return this.enqueueMirror(async () => {
      await this.cancelSuccessor();
    });
  }

  private async cancelSuccessor(): Promise<boolean> {
    const successor = this.successor;
    if (!this.installed || successor === null) return true;
    const result = await this.session.eval<{ removed: boolean; state: PagePlayerState }>(
      `window.__cadenceCtl.clearPlayLater()`,
    ).catch(() => null);
    if (result !== null) {
      // Reconcile the response even if its page event is still in flight.
      const { state, removed } = result;
      this.onPageEvent("playerState", state);
      const reachedPlayhead = state?.nowPlayingId === successor.providerId &&
        (state.queuePos > this.currentQueuePosition || state.nowPlayingId !== this.current?.providerId);
      if (removed && !reachedPlayhead && this.successor === successor) this.successor = null;
    }
    return this.successor === null;
  }

  async pause(lease: PlaybackLease): Promise<void> {
    if (lease.generationId !== this.generation) return;
    await this.session.eval(`window.__cadenceCtl.pause()`);
  }

  async resume(lease: PlaybackLease): Promise<void> {
    if (lease.generationId !== this.generation) return;
    // A refused resume (signed out, lapsed subscription) must reject — a
    // swallowed one leaves the coordinator reporting "playing" over silence.
    try {
      await this.session.eval(`window.__cadenceCtl.resume()`, RESUME_EVAL_MS);
    } catch (e) {
      throw await this.playbackFailure(e);
    }
  }

  async stop(lease: PlaybackLease): Promise<void> {
    if (lease.generationId !== this.generation) return;
    this.playAttempt++;
    this.activePlaybackAttempt = null;
    this.session.setAudioMuted(true);
    // The coordinator's handoff counts on confirmed silence — propagate
    // failures instead of leaving a second source audible.
    await this.session.eval(`window.__cadenceCtl.pause()`);
  }

  async seek(lease: PlaybackLease, positionMs: number): Promise<void> {
    if (lease.generationId !== this.generation) return;
    if (this.current?.station) return; // stations stream — nothing to seek
    await this.session.eval(`window.__cadenceCtl.seek(${Math.round(positionMs)})`).catch(() => {});
  }

  async setEq(bands: readonly EqBand[]): Promise<void> {
    this.eqBands = bands.map((b) => ({ freqHz: b.freqHz, gainDb: b.gainDb }));
    // Not installed: the next install carries the bands.
    if (!this.installed) return;
    const applied = await this.session.eval(`window.__cadenceCtl.setEq(${JSON.stringify(this.eqBands)})`);
    if (applied !== true) throw new Error("Apple Music EQ could not be applied");
  }

  private graphNote(g: { state: string; rateHz: number | null; error: string | null }): string {
    const rate = g.rateHz !== null ? `, context ${g.rateHz} Hz` : "";
    const error = g.error !== null ? ` (${g.error})` : "";
    return `Audio graph: ${g.state}${rate}${error}.`;
  }

  /** Track the page's graph report; log and republish only on change. */
  private noteGraph(s: PagePlayerState): void {
    if (typeof s.audioGraph !== "string") return;
    const next = {
      state: s.audioGraph,
      rateHz: typeof s.contextSampleRateHz === "number" ? s.contextSampleRateHz : null,
      error: typeof s.audioGraphError === "string" ? s.audioGraphError.slice(0, 200) : null,
    };
    const prev = this.graph;
    if (prev !== null && prev.state === next.state && prev.rateHz === next.rateHz && prev.error === next.error) {
      return;
    }
    this.graph = next;
    console.error(`[cadence-apple] ${this.graphNote(next)}`);
    this.emit({ kind: "capabilitiesChanged" });
  }

  async setVolume(volume: number): Promise<void> {
    if (!this.installed) return;
    await this.session.eval(`window.__cadenceCtl.setVolume(${volume})`).catch(() => {});
  }

  async signIn(): Promise<void> {
    // A second Sign-in click while a flow is live doesn't stack another
    // authorize() or popup — it raises the existing one (the popup itself
    // when there is one).
    if (this.signInPending) {
      this.session.focusPopup();
      return;
    }
    // Ownership is claimed BEFORE the first await — the claim must be
    // atomic with checking teardown. A sign-out starting in any gap can
    // only invalidate an attempt it can see.
    this.signInPending = true;
    const attempt = ++this.signInAttempt;
    // Ownership ends on observable events — auth completes, every popup
    // window closes, the user signs out, or a deadline confirms no popup
    // ever opened. Timers only confirm an event that failed to appear.
    let hideTimer: ReturnType<typeof setTimeout> | null = null;
    const endAttempt = () => {
      this.signInPending = false;
      if (hideTimer !== null) {
        clearTimeout(hideTimer);
        hideTimer = null;
      }
      offClose();
      offOpen();
    };
    // A popup counts as dismissed only when ALL popup windows are gone (the
    // flow can open children/grandchildren). The short grace lets a
    // successful auth's playerState land before we treat close as a cancel;
    // a new popup inside the grace cancels the dismissal outright.
    const offClose = this.session.onPopupClosed(() => {
      if (this.session.hasOpenPopups || this.authorized || this.destroyed) return;
      if (hideTimer !== null) clearTimeout(hideTimer);
      hideTimer = setTimeout(() => {
        hideTimer = null;
        if (
          !this.authorized &&
          !this.destroyed &&
          !this.session.hasOpenPopups &&
          attempt === this.signInAttempt
        ) {
          endAttempt();
          this.session.hide();
          this.emit({ kind: "capabilitiesChanged" });
        }
      }, 2500);
    });
    const offOpen = this.session.onPopupOpened(() => {
      this.signInSawPopup = true;
      if (hideTimer !== null) {
        clearTimeout(hideTimer);
        hideTimer = null;
      }
    });
    this.signInSawPopup = false;
    this.signInCleanup = () => {
      // Invalidate outstanding timers and eval results for this attempt,
      // then release — external teardown must make every check stale.
      this.signInAttempt++;
      endAttempt();
    };
    // A sign-out mid-teardown owns the session — wait it out. One that
    // started after our claim already invalidated us via the cleanup.
    await this.signOutInFlight?.catch(() => {});
    if (attempt !== this.signInAttempt || !this.signInPending || this.destroyed) {
      return;
    }
    this.skipLoginRestore = false;
    this.installBackoffUntil = 0; // explicit user action clears backoff
    try {
      // Auth-neutral boot: signing in is how an unauthorized session gets
      // authorized, so the playback preflight must not gate it.
      await this.ensureSession();
    } catch (e) {
      // Only this attempt's own failure may release it — a prepare that
      // outlived its attempt must not clear a newer flow's pending flag.
      if (attempt !== this.signInAttempt) return; // superseded — quiet exit
      endAttempt();
      throw e;
    }
    // prepare() is the first async boundary — sign-out or a newer flow may
    // have taken over while it ran.
    if (
      attempt !== this.signInAttempt ||
      !this.signInPending ||
      this.destroyed ||
      this.skipLoginRestore
    ) {
      return;
    }
    if (this.authorized) {
      endAttempt();
      this.session.hide();
      return;
    }
    // MusicKit's authorize() opens Apple's own IDMSA sign-in popup in the
    // provider partition — the DOM click on the site's button is gesture-
    // gated and silently no-ops from injected code. Keep it as a fallback.
    // Keep the web player hidden. The popup can stay open while the user types;
    // auth completion arrives through playerState → capabilitiesChanged.
    // 'timeout' is not a dismissal — the popup may still be open while the
    // user types; only a real rejection/false means the flow ended.
    const authed: Promise<true | false | "timeout"> = this.session
      .eval<boolean>(
        `window.__cadenceCtl.authorize().then((r) => r !== false).catch(() => false)`,
        120_000,
      )
      .catch((e) => (e instanceof ProviderEvalTimeout ? "timeout" : false));
    // Give authorize() a short window to fail fast — an immediate rejection
    // (no mk.authorize, dead page) needs a different recovery than a popup
    // that's simply waiting on the user.
    const SETTLED = Symbol("settled");
    const settledEarly =
      (await Promise.race([
        authed.then(() => SETTLED),
        new Promise<null>((r) => setTimeout(() => r(null), 5_000)),
      ])) === SETTLED;
    if (settledEarly && (await authed) === false) {
      // A popup may already be open (opened before the rejection, or by the
      // user) — its close event owns the attempt from here.
      if (this.session.hasOpenPopups) return;
      // The settle wait is an async boundary too — if sign-out or a newer
      // attempt took over during it, the fallback click belongs to nobody.
      if (attempt !== this.signInAttempt || !this.signInPending || this.destroyed) return;
      // authorize() rejected immediately — try the page's own button; if
      // even that can't run, fail loudly so the UI can toast it.
      const clicked = await this.session
        .eval<boolean>(`window.__cadenceCtl.clickSignIn()`)
        .catch(() => false);
      // The eval boundary can outlive the attempt — sign-out or a newer
      // flow may own pending state now. Act only if still ours.
      if (attempt !== this.signInAttempt || !this.signInPending || this.destroyed) return;
      if (!clicked) {
        endAttempt();
        this.session.hide();
        throw new Error("couldn't open Apple sign-in — try again");
      }
      // The fallback's own flow may be live — but it can also be a
      // gesture-gated no-op. If no popup materializes shortly, report the
      // failure instead of holding the attempt forever.
      setTimeout(() => {
        if (
          !this.signInSawPopup &&
          this.signInPending &&
          attempt === this.signInAttempt &&
          !this.authorized &&
          !this.destroyed
        ) {
          endAttempt();
          this.error("couldn't open Apple sign-in — try again", true);
        }
      }, 8_000);
      this.emit({ kind: "capabilitiesChanged" });
      return;
    }
    void authed.then((ok) => {
      if (attempt !== this.signInAttempt) return; // stale result — drop it
      if (ok === true) {
        // authorize() resolved — the authorized playerState ends the
        // attempt. With no open popup there is no close event to fall back
        // on, so bound the wait: a resolve that never lands can't lock the
        // Sign-in button.
        if (!this.session.hasOpenPopups) {
          setTimeout(() => {
            if (
              !this.authorized &&
              !this.destroyed &&
              this.signInPending &&
              !this.session.hasOpenPopups &&
              attempt === this.signInAttempt
            ) {
              endAttempt();
              this.emit({ kind: "capabilitiesChanged" });
            }
          }, 15_000);
        }
        return;
      }
      if (ok === "timeout") {
        // Owned while a popup is actually open — its 'closed' event ends
        // the attempt. With no popup the flow is dead; release now or the
        // Sign-in button stays locked forever.
        if (!this.session.hasOpenPopups) endAttempt();
        return;
      }
      // ok === false: rejected. A still-open popup means the real flow is
      // in its window — let its close event end the attempt rather than
      // hiding the view out from under it.
      if (this.session.hasOpenPopups) return;
      endAttempt();
      if (!this.authorized && !this.destroyed) this.session.hide();
      this.emit({ kind: "capabilitiesChanged" });
    });
    this.emit({ kind: "capabilitiesChanged" });
  }

  /** Whether the current sign-in attempt produced a visible popup. */
  private signInSawPopup = false;

  /** A sign-in attempt is outstanding — suppress duplicate popups. */
  private signInPending = false;
  /** Monotonic id for the latest sign-in attempt — stale results drop. */
  private signInAttempt = 0;
  /** Ends the outstanding sign-in attempt (popup listener + pending flag). */
  private signInCleanup: (() => void) | null = null;

  /** In-flight sign-out — signIn waits behind it instead of overlapping. */
  private signOutInFlight: Promise<void> | null = null;
  private signOutVersion = 0;

  async signOut(): Promise<void> {
    this.signOutVersion++;
    this.playAttempt++;
    // Invalidate before joining — a sign-in queued behind an in-flight
    // teardown must not proceed when a LATER sign-out lands.
    this.skipLoginRestore = true; // skip restoring cleared credentials
    this.signInCleanup?.();
    this.signInCleanup = null;
    if (this.signOutInFlight) return this.signOutInFlight;
    const run = this.doSignOut().finally(() => {
      if (this.signOutInFlight === run) this.signOutInFlight = null;
    });
    this.signOutInFlight = run;
    return run;
  }

  private async doSignOut(): Promise<void> {
    // Skip unauthorize when the view was never loaded — signing out cold
    // must not boot the window. The raw eval bypasses prepare(), which
    // waits for the sign-out to finish.
    if (this.installed) {
      try {
        await this.session.eval(`window.__cadenceCtl.unauthorize()`);
      } catch {
        /* unauthorize may not exist on this build — session clear covers it */
      }
    }
    this.authorized = false;
    // Kill the live view so the in-memory MusicKit instance can't keep an
    // authorized session alive; then clear the partition's stored data. A
    // live item can't outlive the session it plays from — end it so the
    // coordinator doesn't hold a dead lease.
    this.session.reset();
    this.installed = false;
    // 'stopped' — an unconditional teardown, not a queue-advance signal.
    // Emitted even with no adapter-side current item: the coordinator may
    // still hold a lease while its start request sits queued on the chain.
    this.emit({ kind: "stopped", generationId: this.generation });
    this.current = null;
    this.successor = null;
    this.activePlaybackAttempt = null;
    let clearFailed = false;
    try {
      await this.session.clearData();
    } catch {
      clearFailed = true;
    }
    this.emit({ kind: "capabilitiesChanged" });
    if (clearFailed) {
      // Reject only — the sign-out caller reports it (once).
      throw new Error("Apple Music session data could not be cleared — sign-out is partial");
    }
  }

  async dispose(): Promise<void> {
    this.playAttempt++;
    this.destroyed = true;
    this.signInCleanup?.();
    this.signInCleanup = null;
    await this.session.dispose();
  }

  private onPageEvent(name: string, data: unknown): void {
    if (this.destroyed) return;
    const generationId = this.generation;
    // The bridge accepts page-originated events — only honor the narrow set
    // the controller is designed to post.
    if (!PAGE_EVENT_NAMES.has(name)) return;
    if (name === "viewGone") return this.error("Apple Music view crashed", true);
    if (name === "needDeveloperToken") {
      this.emit({ kind: "capabilitiesChanged" });
      return;
    }
    if (name === "error") {
      const msg =
        typeof data === "object" && data !== null && "message" in data && typeof (data as { message: unknown }).message === "string"
          ? (data as { message: string }).message.slice(0, 500)
          : "Apple Music error";
      const code = typeof data === "object" && data !== null ? (data as { code?: unknown }).code : undefined;
      if (code === "drm-license") return this.error(DRM_LICENSE_REFUSED, false, "drm-license");
      return this.error(msg, true);
    }
    if (name === "spectrum") {
      const atMs = Date.now();
      if (!this.lyricAudio || !this.current || this.activePlaybackAttempt === null || this.signOutInFlight ||
          atMs - this.lastSpectrumAt < 30 || !data || typeof data !== "object") return;
      const { playbackAttempt, nowPlayingId, bands, peak } = data as Record<string, unknown>;
      if (playbackAttempt !== this.activePlaybackAttempt || typeof nowPlayingId !== "string" ||
          (!this.current.station && nowPlayingId !== this.current.providerId) ||
          typeof peak !== "number" || !Number.isFinite(peak) || peak < 0 ||
          !Array.isArray(bands) || bands.length !== 48) return;
      for (const db of bands) if (!Number.isFinite(db) || db < -100 || db > 0) return;
      this.lastSpectrumAt = atMs;
      this.emit({ kind: "fft", generationId, atMs, bands, peak });
      return;
    }
    if (name !== "playerState") return;
    if (typeof data !== "object" || data === null) return;
    const s = data as PagePlayerState;
    if (typeof s.state !== "string") return; // forged/empty event — ignore
    this.noteGraph(s);
    if (s.isAuthorized !== this.authorized) {
      this.authorized = s.isAuthorized;
      if (this.authorized) {
        this.signInCleanup?.(); // a live sign-in attempt just completed
        this.session.hide(); // sign-in complete — tuck it away
        void this.restoreLogin(); // persist it for the next page load
      }
      this.emit({ kind: "capabilitiesChanged" });
    }
    if (this.current === null || this.activePlaybackAttempt === null ||
        s.playbackAttempt !== this.activePlaybackAttempt || this.signOutInFlight) return;
    if (!this.current.station && s.nowPlayingId !== null) {
      const hasPosition = s.queuePos >= 0 && this.currentQueuePosition >= 0;
      if (hasPosition && s.queuePos < this.currentQueuePosition) return;
      const moved = hasPosition && s.queuePos > this.currentQueuePosition;
      const differentSong = s.nowPlayingId !== this.current.providerId;
      if (moved || differentSong) {
        const successor = this.successor;
        // A slot change can arrive before MusicKit starts the new stream.
        // Adopt it once a single snapshot identifies the playing successor.
        if (s.state !== "playing" || successor?.providerId !== s.nowPlayingId ||
            (hasPosition && !moved)) return;
        this.promoteMirror(successor, s);
      } else if (s.queuePos >= 0 && this.currentQueuePosition < 0) {
        this.currentQueuePosition = s.queuePos;
      }
    }
    if (s.ended && !this.current.station) {
      if (!this.endedCurrent) {
        this.endedCurrent = true;
        this.emit({ kind: "ended", generationId, queueId: this.current.queueId });
      }
      return;
    }
    if (this.endedCurrent) return;
    this.emit({ kind: "position", positionMs: s.positionMs, atMs: sampledAt(s.sampledAtMs, Date.now()), generationId });
    this.emit({
      kind: "state",
      status: s.state === "playing" ? "playing" : s.state === "buffering" ? "buffering" : "paused",
      generationId,
    });
  }

  private promoteMirror(promoted: AppleQueueEntry, state: PagePlayerState): void {
    const previous = this.current;
    if (previous === null) return;
    const alreadyEnded = this.endedCurrent;
    this.successor = null;
    this.current = promoted;
    this.currentQueuePosition = state.queuePos;
    this.endedCurrent = false;
    if (!alreadyEnded) {
      this.emit({ kind: "ended", generationId: this.generation, queueId: previous.queueId, continues: true });
    }
    this.emit({
      kind: "started",
      generationId: this.generation,
      queueId: promoted.queueId,
      durationMs: state.durationMs,
      promoted: true,
    });
  }
}
