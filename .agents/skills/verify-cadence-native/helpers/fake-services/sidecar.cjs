/**
 * Cadence's real sidecar, talking to a YouTube Music and an Apple Music that live in this folder.
 * Everything above the network is the shipped code: the adapters, their hidden pages, the sign-in
 * window, cookies.
 *
 * Nothing leaves this machine and no window appears on screen: windows are told they are shown.
 * A flow steers it through a small HTTP server whose port is written to `fake-services.json` in the
 * profile; `App.fake` in app.mjs is the other end. `CADENCE_FAKE` says how it starts:
 * `{"accounts":{"apple":"ada","youtube":"ada"},"slow":true}`. With `"drums":true` both services'
 * songs and YouTube Music's ads are the drums of beat-song.mjs instead of silence. With
 * `"recorded":["stronger"]` as well, Apple's page hears its songs as the real one heard those: see
 * apple-heard.json, which holds how loud each of 48 bands was, and no sound. `"rate":96000` is what
 * the Mac plays at on Apple's page, 48000 if not given, whatever this one is set to. With `"analysis":true` Apple knows where its songs' beats lie.
 */

const { app, BrowserWindow, session } = require("electron");
const { readFileSync, writeFileSync } = require("node:fs");
const { createServer } = require("node:http");
const { join } = require("node:path");
const { reply, redesigned, song } = require("./youtube.cjs");
const apple = require("./apple.cjs");

const HOME = "https://music.youtube.com/";
const COOKIES = ["SAPISID", "__Secure-3PAPISID", "LOGIN_INFO"];
const APPLE = "https://music.apple.com/";
const playerPage = readFileSync(join(__dirname, "youtube.html"), "utf8");
const applePage = readFileSync(join(__dirname, "apple.html"), "utf8");
const start = JSON.parse(process.env.CADENCE_FAKE ?? "{}");
const recorded = (start.recorded ?? []).map((name) => require("./apple-heard.json")[name]);
const state = { expired: false, faults: [], calls: [], hides: 0, added: {}, pace: start.slow ? 1 : 0 };

/**
 * How long the real services took, in milliseconds, measured signed out on 2026-12-23 from a home
 * connection. `preflight` is the extra trip a browser page makes before it may ask Apple's API.
 */
const TOOK = {
  apple: { page: 400, script: 180, setUp: 420, preflight: 250, api: 340, perKilobyte: 0.35 },
  youtube: { page: 330, api: 330, perKilobyte: 0.35 },
};
const wait = (ms) => (state.pace > 0 && ms > 0 ? new Promise((done) => setTimeout(done, ms * state.pace)) : undefined);
/** Answers after as long as the service would have taken to send this much. */
async function sent(value, took, extra = 0) {
  const body = JSON.stringify(value);
  await wait(took.api + extra + (body.length / 1024) * took.perKilobyte);
  return new Response(body, { headers: { "content-type": "application/json", "access-control-allow-origin": "*" } });
}

// Electron would fetch Widevine for every profile, and leave 6 MB in the temporary folder each time.
app.commandLine.appendSwitch("disable-component-update");

// Windows that only think they are on screen.
const shown = new WeakSet();
BrowserWindow.prototype.show = function show() {
  shown.add(this);
  this.emit("show");
};
BrowserWindow.prototype.hide = function hide() {
  if (shown.delete(this)) this.emit("hide");
};
BrowserWindow.prototype.isVisible = function isVisible() {
  return shown.has(this);
};
BrowserWindow.prototype.focus = function focus() {};
app.hide = () => {
  state.hides++;
};
app.focus = () => {};

const partition = () => session.fromPartition("persist:provider-youtube");
const windows = () => BrowserWindow.getAllWindows().filter((win) => !win.isDestroyed());
const isGoogle = (win) => win.webContents.getURL().startsWith("https://accounts.google.com/");
const signInWindow = () => windows().find(isGoogle);
/** The app says it waits for a sign-in before the window has Google's page in it. */
async function loadedSignIn() {
  for (let i = 0; !signInWindow() && i < 200; i++) await new Promise((done) => setTimeout(done, 25));
  return signInWindow();
}
const playbackView = () => windows().find((win) => !isGoogle(win) && win.webContents.getURL().startsWith(HOME));

