/**
 * `cadence-native-verify explore`: random use of the app, checked against `cadence.spec.ts`.
 *
 * Bombadil (https://github.com/antithesishq/bombadil) does the exploring. Each broken promise is cut
 * down to the fewest steps that still break it and printed as steps, with a trace to replay.
 */

import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, readFileSync, readdirSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { buildNative } from "../runner.mjs";
import { DEFAULT_NATIVE_BIN, REPO_ROOT, VerifyError, checkNativeDesktopBuild, stopSession } from "../session.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const SPEC = join(HERE, "cadence.spec.ts");
const DRIVER = join(HERE, "driver.mjs");

/** Pinned, because the driver protocol is experimental and may change between releases. */
const BOMBADIL = {
  version: "0.9.0",
  files: {
    "darwin-arm64": { name: "bombadil-aarch64-darwin", sha256: "032a89982290e4170f04ef723b8773d452eae7b18e00eeb7c7befb3a1209a837" },
  },
};

async function bombadil() {
  const file = BOMBADIL.files[`${process.platform}-${process.arch}`];
  if (!file) throw new VerifyError(`no pinned Bombadil for ${process.platform}-${process.arch}`);
  const path = join(REPO_ROOT, "native/target/bombadil", BOMBADIL.version, file.name);
  if (existsSync(path)) return path;
  const url = `https://github.com/antithesishq/bombadil/releases/download/v${BOMBADIL.version}/${file.name}`;
  console.error(`Downloading Bombadil ${BOMBADIL.version}…`);
  const response = await fetch(url);
  if (!response.ok) throw new VerifyError(`could not download ${url}: ${response.status}`);
  const bytes = Buffer.from(await response.arrayBuffer());
  const sha256 = createHash("sha256").update(bytes).digest("hex");
  if (sha256 !== file.sha256) throw new VerifyError(`${url} has SHA-256 ${sha256}, not ${file.sha256}`);
  mkdirSync(dirname(path), { recursive: true });
  const partial = `${path}.${process.pid}`;
  writeFileSync(partial, bytes);
  chmodSync(partial, 0o755);
  renameSync(partial, path);
  return path;
}

/** Runs Bombadil and keeps everything it prints in `log`. */
function run(tool, args, log, options = {}) {
  return new Promise((done, failed) => {
    const child = spawn(tool, args, { stdio: ["ignore", "pipe", "pipe"], ...options });
    let output = "";
    for (const stream of [child.stdout, child.stderr]) stream.setEncoding("utf8").on("data", (chunk) => (output += chunk));
    child.on("error", failed);
    child.on("close", (code) => {
      writeFileSync(log, output);
      done({ code, output });
    });
  });
}

const states = (tool, trace, ...more) =>
  execFileSync(tool, ["trace", trace, "--json", ...more], { encoding: "utf8", maxBuffer: 1 << 30 }).split("\n").filter(Boolean).map((line) => JSON.parse(line));

const describe = (action) => {
  const [[kind, how]] = Object.entries(action ?? {});
  const { pace, ...rest } = how;
  const shown = Object.entries(rest).map(([k, v]) => (k === "on" ? v : `${k}=${JSON.stringify(v)}`)).join(" ");
  return `${kind} ${shown}${pace && pace !== "calm" ? `  (${pace})` : ""}`.trim();
};

/** An action as Bombadil records it, whatever it is wrapped in. */
const actionOf = (state) => state.action ?? state.metadata?.action ?? null;
const violationsOf = (state) => (state.violations ?? state.metadata?.violations ?? []).map((v) => v.name ?? v.property ?? v);

function steps(tool, trace) {
  return states(tool, trace).flatMap((state) => {
    const action = actionOf(state);
    const broken = violationsOf(state);
    return [...(action ? [`  ${describe(action)}`] : []), ...broken.map((name) => `  ✗ ${name}`)];
  });
}

/** Stops apps whose driver was killed before it could. */
async function sweep(dir) {
  if (!existsSync(dir)) return;
  for (const path of readdirSync(dir, { recursive: true }).filter((f) => f.endsWith("session.json"))) {
    const session = JSON.parse(readFileSync(join(dir, path), "utf8"));
    if (existsSync(dirname(session.sockPath))) await stopSession(session);
  }
}

