/**
 * YouTube Music route adapter.
 *
 * Playback: a hidden, account-scoped ECS view running music.youtube.com with
 * the injected controller (see inject/ytm-controller.ts). We drive the real
 * player: navigate to the video through the site's SPA router and control the
 * media element — the same approach as Kaset/Pear. Correct-song-over-gapless
 * on any doubt.
 *
 * Catalog: the page's own InnerTube requests, made from the same partition so
 * browsing and playback stay on one account. Neither needs an account; the
 * listener's library does.
 *
 * Sign-in: Google's page in a window of its own. The playback view stays
 * hidden throughout and is loaded again once there is a new account.
 */

import { createHash } from "node:crypto";
import type {
  CatalogPage,
  CatalogRequest,
  PlaybackLease,
  QueueItem,
  RouteCapabilities,
  TrackRef,
} from "@cadence/protocol";
import { ProviderViewAdapter } from "./provider-adapter-base.js";
import { RouteError } from "../route-error.js";
import { accountCookie } from "./innertube.js";
import { ProviderEvalTimeout, ProviderSession, type SignInWindow } from "./provider-session.js";
import { YouTubeMusicCatalog } from "./youtube-music-catalog.js";
import { pageSpectrum } from "./spectrum.js";
import { YTM_CONTROLLER_JS } from "./inject/ytm-controller.js";

/** The catalog surface the adapter searches through (injectable for tests). */
export interface YtmCatalogLike {
  query(req: CatalogRequest): Promise<CatalogPage>;
  /** Ask YouTube Music afresh whether the account is signed in. */
  signedIn(): Promise<boolean>;
  searchTracks(query: string, limit?: number): Promise<TrackRef[]>;
}

export interface YouTubeMusicAdapterDeps {
  /** Injected catalog; defaults to a real YouTubeMusicCatalog. */
  catalog?: YtmCatalogLike;
}

interface YtmPlayerState {
  state: "idle" | "playing" | "paused" | "buffering" | "ended";
  positionMs: number;
  durationMs: number;
  sampledAtMs?: number;
  volume: number;
  title: string;
  byline: string;
  url: string;
  bootId: string;
  generationId: number | null;
  videoId: string | null;
  expectedVideoId: string | null;
  ad: boolean;
}