const appleView = () => windows().find((win) => win.webContents.getURL().startsWith(APPLE));

async function signedIn() {
  return !state.expired && (await partition().cookies.get({ url: HOME, name: "SAPISID" })).length > 0;
}

const tomorrow = () => Date.now() / 1000 + 86_400;
async function setAccount(who = "ada") {
  state.expired = false;
  for (const name of COOKIES) {
    await partition().cookies.set({ url: HOME, domain: ".youtube.com", name, value: `fake-${who}`, secure: true, expirationDate: tomorrow() });
  }
}

const applePartition = () => session.fromPartition("persist:provider-apple");
async function appleAccount() {
  const [token] = await applePartition().cookies.get({ url: APPLE, name: "media-user-token" });
  return token ? token.value.replace("fake-", "") : null;
}
const setAppleAccount = (who = "ada") =>
  applePartition().cookies.set({ url: APPLE, domain: ".music.apple.com", name: "media-user-token", value: `fake-${who}`, secure: true, expirationDate: tomorrow() });

/** Longer than any check watches one. */
const AD_SECONDS = 60;

/** A quiet mono WAV of the song's length. */
function audio(seconds) {
  const rate = 8000;
  const data = Buffer.alloc(rate * seconds, 128);
  const head = Buffer.alloc(44);
  head.write("RIFF", 0);
  head.writeUInt32LE(36 + data.length, 4);
  head.write("WAVEfmt ", 8);
  head.writeUInt32LE(16, 16);
  head.writeUInt16LE(1, 20);
  head.writeUInt16LE(1, 22);
  head.writeUInt32LE(rate, 24);
  head.writeUInt32LE(rate, 28);
  head.writeUInt16LE(1, 32);
  head.writeUInt16LE(8, 34);
  head.write("data", 36);
  head.writeUInt32LE(data.length, 40);
  return Buffer.concat([head, data]);
}

let drums;
/** One recording for all: it takes a moment to make, and a page asks for it many times. */
async function drumming(seconds = 60) {
  const { drumSong, cutTo } = await import("../beat-song.mjs");
  drums ??= drumSong(60);
  return seconds < 60 ? cutTo(drums, seconds) : drums;
}

/** What Apple has worked out about the nth song: beats some 50 ms before they are heard, as its own are. */
async function analysis(n) {
  const { BPM, FIRST_BEAT_MS } = await import("../beat-song.mjs");
  const song = recorded.length ? recorded[n % recorded.length] : { everyMs: 60_000 / BPM, beatMs: FIRST_BEAT_MS };
  if (!song.everyMs) return null;
  const beats = Array.from({ length: Math.floor(30_000 / song.everyMs) }, (_, i) => Math.max(0, Math.round(song.beatMs - 50 + i * song.everyMs)));
  return {
    id: String(n),
    type: "audio-analysis",
    attributes: {
      bpm: { main: Math.floor(60_000 / song.everyMs) },
      beats: { beatsInMilliseconds: beats, barsInMilliseconds: beats.filter((_, i) => i % 4 === 0) },
      energy: { main: 0.6 },
      danceability: { main: 0.6 },
    },
  };
}

/** The next reply that a flow asked to go wrong, if it is this one. */
function faultFor(call) {
  state.calls.push(call);
  const at = state.faults.findIndex((f) => call.includes(f.match));
  return at >= 0 ? state.faults.splice(at, 1)[0].as : null;
}

