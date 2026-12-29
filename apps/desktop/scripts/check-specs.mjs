#!/usr/bin/env node
/**
 * TLA+ model-check runner for the coordinator specs (spec/tla/).
 *
 *   node scripts/check-specs.mjs            — passing configs must be clean
 *   node scripts/check-specs.mjs --mutants  — mutation checks only
 *   --fresh                                 — ignore remembered results
 *   --jobs N                                — checks to run side by side
 *
 * A check that came out as expected is remembered under a hash of everything
 * it depends on (every spec, its config, the checker and Node versions, this
 * script), so it is only repeated once one of those changes. Failures are
 * never remembered.
 *
 * tla-ts always exits 0, so results are parsed from stdout: a run is clean
 * iff it prints "No error" and no "Error" lines. A mutant must be rejected
 * by its DECLARED property — a parse error, crash, or a different invariant
 * firing does not count (a mutant that can't reach its property is dead).
 */
import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { availableParallelism, tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

const DESKTOP = join(dirname(fileURLToPath(import.meta.url)), "..");
const SPEC_DIR = join(DESKTOP, "spec", "tla");
const TLA_TS = join(DESKTOP, "node_modules", ".bin", "tla-ts");
const CACHE_DIR = join(DESKTOP, "node_modules", ".cache", "check-specs");
const mutants = process.argv.includes("--mutants");
const fresh = process.argv.includes("--fresh");
const jobsAt = process.argv.indexOf("--jobs");
const jobs = jobsAt === -1 ? Math.min(4, availableParallelism()) : Number(process.argv[jobsAt + 1]);
if (!Number.isInteger(jobs) || jobs < 1) throw new Error("--jobs needs a whole number, 1 or more");

/**
 * Text mutations: a broken guard in the spec must make the checker fail.
 * Each entry rewrites the fixed code shape back to the buggy one, and
 * `expects` lists the properties whose failure proves the mutation alive.
 */
const TEXT_MUTANTS = {
  CoordinatorHandoff: [
    {
      name: "no-resilence",
      find: `!.phase = IF si.outgoing = "none" THEN "play" ELSE "resile"`,
      replace: `!.phase = "play"`,
      expects: ["SingleAudible"],
    },
    {
      name: "stale-play-resolve",
      find: `IF lease.g = si.cand`,
      replace: `IF TRUE  \\* MUTANT: stale resolve still commits`,
      expects: ["PlayingLeaseSound"],
    },
    {
      name: "no-lease-release",
      find: `          /\\ lease' = NoLease
          /\\ active' = "none"`,
      replace: `          /\\ UNCHANGED lease
          /\\ UNCHANGED active`,
      expects: ["SingleAudible", "PlayingLeaseSound", "PlayingMeansSounding"],
    },
    {
      name: "no-index-reassert",
      find: `    /\\ currentIndex' = si.idx`,
      replace: `    /\\ UNCHANGED currentIndex`,
      expects: ["PlayingLeaseSound"],
    },
    {
      name: "previdx-rollback",
      find: `currentIndex' = IF lease.qid \\in Items THEN lease.qid ELSE si.prevIdx`,
      replace: `currentIndex' = si.prevIdx`,
      expects: ["PrepareFailRollback"],
    },
    // The old "adopt a promoted track" branch was removed when staleness
    // became (generation, queueId): every promotion moves the lease's
    // queueId, so an adopt-eligible link is always stale-skipped first.
    // That protection is now NoMovedAdvance / gen-only-staleness.
    {
      name: "skip-outgoing-stop",
      find: `!.phase = IF out = "none" THEN "commit" ELSE "stopout"`,
      replace: `!.phase = IF out = "none" THEN "commit" ELSE "commit"`,
      expects: ["StopBeforePlay"],
    },
    {
      name: "gen-only-staleness",
      find: `(req.gen /= lease.g \\/ req.endedQid /= lease.qid)`,
      replace: `req.gen /= lease.g  \\* MUTANT: item identity unchecked`,
      expects: ["NoMovedAdvance"],
    },
    {
      name: "skip-clears-promotion",
      find: `                   /\\ UNCHANGED <<generation, lease, status, currentIndex,
                                  active, sounding, pendingPrefetch,
                                  armedGen, armedQid, inFlight,`,
      replace: `                   /\\ armedGen' = 0
                   /\\ armedQid' = 0  \\* MUTANT: skip kills promotion window
                   /\\ UNCHANGED <<generation, lease, status, currentIndex,
                                  active, sounding, pendingPrefetch,
                                  inFlight,`,
      expects: ["PlayingMeansSounding", "AdvanceTerminates"],
    },
  ],
  CoordinatorRestore: [
    {
      name: "restore-autoplays",
      find: `status' = "paused"`,
      replace: `status' = "playing"  \\* MUTANT: restore autoplays`,
      expects: ["NoAutoplay"],
    },
  ],
};

/** Extract the property the checker blamed, from its output text. */
function blamedProperty(out) {
  const inv = out.match(/^Error: Invariant (\w+) is violated/m);
  if (inv) return inv[1];
  const temp = out.match(/^Error: Temporal property (\w+) was violated/m);
  if (temp) return temp[1];
  if (/^Error: Deadlock reached/m.test(out)) return "Deadlock";
  if (/\*\*\*Parse Error\*\*\*/.test(out) || /Semantic.*[Ee]rror/m.test(out)) return "ParseError";
  const err = out.match(/^Error: (.*)$/m);
  return err?.[1] ?? null;
}

async function runCheck(tlaFile, cfgFile) {
  try {
    const { stdout } = await promisify(execFile)(TLA_TS, [tlaFile, "-config", cfgFile, "-noGenerateSpecTE"], {
      cwd: SPEC_DIR,
      encoding: "utf8",
      timeout: 900_000,
      maxBuffer: 64 * 1024 * 1024,
    });
    if (stdout.includes("No error")) return { ok: true };
    return { ok: false, blamed: blamedProperty(stdout) ?? "unknown" };
  } catch (e) {
    const out = `${e.stdout ?? ""}${e.stderr ?? ""}`;
    return { ok: false, blamed: blamedProperty(out) ?? e.message };
  }
}

/**
 * What every check depends on. All specs count, since one may extend another;
 * the counterexample traces that tla-ts leaves beside them when run by hand don't.
 */
const sharedInputs = [
  process.version,
  readFileSync(join(DESKTOP, "node_modules", "tla-ts", "package.json"), "utf8"),
  readFileSync(fileURLToPath(import.meta.url), "utf8"),
  ...readdirSync(SPEC_DIR).filter((f) => f.endsWith(".tla") && !f.includes("_TTrace_")).sort()
    .flatMap((f) => [f, readFileSync(join(SPEC_DIR, f), "utf8")]),
];

/** runCheck, skipped when the same inputs already gave a result `expected` accepts. */
async function check(tlaFile, cfgFile, expected) {
  const inputs = [...sharedInputs, readFileSync(tlaFile, "utf8"), readFileSync(cfgFile, "utf8")];
  const key = createHash("sha256").update(JSON.stringify(inputs)).digest("hex");
  const remembered = join(CACHE_DIR, `${key}.json`);
  if (!fresh && existsSync(remembered)) {
    const r = JSON.parse(readFileSync(remembered, "utf8"));
    if (expected(r)) return { ...r, unchanged: true };
  }
  const r = await runCheck(tlaFile, cfgFile);
  if (expected(r)) {
    mkdirSync(CACHE_DIR, { recursive: true });
    writeFileSync(remembered, JSON.stringify(r));
  }
  return r;
}

const note = (r) => (r.unchanged ? "  (unchanged)" : "");

/** A mutant cfg declares the properties that may prove it: `\* EXPECTS X Y`. */
function cfgExpects(cfgPath) {
  const m = readFileSync(cfgPath, "utf8").match(/^\s*\\\*\s*EXPECTS\s+([\w| ]+)$/m);
  return m ? m[1].trim().split(/[| ]+/).filter(Boolean) : null;
}

const cfgs = readdirSync(SPEC_DIR).filter((f) => f.endsWith(".cfg"));
const pass = [], fail = [];
/** Each task runs one check and returns its report, so reports keep this order. */
const tasks = [];

for (const cfg of cfgs.sort()) {
  const isMutant = cfg.includes(".mutant-");
  if (isMutant !== mutants) continue; // default: pass cfgs; --mutants: mutants only
  const cfgPath = join(SPEC_DIR, cfg);
  const tlaPath = join(SPEC_DIR, cfg.replace(/\.mutant-[^.]+/, "").replace(/\.cfg$/, "") + ".tla");
  if (!isMutant) {
    tasks.push(async () => {
      const r = await check(tlaPath, cfgPath, (r) => r.ok);
      return { good: r.ok, line: `${cfg.padEnd(48)} clean${r.ok ? note(r) : `  UNEXPECTED (${r.blamed})`}` };
    });
    continue;
  }
  const expects = cfgExpects(cfgPath);
  // No EXPECTS declaration = the mutant asserts nothing — a rejection is
  // meaningless. Only a declared-property kill counts.
  const killed = (r) => !r.ok && expects !== null && expects.includes(r.blamed);
  tasks.push(async () => {
    const r = await check(tlaPath, cfgPath, killed);
    const good = killed(r);
    return {
      good,
      line: `${cfg.padEnd(48)} rejected (${r.blamed ?? "no error reported"})${good ? note(r) : `  UNEXPECTED, wanted ${expects?.join("|") ?? "an EXPECTS declaration"}`}`,
    };
  });

  // Bounds must match the parent pass cfg — a stale or missing bound here
  // would silently change which traces the mutant covers.
  const parent = readFileSync(join(SPEC_DIR, `${cfg.replace(/\.mutant-[^.]+/, "")}`), "utf8");
  const mutantText = readFileSync(cfgPath, "utf8");
  for (const bound of ["MaxGen", "MaxSteps", "MaxStarts"]) {
    const pv = parent.match(new RegExp(`${bound}\\s*=\\s*(\\d+)`))?.[1];
    const mv = mutantText.match(new RegExp(`${bound}\\s*=\\s*(\\d+)`))?.[1];
    if (pv !== undefined && pv !== mv) {
      fail.push(`${cfg.padEnd(48)} bound drift: ${bound}=${mv ?? "missing"}, parent=${pv}  UNEXPECTED`);
    }
  }
}

const tmp = mkdtempSync(join(tmpdir(), "tla-mut-"));
if (mutants) {
  for (const [spec, ms] of Object.entries(TEXT_MUTANTS)) {
    const src = readFileSync(join(SPEC_DIR, `${spec}.tla`), "utf8");
    for (const m of ms) {
      if (!src.includes(m.find)) {
        fail.push(`${spec}.${m.name}: mutation anchor not found  UNEXPECTED`);
        continue;
      }
      const dir = join(tmp, `${spec}-${m.name}`);
      const tmpSpec = join(dir, `${spec}.tla`);
      const tmpCfg = join(dir, `${spec}.cfg`);
      mkdirSync(dir);
      writeFileSync(tmpSpec, src.replace(m.find, m.replace));
      copyFileSync(join(SPEC_DIR, `${spec}.cfg`), tmpCfg);
      const killed = (r) => !r.ok && m.expects.includes(r.blamed);
      tasks.push(async () => {
        const r = await check(tmpSpec, tmpCfg, killed);
        const good = killed(r);
        const detail = r.ok ? "checker still passed" : `rejected (${r.blamed})`;
        return {
          good,
          line: `${spec} mutant ${m.name}: ${detail}${good ? note(r) : `  UNEXPECTED, wanted ${m.expects.join("|")}`}`,
        };
      });
    }
  }
}

const reports = new Array(tasks.length);
let next = 0;
try {
  await Promise.all(
    Array.from({ length: jobs }, async () => {
      while (next < tasks.length) {
        const i = next++;
        reports[i] = await tasks[i]();
      }
    }),
  );
} finally {
  rmSync(tmp, { recursive: true, force: true });
}
for (const { good, line } of reports) (good ? pass : fail).push(line);

for (const line of pass) console.log(`PASS ${line}`);
for (const line of fail) console.log(`FAIL ${line}`);
console.log(`\n${pass.length} checks passed, ${fail.length} unexpected results`);
process.exit(fail.length === 0 ? 0 : 1);
