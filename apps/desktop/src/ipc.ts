import { BrowserWindow, ipcMain } from "electron";
import type { CoordinatorEvent, PlatformId, RouteId } from "@cadence/protocol";
import type { Coordinator } from "./coordinator/coordinator.js";
import type { AdapterRegistry } from "./adapters/registry.js";
import type { LibraryService } from "./library/library-service.js";
import type { RemoteService } from "./remote/remote-service.js";
import type { LyricsService } from "./lyrics/lyrics-service.js";
import { IpcChannels as C } from "./ipc-channels.js";
import { isOk } from "./result.js";
import {
  InvalidIpcPayload,
  parseCatalogQuery,
  parseLibraryQuery,
  parseLyricsOffset,
  parseLyricsRequest,
  parsePaths,
  parsePlaybackCommand,
  parseEqBands,
  parsePlatformId,
  parseProviderSearch,
  parseRouteId,
  parseTrackId,
} from "./ipc-validation.js";

/** Inbound adapters for window.cadence. */
export interface IpcDeps {
  /** The app's primary window — coordinator/library events go only here, not
   * to hidden provider playback views. */
  readonly mainWindow?: () => BrowserWindow | null;
  readonly coordinator: Coordinator;
  readonly library: LibraryService;
  readonly registry: AdapterRegistry;
  /** Route sign-in hooks; real provider adapters wire theirs in later. */
  readonly routeSignIn?: (route: RouteId) => Promise<void>;
  readonly routeSignOut?: (route: RouteId) => Promise<void>;
  /** Engine passthrough for EQ + output-device control. */
  readonly audio?: {
    setEq(bands: { freqHz: number; gainDb: number }[]): Promise<unknown>;
    listDevices(): Promise<unknown>;
    setDevice(name: string | null): Promise<unknown>;
  };
  /** Active-platform persistence (one streaming service at a time). */
  readonly platform?: {
    active(): Promise<PlatformId>;
    setActive(platform: PlatformId): Promise<void>;
  };
  /** Phone sync LAN server. */
  readonly remote?: RemoteService;
  /** Lyrics across the route's provider and LRCLIB. */
  readonly lyrics?: LyricsService;
}

function assertOk<T>(r: { _tag: string; value?: T; error?: unknown }): T {
  if (r._tag !== "ok") throw r.error;
  // SAFETY: r._tag === "ok" guarantees value is present (Result contract).
  return r.value as T;
}

/**
 * Register every window.cadence channel on ipcMain and fan coordinator /
 * library events out to all renderer windows. All inbound payloads are
 * parsed through ipc-validation before touching application code.
 */
