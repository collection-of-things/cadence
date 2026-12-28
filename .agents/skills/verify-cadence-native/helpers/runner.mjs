/**
 * Runs flows side by side, each against its own isolated app, and reports PASS/FAIL.
 *
 * A flow is `async (t) => {…}`. `t.app(options, fn)` starts an app and hands `fn` a connected
 * client; `t.check(id, ok, detail)` records a result. A failed check keeps a screenshot and the UI
 * tree it failed on, and a run with failures keeps its directory.
 */

import { AsyncLocalStorage } from "node:async_hooks";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { App } from "./app.mjs";
import { REPO_ROOT, VerifyError, checkNativeDesktopBuild, launchSession, stopSession } from "./session.mjs";

const DEFAULT_JOBS = 4;

/** The app the running code belongs to: a flow may drive several at once. */
const inApp = new AsyncLocalStorage();

class FlowRun {
  checks = [];
  #scratch = [];
  #apps = 0;

  constructor(name, options) {
    this.name = name;
    this.options = options;
    this.dir = join(options.baseDir, name);
  }

  check(id, ok, detail = "", { judged = true } = {}) {
    const now = performance.now();
    const own = inApp.getStore();
    this.checks.push({ id, ok: Boolean(ok), judged, detail: String(detail), ms: Math.round(now - (own?.lastCheck ?? now)) });
    if (!own) return;
    own.lastCheck = now;
    if (!ok && judged) own.evidence.push(this.#capture(own.app, id));
  }

  /**
   * A check that reads `Live` values (a label following the pointer, a slider being dragged). Those
   * stand still in a covered window, so a failure there says nothing: it counts as not judged.
   */
  async checkLive(app, id, ok, detail = "") {
    const covered = !ok && (await app.covered());
    this.check(id, ok, covered ? "the window is covered, so live values stand still" : detail, { judged: !covered });
  }

  async #capture(app, id) {
    const base = join(this.dir, "failed", id);
    mkdirSync(join(this.dir, "failed"), { recursive: true });
    try {
      const [tree] = await Promise.all([app.call("tree"), app.snap(`${base}.png`)]);
      writeFileSync(`${base}.tree.json`, JSON.stringify(tree));
    } catch {
      // the app is gone; the check's own detail has to do
    }
  }

  /** A scratch directory that goes away with the flow. */
  tmp(name) {
    const dir = mkdtempSync(join(tmpdir(), `cadence-${name}-`));
    this.#scratch.push(dir);
    return dir;
  }

  async app(opts, fn) {
    this.#apps += 1;
    const { session } = await launchSession({
      music: this.options.musicDir,
      offscreen: !this.options.window,
      size: "1280x820",
      bin: this.options.bin,
      ...opts,
      runDir: join(this.dir, `app-${this.#apps}`),
    });
    const app = await App.open(session.sockPath);
    app.session = session;
    const own = { app, evidence: [], lastCheck: performance.now() };
    return inApp.run(own, async () => {
      try {
        return await fn(app);
      } catch (err) {
        this.check(`${this.name}-exception`, false, err.message);
        throw err;
      } finally {
        await Promise.all(own.evidence);
        app.close();
        await stopSession(session);
      }
    });
  }

