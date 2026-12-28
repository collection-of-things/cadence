/**
 * Hidden Electron process hosting the DRM provider routes for native Cadence.
 * It intentionally has no application window, tray, Dock presence or lock of
 * its own. stdin closing is the hard lifetime boundary: the process must never
 * outlive the Rust host that owns the pipe.
 */

import "./quiet.js";

import { app, BrowserWindow, webContents } from "electron";
import { writeFileSync } from "node:fs";
import type { RouteId } from "@cadence/protocol";
import { parseContextRate } from "../adapters/providers/apple-musickit.js";
import { YouTubeMusicAdapter } from "../adapters/providers/youtube-music.js";
import { AppleMusicKitAdapter } from "../adapters/providers/apple-musickit.js";
import { SpotifyWebAdapter } from "../adapters/providers/spotify-web.js";
import {
  serveSidecarInput,
  SidecarDispatcher,
  type AdapterFactory,
} from "./dispatcher.js";

function argumentValue(name: string): string | undefined {
  const exact = `--${name}`;
  const prefix = `${exact}=`;
  for (let i = 0; i < process.argv.length; i++) {
    const arg = process.argv[i]!;
    if (arg.startsWith(prefix)) return arg.slice(prefix.length);
    if (arg === exact) return process.argv[i + 1];
  }
  return undefined;
}

const userData = argumentValue("cadence-user-data");
if (!userData) {
  console.error("cadence sidecar requires --cadence-user-data=<path>");
  process.exit(2);
}

if (process.platform === "linux") {
  process.env.PULSE_PROP = [process.env.PULSE_PROP?.trim(), "resample.quality=14"]
    .filter(Boolean).join(" ");
}
const sandboxDisabled =
  process.env.CADENCE_DISABLE_SANDBOX === "1" || process.env.ELECTRON_DISABLE_SANDBOX === "1";
if (sandboxDisabled) {
  app.commandLine.appendSwitch("no-sandbox");
  if (process.platform === "linux") app.commandLine.appendSwitch("no-zygote");
}

app.setName("cadence");
app.setPath("userData", userData);

const appleContextRate = parseContextRate(process.env.CADENCE_APPLE_CONTEXT_RATE);
if (process.env.CADENCE_APPLE_CONTEXT_RATE && appleContextRate === null) {
  console.error(
    `[cadence-apple] ignoring CADENCE_APPLE_CONTEXT_RATE=${process.env.CADENCE_APPLE_CONTEXT_RATE}: expected an integer from 8000 to 384000`,
  );
}

const silentMode = process.env.CADENCE_SILENT === "1";
const verifyStatusPath = process.env.CADENCE_VERIFY_SIDECAR_STATUS;

if (silentMode) {
  app.on("web-contents-created", (_event, contents) => {
    contents.setAudioMuted(true);
  });
}

const ready = (async () => {
  await app.whenReady();
  app.dock?.hide();
  if (process.platform === "darwin") giveFocusBack();
  // Match the shell's DRM setup: the first protected view must not race the
  // Widevine component install on Castlabs ECS. Stock Electron omits this API.
  const components = (app as unknown as { components?: { whenReady(): Promise<unknown> } }).components;
  if (components !== undefined) {
    try {
      await components.whenReady();
    } catch (e) {
      console.error("Widevine component install failed; DRM routes will degrade:", e);
    }
  }
})();

/**
 * A sign-in window makes this process the active app. When the last one goes,
 * stepping aside is what puts the listener back in Cadence.
 */
function giveFocusBack(): void {
  app.on("browser-window-created", (_event, win) => {
    let shown = false;
    const gone = (): void => {
      if (!shown) return;
      shown = false;
      const open = BrowserWindow.getAllWindows().some((other) => !other.isDestroyed() && other.isVisible());
      if (!open) app.hide();
    };
    win.on("show", () => { shown = true; });
    win.on("hide", gone);
    win.on("closed", gone);
  });
}