const HOME = "https://music.youtube.com/";
/** Where YouTube Music's own "Sign in" leads; Google comes back to HOME. */
const SIGN_IN_URL = `https://accounts.google.com/ServiceLogin?${new URLSearchParams({
  ltmpl: "music",
  service: "youtube",
  uilel: "3",
  passive: "true",
  continue: `https://www.youtube.com/signin?${new URLSearchParams({ action_handle_signin: "true", app: "desktop", hl: "en", next: HOME })}`,
  hl: "en",
})}`;
/** The host gives a sign-in request 10 seconds; the window can take longer to fill. */
const SIGN_IN_OPENS_MS = 7_000;

/** Signing in ends on YouTube Music, or on YouTube when Google drops the way back. */
function signInIsDone(raw: string): boolean {
  const url = new URL(raw);
  return url.hostname === "music.youtube.com" || (url.hostname === "www.youtube.com" && url.pathname === "/");
}

export class YouTubeMusicAdapter extends ProviderViewAdapter {
  readonly route = "youtube-music" as const;
  private session: ProviderSession;
  private readonly catalogClient: YtmCatalogLike;
  private generation: number | null = null;
  private volume = 1;
  private queueId: string | null = null;
  /** The song that was asked for, until it is heard. */
  private unstarted: TrackRef | null = null;
  private endedGeneration = -1;
  private signedIn: boolean | null = null;
  private pageBootId: string | null = null;
  /** The playback view still belongs to the account before this one. */
  private viewIsStale = false;
  private signInWindow: SignInWindow | null = null;
  /** Claimed from the click until the listener is signed in or gives up. */
  private signingIn = false;
  private signInProblem: string | null = null;
  private adPlaying = false;
  /** Someone draws the sound of what is playing. */
  private listening = false;
  private signOutInFlight: Promise<void> | null = null;
  private destroyed = false;

  constructor(deps: YouTubeMusicAdapterDeps = {}) {
    super();
    this.session = new ProviderSession({
      partition: "persist:provider-youtube",
      url: "https://music.youtube.com",
      // Re-installed after hard loads (reload fallback, sign-in round-trips).
      injectScript: YTM_CONTROLLER_JS,
      onEvent: (e) => this.onPageEvent(e.name, e.data),
    });
    this.catalogClient = deps.catalog ?? new YouTubeMusicCatalog({
      session: this.session,
      onSignedIn: () => this.setSignedIn(true),
      onSignedOut: () => this.setSignedIn(false),
    });
  }

  /** Ensure the injected controller exists. With `notBootId`, wait for a
   * controller from a fresh page load rather than the one being torn down. */
  private async ensureController(timeoutMs = 10_000, notBootId?: string): Promise<void> {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      try {
        const boot = await this.session.eval<string | null>(
          `window.__cadenceCtl ? String(window.__cadenceCtl.bootId) : null`,
        );
        if (boot !== null && boot !== notBootId) return;
        if (boot === null) {
          await this.session.eval(YTM_CONTROLLER_JS);
          continue;
        }
      } catch {
        /* page mid-navigation */
      }
      await new Promise((r) => setTimeout(r, 250));
    }
    throw new Error(`YouTube Music controller did not install within ${timeoutMs / 1000}s`);
  }

  async prepare(): Promise<void> {
    await this.ensureView();
    await this.refreshSignedIn();
  }

  /** The hidden player page, ready for commands and on the current account. */
  private async ensureView(): Promise<void> {
    // A view opened while the partition is being cleared would keep what is cleared.
    await this.signOutInFlight?.catch(() => {});
    await this.session.prepare();
    if (this.viewIsStale) {
      this.viewIsStale = false;
      const before = this.pageBootId;
      this.session.reload();
      await this.ensureController(20_000, before ?? undefined);
      return;
    }
    await this.ensureController();
  }

  private setSignedIn(signedIn: boolean): void {
    if (signedIn === this.signedIn) return;
    this.signedIn = signedIn;
    this.emit({ kind: "capabilitiesChanged" });
  }

  /** Page config is authoritative once loaded; auth cookies otherwise. */
  private async refreshSignedIn(): Promise<void> {
    if (this.viewIsStale) return;
    let next: boolean | null = null;
    try {
      next = await this.session.eval<boolean | null>(`window.__cadenceCtl.isSignedIn()`);
    } catch {
      /* controller may not be ready yet */
    }
    this.setSignedIn(next ?? (await this.hasAccount()));
  }

  private async hasAccount(): Promise<boolean> {
    return accountCookie(await this.session.cookies()) !== "";
  }

  async capabilities(): Promise<RouteCapabilities> {
    // Auth cookies answer "likely signed in" without starting the view.
    const cookie = accountCookie(await this.session.cookies().catch(() => new Map<string, string>()));
    this.signedIn ??= cookie !== "";
    const signedIn = this.signedIn;
    const accountId =
      signedIn && cookie !== ""
        ? createHash("sha256").update(`cadence-account-v1:youtube-music:${cookie}`).digest("hex").slice(0, 16)
        : undefined;
    return this.baseCapabilities({
      state: signedIn ? "ready" : "unauthenticated",
      ...(signedIn ? {} : { stateDetail: this.signInProblem ?? "Search and play without an account, or sign in for your library." }),
      canSignOut: signedIn,
      ...(accountId ? { accountId } : {}),
      ...(this.signingIn ? { signingIn: true } : {}),
      ...(this.adPlaying ? { adPlaying: true } : {}),
      playback: {
        engine: "provider-engine",
        canPlay: true,
        canPause: true,
        canSeek: true,
        canNextPrevious: true,
        // We navigate per track; seamlessness is not established.
        gapless: "unknown",
        exclusiveOutput: "no",
      },
      audio: {
        pcmAccess: "unknown",
        eq: "unknown",
        replayGain: "no",
        qualityCeiling: "provider-selected opus (~256kbps typical)",
      },
      visuals: { kind: "ambient" },
      notes: [
        "Playback runs the real music.youtube.com player in a hidden view.",
        "Per-track navigation prefers the correct song and accepts a gap.",
        "PCM/EQ access varies by media and runtime — not established.",
      ],
    });
  }

  async play(item: QueueItem, lease: PlaybackLease, opts: { positionMs?: number }): Promise<void> {
    if (item.track.source.kind !== "provider") throw new Error("not a provider track");
    this.session.setAudioMuted(true);
    this.generation = lease.generationId;
    this.queueId = item.queueId;
    this.unstarted = null;
    this.setAdPlaying(false);
    const id = item.track.source.providerItemId;
    try {
      await this.ensureView();
      if (lease.generationId !== this.generation) return;
      this.session.setAudioMuted(true);
      if (this.signedIn === null) await this.refreshSignedIn();
      // The controller navigates through the site's SPA router; if that fails
      // it starts a full page load and we re-issue play on the new page.
      const play = () => {
        const args = [id, Math.max(0, Math.round(opts.positionMs ?? 0)), lease.generationId, this.volume];
        return this.session.eval<YtmPlayerState | "reloading" | "superseded">(
          `window.__cadenceCtl.play(...${JSON.stringify(args)})`,
          15_000,
        );
      };
      const bootId = await this.session.eval<string>(`String(window.__cadenceCtl.bootId)`);
      if (lease.generationId !== this.generation) return;
      let result = await play().catch(async (e: unknown) => {
        if (lease.generationId !== this.generation) return "superseded" as const;
        if (e instanceof ProviderEvalTimeout) throw e;
        // The page was torn down mid-eval by a hard load.
        const currentBoot = await this.session.eval<string>(`String(window.__cadenceCtl.bootId)`).catch(() => null);
        if (currentBoot === bootId) throw e;
        return "reloading" as const;
      });
      if (result === "reloading") {
        await this.ensureController(20_000, bootId);
        if (lease.generationId !== this.generation) return;
        result = await play();
      }
      if (lease.generationId !== this.generation) return;
      if (typeof result === "string") throw new Error("YouTube Music did not start the requested track");
      this.session.setAudioMuted(false);
      // The page may be a new one since that was asked for.
      this.tellListening();
      this.unstarted = item.track;
      this.onPageEvent("playerState", result);
    } catch (e) {
      if (lease.generationId !== this.generation) return;
      // Reject only — the coordinator reports the failure (once).
      throw new RouteError(`YouTube Music play failed: ${(e as Error).message}`, { retriable: true });
    }
  }

  async pause(lease: PlaybackLease): Promise<void> {
    if (lease.generationId !== this.generation) return;
    await this.session.eval(`window.__cadenceCtl.pause()`).catch(() => {});
  }

  async resume(lease: PlaybackLease): Promise<void> {
    if (lease.generationId !== this.generation) return;
    await this.session.eval(`window.__cadenceCtl.resume()`).catch(() => {});
  }

  /** Confirmed silence: stop the page's current play attempt. */
  async stop(lease: PlaybackLease): Promise<void> {
    if (lease.generationId !== this.generation) return;
    this.generation = null;
    this.unstarted = null;
    this.setAdPlaying(false);
    this.session.setAudioMuted(true);
    // The coordinator's handoff counts on confirmed silence — propagate
    // failures instead of leaving a second source audible.
    await this.session.eval(`window.__cadenceCtl.stop()`);
  }

  async seek(lease: PlaybackLease, positionMs: number): Promise<void> {
    if (lease.generationId !== this.generation) return;
    await this.session.eval(`window.__cadenceCtl.seek(${Math.round(positionMs)})`).catch(() => {});
  }

  async setVolume(volume: number): Promise<void> {
    this.volume = volume;
    await this.session.eval(`window.__cadenceCtl.setVolume(${volume})`).catch(() => {});
  }

  /** Send `fft` events while a song plays. Off, nothing is analysed and the player is left alone. */
  async setSpectrum(enabled: boolean): Promise<void> {
    this.listening = enabled;
    this.tellListening();
  }

  private tellListening(): void {
    if (!this.session.alive) return;
    void this.session.eval(`window.__cadenceCtl?.listen(${this.listening})`).catch(() => {});
  }

  async releaseIdle(): Promise<void> {
    // Keep the view — teardown costs a re-login risk; idle views are cheap.
  }

  async dispose(): Promise<void> {
    this.destroyed = true;
    this.endSignIn();
    await this.session.dispose();
  }

  async catalog(req: CatalogRequest): Promise<CatalogPage> {
    await this.signOutInFlight?.catch(() => {});
    if (this.signedIn === null && (await this.hasAccount().catch(() => false))) {
      // Publish the cookie-based account state before the network round-trip so the host
      // and cache learn the account bucket right away instead of after the first page lands.
      this.setSignedIn(true);
    }
    return this.catalogClient.query(req);
  }

  async search(text: string): Promise<TrackRef[]> {
    const query = text.trim();
    return query ? this.catalogClient.searchTracks(query) : [];
  }

  /**
   * Open Google's sign-in and return once it is up; `capabilitiesChanged`
   * tells how it ended. A second click brings the open window forward.
   */
  async signIn(): Promise<void> {
    if (this.signingIn) {
      this.signInWindow?.show();
      return;
    }
    this.signingIn = true;
    this.signInProblem = null;
    await this.signOutInFlight?.catch(() => {});
    if (this.destroyed || !this.signingIn) return;
    if (this.signedIn && (await this.hasAccount())) {
      this.endSignIn();
      this.emit({ kind: "capabilitiesChanged" });
      return;
    }
    const opened: SignInWindow = this.session.openSignIn({
      url: SIGN_IN_URL,
      title: "Sign in to YouTube Music",
      isDone: signInIsDone,
      onDone: () => void this.finishSignIn(opened),
      onClosed: () => {
        if (this.signInWindow !== opened) return;
        this.endSignIn();
        this.emit({ kind: "capabilitiesChanged" });
      },
    });
    this.signInWindow = opened;
    this.emit({ kind: "capabilitiesChanged" });
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      await Promise.race([opened.loaded, new Promise((resolve) => (timer = setTimeout(resolve, SIGN_IN_OPENS_MS)))]);
      opened.show();
    } catch {
      if (this.signInWindow === opened) this.endSignIn();
      this.emit({ kind: "capabilitiesChanged" });
      throw new RouteError("Can't reach Google to sign in. Check your internet connection.", { retriable: true, code: "offline" });
    } finally {
      clearTimeout(timer);
    }
  }

  /** The window came back from Google: make sure YouTube Music knows the listener now. */
  private async finishSignIn(window: SignInWindow): Promise<void> {
    const known = await this.catalogClient.signedIn().catch(() => this.hasAccount());
    if (this.signInWindow !== window || this.destroyed) return;
    this.endSignIn();
    if (known) {
      this.viewIsStale = this.session.alive;
      this.signedIn = true;
    } else {
      this.signInProblem = "YouTube Music didn't accept that sign-in. Try again.";
    }
    this.emit({ kind: "capabilitiesChanged" });
    // A song that is playing keeps its page; the next one starts on the new account's.
    if (this.viewIsStale && this.generation === null) await this.ensureView().catch(() => {});
  }

  private endSignIn(): void {
    const window = this.signInWindow;
    this.signInWindow = null;
    this.signingIn = false;
    window?.close();
  }

  async signOut(): Promise<void> {
    this.endSignIn();
    this.signOutInFlight ??= this.doSignOut().finally(() => {
      this.signOutInFlight = null;
    });
    return this.signOutInFlight;
  }

  private async doSignOut(): Promise<void> {
    // The song can't outlive the page it plays in; the coordinator lets go of it.
    this.session.reset();
    const generationId = this.generation;
    this.generation = null;
    this.viewIsStale = false;
    if (generationId !== null) this.emit({ kind: "stopped", generationId });
    try {
      await this.session.clearData();
    } catch {
      this.signedIn = null; // whatever is left decides
      this.emit({ kind: "capabilitiesChanged" });
      throw new RouteError("Couldn't sign out of YouTube Music. Try again.", { retriable: true });
    }
    this.signInProblem = null;
    this.signedIn = false;
    this.emit({ kind: "capabilitiesChanged" });
  }

  /** Without Premium, YouTube puts ads before songs. The song's clock stands
   * still meanwhile, so the listener has to be told why. */
  private setAdPlaying(playing: boolean): void {
    if (this.adPlaying === playing) return;
    this.adPlaying = playing;
    this.emit({ kind: "capabilitiesChanged" });
  }

  private onPageEvent(name: string, data: unknown): void {
    if (this.destroyed) return;
    if (name === "viewGone") {
      this.setAdPlaying(false);
      this.error("YouTube Music view crashed", true);
      return;
    }
    if (name === "spectrum") {
      const generationId = this.generation;
      const frame = pageSpectrum(data, Date.now());
      if (!frame || !this.listening || generationId === null) return;
      if ((data as { generationId?: unknown }).generationId !== generationId) return;
      this.emit({ kind: "fft", generationId, ...frame });
      return;
    }
    if (name !== "playerState") return;
    const s = data as YtmPlayerState;
    // A fresh page load (e.g. after signing in) may change the account.
    if (s.bootId !== this.pageBootId) {
      this.pageBootId = s.bootId;
      void this.refreshSignedIn();
    }
    const { generationId } = s;
    if (generationId === null || generationId !== this.generation) return;
    this.setAdPlaying(s.ad);
    if (s.state === "ended") {
      // The controller keeps reporting `ended` while it holds the site's
      // autoplay; the coordinator needs it once per track.
      if (this.endedGeneration === generationId) return;
      this.endedGeneration = generationId;
      this.emit({ kind: "ended", generationId, ...(this.queueId ? { queueId: this.queueId } : {}) });
      return;
    }
    // A pre-roll can hold the player when the start resolves. The song starts after it, and only
    // then does the page know how long it is; shelves and cards often don't say.
    if (this.unstarted && !s.ad && s.state !== "buffering") {
      const durationMs = this.unstarted.durationMs || s.durationMs;
      this.unstarted = null;
      this.emit({ kind: "started", generationId, durationMs });
    }
    const now = Date.now();
    const atMs =
      typeof s.sampledAtMs === "number" && Number.isFinite(s.sampledAtMs) && Math.abs(now - s.sampledAtMs) <= 1000
        ? s.sampledAtMs
        : now;
    this.emit({
      kind: "position",
      positionMs: s.positionMs,
      atMs,
      generationId,
    });
    this.emit({
      kind: "state",
      status:
        s.state === "playing" ? "playing" : s.state === "buffering" ? "buffering" : "paused",
      generationId,
    });
  }
}
