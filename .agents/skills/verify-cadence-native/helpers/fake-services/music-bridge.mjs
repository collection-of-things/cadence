#!/usr/bin/env node
/**
 * Stands in for `music-bridge`: speaks its wire (see native/helpers/music-bridge/main.swift) and plays made-up songs in real
 * time, without Apple's Music app. The sound says its own place: its level grows evenly from the first moment of
 * a song to the last (`levelAt`), so whoever hears it knows where the song is.
 *
 * It takes as long as Music was seen to take in its own log (`TOOK`), and stands still, loses captures and
 * tells old news when it is asked to: one JSON object per line in $CADENCE_FAKE_MUSIC_SCRIPT, `{"stall":700}`.
 * What it was told is written to $CADENCE_FAKE_MUSIC_LOG, one JSON line per command.
 * With CADENCE_FAKE_MUSIC_STYLE=first it does as the first version of the helper did, for comparison.
 */
import { appendFileSync, existsSync, readFileSync } from "node:fs";
import { createInterface } from "node:readline";

const FIRST = process.env.CADENCE_FAKE_MUSIC_STYLE === "first";
const RATE = 44_100;
const STEP_MS = 10;
/** Medians from the log of Music on the Mac this was made on, in ms. `prepared` is a guess: it was never seen there. */
const TOOK = FIRST ? { song: 1540, seek: 205, resume: 47, prepared: 1540 } : { song: 1440, seek: 125, resume: 47, prepared: 150 };
/** A song begins with this much silence of its own. */
const LEAD_IN_MS = 400;
/** Every song is a little longer than the whole seconds Music first gives as its length. */
export const lengthOf = (song) => (30 + ((Number(song) - 1_000_000) % 5)) * 1000 + 480;
export const levelAt = (ms) => 0.05 + (0.9 * ms) / 40_000;

const log = (entry) => process.env.CADENCE_FAKE_MUSIC_LOG && appendFileSync(process.env.CADENCE_FAKE_MUSIC_LOG, `${JSON.stringify({ at: Date.now(), ...entry })}\n`);

let song = null; // { id, at }: the song and the place in it
let successor = "";
let session = 0;
let frames = 0;
let playing = false;
let last = performance.now();
let ticks = 0;
let turn = 0;
/** For how many ms Music stands still, and whether anything is captured meanwhile. */
let stall = { ms: 0, silent: true };
let lost = 0;
/** The first version counted from the first sound it heard. */
let counted = { frame: 0, ms: 0 };
let heardAny = false;

function frame(kind, payload) {
  const head = Buffer.alloc(5);
  head.write(kind, "latin1");
  head.writeUInt32LE(payload.length, 1);
  process.stdout.write(Buffer.concat([head, payload]));
}
const event = (ev, fields = {}) => frame("J", Buffer.from(JSON.stringify({ ev, ...fields })));
const place = (at, positionMs, still = false, of = session) => FIRST || event("place", { session: of, frame: at, rate: RATE, positionMs, still });

/** `count` frames of the song from `from` on, or silence. */
function sound(count, from) {
  const out = Buffer.alloc(16 + count * 8);
  out.writeUInt32LE(session, 0);
  out.writeUInt32LE(RATE, 4);
  out.writeBigUInt64LE(BigInt(frames), 8);
  for (let i = 0; i < count; i += 1) {
    const ms = from + (i * 1000) / RATE;
    const level = from === null || ms < LEAD_IN_MS ? 0 : levelAt(ms);
    out.writeFloatLE(level, 16 + i * 8);
    out.writeFloatLE(level, 20 + i * 8);
  }
  frames += count;
  frame("A", out);
}
const framesOf = (ms) => Math.round((ms * RATE) / 1000);

let read = 0;
function script() {
  const path = process.env.CADENCE_FAKE_MUSIC_SCRIPT;
  if (!path || !existsSync(path)) return;
  const lines = readFileSync(path, "utf8").split("\n").filter(Boolean);
  for (const line of lines.slice(read)) {
    const said = JSON.parse(line);
    if (said.stall) stall = { ms: said.stall, silent: said.silent ?? true };
    if (said.lose) lost = said.lose;
    // Late news about what played before, and news of a pause that is over.
    if (said.stale) {
      event("place", { session: session - 1, frame: 0, rate: RATE, positionMs: 1000, still: true });
      event("paused", { session: session - 1 });
      event("ended", { session: session - 1 });
    }
  }
  read = lines.length;
}