function memoryReport(): Record<string, unknown> {
  const metrics = app.getAppMetrics();
  const processes = metrics.map((metric) => ({
    pid: metric.pid,
    type: metric.type,
    ...(metric.name ? { name: metric.name } : {}),
    ...(metric.serviceName ? { serviceName: metric.serviceName } : {}),
    // Electron reports working-set sizes in KiB on all desktop platforms.
    workingSetBytes: metric.memory.workingSetSize * 1024,
    peakWorkingSetBytes: metric.memory.peakWorkingSetSize * 1024,
  }));
  return {
    unit: "bytes",
    main: process.memoryUsage(),
    totalWorkingSetBytes: processes.reduce((sum, p) => sum + Number(p.workingSetBytes), 0),
    totalPeakWorkingSetBytes: processes.reduce((sum, p) => sum + Number(p.peakWorkingSetBytes), 0),
    processes,
  };
}

function hostStatus(): Record<string, unknown> {
  const windows = BrowserWindow.getAllWindows();
  const visible = windows.filter((win) => !win.isDestroyed() && win.isVisible()).length;
  const liveContents = webContents.getAllWebContents().filter((contents) => !contents.isDestroyed());
  const audibleCount = liveContents.filter((contents) => contents.isCurrentlyAudible()).length;
  const allMuted = liveContents.every((contents) => contents.isAudioMuted());
  return {
    openSignIn: visible > 0,
    windowCount: windows.filter((win) => !win.isDestroyed()).length,
    visibleWindowCount: visible,
    audibleCount,
    anyAudible: audibleCount > 0,
    allMuted,
    silentMode,
    memory: memoryReport(),
  };
}

const factories = new Map<RouteId, AdapterFactory>([
  ["apple-musickit", () => new AppleMusicKitAdapter({
    contextRate: appleContextRate,
    lyricAudio: process.env.CADENCE_APPLE_LYRIC_AUDIO !== "0",
    spectrumMs: 25,
    aheadMs: 100,
  })],
  ["youtube-music", () => new YouTubeMusicAdapter()],
  ["spotify-web", () => new SpotifyWebAdapter()],
]);

let lastVerifyEvent: unknown = null;
const writeVerifyStatus = (): void => {
  if (!verifyStatusPath) return;
  try {
    const payload = {
      ts: Date.now(),
      status: app.isReady() ? hostStatus() : { ready: false },
      lastEvent: lastVerifyEvent,
    };
    writeFileSync(verifyStatusPath, JSON.stringify(payload));
  } catch {
    // Verification telemetry is best-effort.
  }
};

const write = (line: string) => {
  if (verifyStatusPath) {
    try {
      const parsed = JSON.parse(line) as { event?: unknown };
      if (parsed.event !== undefined) lastVerifyEvent = parsed.event;
    } catch {
      // ignore non-event lines
    }
  }
  process.stdout.write(line);
};

let verifyStatusTimer: ReturnType<typeof setInterval> | null = null;
if (verifyStatusPath) {
  verifyStatusTimer = setInterval(writeVerifyStatus, 250);
  verifyStatusTimer.unref();
}

const dispatcher = new SidecarDispatcher({
  adapters: factories,
  write,
  host: {
    status: hostStatus,
    memory: memoryReport,
  },
  beforeRequest: () => ready,
});

// Closing the last provider window must not quit the otherwise windowless
// sidecar. Its owner controls lifetime exclusively through stdin.
app.on("window-all-closed", () => {});

let shutdownStarted = false;
function shutdown(): void {
  if (shutdownStarted) return;
  shutdownStarted = true;
  if (verifyStatusTimer !== null) clearInterval(verifyStatusTimer);
  const dispose = Promise.allSettled(
    dispatcher.createdAdapters().map((adapter) => adapter.dispose()),
  );
  const deadline = new Promise<void>((resolve) => setTimeout(resolve, 1200));
  void Promise.race([dispose, deadline]).finally(() => {
    if (app.isReady()) app.exit(0);
    else process.exit(0);
  });
}

serveSidecarInput(process.stdin, dispatcher, shutdown);
process.stdout.on("error", shutdown);
process.on("SIGINT", shutdown);
process.on("SIGTERM", shutdown);
