/**
 * Starting and stopping isolated Cadence instances for verification.
 *
 * Every instance gets a throwaway profile and a silent audio sink. Nothing here reads, writes or
 * signals the user's own Cadence, profile or audio device.
 */

import { execFileSync, spawn } from "node:child_process";
import {
  chmodSync,
  closeSync,
  existsSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  openSync,
  readFileSync,
  readlinkSync,
  realpathSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { createServer } from "node:net";
import { homedir, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { CdpClient, NativeClient, sleep } from "./client.mjs";

export const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../../../..");
export const USER_PROFILE = join(homedir(), "Library", "Application Support", "cadence");
const USER_BUNDLE = join(REPO_ROOT, "native", "target", "Cadence.app");

export const DEFAULT_NATIVE_BIN = join(REPO_ROOT, "native", "target", "debug", "cadence-native");
export const DEFAULT_ELECTRON_BIN = join(
  REPO_ROOT,
  "apps",
  "desktop",
  "node_modules",
  "electron",
  "dist",
  "Electron.app",
  "Contents",
  "MacOS",
  "Electron",
);
export const DEFAULT_SIDECAR_SCRIPT = join(REPO_ROOT, "apps", "desktop", "dist", "sidecar.cjs");
/** The same sidecar with made-up services behind it, see `App.fake`. */
const FAKE_SCRIPT = join(REPO_ROOT, ".agents/skills/verify-cadence-native/helpers/fake-services/sidecar.cjs");
const DEFAULT_AUDIO_RELEASE = join(REPO_ROOT, "native", "target", "backend", "release", "cadence-audio");
const DEFAULT_AUDIO_DEBUG = join(REPO_ROOT, "native", "target", "backend", "debug", "cadence-audio");


/** A refusal or setup problem; the CLI prints it and exits with `code`. */
export class VerifyError extends Error {
  constructor(message, code = 1) {
    super(message);
    this.code = code;
  }
}

function fail(message, code) {
  throw new VerifyError(message, code);
}

export function resolveAudioBin() {
  if (process.env.CADENCE_AUDIO_BIN && existsSync(process.env.CADENCE_AUDIO_BIN)) {
    return process.env.CADENCE_AUDIO_BIN;
  }
  if (existsSync(DEFAULT_AUDIO_RELEASE)) return DEFAULT_AUDIO_RELEASE;
  if (existsSync(DEFAULT_AUDIO_DEBUG)) return DEFAULT_AUDIO_DEBUG;
  return null;
}

function safeRealpath(p) {
  try {
    return realpathSync(p);
  } catch {
    return resolve(p);
  }
}

export function assertNotUserProfile(candidate) {
  const realCand = safeRealpath(candidate);
  const realUser = safeRealpath(USER_PROFILE);
  if (realCand === realUser || realCand.startsWith(realUser + "/")) {
    fail(`refusing to use or modify the user's profile: ${realCand}`, 2);
  }
}

function processAlive(pid) {
  if (!Number.isInteger(pid) || pid <= 0) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch (e) {
    return e?.code === "EPERM";
  }
}

function listProcesses() {
  try {
    const out = execFileSync("ps", ["-axo", "pid=,ppid=,command="], { encoding: "utf8" });
    return out
      .split("\n")
      .map((line) => line.trim())
      .filter(Boolean)
      .map((line) => {
        const m = line.match(/^(\d+)\s+(\d+)\s+(.*)$/);
        if (!m) return null;
        return { pid: Number(m[1]), ppid: Number(m[2]), command: m[3] };
      })
      .filter(Boolean);
  } catch {
    return [];
  }
}

export function inspectUserProfileLock() {
  const exists = existsSync(USER_PROFILE);
  const singletonLockPath = join(USER_PROFILE, "SingletonLock");
  const nativeLockPath = join(USER_PROFILE, "cadence-native-instance.lock");
  let singletonLock = null;
  let singletonPidAlive = false;
  try {
    const st = lstatSync(singletonLockPath);
    if (st.isSymbolicLink()) {
      singletonLock = readlinkSync(singletonLockPath);
      const pidText = singletonLock.split("-").at(-1);
      const pid = Number(pidText);
      singletonPidAlive = Number.isInteger(pid) && processAlive(pid);
    } else {
      singletonLock = "present-non-symlink";
    }
  } catch {
    singletonLock = null;
  }

  let nativeLockPresent = false;
  try {
    nativeLockPresent = existsSync(nativeLockPath);
  } catch {
    nativeLockPresent = false;
  }

  const procs = listProcesses().filter(
    (p) =>
      p.command.includes(USER_PROFILE) ||
      p.command.includes(USER_BUNDLE),
  );
  const inUse = singletonPidAlive || procs.length > 0;
  return {
    profilePath: USER_PROFILE,
    exists,
    singletonLock,
    singletonPidAlive,
    nativeLockPresent,
    liveProcesses: procs,
    inUse,
  };
}

export function checkDisplayLock() {
  try {
    const out = execFileSync("ioreg", ["-n", "Root", "-d1", "-l"], { encoding: "utf8", maxBuffer: 8 * 1024 * 1024 });
    const lockedMatch = out.match(/"IOConsoleLocked"\s*=\s*(Yes|No)/);
    const consoleMatch = out.match(/"kCGSSessionOnConsoleKey"=(Yes|No)/);
    const loginDoneMatch = out.match(/"kCGSessionLoginDoneKey"=(Yes|No)/);
    const locked = lockedMatch ? lockedMatch[1] === "Yes" : null;
    const onConsole = consoleMatch ? consoleMatch[1] === "Yes" : null;
    const loginDone = loginDoneMatch ? loginDoneMatch[1] === "Yes" : null;
    return {
      ok: locked === false && onConsole === true,
      consoleLocked: locked,
      onConsole,
      loginDone,
    };
  } catch (e) {
    return { ok: false, error: e.message };
  }
}

const desktopBuilds = new Map();
export function checkNativeDesktopBuild(binPath) {
  if (!existsSync(binPath)) return false;
  const id = `${binPath}:${statSync(binPath).mtimeMs}`;
  if (!desktopBuilds.has(id)) {
    // Only the desktop build starts the sidecar, and a release has no symbols left to look for.
    desktopBuilds.set(id, readFileSync(binPath).includes("CADENCE_SIDECAR_SCRIPT"));
  }
  return desktopBuilds.get(id);
}

export function timestampSlug() {
  const d = new Date();
  const pad = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}${pad(d.getMonth() + 1)}${pad(d.getDate())}-${pad(d.getHours())}${pad(d.getMinutes())}${pad(d.getSeconds())}`;
}

async function freePort() {
  return new Promise((res, rej) => {
    const srv = createServer();
    srv.unref();
    srv.on("error", rej);
    srv.listen(0, "127.0.0.1", () => {
      const addr = srv.address();
      const port = typeof addr === "object" && addr ? addr.port : 0;
      srv.close(() => res(port));
    });
  });
}

function seedMusicRoot(userData, musicDir) {
  const settingsPath = join(userData, "cadence-settings.json");
  let doc = {};
  if (existsSync(settingsPath)) {
    try {
      doc = JSON.parse(readFileSync(settingsPath, "utf8"));
    } catch {
      doc = {};
    }
  }
  const absMusic = resolve(musicDir);
  doc.library = { roots: [absMusic] };
  writeFileSync(settingsPath, JSON.stringify(doc, null, 2));
}

function killSessionProcesses(session) {
  const targets = new Set();
  if (Number.isInteger(session.pid) && session.pid > 0) {
    targets.add(session.pid);
  }
  for (const proc of listProcesses()) {
    if (session.userData && proc.command.includes(session.userData)) {
      targets.add(proc.pid);
    }
    if (session.pid && proc.ppid === session.pid) {
      targets.add(proc.pid);
    }
  }
  for (const pid of targets) {
    if (processAlive(pid)) {
      try { process.kill(pid, "SIGTERM"); } catch { /* ignore */ }
    }
  }
}

async function waitPidExit(pid, timeoutMs) {
  const deadline = Date.now() + timeoutMs;
  while (processAlive(pid)) {
    if (Date.now() >= deadline) return false;
    await sleep(20);
  }
  return true;
}

/**
 * Starts one isolated app and writes `session.json` into its run directory.
 *
 * `offscreen` runs Rune's headless host in real time. Its window is never covered, so live values keep
 * moving. At rest it draws backend news only when asked (`NativeClient.waitFor` does), and Tab reaches
 * every control whatever the app says. Layout, paint and Tab claims need a real window.
 */
export async function launchSession(opts = {}) {
  const app = opts.app ?? "native";
  if (app !== "native" && app !== "electron") fail(`--app must be "native" or "electron", got ${app}`);
  const needsDisplay = app === "electron" || !opts.offscreen;
  if (needsDisplay) {
    const display = checkDisplayLock();
    if (!display.ok) {
      fail(`real-window launch blocked: display locked or off-console (${JSON.stringify(display)})`, 2);
    }
  }

  const runDir = resolve(opts.runDir ?? join(REPO_ROOT, "verify-runs", "native", `${timestampSlug()}-${app}`));
  const evidenceDir = join(runDir, "evidence");
  mkdirSync(evidenceDir, { recursive: true });

  let userData;
  if (opts.userData) {
    userData = resolve(opts.userData);
    assertNotUserProfile(userData);
    mkdirSync(userData, { recursive: true });
  } else {
    userData = mkdtempSync(join(tmpdir(), `cadence-verify-${app}-`));
  }
  const scratchUserData = !opts.userData && !opts.keepData;
  if (opts.music) seedMusicRoot(userData, opts.music);

  const sidecarStatusPath = opts.sidecarStatus ? join(runDir, "sidecar-status.json") : null;
  const size = /^\d+x\d+$/.test(opts.size ?? "") ? opts.size.split("x").map(Number) : null;
  const logPath = join(evidenceDir, `${app}.log`);
  const logFd = openSync(logPath, "a");
  const start = app === "native" ? startNative : startElectron;
  const started = {};
  try {
    const own = await start({ ...opts, userData, sidecarStatusPath, size, logPath, logFd }, started);
    const session = { app, ...own, userData, scratchUserData, sidecarStatusPath, logPath, startedAt: new Date().toISOString() };
    writeFileSync(join(runDir, "session.json"), JSON.stringify(session, null, 2));
    return { runDir, session };
  } catch (err) {
    if (started.pid) {
      killSessionProcesses({ pid: started.pid, userData });
      await waitPidExit(started.pid, 2000);
    }
    if (scratchUserData) rmSync(userData, { recursive: true, force: true });
    throw err;
  } finally {
    closeSync(logFd);
  }
}

/** Polls `attempt` until it returns a value, failing as soon as the process is gone. */
async function untilReady(pid, what, logPath, timeoutMs, attempt) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (!processAlive(pid)) fail(`the app exited before ${what} (see ${logPath})`);
    const value = await attempt().catch(() => null);
    if (value) return value;
    await sleep(25);
  }
  return fail(`timed out waiting for ${what} (see ${logPath})`);
}

async function startNative(opts, started) {
  const bin = opts.bin ? resolve(opts.bin) : DEFAULT_NATIVE_BIN;
  if (!existsSync(bin)) fail(`native binary not found: ${bin}`);
  if (!opts.mock && !checkNativeDesktopBuild(bin)) {
    fail(`native binary ${bin} was not built with desktop features (run: cd native && cargo build -p cadence-native)`);
  }
  if (!existsSync(DEFAULT_ELECTRON_BIN)) fail(`sidecar Electron not found: ${DEFAULT_ELECTRON_BIN}`);
  if (!existsSync(DEFAULT_SIDECAR_SCRIPT)) fail(`sidecar script not found: ${DEFAULT_SIDECAR_SCRIPT}`);
  const sockPath = join(mkdtempSync(join(tmpdir(), "cadence-insp-")), "s");
  const env = {
    ...process.env,
    CADENCE_USER_DATA: opts.userData,
    CADENCE_SILENT: "1",
    CADENCE_SIDECAR_ELECTRON: DEFAULT_ELECTRON_BIN,
    CADENCE_SIDECAR_SCRIPT: opts.fake ? FAKE_SCRIPT : DEFAULT_SIDECAR_SCRIPT,
  };
  if (opts.fake) env.CADENCE_FAKE = JSON.stringify(opts.fake);
  if (opts.sidecar) env[opts.fake ? "CADENCE_FAKE_SIDECAR" : "CADENCE_SIDECAR_SCRIPT"] = resolve(opts.sidecar);
  if (opts.mock) env.CADENCE_MOCK = String(opts.mock);
  // The real helper would play in the listener's own Music app.
  env.CADENCE_MUSIC_BRIDGE = opts.musicBridge ?? process.env.CADENCE_VERIFY_MUSIC_BRIDGE ?? join(dirname(fileURLToPath(import.meta.url)), "fake-services/music-bridge.mjs");
  if (opts.musicLog) env.CADENCE_FAKE_MUSIC_LOG = resolve(opts.musicLog);
  // Tempos are looked up at a stand-in or nowhere, never at the real service.
  env.CADENCE_TEMPO_API = opts.tempoServer ?? "http://127.0.0.1:9";
  if (opts.fakeMusic) env.FAKE_MUSIC = opts.fakeMusic;
  if (opts.musicScript) env.CADENCE_FAKE_MUSIC_SCRIPT = resolve(opts.musicScript);
  if (opts.sync) env.CADENCE_SYNC = resolve(opts.sync);
  if (opts.rhythm) env.CADENCE_RHYTHM = resolve(opts.rhythm);
  if (opts.sidecarStatusPath) env.CADENCE_VERIFY_SIDECAR_STATUS = opts.sidecarStatusPath;

  const hostArgs = opts.offscreen ? ["--realtime"] : ["--inspect-background"];
  const child = spawn(bin, ["--inspect-socket", sockPath, ...hostArgs], {
    cwd: REPO_ROOT,
    env,
    detached: true,
    stdio: ["ignore", opts.logFd, opts.logFd],
  });
  child.unref();
  started.pid = child.pid;

  const client = await untilReady(child.pid, "its inspect socket", opts.logPath, 20_000, () =>
    existsSync(sockPath) ? NativeClient.open(sockPath) : Promise.resolve(null),
  );
  try {
    const hello = await client.call("hello");
    if (!opts.offscreen && hello.backgroundLocked !== true) {
      fail(`expected backgroundLocked=true, got ${hello.backgroundLocked}`);
    }
    await client.call("wait", { frame: 1, timeout: 10 });
    if (opts.size) await client.resize(...opts.size);
  } finally {
    client.close();
  }
  if (!opts.mock && !existsSync(join(opts.userData, "cadence-native-instance.lock"))) {
    fail(`expected single-instance lock in ${opts.userData}`);
  }
  return { pid: child.pid, bin, sockPath };
}

async function startElectron(opts, started) {
  if (!existsSync(DEFAULT_ELECTRON_BIN)) fail(`Electron binary not found: ${DEFAULT_ELECTRON_BIN}`);
  const audioBin = resolveAudioBin();
  if (!audioBin) fail("cadence-audio binary not found");
  const wrapperDir = mkdtempSync(join(tmpdir(), "cadence-audio-wrap-"));
  const wrapperPath = join(wrapperDir, "cadence-audio-null");
  writeFileSync(wrapperPath, `#!/bin/sh\nexec "${audioBin}" --null-sink "$@"\n`);
  chmodSync(wrapperPath, 0o755);

  const cdpPort = await freePort();
  const env = { ...process.env };
  delete env.ELECTRON_RUN_AS_NODE;
  env.CADENCE_USER_DATA = opts.userData;
  env.CADENCE_E2E_CDP_PORT = String(cdpPort);
  env.CADENCE_SILENT = "1";
  env.CADENCE_BACKGROUND = "1";
  env.CADENCE_AUDIO_BIN = wrapperPath;
  if (opts.sidecarStatusPath) env.CADENCE_VERIFY_SIDECAR_STATUS = opts.sidecarStatusPath;

  const child = spawn(
    DEFAULT_ELECTRON_BIN,
    [".", `--remote-debugging-port=${cdpPort}`, `--user-data-dir=${opts.userData}`],
    { cwd: join(REPO_ROOT, "apps", "desktop"), env, detached: true, stdio: ["ignore", opts.logFd, opts.logFd] },
  );
  child.unref();
  started.pid = child.pid;

  const client = await untilReady(child.pid, "its CDP page", opts.logPath, 25_000, async () => {
    const c = await CdpClient.open(cdpPort);
    if (await c.eval(`Boolean(document.querySelector('.sidebar'))`)) return c;
    c.close();
    return null;
  });
  if (opts.size) {
    // Electron's CDP has no Browser window domain; the frameless window resizes itself from the
    // renderer and keeps the new size for later connections.
    await client.eval(`window.resizeTo(${opts.size.join(", ")})`);
    await sleep(400);
  }
  client.close();
  return { pid: child.pid, cdpPort, wrapperDir };
}

export function loadSession(runDir) {
  const path = join(resolve(runDir), "session.json");
  if (!existsSync(path)) fail(`session.json not found in ${runDir}`);
  return JSON.parse(readFileSync(path, "utf8"));
}

/** Asks the app to quit, then makes sure its processes and scratch files are gone. */
export async function stopSession(session) {
  try {
    if (session.sockPath && existsSync(session.sockPath)) {
      const client = await NativeClient.open(session.sockPath);
      await client.call("quit", { confirm: true }).catch(() => {});
      client.close();
    } else if (session.cdpPort) {
      const client = await CdpClient.open(session.cdpPort);
      await client.call("Browser.close").catch(() => {});
      client.close();
    }
  } catch {
    // already closing
  }
  if (!(await waitPidExit(session.pid, 3000))) {
    killSessionProcesses(session);
    if (!(await waitPidExit(session.pid, 2000))) {
      for (const proc of listProcesses()) {
        if (proc.pid === session.pid || (session.userData && proc.command.includes(session.userData))) {
          try { process.kill(proc.pid, "SIGKILL"); } catch { /* already gone */ }
        }
      }
    }
  }
  if (session.sockPath) {
    rmSync(session.sockPath, { force: true });
    const dir = dirname(session.sockPath);
    if (/\/cadence-insp-[^/]+$/.test(dir)) rmSync(dir, { recursive: true, force: true });
  }
  if (session.wrapperDir) rmSync(session.wrapperDir, { recursive: true, force: true });
  if (session.scratchUserData && session.userData) {
    assertNotUserProfile(session.userData);
    rmSync(session.userData, { recursive: true, force: true });
  }
}