export function registerIpcHandlers(deps: IpcDeps): () => void {
  const { coordinator, library, registry } = deps;

  ipcMain.handle(C.command, async (_e, payload: unknown) => {
    const cmd = assertOk(parsePlaybackCommand(payload));
    // While a phone owns playback, the player bar drives the phone.
    if (deps.remote?.routeCommand(cmd) === true) return;
    await coordinator.handleCommand(cmd);
  });
  ipcMain.handle(C.snapshot, () => coordinator.getSnapshot());
  ipcMain.handle(C.queue, () => coordinator.getQueue());
  ipcMain.handle(C.capabilities, () => coordinator.getCapabilities());

  ipcMain.handle(C.libraryTracks, (_e, q: unknown) =>
    library.tracks(assertOk(parseLibraryQuery(q))),
  );
  ipcMain.handle(C.libraryAlbums, (_e, q: unknown) =>
    library.albums(assertOk(parseLibraryQuery(q))),
  );
  ipcMain.handle(C.libraryArtists, (_e, q: unknown) =>
    library.artists(assertOk(parseLibraryQuery(q))),
  );
  ipcMain.handle(C.libraryTrack, (_e, id: unknown) =>
    library.track(assertOk(parseTrackId(id))),
  );
  ipcMain.handle(C.libraryCounts, () => library.counts());
  ipcMain.handle(C.libraryAddFolders, () => library.addFoldersAndScan());
  ipcMain.handle(C.libraryScan, async (_e, paths: unknown) => {
    await library.scan(assertOk(parsePaths(paths)));
  });
  ipcMain.handle(C.libraryRoots, () => library.roots());
  ipcMain.handle(C.libraryRemoveRoots, (_e, paths: unknown) => {
    const parsed = parsePaths(paths);
    if (isOk(parsed)) library.removeRoots(parsed.value);
    return parsed;
  });
  ipcMain.handle(C.libraryImportLyrics, (_e, id: unknown) =>
    library.importLyrics(assertOk(parseTrackId(id))),
  );
  ipcMain.handle(C.librarySetLyricsOffset, (_e, payload: unknown) => {
    const { trackId, offsetMs } = assertOk(parseLyricsOffset(payload));
    return library.setLyricsOffset(trackId, offsetMs);
  });

  if (deps.audio !== undefined) {
    const audio = deps.audio;
    ipcMain.handle(C.audioSetEq, async (_e, payload: unknown) => {
      const bands = assertOk(parseEqBands(payload));
      await audio.setEq(bands);
    });
    ipcMain.handle(C.audioListDevices, () => audio.listDevices());
    ipcMain.handle(C.audioSetDevice, async (_e, payload: unknown) => {
      if (payload !== null && typeof payload !== "string")
        throw new InvalidIpcPayload("setDevice expects a device name or null");
      await audio.setDevice(payload as string | null);
    });
  }

  ipcMain.handle(C.routeSignIn, async (_e, route: unknown) => {
    const r = assertOk(parseRouteId(route));
    if (deps.routeSignIn !== undefined) {
      await deps.routeSignIn(r);
      return;
    }
    if (registry.get(r) === undefined) throw new InvalidIpcPayload(`no adapter for ${r}`);
    throw new Error(`sign-in for route "${r}" is not implemented yet`);
  });
  ipcMain.handle(C.routeSignOut, async (_e, route: unknown) => {
    const r = assertOk(parseRouteId(route));
    const adapter = registry.get(r);
    if (adapter?.signOut === undefined) {
      throw new Error(`sign-out is not available for route "${r}"`);
    }
    await adapter.signOut();
    if (deps.routeSignOut !== undefined) await deps.routeSignOut(r);
  });

  // Provider catalog search. Routes whose adapter omits `search` fail
  // honestly here rather than returning fabricated results.
  ipcMain.handle(C.searchProvider, async (_e, payload: unknown) => {
    const { route, text } = assertOk(parseProviderSearch(payload));
    const adapter = registry.get(route);
    if (adapter?.search === undefined) {
      throw new Error(`search is not available for route "${route}"`);
    }
    // Bound catalog calls — a hung provider page must not wedge the UI.
    return Promise.race([
      adapter.search(text),
      new Promise<never>((_, rej) =>
        setTimeout(() => rej(new Error(`search on route "${route}" timed out`)), 30_000),
      ),
    ]);
  });

  // Full catalog surface (home/browse/detail/library/lyrics).
  ipcMain.handle(C.catalogQuery, async (_e, payload: unknown) => {
    const { route, request } = assertOk(parseCatalogQuery(payload));
    const adapter = registry.get(route);
    if (adapter?.catalog === undefined) {
      throw new Error(`catalog is not available for route "${route}"`);
    }
    return Promise.race([
      adapter.catalog(request),
      new Promise<never>((_, rej) =>
        setTimeout(() => rej(new Error(`catalog on route "${route}" timed out`)), 30_000),
      ),
    ]);
  });

  ipcMain.handle(C.lyricsFind, async (_e, payload: unknown) => {
    const request = assertOk(parseLyricsRequest(payload));
    return deps.lyrics === undefined ? null : deps.lyrics.find(request);
  });

  if (deps.platform !== undefined) {
    const platform = deps.platform;
    ipcMain.handle(C.platformGet, () => platform.active());
    ipcMain.handle(C.platformSet, async (_e, payload: unknown) => {
      await platform.setActive(assertOk(parsePlatformId(payload)));
    });
  }

  const remote = deps.remote;
  let unsubRemote = (): void => undefined;
  if (remote !== undefined) {
    ipcMain.handle(C.remoteStatus, () => remote.status());
    ipcMain.handle(C.remoteSetEnabled, (_e, payload: unknown) => {
      if (typeof payload !== "boolean") throw new InvalidIpcPayload("setEnabled expects a boolean");
      return remote.setEnabled(payload);
    });
    ipcMain.handle(C.remoteStartPairing, () => remote.startPairing());
    ipcMain.handle(C.remoteCancelPairing, () => remote.cancelPairing());
    ipcMain.handle(C.remoteRevoke, (_e, payload: unknown) => {
      if (typeof payload !== "string" || payload.length === 0)
        throw new InvalidIpcPayload("revoke expects a device id");
      return remote.revoke(payload);
    });
    ipcMain.handle(C.remoteHandoff, (_e, payload: unknown) => {
      if (typeof payload !== "string" || payload.length === 0)
        throw new InvalidIpcPayload("handoff expects a device id");
      return remote.handoff(payload);
    });
    ipcMain.handle(C.remoteReclaim, () => remote.reclaim());
  }

  ipcMain.handle(C.windowMinimize, (e) => {
    BrowserWindow.fromWebContents(e.sender)?.minimize();
  });
  ipcMain.handle(C.windowToggleMaximize, (e) => {
    const win = BrowserWindow.fromWebContents(e.sender);
    if (win === null) return;
    if (win.isMaximized()) win.unmaximize();
    else win.maximize();
  });
  ipcMain.handle(C.windowIsMaximized, (e) =>
    BrowserWindow.fromWebContents(e.sender)?.isMaximized() ?? false,
  );
  ipcMain.handle(C.windowClose, (e) => {
    BrowserWindow.fromWebContents(e.sender)?.close();
  });

  // --- outbound events ----------------------------------------------------------
  const broadcast = (channel: string, payload: unknown): void => {
    const target = deps.mainWindow?.() ?? BrowserWindow.getAllWindows()[0];
    if (target !== undefined && !target.webContents.isDestroyed()) {
      target.webContents.send(channel, payload);
    }
  };
  // Keep high-rate frames off the general event bus and out of hidden views.
  let spectrumTarget: Electron.WebContents | undefined;
  const listen = (event: Electron.IpcMainEvent, enabled: unknown) => {
    if (event.sender !== deps.mainWindow?.()?.webContents) return;
    spectrumTarget = enabled === true ? event.sender : undefined;
  };
  ipcMain.on(C.lyricsListening, listen);
  const unsubCoordinator = coordinator.onEvent((e: CoordinatorEvent) => {
    if (e.kind === "fft") {
      if (spectrumTarget && !spectrumTarget.isDestroyed() && deps.mainWindow?.()?.isVisible()) {
        spectrumTarget.send(C.lyricsSpectrum, e);
      }
      return;
    }
    broadcast(C.event, e);
  });
  const unsubScan = library.onScanProgress((p) => {
    broadcast(C.scanProgress, p);
  });
  if (remote !== undefined) {
    unsubRemote = remote.onStatus((s) => broadcast(C.remoteStatusEvent, s));
  }
  return () => {
    ipcMain.removeListener(C.lyricsListening, listen);
    unsubCoordinator();
    unsubScan();
    unsubRemote();
  };
}
