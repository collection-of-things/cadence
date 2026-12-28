/**
 * ProviderSession — an account-scoped, sandboxed hidden playback view for a
 * streaming provider page (music.youtube.com, music.apple.com, open.spotify.com).
 *
 * Design follows the v3 architecture: each provider runs in its own persistent
 * Electron partition (login survives view teardown), the view stays alive while
 * its route is active or prepared as successor, and a narrow preload bridge
 * carries validated events page -> adapter. Commands travel the other way via
 * webContents.executeJavaScript into the page world.
 */

import { app, BrowserWindow, session, type WebContents } from "electron";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

// Closing a revealed provider window hides it (it IS the playback view) —
// except while the app quits, when every window must be allowed to close.
let appQuitting = false;
let quitWatched = false;
function watchQuit(): void {
  if (quitWatched) return;
  quitWatched = true;
  app.on("before-quit", () => {
    appQuitting = true;
  });
}

/** The native host's sidecar hides itself between sign-ins, and a hidden
 * app's windows stay out of sight however they are shown. */
function unhideApp(): void {
  if (process.platform === "darwin" && app.isHidden()) app.show();
}

// Works under both the bundled CJS build (tsup emits __dirname) and ESM.
const moduleDir =
  typeof __dirname === "string"
    ? __dirname
    : dirname(fileURLToPath(import.meta.url));

export interface ProviderSessionOptions {
  /** Session partition key, e.g. "persist:provider-youtube". */
  partition: string;
  /** Initial URL to load, e.g. https://music.youtube.com */
  url: string;
  /** Preload bundle path (defaults to the bundled provider preload). */
  preloadPath?: string;
  /**
   * Expression re-evaluated after every page load (in-page navigations wipe
   * injected state). Must be idempotent — controllers self-guard. A function
   * is called per load, so the script can carry current settings.
   */
  injectScript?: string | (() => string);
  /** Called for every event posted by the injected controller. */
  onEvent?: (event: { name: string; data: unknown }) => void;
}

export interface SignInWindowOptions {
  url: string;
  title: string;
  /** Whether an address is where signing in ends. */
  isDone: (url: string) => boolean;
  /** Signing in reached its end. The window is already hidden. */
  onDone: () => void;
  /** The listener closed the window first. */
  onClosed: () => void;
}

export interface SignInWindow {
  /** Resolves once the first page is up; rejects when it can't be reached. */
  loaded: Promise<void>;
  /** Bring it to the front. */
  show(): void;
  close(): void;
}

/** Which hosts a given provider partition may navigate/popup to. */
function hostAllowedFor(partition: string, hostname: string): boolean {
  if (partition.includes("apple")) {
    return hostname.endsWith(".apple.com") || hostname === "apple.com";
  }
  if (partition.includes("youtube")) {
    return (
      hostname.endsWith(".youtube.com") ||
      hostname === "youtube.com" ||
      hostname.endsWith(".google.com") ||
      hostname.endsWith(".googleusercontent.com") ||
      // Signing in passes through the listener's own country: accounts.google.co.in.
      /^accounts\.google\.(?:com?\.)?[a-z]{2}$/.test(hostname)
    );
  }
  if (partition.includes("spotify")) {
    return hostname.endsWith(".spotify.com") || hostname === "spotify.com";
  }
  return false;
}

/** The page eval exceeded its time budget — the call's fate is unknown. */
export class ProviderEvalTimeout extends Error {
  constructor(partition: string) {
    super(`provider eval timed out on ${partition}`);
    this.name = "ProviderEvalTimeout";
  }
}

export class ProviderSession {
  readonly partition: string;
  private win: BrowserWindow | null = null;
  private listeners = new Set<(e: { name: string; data: unknown }) => void>();
  private readyPromise: Promise<void> | null = null;

  constructor(private opts: ProviderSessionOptions) {
    this.partition = opts.partition;
    if (opts.onEvent) this.listeners.add(opts.onEvent);
  }

