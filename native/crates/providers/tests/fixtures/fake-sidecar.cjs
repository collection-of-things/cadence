/**
 * Scripted stand-in for the Electron sidecar, driven by the Rust host tests.
 * Speaks the same newline-delimited JSON protocol; test hooks:
 *   - params.hang: never answer (timeout tests)
 *   - params.delayMs: answer after a delay (concurrency tests)
 *   - method "die": exit(1) without answering (crash tests)
 *   - method "emit": write an event line, answer null
 *   - method "emitThenDie": write an event line, then exit without answering
 *   - env FAKE_SIDECAR_OPEN_SIGNIN=1: host.status reports openSignIn true
 *   - env FAKE_SIDECAR_CRASH_AFTER=N: exit(1) after answering N requests
 */
const readline = require("node:readline");

const write = (obj) => process.stdout.write(JSON.stringify(obj) + "\n");
let answered = 0;
const crashAfter = Number(process.env.FAKE_SIDECAR_CRASH_AFTER || "0");

function capabilities(route) {
  return {
    route,
    state: "ready",
    playback: {
      engine: "provider-engine",
      canPlay: true,
      canPause: true,
      canSeek: true,
      canNextPrevious: true,
      gapless: "unknown",
      exclusiveOutput: "no",
    },
    audio: { pcmAccess: "unknown", eq: "unknown", replayGain: "no" },
    visuals: { kind: "ambient" },
    canSignOut: false,
    notes: [],
  };
}

function hit(trackId) {
  return {
    id: trackId,
    route: "apple-musickit",
    provider: "apple",
    title: "Fixture Song",
    artists: [{ name: "Fixture Artist" }],
    durationMs: 201000,
    source: { kind: "provider", providerItemId: "fixture.1" },
    availability: "available",
  };
}

function respond(id, value) {
  write({ id, value: value === undefined ? null : value });
  answered += 1;
  if (crashAfter > 0 && answered >= crashAfter) process.exit(1);
}

const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", (line) => {
  if (!line.trim()) return;
  let req;
  try {
    req = JSON.parse(line);
  } catch {
    return;
  }
  const { id, method } = req;
  const route = req.route;
  const params = req.params || {};

  if (method === "die") process.exit(1);
  if (method === "emit") {
    write({ event: { route, data: params.data } });
    respond(id, null);
    return;
  }
  if (method === "emitThenDie") {
    write({ event: { route, data: params.data } });
    process.exit(1);
  }
  if (params.hang) return;

  const answer = () => {
    switch (method) {
      case "host.status":
        respond(id, {
          openSignIn: process.env.FAKE_SIDECAR_OPEN_SIGNIN === "1",
          windowCount: 0,
          visibleWindowCount: 0,
        });
        return;
      case "host.memory":
        respond(id, { unit: "bytes", totalWorkingSetBytes: 42424242 });
        return;
      case "capabilities":
        respond(id, capabilities(route));
        return;
      case "search":
        respond(id, [hit(`${route}:fixture.1`)]);
        return;
      case "catalog":
        respond(id, { sections: [], echoedKind: params.request && params.request.kind });
        return;
      case "prefetch":
        respond(id, true);
        return;
      case "prepare":
      case "play":
      case "pause":
      case "resume":
      case "stop":
      case "seek":
      case "setVolume":
      case "clearPrefetch":
      case "releaseIdle":
      case "setFidelityMode":
      case "setReplayGain":
      case "setEq":
      case "signIn":
      case "signOut":
      case "dispose":
        respond(id, null);
        return;
      default:
        write({ id, error: { message: `unknown sidecar method "${method}"`, retriable: false } });
    }
  };
  if (typeof params.delayMs === "number") setTimeout(answer, params.delayMs);
  else answer();
});
rl.on("close", () => process.exit(0));