  async run(flow) {
    const startedAt = performance.now();
    try {
      await flow(this);
    } catch (err) {
      if (!this.checks.some((c) => c.id === `${this.name}-exception`)) {
        this.check(`${this.name}-exception`, false, err.message);
      }
    } finally {
      for (const dir of this.#scratch) rmSync(dir, { recursive: true, force: true });
    }
    const passed = this.checks.filter((c) => c.ok).length;
    const notJudged = this.checks.filter((c) => !c.judged).length;
    return {
      flow: this.name,
      verdict: passed > 0 && passed + notJudged === this.checks.length ? "PASS" : "FAIL",
      durationMs: Math.round(performance.now() - startedAt),
      passedCount: passed,
      notJudgedCount: notJudged,
      totalCount: this.checks.length,
      checks: this.checks,
    };
  }
}

export function buildNative() {
  const res = spawnSync("cargo", ["build", "-q", "-p", "cadence-native"], {
    cwd: join(REPO_ROOT, "native"),
    env: { ...process.env, CARGO_INCREMENTAL: "0" },
    stdio: ["ignore", "inherit", "inherit"],
  });
  if (res.status !== 0) throw new VerifyError("the native build failed, so nothing was verified");
}

function report(result) {
  const lines = [`\n${result.verdict}  ${result.flow}  ${(result.durationMs / 1000).toFixed(1)}s`];
  const mark = (c) => (c.ok ? "PASS" : c.judged ? "FAIL" : " -- ");
  for (const c of result.checks) lines.push(`  [${mark(c)}] ${String(c.ms).padStart(5)}ms  ${c.id}${c.detail ? `: ${c.detail}` : ""}`);
  console.error(lines.join("\n"));
}

export async function runAll(flows, names, flags) {
  const wanted = names.length === 0 || names.includes("all") ? Object.keys(flows) : names;
  for (const name of wanted) {
    if (!flows[name]) throw new VerifyError(`unknown flow "${name}". Flows: ${Object.keys(flows).join(", ")}, all`);
  }
  if (!flags.bin && !flags["no-build"]) buildNative();
  if (flags.bin) checkNativeDesktopBuild(resolve(flags.bin));

  const startedAt = new Date();
  const baseDir = resolve(
    flags["run-dir"] ?? join(REPO_ROOT, "verify-runs/native", `flow-${startedAt.toISOString().replace(/[:.]/g, "-")}`),
  );
  for (const name of wanted) rmSync(join(baseDir, name), { recursive: true, force: true });
  mkdirSync(baseDir, { recursive: true });
  const options = {
    baseDir,
    bin: flags.bin,
    window: Boolean(flags.window),
    breakMode: flags.break ? String(flags.break) : null,
    musicDir: resolve(flags.music ?? join(REPO_ROOT, "test/fixtures/library")),
  };

  const queue = [...wanted];
  const results = [];
  const worker = async () => {
    for (let name = queue.shift(); name; name = queue.shift()) {
      const result = await new FlowRun(name, options).run(flows[name]);
      report(result);
      results.push(result);
    }
  };
  await Promise.all(Array.from({ length: Math.max(1, Number(flags.jobs ?? DEFAULT_JOBS)) }, worker));
  results.sort((a, b) => wanted.indexOf(a.flow) - wanted.indexOf(b.flow));

  const ok = results.every((r) => r.verdict === "PASS");
  const wallMs = Date.now() - startedAt.getTime();
  const verdict = {
    verdict: ok ? "PASS" : "FAIL",
    startedAt: startedAt.toISOString(),
    wallMs,
    host: options.window ? "window" : "offscreen",
    breakMode: options.breakMode,
    flows: results,
  };
  const keep = !ok || flags["run-dir"] || flags["keep-run-dir"];
  if (keep) writeFileSync(join(baseDir, "verdict.json"), `${JSON.stringify(verdict, null, 2)}\n`);
  else rmSync(baseDir, { recursive: true, force: true });

  if (flags.json) console.log(JSON.stringify(verdict, null, 2));
  else {
    const passed = results.reduce((n, r) => n + r.passedCount, 0);
    const total = results.reduce((n, r) => n + r.totalCount, 0);
    const notJudged = results.reduce((n, r) => n + r.notJudgedCount, 0);
    const gap = notJudged ? `, ${notJudged} NOT JUDGED (covered window)` : "";
    console.log(`\n${verdict.verdict}: ${passed}/${total} checks${gap} in ${results.length} flows, ${(wallMs / 1000).toFixed(1)}s`);
    if (keep) console.log(`Evidence: ${baseDir}`);
  }
  return ok ? 0 : 1;
}