  get webContents(): WebContents | null {
    return this.win?.webContents ?? null;
  }

  get alive(): boolean {
    return this.win !== null && !this.win.webContents.isDestroyed();
  }

  /** Create (or reuse) the hidden playback view. Idempotent. */
  async prepare(): Promise<void> {
    if (this.alive) return;
    if (this.readyPromise) return this.readyPromise;

    this.readyPromise = (async () => {
      const ses = session.fromPartition(this.partition);
      const win = new BrowserWindow({
        show: false,
        width: 1280,
        height: 800,
        webPreferences: {
          session: ses,
          preload: this.opts.preloadPath ?? join(moduleDir, "provider-preload.cjs"),
          contextIsolation: true,
          nodeIntegration: false,
          sandbox: true,
          // Keep playback alive while hidden; the coordinator owns audibility.
          backgroundThrottling: false,
          // A hidden view gets no user gestures. Electron's default, stated
          // because provider Web Audio graphs depend on it: a context that
          // could not start would silence the element routed into it.
          autoplayPolicy: "no-user-gesture-required",
        },
      });
      if (process.env.CADENCE_SILENT === "1") {
        win.webContents.setAudioMuted(true);
      }

      // Route provider events posted through the preload bridge — only from
      // frames inside the provider's own host family.
      win.webContents.on("ipc-message", (e, channel, name, data) => {
        if (channel !== "cadence:provider-event") return;
        const frameUrl = e.senderFrame?.url ?? "";
        if (!frameUrl || !this.hostAllowed(frameUrl)) return;
        const evt = { name: String(name), data };
        for (const l of this.listeners) l(evt);
      });

      // A provider page crashing or being killed is a route-local failure:
      // report it, never take the app down.
      win.webContents.on("render-process-gone", (_e, details) => {
        for (const l of this.listeners)
          l({ name: "viewGone", data: { reason: details.reason } });
      });

      // Re-inject the controller after every (in-page) navigation — SPAs
      // keep JS state, but hard loads (redirects, OAuth round-trips) wipe it.
      if (this.opts.injectScript) {
        const script = this.opts.injectScript;
        win.webContents.on("did-finish-load", () => {
          void win.webContents
            .executeJavaScript(typeof script === "function" ? script() : script, true)
            .catch(() => undefined);
        });
      }

      // Keep the provider page inside its own service: sign-in popups and
      // navigations may only go to the provider's family of hosts. A
      // post-redirect landed outside the family gets rolled back.
      this.keepInside(win.webContents);
      let rollbackCount = 0;
      win.webContents.on("did-navigate", (_e, url) => {
        if (!this.hostAllowed(url)) {
          if (rollbackCount++ >= 3) return; // offline error pages — don't loop
          setTimeout(() => (rollbackCount = 0), 30_000);
          void win.webContents.loadURL(this.opts.url).catch(() => undefined);
        }
      });
      // A provider that signs in inside this same window reveals it. A user
      // closing it must not destroy the playback page (and the in-memory
      // sign-in with it) — hide it instead. Quit and our own teardown (destroy()) are
      // unaffected: destroy() emits no 'close'.
      watchQuit();
      win.on("close", (event) => {
        if (appQuitting) return;
        event.preventDefault();
        win.hide();
      });
      // However the window goes, forget it so the next prepare() rebuilds
      // the view instead of driving a destroyed one.
      win.on("closed", () => {
        if (this.win === win) this.win = null;
      });

      // Assign before loadURL: reveal() and eval() see the window even while
      // the page is still loading (or the load fails). A reset() during the
      // load must not let the stale attempt overwrite the fresh state.
      const attempt = { win };
      this.win = win;
      try {
        await win.loadURL(this.opts.url);
      } catch (e) {
        // Don't leak the failed hidden window — destroy so a retry starts clean.
        if (this.win === attempt.win) this.win = null;
        if (!win.isDestroyed()) win.destroy();
        throw e;
      }
    })();

    const pending = this.readyPromise;
    try {
      await pending;
    } finally {
      if (this.readyPromise === pending) this.readyPromise = null;
    }
  }