async function answerApple(request) {
  const url = new URL(request.url);
  const account = await appleAccount();
  if (url.hostname === "music.apple.com") {
    if (/^\/fake-song\/[^/]+\/sound$/.test(url.pathname)) {
      return new Response(await drumming(apple.lengthOf(url.pathname.split("/")[2])), { headers: { "content-type": "audio/wav" } });
    }
    if (url.pathname.startsWith("/fake-song/")) return Response.json({ seconds: apple.lengthOf(url.pathname) });
    await wait(TOOK.apple.page);
    const kit = [TOOK.apple.script, TOOK.apple.setUp].map((ms) => ms * state.pace);
    return html(applePage.replace("%ACCOUNT%", JSON.stringify(account && `fake-${account}`)).replace("%KIT_MS%", JSON.stringify(kit)).replace("%SOUNDS%", String(Boolean(start.drums))).replace("%RECORDED%", () => JSON.stringify(recorded)).replace("%RATE%", String(start.rate ?? 48_000)));
  }
  if (url.hostname !== "amp-api.music.apple.com") return new Response(null, { status: 404 });
  const cors = { "access-control-allow-origin": "*", "access-control-allow-headers": "*", "access-control-allow-methods": "*" };
  if (request.method === "OPTIONS") return new Response(null, { headers: cors });
  const fault = faultFor(`apple ${request.method} ${decodeURIComponent(url.pathname + url.search)}`);
  if (fault === "offline") return Response.error();
  if (fault === "busy") return new Response("{}", { status: 503, headers: cors });
  if (request.method === "POST") {
    for (const kind of ["songs", "albums", "playlists"]) {
      const ids = url.searchParams.get(`ids[${kind}]`);
      if (ids) (state.added[kind] ??= []).unshift(...ids.split(","));
    }
    return new Response(null, { status: 202, headers: cors });
  }
  const sung = start.words && /\/songs\/\d+\/(?:syllable-)?lyrics$/.test(url.pathname);
  const said = sung ? apple.lyrics() : apple.reply(url, request.headers.get("media-user-token") === null ? null : account, state.added);
  const [asked] = /\/songs\/\d+$/.test(url.pathname) && url.searchParams.get("include") === "audio-analysis" ? (said.data ?? []) : [];
  if (asked && start.analysis) asked.relationships["audio-analysis"] = { data: [await analysis(Number(asked.id) - 1_000_000)].filter(Boolean) };
  // A page asks for leave first; the partition's own requests don't.
  const preflight = request.headers.get("origin") === null ? 0 : TOOK.apple.preflight;
  if (said === apple.NOT_FOUND || said === apple.NOT_ALLOWED) {
    await wait(TOOK.apple.api + preflight);
    return new Response("{}", { status: said === apple.NOT_FOUND ? 404 : 403, headers: cors });
  }
  return sent(said, TOOK.apple, preflight);
}

const html = (body) => new Response(body, { headers: { "content-type": "text/html; charset=utf-8" } });

async function answer(request) {
  const url = new URL(request.url);
  if (url.hostname === "accounts.google.com") return html("<!doctype html><title>Sign in</title><h1>Sign in</h1>");
  if (url.hostname === "www.youtube.com" && url.pathname === "/signin") {
    return new Response(null, { status: 302, headers: { location: url.searchParams.get("next") } });
  }
  if (url.hostname !== "music.youtube.com") return new Response(null, { status: 404 });
  if (url.pathname.startsWith("/fake-audio/")) {
    const id = url.pathname.slice("/fake-audio/".length, -".wav".length);
    const wav = start.drums ? await drumming() : audio(id === "ad" ? AD_SECONDS : song(Number(id.replace("fake", "")) || 0).seconds);
    // Without ranges, Chromium takes every seek to the start.
    const from = Number(/^bytes=(\d+)-/.exec(request.headers.get("range") ?? "")?.[1] ?? 0);
    const headers = {
      "content-type": "audio/wav",
      "accept-ranges": "bytes",
      "content-range": `bytes ${from}-${wav.length - 1}/${wav.length}`,
      "content-length": String(wav.length - from),
    };
    return new Response(wav.subarray(from), { status: 206, headers });
  }
  if (!url.pathname.startsWith("/youtubei/v1/")) {
    await wait(TOOK.youtube.page);
    return html(playerPage.replace("%SIGNED_IN%", String(await signedIn())));
  }

  const endpoint = url.pathname.slice("/youtubei/v1/".length);
  const body = await request.json();
  const what = body.browseId ?? body.query ?? (body.continuation ? "continuation" : (body.target?.playlistId ?? body.target?.videoId ?? body.videoId));
  const as = faultFor(`${endpoint} ${what}`);
  if (as === "offline") return Response.error();
  if (as === "busy") return new Response("{}", { status: 503 });
  const said = reply(endpoint, body, await signedIn());
  return sent(as === "redesign" ? redesigned(said) : said, TOOK.youtube);
}