let still = false;
setInterval(() => {
  const now = performance.now();
  const ms = now - last;
  last = now;
  script();
  if (!playing || !song) return;
  if (stall.ms > 0) {
    if (!still) place(frames, song.at, true);
    still = true;
    stall.ms -= ms;
    if (stall.silent) sound(framesOf(ms), null);
    return;
  }
  if (still) place(frames, song.at);
  still = false;
  if (lost > 0) {
    lost -= ms;
    song.at += ms;
    // The helper fills what the system dropped. Its first version did not notice.
    if (!FIRST) sound(framesOf(ms), null);
    return;
  }
  if (FIRST && !heardAny) {
    // It waited for a sound, and took that for the place it was asked to begin at.
    if (song.at + ms < LEAD_IN_MS) return void (song.at += ms);
    heardAny = true;
  }
  const count = framesOf(ms);
  sound(count, song.at);
  song.at += (count * 1000) / RATE;
  ticks += 1;
  if (ticks % 50 === 5) event("clock", { session, positionMs: counted.ms + ((frames - counted.frame) * 1000) / RATE, frame: frames, rate: RATE, exactBits: 16 });
  if (song.at < lengthOf(song.id)) return;
  if (successor) {
    const over = song.at - lengthOf(song.id);
    const rounded = lengthOf(song.id) % 1000;
    song = { id: successor, at: over };
    successor = "";
    // Its first version went by the length in whole seconds.
    const at = frames - framesOf(over + (FIRST ? rounded : 0));
    counted = { frame: at, ms: 0 };
    event("next", { session, frame: at, rate: RATE, positionMs: 0, durationMs: lengthOf(song.id) });
  } else {
    playing = false;
    event("ended", { session });
  }
}, STEP_MS);

/** Begins a session's sound after `ms`, unless something newer is asked first. */
function begin(ms, next, to) {
  turn += 1;
  const mine = turn;
  playing = false;
  stall.ms = 0;
  still = false;
  return new Promise((done) => {
    setTimeout(() => {
      if (mine === turn) {
        to();
        [session, frames, last, heardAny] = [next, 0, performance.now(), song.at >= LEAD_IN_MS];
        counted = { frame: 0, ms: song.at };
        place(0, song.at);
      }
      done(mine === turn);
    }, ms);
  });
}

const commands = {
  async play({ song: id, positionMs, session: next }) {
    const ready = id === successor;
    successor = "";
    const mine = await begin(ready ? TOOK.prepared : TOOK.song, next, () => {
      song = { id, at: positionMs };
      playing = true;
    });
    return mine ? { durationMs: lengthOf(id) } : { error: "overtaken", code: "overtaken" };
  },
  pause() {
    turn += 1;
    playing = false;
  },
  async resume() {
    turn += 1;
    const mine = turn;
    setTimeout(() => {
      if (mine === turn && song) [playing, last] = [true, performance.now()];
    }, TOOK.resume);
  },
  async seek({ positionMs, session: next }) {
    if (!song) return;
    const goesOn = playing || seeking;
    seeking = goesOn;
    const answered = begin(TOOK.seek, next, () => {
      song.at = positionMs;
      playing = goesOn;
      seeking = false;
    });
    if (FIRST) await answered;
  },
  successor: ({ song: id }) => void (successor = id),
  stop() {
    turn += 1;
    [song, playing, successor] = [null, false, ""];
  },
  release: () => commands.stop(),
};
let seeking = false;
const lines = createInterface({ input: process.stdin });
lines.on("line", async (line) => {
  const { id, cmd, ...args } = JSON.parse(line);
  log({ cmd, ...args, pid: process.pid });
  if (cmd === "play") event("output", { rate: RATE, wireless: false });
  const said = await commands[cmd]?.(args);
  setTimeout(() => event("reply", { id, ...said }), 5);
});
lines.on("close", () => {
  log({ cmd: "quit" });
  process.exit(0);
});