  private hostAllowed(raw: string): boolean {
    try {
      const u = new URL(raw);
      return u.protocol === "https:" && hostAllowedFor(this.partition, u.hostname);
    } catch {
      return false;
    }
  }

  /** Hold a page and every popup it opens to the provider's own hosts.
   * Recursive: grandchildren get the same guards and lifecycle tracking. */
  private keepInside(wc: WebContents): void {
    wc.on("will-navigate", (event, url) => {
      if (!this.hostAllowed(url)) event.preventDefault();
    });
    // Server redirects bypass will-navigate — check those too.
    wc.on("will-redirect", (event, url) => {
      if (!this.hostAllowed(url)) event.preventDefault();
    });
    // Popups open in the same account partition.
    wc.setWindowOpenHandler(({ url }) =>
      this.hostAllowed(url)
        ? { action: "allow", overrideBrowserWindowOptions: { show: true } }
        : { action: "deny" },
    );
    wc.on("did-create-window", (child) => {
      this.keepInside(child.webContents);
      this.trackPopup(child);
    });
  }

  private trackPopup(win: BrowserWindow): void {
    unhideApp();
    this.popups.add(win);
    for (const l of this.popupOpenedListeners) l();
    win.on("closed", () => {
      this.popups.delete(win);
      for (const l of this.popupClosedListeners) l();
    });
  }

  /**
   * Open the provider's sign-in page in a window of its own, beside the
   * hidden playback view. Both share the partition, so the login the window
   * ends with is the one playback and the catalog use.
   */
  openSignIn(opts: SignInWindowOptions): SignInWindow {
    const win = new BrowserWindow({
      show: false,
      width: 520,
      height: 720,
      title: opts.title,
      webPreferences: {
        session: session.fromPartition(this.partition),
        contextIsolation: true,
        nodeIntegration: false,
        sandbox: true,
      },
    });
    this.keepInside(win.webContents);
    this.trackPopup(win);
    // The window is named for what it is for, not for each page on the way.
    win.on("page-title-updated", (event) => event.preventDefault());
    const show = (): void => {
      if (win.isDestroyed()) return;
      unhideApp();
      win.show();
      win.focus();
    };
    let landed = false;
    const conceal = (url: string): void => {
      if (opts.isDone(url) && !win.isDestroyed()) win.hide();
    };
    win.webContents.on("did-start-navigation", (details) => {
      if (details.isMainFrame) conceal(details.url);
    });
    win.webContents.on("will-redirect", (details) => {
      if (details.isMainFrame) conceal(details.url);
    });
    win.webContents.on("did-navigate", (_e, url) => {
      if (landed || !opts.isDone(url)) return;
      landed = true;
      opts.onDone();
    });
    win.on("closed", () => {
      if (!landed) opts.onClosed();
    });
    const loaded = win.loadURL(opts.url).then(
      () => undefined,
      (e: Error & { code?: string }) => {
        // A redirect or the listener moving on replaces the first load.
        if (e.code === "ERR_ABORTED" || win.isDestroyed()) return;
        landed = true; // failed, not cancelled
        win.destroy();
        throw e;
      },
    );
    return {
      loaded,
      show: () => {
        if (!landed) show();
      },
      close: () => {
        landed = true;
        if (!win.isDestroyed()) win.destroy();
      },
    };
  }

  /** Load the provider page again in the same view, for a new account. */
  reload(): void {
    this.liveWindow()?.webContents.loadURL(this.opts.url).catch(() => undefined);
  }

