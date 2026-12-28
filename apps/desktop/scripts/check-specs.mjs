#!/usr/bin/env node
/**
 * TLA+ model-check runner for the coordinator specs (spec/tla/).
 *
 *   node scripts/check-specs.mjs                     — passing configs must be clean
 *   node scripts/check-specs.mjs --mutants           — mutation checks only
 *   node scripts/check-specs.mjs --rust-traces <dir> — validate Rust coordinator traces
 *
 * tla-ts always exits 0, so results are parsed from stdout: a run is clean
 * iff it prints "No error" and no "Error" lines. A mutant must be rejected
 * by its DECLARED property — a parse error, crash, or a different invariant
 * firing does not count (a mutant that can't reach its property is dead).
 */
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const SPEC_DIR = join(dirname(fileURLToPath(import.meta.url)), "..", "spec", "tla");
const TLA_TS = join(
  dirname(fileURLToPath(import.meta.url)),
  "..",
  "node_modules",
  ".bin",
  "tla-ts",
);
const mutants = process.argv.includes("--mutants");
const rustTraceIdx = process.argv.indexOf("--rust-traces");
const rustTracesDir = rustTraceIdx >= 0 ? process.argv[rustTraceIdx + 1] : null;
if (rustTraceIdx >= 0 && !rustTracesDir) {
  console.error("--rust-traces requires a directory argument");
  process.exit(1);
}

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
      find: `currentIndex' = IF lease.qid \\in Items THEN lease.qid
                             ELSE IF`,
      replace: `currentIndex' = IF`,
      expects: ["PrepareFailRollback"],
    },
    {
      name: "overtaken-keeps-sounding",
      find: `sounding' = [r \\in Routes |-> IF r \\in touched THEN FALSE ELSE sounding[r]]`,
      replace: `sounding' = sounding  \\* MUTANT: the overtaken start is not silenced`,
      expects: ["SingleAudible"],
    },
    {
      name: "overtaken-by-nothing",
      find: `    /\\ \\E i \\in DOMAIN startQueue : ~startQueue[i].advance
    /\\ LET touched`,
      replace: `    /\\ LET touched`,
      expects: ["LoadingMeansStarting"],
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

function toTlaVal(v) {
  if (typeof v === "boolean") return v ? "TRUE" : "FALSE";
  if (typeof v === "number") return String(v);
  if (typeof v === "string") return JSON.stringify(v);
  if (Array.isArray(v)) return `<<${v.map(toTlaVal).join(", ")}>>`;
  if (v && typeof v === "object") {
    const entries = Object.entries(v).map(([k, val]) => `${k} |-> ${toTlaVal(val)}`);
    return `[${entries.join(", ")}]`;
  }
  throw new Error(`Unsupported trace value: ${String(v)}`);
}

function buildTraceSpec(trace, moduleName) {
  const traceSeq = toTlaVal(trace.steps);
  switch (trace.spec) {
    case "CoordinatorHandoff":
      return {
        tla: `---- MODULE ${moduleName} ----
EXTENDS CoordinatorHandoff
VARIABLE pc
traceVars == <<vars, pc>>
Range(s) == {s[k] : k \\in DOMAIN s}
Trace == ${traceSeq}
MatchState(t, vGen, vLease, vStatus, vIdx, vActive, vSounding, vPf, vInFlight, vArmedGen, vArmedQid, vSi, vSq, vUserStarts, vHandled, vSucc, vRemoved) ==
  /\\ vGen = t.t_gen
  /\\ vLease = [g |-> t.t_lease.t_g, route |-> t.t_lease.t_route, qid |-> t.t_lease.t_qid]
  /\\ vStatus = t.t_status
  /\\ vIdx = t.t_currentIndex
  /\\ vActive = t.t_active
  /\\ vSounding = [r \\in Routes |-> IF r = "local" THEN t.t_sLocal ELSE t.t_sYt]
  /\\ vPf = [qid |-> t.t_pf.t_qid, gen |-> t.t_pf.t_gen, route |-> t.t_pf.t_route]
  /\\ vInFlight = { [qid |-> x.t_qid, gen |-> x.t_gen, route |-> x.t_route] : x \\in Range(t.t_inFlight) }
  /\\ vArmedGen = t.t_armedGen
  /\\ vArmedQid = t.t_armedQid
  /\\ vSi.phase = t.t_si.t_phase
  /\\ vSi.idx = t.t_si.t_idx
  /\\ vSi.advance = t.t_si.t_advance
  /\\ vSi.issueGen = t.t_si.t_issueGen
  /\\ vSi.cand = t.t_si.t_cand
  /\\ vSi.route = t.t_si.t_route
  /\\ vSi.prevIdx = t.t_si.t_prevIdx
  /\\ vSi.endedQid = t.t_si.t_endedQid
  /\\ vSi.outgoing = t.t_si.t_outgoing
  /\\ vSi.stoppedOut = t.t_si.t_stoppedOut
  /\\ Len(vSq) = Len(t.t_startQueue)
  /\\ \\A k \\in DOMAIN vSq :
       /\\ vSq[k].idx = t.t_startQueue[k].t_idx
       /\\ vSq[k].advance = t.t_startQueue[k].t_advance
       /\\ vSq[k].gen = t.t_startQueue[k].t_gen
       /\\ vSq[k].endedQid = t.t_startQueue[k].t_endedQid
  /\\ vUserStarts = t.t_userStarts
  /\\ vHandled = { <<p[1], p[2]>> : p \\in Range(t.t_handledEnded) }
  /\\ vSucc = [i \\in Items |-> t.t_succ[i]]
  /\\ vRemoved = Range(t.t_removed)
ActionStep(t) ==
  \\/ (t.t_action = "UserStart" /\\ UserStart(t.t_arg_i))
  \\/ (t.t_action = "BeginStart" /\\ BeginStart)
  \\/ (t.t_action = "PrepareResolve" /\\ PrepareResolve)
  \\/ (t.t_action = "FailSettle" /\\ FailSettle)
  \\/ (t.t_action = "StopOutResolve" /\\ StopOutResolve)
  \\/ (t.t_action = "CommitLease" /\\ CommitLease)
  \\/ (t.t_action = "ResilenceResolve" /\\ ResilenceResolve)
  \\/ (t.t_action = "PlayResolve" /\\ PlayResolve)
  \\/ (t.t_action = "Overtaken" /\\ Overtaken)
  \\/ (t.t_action = "EngineEnded" /\\ EngineEnded(t.t_arg_resolved))
  \\/ (t.t_action = "EngineStarted" /\\ EngineStarted)
  \\/ (t.t_action = "EnginePromoted" /\\ EnginePromoted(t.t_arg_q, t.t_arg_resolved))
  \\/ (t.t_action = "TimerFire" /\\ TimerFire)
  \\/ (t.t_action = "PrefetchResolve" /\\ PrefetchResolve)
  \\/ (t.t_action = "QueueRemove" /\\ QueueRemove(t.t_arg_i))
TraceInit ==
  /\\ Init
  /\\ pc = 1
  /\\ MatchState(Trace[1], generation, lease, status, currentIndex, active, sounding, pendingPrefetch, inFlight, armedGen, armedQid, si, startQueue, userStarts, handledEnded, succ, removed)
TraceNext ==
  \\/ ( /\\ pc < Len(Trace)
       /\\ ActionStep(Trace[pc + 1])
       /\\ pc' = pc + 1
       /\\ MatchState(Trace[pc + 1], generation', lease', status', currentIndex', active', sounding', pendingPrefetch', inFlight', armedGen', armedQid', si', startQueue', userStarts', handledEnded', succ', removed') )
  \\/ (pc = Len(Trace) /\\ UNCHANGED traceVars)
TraceSpec == TraceInit /\\ [][TraceNext]_traceVars
====
`,
        cfg: `CONSTANTS
    MaxGen = 5
    MaxSteps = 18
    MaxStarts = 2
    PrefetchGuarded = TRUE
    AdvanceGuarded = TRUE
SPECIFICATION TraceSpec
INVARIANT SingleAudible
INVARIANT StopBeforePlay
INVARIANT PrepareFailRollback
INVARIANT PendingPrefetchSound
INVARIANT NoStaleAdvance
INVARIANT PlayingLeaseSound
INVARIANT PlayingMeansSounding
INVARIANT AdvanceTargetSound
INVARIANT LoadingMeansStarting
INVARIANT NoMovedAdvance
`,
      };
    case "CoordinatorLease":
      return {
        tla: `---- MODULE ${moduleName} ----
EXTENDS CoordinatorLease, Sequences
VARIABLE pc
traceVars == <<vars, pc>>
Range(s) == {s[k] : k \\in DOMAIN s}
Trace == ${traceSeq}
MatchState(t, vGen, vLease, vPosGen, vAdvGen, vAdvCount, vEndedSeen, vCur) ==
  /\\ vGen = t.t_gen
  /\\ vLease = [g |-> t.t_lease.t_g, route |-> t.t_lease.t_route, qid |-> t.t_lease.t_qid]
  /\\ vPosGen = t.t_posGen
  /\\ vAdvGen = t.t_advGen
  /\\ vAdvCount = t.t_advCount
  /\\ vEndedSeen = { <<e.t_g, e.t_q>> : e \\in Range(t.t_endedSeen) }
  /\\ vCur = t.t_current
ActionStep(t) ==
  \\/ (t.t_action = "Mint" /\\ Mint(t.t_arg_r, t.t_arg_q))
  \\/ (t.t_action = "Stop" /\\ Stop)
  \\/ (t.t_action = "PositionEvent" /\\ PositionEvent(t.t_arg_g, t.t_arg_r))
  \\/ (t.t_action = "EndedEvent" /\\ EndedEvent(t.t_arg_g, t.t_arg_r, t.t_arg_q))
TraceInit ==
  /\\ Init
  /\\ pc = 1
  /\\ MatchState(Trace[1], gen, lease, posGen, advGen, advCount, endedSeen, current)
TraceNext ==
  \\/ ( /\\ pc < Len(Trace)
       /\\ ActionStep(Trace[pc + 1])
       /\\ pc' = pc + 1
       /\\ MatchState(Trace[pc + 1], gen', lease', posGen', advGen', advCount', endedSeen', current') )
  \\/ (pc = Len(Trace) /\\ UNCHANGED traceVars)
TraceSpec == TraceInit /\\ [][TraceNext]_traceVars
====
`,
        cfg: `CONSTANTS
    MaxGen = 4
    GateOn = TRUE
    DedupeOn = TRUE
SPECIFICATION TraceSpec
INVARIANT StalePositionNoEffect
INVARIANT StaleEndedNoAdvance
INVARIANT LeaseNamesItem
INVARIANT EndedProcessedOnce
`,
      };
    case "CoordinatorRestore":
      return {
        tla: `---- MODULE ${moduleName} ----
EXTENDS CoordinatorRestore
VARIABLE pc
traceVars == <<vars, pc>>
Trace == ${traceSeq}
StoredOf(t) ==
  [items |-> [k \\in DOMAIN t.t_storedItems |-> IF t.t_storedItems[k] = "good" THEN GoodItem ELSE BadItem],
   currentIndex |-> t.t_storedIdx]
MatchState(t, vRestored, vStatus, vPos, vPlays, vUserPlayed, vUp, vRestarted) ==
  /\\ vRestored = t.t_restored
  /\\ (IF t.t_action = "EngineDies" THEN t.t_status = "error" ELSE vStatus = t.t_status)
  /\\ vPos = t.t_position
  /\\ vPlays = t.t_playsIssued
  /\\ vUserPlayed = t.t_userPlayed
  /\\ vUp = t.t_engineUp
  /\\ vRestarted = t.t_restarted
ActionStep(t) ==
  \\/ (t.t_action = "Restore" /\\ Restore)
  \\/ (t.t_action = "EngineDies" /\\ EngineDies)
  \\/ (t.t_action = "EngineRestarted" /\\ EngineRestarted)
  \\/ (t.t_action = "UserPlay" /\\ UserPlay)
  \\/ (t.t_action = "UserPause" /\\ UserPause)
TraceInit ==
  /\\ Init
  /\\ stored = StoredOf(Trace[1])
  /\\ pc = 1
  /\\ MatchState(Trace[1], restored, status, position, playsIssued, userPlayed, engineUp, restarted)
TraceNext ==
  \\/ ( /\\ pc < Len(Trace)
       /\\ ActionStep(Trace[pc + 1])
       /\\ pc' = pc + 1
       /\\ MatchState(Trace[pc + 1], restored', status', position', playsIssued', userPlayed', engineUp', restarted') )
  \\/ (pc = Len(Trace) /\\ UNCHANGED traceVars)
TraceSpec == TraceInit /\\ [][TraceNext]_traceVars
====
`,
        cfg: `CONSTANTS
    CheckStrict = TRUE
SPECIFICATION TraceSpec
INVARIANT RestoredSound
INVARIANT NoAutoplay
INVARIANT IntentKept
`,
      };
    case "CoordinatorChain":
      return {
        tla: `---- MODULE ${moduleName} ----
EXTENDS CoordinatorChain
VARIABLE pc
traceVars == <<vars, pc>>
Trace == ${traceSeq}
MatchState(t, vRejected, vLinks, vCmdState, vUserEnq, vIntEnq, vWedged) ==
  /\\ vRejected = t.t_rejected
  /\\ Len(vLinks) = Len(t.t_links)
  /\\ \\A k \\in DOMAIN vLinks : vLinks[k].guard = t.t_links[k].t_guard /\\ vLinks[k].cmd = t.t_links[k].t_cmd
  /\\ vCmdState = [c \\in UserCmds |-> t.t_cmdState[c]]
  /\\ vUserEnq = t.t_userEnqueued
  /\\ vIntEnq = t.t_intEnqueued
  /\\ vWedged = t.t_wedged
ActionStep(t) ==
  \\/ (t.t_action = "EnqueueUser" /\\ EnqueueUser)
  \\/ (t.t_action = "EnqueueInternal" /\\ EnqueueInternal)
  \\/ (t.t_action = "RunLink" /\\ RunLink)
  \\/ (t.t_action = "RunMeanwhile" /\\ RunMeanwhile)
TraceInit ==
  /\\ Init
  /\\ pc = 1
  /\\ MatchState(Trace[1], rejected, links, cmdState, userEnqueued, intEnqueued, wedged)
TraceNext ==
  \\/ ( /\\ pc < Len(Trace)
       /\\ ActionStep(Trace[pc + 1])
       /\\ pc' = pc + 1
       /\\ MatchState(Trace[pc + 1], rejected', links', cmdState', userEnqueued', intEnqueued', wedged') )
  \\/ (pc = Len(Trace) /\\ UNCHANGED traceVars)
TraceSpec == TraceInit /\\ [][TraceNext]_traceVars
====
`,
        cfg: `CONSTANTS
    MaxUserCmds = 3
    MaxInternal = 3
    InternalGuarded = TRUE
    CallsHaveTimeout = TRUE
SPECIFICATION TraceSpec
INVARIANT NoDropped
`,
      };
    default:
      throw new Error(`Unknown trace spec: ${trace.spec}`);
  }
}

function runRustTraceDir(traceDir) {
  const absDir = resolve(traceDir);
  const files = readdirSync(absDir).filter((f) => f.endsWith(".json")).sort();
  if (files.length === 0) {
    fail.push(`--rust-traces ${absDir}: no *.json trace files found  UNEXPECTED`);
    return;
  }
  const tmp = mkdtempSync(join(tmpdir(), "tla-rust-traces-"));
  try {
    for (const base of ["CoordinatorChain", "CoordinatorLease", "CoordinatorHandoff", "CoordinatorRestore"]) {
      copyFileSync(join(SPEC_DIR, `${base}.tla`), join(tmp, `${base}.tla`));
    }
    for (let i = 0; i < files.length; i += 1) {
      const file = files[i];
      const trace = JSON.parse(readFileSync(join(absDir, file), "utf8"));
      const modName = `Trace_${i}`;
      const { tla, cfg } = buildTraceSpec(trace, modName);
      const tlaPath = join(tmp, `${modName}.tla`);
      const cfgPath = join(tmp, `${modName}.cfg`);
      writeFileSync(tlaPath, tla);
      writeFileSync(cfgPath, cfg);
      const r = runCheck(tlaPath, cfgPath, tmp, trace.steps.length);
      const label = `rust-trace ${file}`;
      (r.ok ? pass : fail).push(`${label.padEnd(48)} ${r.ok ? `clean (${r.distinct ?? "?"} states)` : `REJECTED (${r.blamed})`}`);
    }
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
}

function runCheck(tlaFile, cfgFile, cwd = SPEC_DIR, minStates = 1) {
  try {
    const out = execFileSync(TLA_TS, [tlaFile, "-config", cfgFile], {
      cwd,
      encoding: "utf8",
      timeout: 900_000,
      stdio: ["ignore", "pipe", "pipe"],
      maxBuffer: 64 * 1024 * 1024,
    });
    if (out.includes("No error")) {
      const m = out.match(/(\d+)\s+states generated,\s+(\d+)\s+distinct states found/);
      const distinct = m ? Number(m[2]) : null;
      if (distinct === null ? minStates > 1 : distinct < minStates) {
        return { ok: false, blamed: `VacuousTrace(${distinct ?? "?"}<${minStates})` };
      }
      return { ok: true, distinct };
    }
    return { ok: false, blamed: blamedProperty(out) ?? "unknown" };
  } catch (e) {
    const out = `${e.stdout ?? ""}${e.stderr ?? ""}`;
    return { ok: false, blamed: blamedProperty(out) ?? e.message };
  }
}

/** A mutant cfg declares the properties that may prove it: `\* EXPECTS X Y`. */
function cfgExpects(cfgPath) {
  const m = readFileSync(cfgPath, "utf8").match(/^\s*\\\*\s*EXPECTS\s+([\w| ]+)$/m);
  return m ? m[1].trim().split(/[| ]+/).filter(Boolean) : null;
}

const cfgs = readdirSync(SPEC_DIR).filter((f) => f.endsWith(".cfg"));
const pass = [], fail = [];

for (const cfg of cfgs.sort()) {
  if (rustTracesDir && !mutants) continue;
  const isMutant = cfg.includes(".mutant-");
  if (isMutant !== mutants) continue; // default: pass cfgs; --mutants: mutants only
  const tla = cfg.replace(/\.mutant-[^.]+/, "").replace(/\.cfg$/, "") + ".tla";
  const r = runCheck(join(SPEC_DIR, tla), join(SPEC_DIR, cfg));
  if (!isMutant) {
    (r.ok ? pass : fail).push(`${cfg.padEnd(48)} clean${r.ok ? "" : `  UNEXPECTED (${r.blamed})`}`);
    continue;
  }
  const expects = cfgExpects(join(SPEC_DIR, cfg));
  // No EXPECTS declaration = the mutant asserts nothing — a rejection is
  // meaningless. Only a declared-property kill counts.
  const good = !r.ok && expects !== null && expects.includes(r.blamed);
  (good ? pass : fail).push(
    `${cfg.padEnd(48)} rejected (${r.blamed ?? "no error reported"})${good ? "" : `  UNEXPECTED, wanted ${expects?.join("|") ?? "an EXPECTS declaration"}`}`,
  );

  // Bounds must match the parent pass cfg — a stale or missing bound here
  // would silently change which traces the mutant covers.
  const parent = readFileSync(join(SPEC_DIR, `${cfg.replace(/\.mutant-[^.]+/, "")}`), "utf8");
  const mutantText = readFileSync(join(SPEC_DIR, cfg), "utf8");
  for (const bound of ["MaxGen", "MaxSteps", "MaxStarts"]) {
    const pv = parent.match(new RegExp(`${bound}\\s*=\\s*(\\d+)`))?.[1];
    const mv = mutantText.match(new RegExp(`${bound}\\s*=\\s*(\\d+)`))?.[1];
    if (pv !== undefined && pv !== mv) {
      fail.push(`${cfg.padEnd(48)} bound drift: ${bound}=${mv ?? "missing"}, parent=${pv}  UNEXPECTED`);
    }
  }
}

if (mutants) {
  for (const [spec, ms] of Object.entries(TEXT_MUTANTS)) {
    const tlaPath = join(SPEC_DIR, `${spec}.tla`);
    const cfgPath = join(SPEC_DIR, `${spec}.cfg`);
    const src = readFileSync(tlaPath, "utf8");
    const tmp = mkdtempSync(join(tmpdir(), "tla-mut-"));
    for (const m of ms) {
      if (!src.includes(m.find)) {
        fail.push(`${spec}.${m.name}: mutation anchor not found  UNEXPECTED`);
        continue;
      }
      const mutated = src.replace(m.find, m.replace);
      const tmpSpec = join(tmp, `${spec}.tla`);
      const tmpCfg = join(tmp, `${spec}.cfg`);
      writeFileSync(tmpSpec, mutated);
      copyFileSync(cfgPath, tmpCfg);
      const r = runCheck(tmpSpec, tmpCfg);
      const good = !r.ok && m.expects.includes(r.blamed);
      const detail = r.ok ? "checker still passed" : `rejected (${r.blamed})`;
      (good ? pass : fail).push(
        `${spec} mutant ${m.name}: ${detail}${good ? "" : `  UNEXPECTED, wanted ${m.expects.join("|")}`}`,
      );
    }
    rmSync(tmp, { recursive: true, force: true });
  }
}

if (rustTracesDir) {
  runRustTraceDir(rustTracesDir);
}

for (const line of pass) console.log(`PASS ${line}`);
for (const line of fail) console.log(`FAIL ${line}`);
console.log(`\n${pass.length} checks passed, ${fail.length} unexpected results`);
process.exit(fail.length === 0 ? 0 : 1);