const commands = {
  /** The listener gives Google their password. */
  async signIn() {
    const win = await loadedSignIn();
    if (!win) return { error: "no sign-in window" };
    await setAccount();
    const back = new URL(win.webContents.getURL()).searchParams.get("continue");
    void win.loadURL(back).catch(() => {});
    return {};
  },
  async closeSignIn() {
    const win = await loadedSignIn();
    win?.close();
    return win ? {} : { error: "no sign-in window" };
  },
  async signedInAlready({ service = "youtube", who } = {}) {
    await (service === "apple" ? setAppleAccount(who) : setAccount(who));
    return {};
  },
  /** How slowly everything answers from now on: 1 is as the real services do, 0 at once. */
  async pace({ pace }) {
    state.pace = pace;
    return {};
  },
  /** The account's session ends on YouTube's side; its cookies stay. */
  async expire() {
    state.expired = true;
    return {};
  },
  /** Puts an ad before the rest of the song, or ends it. `next` puts one before every song from now on. */
  async ad({ on, next }) {
    const run = [];
    if (next !== undefined) run.push(`window.adFirst = ${Boolean(next)}`);
    if (on !== undefined) run.push(`setAd(${Boolean(on)})`);
    await playbackView().webContents.executeJavaScript(`${run.join(";")};0`);
    return {};
  },
  /** What Apple's player does with its next seeks, or with every one: see apple.html. */
  async seeks({ next = [], every = null }) {
    await appleView().webContents.executeJavaScript(`window.nextSeeks = ${JSON.stringify(next)}; window.everySeek = ${JSON.stringify(every)};0`);
    return {};
  },
  /** Where in its song Apple's player is, from 0 to 1, and how loud: 0 is silence. */
  async applePlayer() {
    const ask = "(({ currentPlaybackTime: at, currentPlaybackDuration: length, volume }) => ({ place: at / length, volume }))(MusicKit.getInstance())";
    return appleView().webContents.executeJavaScript(ask);
  },
  async fault({ match, as }) {
    state.faults.push({ match, as });
    return {};
  },
  async state() {
    const view = playbackView();
    return {
      signIn: signInWindow() ? { title: signInWindow().getTitle(), visible: signInWindow().isVisible() } : null,
      windows: windows().map((win) => ({ url: win.webContents.getURL(), visible: win.isVisible() })),
      view: view ? { id: view.id, visible: view.isVisible() } : null,
      cookies: (await partition().cookies.get({ url: HOME })).map((cookie) => cookie.name),
      calls: state.calls,
      hides: state.hides,
    };
  },
};

// The sidecar must not look at the cookies before they are there.
const ready = app.whenReady().then(async () => {
  for (const [ses, reply] of [[partition(), answer], [applePartition(), answerApple]]) {
    ses.protocol.handle("https", (request) => reply(request).catch((e) => new Response(String(e), { status: 500 })));
  }
  if (start.accounts?.youtube) await setAccount(start.accounts.youtube);
  if (start.accounts?.apple) await setAppleAccount(start.accounts.apple);
  const server = createServer((req, res) => {
    let body = "";
    req.on("data", (chunk) => (body += chunk));
    req.on("end", async () => {
      const command = commands[req.url.slice(1)];
      const said = command ? await command(JSON.parse(body || "{}")).catch((e) => ({ error: String(e) })) : { error: `no command ${req.url}` };
      res.end(JSON.stringify(said));
    });
  });
  server.listen(0, "127.0.0.1", () => {
    writeFileSync(join(app.getPath("userData"), "fake-services.json"), JSON.stringify({ port: server.address().port }));
  });
});

app.whenReady = () => ready;

require(process.env.CADENCE_FAKE_SIDECAR ?? "../../../../../apps/desktop/dist/sidecar.cjs");