  /** Run a command inside the page world. Serialized + validated strings only. */
  async eval<T = unknown>(expression: string, timeoutMs = 10_000): Promise<T> {
    if (!this.alive) throw new Error(`provider session ${this.partition} is not alive`);
    // A wedged provider page must not stall the coordinator chain.
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      const result = await Promise.race([
        this.win!.webContents.executeJavaScript(expression, true),
        new Promise<never>((_, rej) => {
          timer = setTimeout(
            () => rej(new ProviderEvalTimeout(this.partition)),
            timeoutMs,
          );
        }),
      ]);
      return result as T;
    } finally {
      clearTimeout(timer);
    }
  }

  /**
   * Destroy the view and drop the pending-load promise — used on sign-out so
   * the live in-page instance (and its MusicKit auth) is fully gone.
   */
  reset(): void {
    if (this.win && !this.win.isDestroyed()) this.win.destroy();
    this.destroyPopups();
    this.win = null;
    this.readyPromise = null;
  }

  /** Popups outlive the parent — an auth window surviving teardown could
   * re-seed auth into a wiped partition. Every teardown path kills them. */
  private destroyPopups(): void {
    for (const p of this.popups) {
      if (!p.isDestroyed()) p.destroy();
    }
    this.popups.clear();
  }

  onEvent(cb: (e: { name: string; data: unknown }) => void): () => void {
    this.listeners.add(cb);
    return () => this.listeners.delete(cb);
  }

  private popupClosedListeners = new Set<() => void>();
  private popupOpenedListeners = new Set<() => void>();
  /** Live popup windows (sign-in flows) this view spawned. */
  private popups = new Set<BrowserWindow>();

  /** Popup windows this session's view spawned (sign-in flows) closing. */
  onPopupClosed(cb: () => void): () => void {
    this.popupClosedListeners.add(cb);
    return () => this.popupClosedListeners.delete(cb);
  }

  /** A provider popup window was created — a sign-in flow became visible. */
  onPopupOpened(cb: () => void): () => void {
    this.popupOpenedListeners.add(cb);
    return () => this.popupOpenedListeners.delete(cb);
  }

  /** Whether a provider popup (e.g. the sign-in window) is still open. */
  get hasOpenPopups(): boolean {
    return this.popups.size > 0;
  }

  /** Raise the newest open popup — a sign-in retry should surface it, not
   * the parent view. */
  focusPopup(): boolean {
    const last = [...this.popups].at(-1);
    if (!last || last.isDestroyed()) return false;
    unhideApp();
    last.show();
    last.focus();
    return true;
  }

  /** The partition's cookies for the provider's own address, by name. No
   * live view required; a failed read counts as holding none. */
  async cookies(): Promise<ReadonlyMap<string, string>> {
    try {
      const cookies = await session.fromPartition(this.partition).cookies.get({ url: this.opts.url });
      return new Map(cookies.map((c) => [c.name, c.value]));
    } catch {
      return new Map();
    }
  }

  /** `fetch` as the provider page would: its cookies go out, and the ones
   * the provider renews are kept. */
  fetch(url: string, init: RequestInit = {}): Promise<Response> {
    return session.fromPartition(this.partition).fetch(url, { ...init, credentials: "include" });
  }

  private originRules = new Set<string>();

  /** Attach an `Origin` header on outgoing requests matching `urlPattern`
   * when none is set, so main-process `fetch()` avoids a CORS preflight
   * while still satisfying servers that check `Origin`. Idempotent. */
  ensureOriginHeader(urlPattern: string, origin: string): void {
    const key = `${urlPattern}|${origin}`;
    if (this.originRules.has(key)) return;
    this.originRules.add(key);
    try {
      const ses = session.fromPartition(this.partition);
      ses.webRequest.onBeforeSendHeaders({ urls: [urlPattern] }, (details, callback) => {
        const headers = details.requestHeaders;
        if (!Object.keys(headers).some((k) => k.toLowerCase() === "origin")) {
          headers.Origin = origin;
        }
        callback({ requestHeaders: headers });
      });
    } catch {
      /* session unavailable in unit tests */
    }
  }

  /** Cheap signal that the partition likely holds a signed-in session —
   * looks for the provider's auth cookie names (Apple's media-user-token by
   * default; a signed-out visit still leaves anonymous cookies). */
  async hasSessionCookies(names: RegExp = /media-user-token|media_user_token/): Promise<boolean> {
    try {
      const ses = session.fromPartition(this.partition);
      const cookies = await ses.cookies.get({ url: this.opts.url });
      return cookies.some((c) => names.test(c.name));
    } catch {
      return false;
    }
  }

  /**
   * Make sure the provider page can restore its login: copy cookie `name`
   * onto `targetDomain` from the first of `sourceDomains` holding it, when
   * the target lacks it or holds a different value. Returns true if it set
   * one. Values never leave the partition.
   */
  async promoteCookie(name: string, sourceDomains: string[], targetDomain: string): Promise<boolean> {
    const run = this.promoteCookieOnce(name, sourceDomains, targetDomain, this.dataEpoch);
    this.promotions.add(run);
    try {
      return await run;
    } finally {
      this.promotions.delete(run);
    }
  }

  /** Bumped by clearData: a promotion that read cookies before a sign-out
   * cleared them must not write the token back. */
  private dataEpoch = 0;
  private readonly promotions = new Set<Promise<boolean>>();

  private async promoteCookieOnce(name: string, sourceDomains: string[], targetDomain: string, epoch: number): Promise<boolean> {
    try {
      const ses = session.fromPartition(this.partition);
      const all = await ses.cookies.get({ name });
      const source = sourceDomains
        .map((d) => all.find((c) => c.domain === d))
        .find((c) => c !== undefined && c.value !== "");
      if (source === undefined) return false;
      const target = all.find((c) => c.domain === targetDomain);
      if (target?.value === source.value) return false;
      if (epoch !== this.dataEpoch) return false;
      await ses.cookies.set({
        url: `https://${targetDomain.replace(/^\./, "")}/`,
        domain: targetDomain,
        path: "/",
        name,
        value: source.value,
        secure: true,
        httpOnly: false,
        sameSite: "no_restriction",
        ...(source.expirationDate !== undefined ? { expirationDate: source.expirationDate } : {}),
      });
      return true;
    } catch {
      return false;
    }
  }

  /** Destroy the view. The session partition (and login) persists. */
  async release(): Promise<void> {
    // Popups die even when the parent is already gone — a dead view's
    // auth window must not linger.
    this.destroyPopups();
    if (!this.alive) return;
    const win = this.win!;
    this.win = null;
    if (!win.isDestroyed()) win.destroy();
  }

  async dispose(): Promise<void> {
    await this.release();
    this.destroyPopups();
    this.listeners.clear();
  }

  /** Hard mute the page — real silence even if JS-level pause fails. */
  setAudioMuted(muted: boolean): void {
    if (this.win !== null && !this.win.webContents.isDestroyed()) {
      this.win.webContents.setAudioMuted(muted || process.env.CADENCE_SILENT === "1");
    }
  }

  /** Show the view (sign-in flow). Caller decides how to surface it. */
  reveal(): void {
    const win = this.liveWindow();
    unhideApp();
    win?.show();
    win?.focus();
  }

  hide(): void {
    this.liveWindow()?.hide();
  }

  /** The view's window, or null once it is gone — timers that outlive the
   * window (sign-in fallbacks) must never touch a destroyed one. */
  private liveWindow(): BrowserWindow | null {
    const win = this.win;
    return win !== null && !win.isDestroyed() ? win : null;
  }

  /** Wipe the partition's storage — full provider sign-out. Throws on
   * failure: callers must not report a clean sign-out they can't confirm. */
  async clearData(): Promise<void> {
    this.dataEpoch++;
    // A promotion already writing finishes first, so the clear removes it.
    await Promise.all([...this.promotions]);
    await session.fromPartition(this.partition).clearStorageData();
  }
}