export async function explore(flags) {
  const tool = await bombadil();
  if (!flags.bin && !flags["no-build"]) buildNative();
  const bin = resolve(flags.bin ?? DEFAULT_NATIVE_BIN);
  checkNativeDesktopBuild(bin);
  const jobs = String(Math.max(1, Number(flags.jobs ?? 4)));
  const dir = resolve(flags["run-dir"] ?? join(REPO_ROOT, "verify-runs/native", `explore-${new Date().toISOString().replace(/[:.]/g, "-")}`));
  const apps = join(dir, "apps");
  mkdirSync(apps, { recursive: true });
  const driver = (...more) => ["--specification", SPEC, "--", process.execPath, DRIVER, "--bin", bin, "--run-dir", apps, ...more];

  try {
    if (flags.replay) return await replay(tool, resolve(flags.replay), dir, driver);

    const startedAt = Date.now();
    const { code, output } = await run(
      tool,
      ["external", "fuzz", "--time-limit-run", flags["run-time"] ?? "20s", "--time-limit-fuzz", flags.time ?? "2m", "--parallelism", jobs, "--output-path", join(dir, "run.bin"), ...driver()],
      join(dir, "fuzz.log"),
    );
    const traces = readdirSync(dir).filter((f) => /^run-\d+\.bin$/.test(f));
    const runs = traces.map((trace) => ({ trace: join(dir, trace), states: states(tool, join(dir, trace)) }));
    const actions = runs.reduce((n, r) => n + r.states.filter(actionOf).length, 0);
    if (actions === 0) throw new VerifyError(`nothing was explored (Bombadil exited ${code}):\n${output.slice(-2000)}`);

    // One example per broken promise: the one that broke soonest.
    const found = new Map();
    for (const { trace, states: seen } of runs) {
      seen.forEach((state, i) => {
        for (const property of violationsOf(state)) {
          const known = found.get(property);
          found.set(property, { property, times: (known?.times ?? 0) + 1, ...(known && known.after <= i ? { trace: known.trace, after: known.after } : { trace, after: i }) });
        }
      });
    }
    const took = ((Date.now() - startedAt) / 1000).toFixed(0);
    if (found.size === 0) {
      console.log(`PASS: ${actions} random actions in ${runs.length} runs broke nothing, ${took}s`);
      await sweep(apps);
      if (!flags["keep-run-dir"] && !flags["run-dir"]) rmSync(dir, { recursive: true, force: true });
      return 0;
    }

    console.log(`FAIL: ${found.size} promises broken in ${actions} random actions over ${runs.length} runs, ${took}s`);
    for (const { property, times, trace, after } of [...found.values()].sort((a, b) => a.after - b.after)) {
      const small = join(dir, `${property}.bin`);
      if (!flags["no-shrink"]) {
        await run(tool, ["external", "shrink", "--trace", trace, "--property", property, "--time-limit", flags["shrink-time"] ?? "60s", "--parallelism", jobs, "--output-path", small, ...driver()], join(dir, `${property}.shrink.log`));
      }
      const shown = existsSync(small) ? small : trace;
      console.log(`\n${property} (${times}×, first after ${after} actions)`);
      console.log(steps(tool, shown).slice(-40).join("\n"));
      console.log(`  replay: cadence-native-verify explore --replay ${shown}`);
    }
    console.log(`\nEvidence: ${dir}`);
    return 1;
  } finally {
    await sweep(apps);
  }
}

/** Runs a trace again with a screenshot of every step. */
async function replay(tool, trace, dir, driver) {
  const again = join(dir, "replay.bin");
  const { output } = await run(tool, ["external", "test", "--reproduce", trace, "--output-path", again, ...driver("--shots")], join(dir, "replay.log"));
  if (!existsSync(again)) throw new VerifyError(`the replay did not start:\n${output.slice(-2000)}`);
  const shots = join(dir, "screenshots");
  const seen = states(tool, again, "--screenshots", shots);
  console.log(steps(tool, again).join("\n"));
  const broken = [...new Set(seen.flatMap(violationsOf))];
  console.log(broken.length ? `\nFAIL: still breaks ${broken.join(", ")}` : "\nPASS: no longer breaks anything");
  console.log(`Screenshots: ${shots}`);
  return broken.length ? 1 : 0;
}
