/**
 * The verification flows. Each runs against its own app; `runner.mjs` runs them side by side.
 *
 * Wait for the state a step should lead to (`until`, `holds`), never for a fixed time. Prefer the
 * generic checks in `ui-checks.mjs` and the sweeps in `labels` and `overlays` to a check for one bug.
 */

import { execFileSync, spawn } from "node:child_process";
import { createServer } from "node:http";
import { appendFileSync, copyFileSync, cpSync, existsSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";
import { BPM, beatAt, drumSong, isMissing, offBeatMs, stillSong } from "./beat-song.mjs";
import { sleep } from "./client.mjs";
import { cards, current, isPlayButton, openService, paused, playing, trackRows } from "./app.mjs";
import { colourful, contrasts, differing, readPng, typical } from "./pixels.mjs";
import { runAll } from "./runner.mjs";
import { REPO_ROOT } from "./session.mjs";
import { audioFiles, holdStart } from "./slow-song.mjs";
import { clashingTooltips, croppedText, isInside, reachesThrough } from "./ui-checks.mjs";

const has = (pattern) => (tree) => Boolean(tree.byName(pattern));
const toasts = (tree) => tree.elements.filter((e) => e.text && e.path.includes("toast-")).map((e) => e.text).join(" ");
const list = (problems, max = 4) =>
  problems.length === 0 ? "" : `${problems.slice(0, max).join("; ")}${problems.length > max ? ` (+${problems.length - max} more)` : ""}`;

/** Hit the actual label inside the parent control. Opening the parent or starting a song fails. */
async function followCredit(t, app, check, within, key, destination) {
  const before = await app.settled();
  const link = before.elements.find((e) => e.path.includes(within) && e.key === key);
  const name = link && before.nodes.find((n) => n.key === key && n.name === link.label && n.role === "link")?.name;
  if (!name) {
    t.check(check, false, `missing named link ${within}/${key}`);
    return false;
  }
  const [x, y, w, h] = link.rect;
  await app.hover([x + w / 2, y + h / 2]);
  await app.click([x + w / 2, y + h / 2]);
  const landed = await app.holds((s) => s.heading() === name && s.byKey(destination), 8000);
  const after = await app.settled();
  const unchanged = current(before) === current(after) && playing(before) === playing(after);
  t.check(check, landed && unchanged && !after.byKey("npf-back"), `${name} → ${after.heading()}, playback unchanged=${unchanged}`);
  return landed;
}

// --- The player bar ----------------------------------------------------------

async function playerBar(t) {
  await t.app({ size: "1280x520" }, async (app) => {
    await app.play(0, { pause: true });

    // Song rows run under the bar at this height.
    const through = await reachesThrough(app, "docked-playerbar");
    t.check("bar-blocks-what-is-behind", through.length === 0, list(through));

    const wanted = {
      "art-slot": "Now playing",
      "docked-shuffle": "Shuffle",
      "docked-previous": "Previous",
      "docked-play": "Play",
      "docked-next": "Next",
      "docked-repeat": "Repeat: off",
      "docked-favourite": "Favourite",
      "docked-device-trigger": "Play on",
      "docked-mute": "Mute (M)",
      "docked-lyrics": "Lyrics (L)",
      "docked-queue": "Queue (Q)",
      "docked-fullscreen": "Full screen",
    };
    const bar = await app.tree();
    const wrong = Object.entries(wanted)
      .map(([key, label]) => [key, label, bar.elements.find((e) => e.key === key && e.path.includes("docked-bar"))?.help])
      .filter(([, label, help]) => help !== label)
      .map(([key, label, help]) => `${key} says "${help}", not "${label}"`);
    wrong.push(...clashingTooltips(bar).map((c) => `overlapping: ${c}`));
    t.check("bar-tooltips", wrong.length === 0, list(wrong));

    // Tooltips follow the state they describe.
    await app.click("docked-play");
    await app.click("docked-repeat");
    const follows = await app.holds(
      (x) => x.element("docked-play")?.help === "Pause" && x.element("docked-repeat")?.help === "Repeat: all",
    );
    t.check("bar-tooltips-follow-state", follows);
    await app.click("docked-play");
    await app.until("playback to pause", paused);

    await seekLabel(t, app);
    await volumeLabel(t, app);
    await followCredit(t, app, "player-artist", "docked-bar", "credit-artist-0", "artist-play");
    await followCredit(t, app, "player-album", "docked-bar", "credit-album", "album-pin");
  });
  await playerStyles(t);
}

const PLAYER_STYLES = ["capsule", "islands", "classic", "slim", "pocket", "trail"];
const PLAYER_CONTROLS = [
  "shuffle", "previous", "play", "next", "repeat", "seek", "elapsed", "remaining", "favourite",
  "device-trigger", "mute", "volume", "lyrics", "queue", "fullscreen",
];

/** Every player style, chosen in Settings, reaches every control: on the bar, or on its More card. */
async function playerStyles(t) {
  const userData = t.tmp("player-styles");
  await t.app({ userData, size: "1280x800" }, async (app) => {
    await app.play(0, { pause: true });
    await app.click("topbar-settings");
    await app.click("set-nav-Appearance");
    // What is there, not how it moves.
    await app.call("window.appearance", { reduceMotion: true, awaitFrame: true });
    const problems = [];
    for (const style of PLAYER_STYLES) {
      await app.reveal(`player-style-${style}`);
      await app.click(`player-style-${style}`);
      if (!(await app.holds((s) => s.element(`player-${style}`) && s.byKey(`player-style-${style}`)?.states?.includes("checked")))) {
        problems.push(`${style} is not on after a click`);
        continue;
      }
      for (const [width, height] of [[1280, 800], [820, 640]]) {
        await app.resize(width, height);
        const tree = await app.settled();
        const there = new Set(tree.elements.filter((e) => e.key && isInside(e, "docked-playerbar")).map((e) => e.key));
        if (![...there].some((key) => key.startsWith("docked-open-"))) problems.push(`${style} at ${width}: no way to Now Playing`);
        if (there.has("docked-more")) {
          await app.click("docked-more");
          await app.until("the More card", (s) => s.element("docked-more-card"));
          for (const e of (await app.settled()).elements) if (e.key && isInside(e, "docked-more-card")) there.add(e.key);
          await app.key("Escape");
          await app.until("the More card to close", (s) => !s.element("docked-more-card"));
        }
        const missing = PLAYER_CONTROLS.filter((name) => !there.has(`docked-${name}`));
        if (missing.length) problems.push(`${style} at ${width} has no ${missing.join(", ")}`);
      }
      await app.resize(1280, 800);
    }
    t.check("player-styles-reach-everything", problems.length === 0, list(problems));
  });
  await t.app({ userData, music: null }, async (app) => {
    t.check("player-style-kept", await app.holds((s) => s.element(`player-${PLAYER_STYLES.at(-1)}`)));
  });
}

const seconds = (clock) => clock.split(":").reduce((total, part) => total * 60 + Math.abs(Number(part.replace("−", "-"))), 0);

async function seekLabel(t, app) {
  const rest = await app.tree();
  const [x, y, w, h] = rest.element("docked-seek-hover").rect;
  const rowTime = rest.elements.find((e) => e.path.includes("songs-rows") && /^\d+:\d\d$/.test(e.text ?? ""))?.text;
  const length = seconds(rowTime);
  const problems = [];
  for (const f of [0.01, 0.15, 0.3, 0.5, 0.75, 0.97]) {
    await app.hover([x + w * f, y + h / 2]);
    const tree = await app.tree();
    const label = tree.element("seek-tip-text");
    const pill = tree.element("seek-tip");
    const at = `at ${Math.round(f * 100)}%`;
    if (!label?.text || !(pill.opacity > 0.9)) {
      problems.push(`${at} shows no label`);
      continue;
    }
    if (Math.abs(seconds(label.text) - length * f) > 1) problems.push(`${at} of ${rowTime} says ${label.text}`);
    const middle = pill.rect[0] + pill.rect[2] / 2;
    if (Math.abs(middle - (x + w * f)) > 1.5) problems.push(`${at} is ${(middle - x - w * f).toFixed(1)}px off the pointer`);
    if (pill.rect[1] + pill.rect[3] > y) problems.push(`${at} covers the track`);
    problems.push(...croppedText(tree).filter((c) => c.startsWith("seek")).map((c) => `${at} cut off: ${c}`));
  }
  await t.checkLive(app, "seek-label", problems.length === 0, list(problems));

  const part = (tree, key) => tree.element(key)?.opacity ?? 0;
  const thick = await app.holds((s) => part(s, "playback-track-7") > 0.9 && part(s, "playback-knob") > 0.9, 1500);
  await app.hover([x + w / 2, y - 120]);
  const calm = await app.holds((s) => part(s, "playback-track-7") < 0.1 && part(s, "playback-knob") < 0.1 && part(s, "seek-tip") < 0.1, 1500);
  t.check("seek-hover-look", thick && calm, `thicker with knob=${thick} back to rest=${calm}`);
}

async function volumeLabel(t, app) {
  const [x, y, w, h] = (await app.tree()).element("docked-volume").rect;
  const mid = y + h / 2;
  const problems = [];
  await app.input([{ type: "move", x: x + 10, y: mid }, { type: "down", x: x + 10, y: mid }]);
  for (const f of [0.05, 0.2, 0.5, 0.87, 1]) {
    const px = x + w * f;
    await app.input({ type: "move", x: px, y: mid });
    const want = String(Math.round(f * 100));
    const settled = await app.holds((s) => {
      const pill = s.element("tip");
      return pill?.opacity > 0.9 && Math.abs(Number(s.element("tip-text")?.text) - want) <= 1 && Math.abs(pill.rect[0] + pill.rect[2] / 2 - px) <= 1.5;
    }, 1500);
    const tree = await app.tree();
    if (!settled) problems.push(`at ${want}% says "${tree.element("tip-text")?.text}" at ${tree.element("tip")?.rect}`);
    const [pill, text] = [tree.element("tip")?.rect, tree.element("tip-text")?.rect];
    if (pill && text) {
      const off = [0, 1].map((i) => text[i] + text[i + 2] / 2 - pill[i] - pill[i + 2] / 2);
      if (off.some((v) => Math.abs(v) > 0.75)) problems.push(`"${want}" sits ${off.map((v) => v.toFixed(1)).join(",")}px off centre`);
    }
    problems.push(...croppedText(tree).filter((c) => c.startsWith("tip")).map((c) => `cut off: ${c}`));
  }
  await app.input({ type: "up", x: x + w, y: mid });
  if (!(await app.holds((s) => s.element("tip").opacity < 0.1, 1500))) problems.push("stays after release");
  await t.checkLive(app, "volume-label", problems.length === 0, list(problems));
}

// --- Everything that floats ---------------------------------------------------

async function overlays(t) {
  const blocks = async (app, id, key, opts) => {
    const problems = await reachesThrough(app, key, opts);
    t.check(id, problems.length === 0, list(problems));
  };

  // Under 1001 points the side panel floats over the page.
  await t.app({ size: "960x560", fake: {} }, async (app) => {
    await app.play(0, { pause: true });
    await app.key("q");
    await app.until("the floating panel", (s) => s.element("side-panel-float")?.opacity > 0.9);
    await blocks(app, "side-panel-blocks-what-is-behind", "side-panel-float");
    await app.key("Escape");
    await app.until("the panel to close", (s) => !s.element("side-panel-float"));

    // Only a streaming service has the search panel; the made-up one puts cards behind it offline.
    await app.service("youtube");
    await app.until("the songs of its home page", (s) => trackRows(s).length >= 8, 15_000);
    await app.input({ type: "wheel", x: 600, y: 300, dx: 0, dy: -200 });
    await app.click("catalog-search-input");
    await app.until("the search panel", (s) => s.element("catalog-search-pop")?.opacity > 0.9);
    await blocks(app, "search-panel-blocks-what-is-behind", "catalog-search-pop");
  });
}

// --- Every label on every page --------------------------------------------------

async function labels(t) {
  const found = { cropped: new Set(), clashing: new Set() };
  await Promise.all([localLabels(t, found), youtubeLabels(t, found)]);
  t.check("no-text-cut-off", found.cropped.size === 0, list([...found.cropped], 12));
  t.check("no-clashing-tooltips", found.clashing.size === 0, list([...found.clashing], 12));
}

/** Opens each page at three window sizes and collects what is wrong with its labels. */
async function sweepLabels(app, pages, { cropped, clashing }) {
  for (const [page, [open, isOpen]] of Object.entries(pages)) {
    await open();
    await app.until(`${page} to open`, isOpen);
    for (const size of [[1280, 820], [1000, 700], [720, 520]]) {
      await app.resize(...size);
      const tree = await app.settled();
      for (const c of croppedText(tree)) cropped.add(`${page} ${size.join("x")}: ${c}`);
      for (const c of clashingTooltips(tree)) clashing.add(`${page} ${size.join("x")}: ${c}`);
    }
    await app.resize(1280, 820);
  }
}

async function youtubeLabels(t, found) {
  await t.app({ fake: {} }, async (app) => {
    await app.call("window.appearance", { reduceMotion: true, awaitFrame: true });
    await app.service("youtube");
    const pages = {
      "youtube signed out": [() => app.page("songs"), (s) => Boolean(s.byKey("sidebar-signin")) && has(/Sign in/)(s)],
      "youtube home": [async () => { await app.signedInToYouTube(); await app.page("home"); }, (s) => s.heading() === "Home" && cards(s).length > 1],
      "youtube albums": [() => app.page("albums"), (s) => has("30 albums")(s)],
      "youtube long playlist": [() => app.click("side-row-playlist-PLfake-focus"), (s) => /^Focus/.test(s.heading() ?? "") && Boolean(s.byKey(/^detail-row-0-/))],
      "youtube empty playlist": [() => app.click("side-row-playlist-PLfake-empty"), (s) => s.heading() === "Nothing Here Yet"],
      "services menu": [() => app.click("side-switcher"), (s) => Boolean(s.byKey("switch-local"))],
    };
    await sweepLabels(app, pages, found);
  });
}

async function localLabels(t, found) {
  await t.app({}, async (app) => {
    await app.play(0, { pause: true });
    await app.call("window.appearance", { reduceMotion: true, awaitFrame: true });
    const openFirstCard = async (page) => {
      await app.page(page);
      await app.click((await app.until(`${page} cards`, (s) => s.heading()?.toLowerCase() === page && cards(s)[0])).key);
    };
    const heading = (name) => (s) => s.heading() === name;
    const keyed = (key) => (s) => Boolean(s.byKey(key));
    // How to open each page, and what shows that it did.
    const pages = {
      home: [() => app.page("home"), (s) => s.elements.some((e) => e.path.includes("page:Local:home"))],
      songs: [() => app.page("songs"), heading("Songs")],
      albums: [() => app.page("albums"), heading("Albums")],
      artists: [() => app.page("artists"), heading("Artists")],
      favourites: [() => app.page("favorites"), heading("Favourite Songs")],
      sources: [() => app.page("sources"), heading("Sources")],
      album: [() => openFirstCard("albums"), keyed("album-pin")],
      artist: [() => openFirstCard("artists"), (s) => /Vector Choir|Cadence Test/.test(s.heading() ?? "")],
      queue: [() => app.key("q"), keyed(/^q-row-/)],
      lyrics: [() => app.key("l"), keyed("panel-tab-lyrics")],
      settings: [() => app.click("topbar-settings"), (s) => s.nodes.some((n) => n.name === "About" && n.role === "button")],
      "now playing": [() => app.click({ label: "Open now playing" }), keyed("npf-sidebar")],
      "now playing queue": [() => app.key("q"), keyed(/^q-row-/)],
    };
    await sweepLabels(app, pages, found);
  });
}

// --- Navigation ------------------------------------------------------------------

async function navigate(t) {
  await t.app({ size: "1280x800", fake: {} }, async (app) => {
    await app.songs(2);
    await switcher(t, app);

    await app.local("artists");
    await app.page("songs");
    await app.click("topbar-back");
    const back = await app.holds((s) => s.heading() === "Artists");
    await app.click("topbar-forward");
    const forward = await app.holds((s) => s.heading() === "Songs");
    t.check("history-back-forward", back && forward, `back=${back} forward=${forward}`);

    const favourites = (s) => Boolean(s.byKey("side-row-favorites"));
    await app.click("side-section-head-Playlists");
    const closed = await app.holds((s) => !favourites(s));
    await app.click("side-section-head-Playlists");
    const reopened = await app.holds(favourites);
    t.check("sidebar-section-collapse", closed && reopened, `closed=${closed} reopened=${reopened}`);

    await app.resize(720, 520);
    const rail = await app.holds((s) => s.element("sidebar").rect[2] < 100);
    await app.resize(1280, 800);
    const wide = await app.holds((s) => s.element("sidebar").rect[2] >= 200);
    t.check("responsive-icon-rail", rail && wide, `rail=${rail} wide=${wide}`);

    await app.click("topbar-settings");
    const sections = ["Accounts", "Library", "Audio", "Player", "Appearance", "Phone", "About"];
    const about = (s) => s.nodes.some((n) => n.name === "About" && n.role === "button");
    const open = await app.holds((s) => about(s) && sections.every((name) => s.nodes.some((n) => n.name?.includes(name))));
    await app.click("topbar-back");
    const left = await app.holds((s) => !about(s));
    t.check("settings-open-sections-back", open && left, `open=${open} closed=${left}`);

    // Now Playing has its own drawer when the sidebar is collapsed.
    await app.play(0, { pause: true });
    const inNowPlaying = (s) => Boolean(s.byKey("npf-sidebar"));
    await app.click("topbar-sidebar");
    await app.click({ label: "Open now playing" });
    await app.until("Now Playing", inNowPlaying);
    await app.click("npf-sidebar");
    const row = await app
      .until("the drawer", (s) => s.elements.find((e) => e.key === "side-row-songs" && !e.inert && e.path.includes("npf")), 3000)
      .catch(() => null);
    if (row) await app.click([row.target[0] + row.target[2] / 2, row.target[1] + row.target[3] / 2]);
    const navigated = Boolean(row) && (await app.holds((s) => !inNowPlaying(s)));
    await app.click("topbar-sidebar");
    t.check("nowplaying-collapsed-sidebar-drawer", navigated, `drawer=${Boolean(row)} navigated=${navigated}`);

    // Escape closes the queue first, then Now Playing.
    await app.click({ label: "Open now playing" });
    await app.until("Now Playing", inNowPlaying);
    await app.key("q");
    const queue = (s) => s.nodes.some((n) => n.key?.startsWith("q-row-"));
    const queueOpen = await app.holds(queue);
    await app.key("Escape");
    const first = await app.holds((s) => !queue(s) && inNowPlaying(s));
    await app.key("Escape");
    const second = await app.holds((s) => !inNowPlaying(s));
    t.check("nowplaying-escape-stack", queueOpen && first && second, `queue=${queueOpen} first=${first} second=${second}`);

    // The button used last goes away with Now Playing. Focus may not slide onto something else: the
    // search field opens its panel as soon as it gets it.
    await app.click({ label: "Open now playing" });
    await app.until("Now Playing", inNowPlaying);
    await app.click("floating-repeat");
    const focused = (s) => s.elements.find((e) => e.focused)?.key ?? null;
    const used = await app.holds((s) => focused(s) === "floating-repeat");
    await app.key("Escape");
    await app.until("Now Playing to close", (s) => !inNowPlaying(s));
    const end = focused(await app.settled());
    t.check("nowplaying-escape-focus", used && (end === null || end.startsWith("docked-open-")), `focus went from floating-repeat (${used}) to ${end}`);

    // Space always plays or pauses, so Enter is how the keyboard presses a button.
    await app.click("side-row-songs");
    const at = [];
    for (let i = 0; i < 80 && !at.at(-1)?.startsWith("docked-open-"); i++) {
      await app.key("Tab");
      at.push(focused(await app.tree()) ?? "nothing");
    }
    await app.key("Enter");
    const opened = await app.holds(inNowPlaying);
    if (opened) await app.key("Escape");
    const after = focused(await app.settled());
    t.check("keyboard-enter-presses", opened && after === at.at(-1), `focused ${at.at(-1)}, Enter opened Now Playing=${opened}, Escape left focus on ${after}`);
  });
}

/** Choosing a music service: with the pointer, with the keyboard, and going back over it. */
async function switcher(t, app) {
  const button = (s) => s.byKey("side-switcher");
  const rows = (s) => s.nodes.filter((n) => n.role === "menuitemradio" || /^switch-/.test(n.key ?? ""));
  const onIt = (s) => s.elements.find((e) => e.focused)?.key;

  await app.click("side-switcher");
  const open = await app.until("the menu of services", (s) => rows(s).length >= 3 && s, 3000).catch(() => null);
  const names = open ? rows(open).map((n) => n.name) : [];
  const said = ["Apple Music, not signed in", "YouTube Music, not signed in", "Local Files, on this computer"].every((name) => names.includes(name));
  await app.click("switch-apple");
  const apple = await app.holds((s) => openService(s) === "Apple Music" && rows(s).length === 0 && Boolean(s.byKey("sidebar-signin")));
  t.check("switcher-pointer", said && apple, `rows=${names.join(" | ")} opened=${apple}`);

  // The menu opens on the service in use, so one arrow and Enter is the next one. Afterwards the
  // keyboard is back on the button.
  await app.click("side-row-browse");
  for (let i = 0; i < 80 && onIt(await app.tree()) !== "side-switcher"; i += 1) await app.key("Tab");
  await app.key("Enter");
  const starts = await app.holds((s) => onIt(s) === "switch-apple");
  await app.key("ArrowDown");
  const moves = await app.holds((s) => onIt(s) === "switch-youtube");
  await app.key("Enter");
  const enters = await app.holds((s) => openService(s) === "YouTube Music" && rows(s).length === 0 && onIt(s) === "side-switcher");
  await app.key("Enter");
  await app.holds((s) => rows(s).length > 0);
  await app.key("Escape");
  const closes = await app.holds((s) => rows(s).length === 0 && openService(s) === "YouTube Music" && onIt(s) === "side-switcher");
  t.check("switcher-keyboard", starts && moves && enters && closes, `starts=${starts} arrow=${moves} enter=${enters} escape=${closes}`);

  // Back returns to the page and to the service it was in.
  await app.service("local");
  const local = await app.holds((s) => openService(s) === "Local Files");
  await app.click("topbar-back");
  const youtube = await app.holds((s) => openService(s) === "YouTube Music");
  await app.click("topbar-back");
  const browse = await app.holds((s) => openService(s) === "Apple Music" && s.heading() === "Browse");
  t.check("switcher-shortcut-and-back", local && youtube && browse, `local=${local} youtube=${youtube} appleBrowse=${browse} at ${button(await app.tree())?.name}`);
}

// --- The sidebar styles ---------------------------------------------------------------

const SIDEBAR_STYLES = ["classic", "neat", "spaces", "stack"];
const SIDEBAR_PLACES = {
  local: { home: "", songs: "Songs", albums: "Albums", artists: "Artists", sources: "Sources", favorites: "Favourite Songs" },
  apple: { browse: "Browse", radio: "Radio", songs: "Songs", albums: "Albums", artists: "Artists", home: "" },
  youtube: { browse: "Explore", songs: "Songs", albums: "Albums", artists: "Artists", home: "" },
};
const SERVICE_NAMES = { local: "Local Files", apple: "Apple Music", youtube: "YouTube Music" };

/** Every sidebar style, chosen in Settings, reaches every page: wide, as a rail and in the drawer. */
async function sidebarStyles(t) {
  const userData = t.tmp("sidebar-styles");
  const pictures = t.tmp("sidebar-pictures");
  await t.app({ userData, size: "1280x800", fake: {} }, async (app) => {
    await app.play(0, { pause: true });
    await app.page("albums");
    const card = cards(await app.until("an album", (s) => cards(s).length > 0 && s))[0];
    await app.click(card.key);
    await app.until("the album's page", (s) => s.byKey("album-pin"));
    const album = (await app.settled()).heading();
    await app.click("album-pin");
    const pin = (await app.until("the pin", (s) => s.byKey(/^side-row-pin-/))).key;
    // What is there, not how it moves.
    await app.call("window.appearance", { reduceMotion: true, awaitFrame: true });

    const row = (key) => (s) => s.elements.find((e) => e.key === key && !e.inert);
    const problems = { reach: [], menu: [], fold: [], rail: [], drawer: [], words: [], account: [] };
    for (const style of SIDEBAR_STYLES) {
      const wrong = (kind, what) => problems[kind].push(`${style}: ${what}`);
      await app.service("local");
      await app.click("topbar-settings");
      await app.click("set-nav-Appearance");
      await app.reveal(`sidebar-style-${style}`);
      await app.click(`sidebar-style-${style}`);
      if (!(await app.holds((s) => s.byKey(`sidebar-style-${style}`)?.states?.includes("checked")))) {
        wrong("reach", "is not on after a click");
        continue;
      }

      // By the menu under the service's name, then every page of that service.
      for (const [service, pages] of Object.entries(SIDEBAR_PLACES)) {
        await app.click("side-switcher");
        await app.click(`switch-${service}`);
        if (!(await app.holds((s) => openService(s) === SERVICE_NAMES[service]))) wrong("menu", `${service} does not open`);
        const asks = await app.holds((s) => Boolean(s.byKey("sidebar-signin")) === (service !== "local"));
        if (!asks) wrong("account", `sign-in button on ${service}`);
        for (const [key, heading] of Object.entries(pages)) {
          await app.page(key);
          if (heading && !(await app.holds((s) => s.heading() === heading))) wrong("reach", `${service} ${key} shows ${(await app.tree()).heading()}`);
        }
        const tree = await app.settled();
        const { rect: [, , width] } = tree.element("sidebar");
        const inside = tree.elements.filter((e) => isInside(e, "sidebar") && !e.inert && e.rect[0] >= 0 && e.rect[0] + e.rect[2] <= width + 1);
        const file = join(pictures, `sidebar-${style}-${service}.png`);
        await app.snap(file);
        for (const { text, ratio } of contrasts(readPng(file), inside, tree.viewport[0])) if (ratio < 4.5) wrong("words", `"${text}" ${ratio.toFixed(1)}:1`);
      }

      await app.service("local");
      await app.click(pin);
      if (!(await app.holds((s) => s.heading() === album))) wrong("reach", "the pinned album does not open");

      await app.click("side-section-head-Pins");
      const shut = await app.holds((s) => !row(pin)(s));
      await app.click("side-section-head-Pins");
      if (!shut || !(await app.holds(row(pin)))) wrong("fold", `Pins shut=${shut}`);

      await app.resize(820, 620);
      await app.holds((s) => s.element("sidebar").rect[2] < 100);
      for (const [key, heading] of [["artists", "Artists"], [pin.replace("side-row-", ""), album], ["favorites", "Favourite Songs"]]) {
        await app.page(key);
        if (!(await app.holds((s) => s.heading() === heading))) wrong("rail", `no way to ${heading}`);
      }
      await app.resize(1280, 800);
      await app.holds((s) => s.element("sidebar").rect[2] >= 200);

      // The same sidebar comes in over Now Playing when the window has none.
      await app.click("topbar-sidebar");
      await app.click({ label: "Open now playing" });
      await app.click("npf-sidebar");
      const albums = (s) => s.elements.find((e) => e.key === "side-row-albums" && !e.inert && e.path.includes("npf"));
      await app.holds(albums);
      const there = albums(await app.settled());
      // Where it is drawn: `target` leaves out the way Spaces' row of places has moved.
      if (there) await app.click([there.rect[0] + there.rect[2] / 2, there.rect[1] + there.rect[3] / 2]);
      if (!there || !(await app.holds((s) => !s.byKey("npf-sidebar") && s.heading() === "Albums"))) wrong("drawer", `drawer=${Boolean(there)}`);
      await app.click("topbar-sidebar");
      await app.until("the sidebar", row("side-row-home"));
    }
    t.check("sidebar-styles-reach-every-page", problems.reach.length === 0, list(problems.reach));
    t.check("sidebar-styles-service-menu", problems.menu.length + problems.account.length === 0, list([...problems.menu, ...problems.account]));
    t.check("sidebar-styles-sections-shut", problems.fold.length === 0, list(problems.fold));
    t.check("sidebar-styles-rail", problems.rail.length === 0, list(problems.rail));
    t.check("sidebar-styles-now-playing-drawer", problems.drawer.length === 0, list(problems.drawer));
    t.check("sidebar-styles-words-are-readable", problems.words.length === 0, list(problems.words));

    await app.click("topbar-settings");
    await app.click("set-nav-Appearance");
    await app.reveal("sidebar-style-spaces");
    await app.click("sidebar-style-spaces");
    await app.call("window.appearance", { reduceMotion: false, awaitFrame: true });
    await spaces(t, app);
  });
  await t.app({ userData, music: null }, async (app) => {
    t.check("sidebar-style-kept", await app.holds((s) => Boolean(s.byKey("dock-side-local"))));
  });
}

// --- The looks of album covers ----------------------------------------------------------

/** Every look of the covers, chosen in Settings: on the page's edge, readable, and each card still opens, plays and leads on. */
async function coverStyles(t) {
  const userData = t.tmp("cover-styles");
  const pictures = t.tmp("cover-pictures");
  const cover = (s) => s.elements.find((e) => /^card-.*-open$/.test(e.key ?? "") && !e.inert);
  const words = (e) => /(^|\/)caption(\/|$)/.test(e.path ?? "");
  await t.app({ userData, size: "1280x800", fake: {} }, async (app) => {
    await app.play(0, { pause: true });
    await app.call("window.appearance", { reduceMotion: true, awaitFrame: true });
    const problems = { chosen: [], edges: [], opens: [], words: [] };
    const sizes = new Set();
    for (const look of ["vinyl", "soft", "tint", "plate", "clean"]) {
      const wrong = (kind, what) => problems[kind].push(`${look}: ${what}`);
      await app.click("topbar-settings");
      await app.click("set-nav-Appearance");
      await app.reveal(`card-style-${look}`);
      await app.click(`card-style-${look}`);
      if (!(await app.holds((s) => s.byKey(`card-style-${look}`)?.states?.includes("checked")))) wrong("chosen", "is not on after a click");

      for (const [width, height] of [[1280, 800], [760, 700]]) {
        await app.resize(width, height);
        for (const page of ["albums", "artists"]) {
          await app.page(page);
          await app.until(`the ${page}`, (s) => cards(s).length > 0 && s.heading().toLowerCase() === page);
          const tree = await app.settled();
          const edge = tree.elements.find((e) => e.text?.toLowerCase() === page && e.rect[1] < 200 && e.rect[0] > 60)?.rect[0];
          const open = tree.elements.filter((e) => /^(card|artist)-.*-open$/.test(e.key ?? ""));
          const left = Math.min(...open.map((e) => e.rect[0]));
          if (edge === undefined || Math.abs(left - edge) > 1.5) wrong("edges", `${page} at ${width}: covers at ${left}, title at ${edge}`);
          if (open.some((e) => e.rect[0] + e.rect[2] > width - 8)) wrong("edges", `${page} at ${width}: a cover is past the page`);
          if (page === "albums" && width === 1280) sizes.add(`${open[0]?.rect[2]}x${open[0]?.rect[3]}`);
          const file = join(pictures, `${look}-${page}-${width}.png`);
          await app.snap(file);
          const said = tree.elements.filter((e) => words(e) && e.text && e.rect[1] + e.rect[3] < (tree.element("docked-playerbar")?.rect[1] ?? height) - 24);
          if (page === "albums" && width === 1280 && said.length === 0) wrong("words", "none found");
          for (const { text, ratio } of contrasts(readPng(file), said, tree.viewport[0])) if (ratio < 4.5) wrong("words", `"${text}" ${ratio.toFixed(1)}:1`);
        }
      }
      await app.resize(1280, 800);

      // The disc plays in place, the name leads to the artist, and the rest of the card opens the album.
      await app.page("albums");
      const card = cover(await app.until("an album", (s) => cover(s) && s));
      await app.input({ type: "move", x: card.rect[0] + 40, y: card.rect[1] + 40 });
      await app.click(card.key.replace(/-open$/, "-play-button"));
      if (!(await app.holds((s) => playing(s) && s.heading() === "Albums"))) wrong("opens", "the disc does not play in place");
      else await app.click("docked-play");
      const name = (await app.settled()).elements.find((e) => e.key === "credit-artist-0" && e.path.includes(card.key));
      if (name) {
        await app.click([name.rect[0] + 6, name.rect[1] + name.rect[3] / 2]);
        if (!(await app.holds((s) => s.heading() === (name.name ?? name.label)))) wrong("opens", `the name leads to ${(await app.tree()).heading()}`);
        await app.page("albums");
      } else wrong("opens", "no artist's name to press");
      await app.until("the albums", cover);
      await app.click([card.rect[0] + 30, card.rect[1] + 30]);
      if (!(await app.holds((s) => Boolean(s.byKey("album-pin"))))) wrong("opens", "the cover does not open the album");
    }
    t.check("cover-styles-are-chosen", problems.chosen.length === 0 && sizes.size === 5, `${list(problems.chosen)}; sizes ${[...sizes].join(" ")}`);
    t.check("cover-styles-stand-on-the-edge", problems.edges.length === 0, list(problems.edges));
    t.check("cover-styles-open-play-and-lead-on", problems.opens.length === 0, list(problems.opens));
    t.check("cover-styles-words-are-readable", problems.words.length === 0, list(problems.words));
    await app.click("topbar-settings");
    await app.click("set-nav-Appearance");
    await app.reveal("card-style-tint");
    await app.click("card-style-tint");
    await app.holds((s) => s.byKey("card-style-tint")?.states?.includes("checked"));
  });
  await t.app({ userData, music: null }, async (app) => {
    await app.click("topbar-settings");
    await app.click("set-nav-Appearance");
    t.check("cover-style-kept", await app.holds((s) => s.byKey("card-style-tint")?.states?.includes("checked")));
  });
}

/** Spaces: two fingers sideways, or a service's tile at the foot, go to the next service. */
async function spaces(t, app) {
  const opens = (name) => app.holds((s) => openService(s) === SERVICE_NAMES[name]);
  const swipe = async (dx, dy = 0) => {
    const wheel = (phase, x = 0, y = 0) => ({ type: "wheel", x: 110, y: 480, dx: x, dy: y, phase });
    await app.input([wheel("began"), ...Array.from({ length: 8 }, () => wheel("moved", dx / 8, dy / 8)), wheel("ended")]);
    await app.settled();
    // A gesture within 50 ms of the last one is its momentum to Rune; no hand is that quick.
    await sleep(80);
  };
  await app.click("dock-side-local");
  const start = await opens("local");
  await swipe(120);
  const next = await opens("youtube");
  await swipe(120);
  const far = await opens("apple");
  await swipe(120);
  const end = await opens("apple");
  await swipe(12);
  const short = await opens("apple");
  await swipe(4, -160);
  const scroll = await opens("apple");
  await swipe(-120);
  const back = await opens("youtube");
  t.check("sidebar-spaces-swipe", start && next && far && end && short && scroll && back, `local=${start} next=${next} next=${far} staysAtTheEnd=${end} aLittle=${short} scroll=${scroll} back=${back}`);

  await app.click("dock-side-apple");
  const apple = await opens("apple");
  await app.click("dock-side-local");
  const local = await opens("local");
  t.check("sidebar-spaces-dock", apple && local, `apple=${apple} local=${local}`);
}

// --- Library ---------------------------------------------------------------------

async function library(t) {
  await Promise.all([fixtureLibrary(t), emptyLibrary(t)]);
}

async function fixtureLibrary(t) {
  await t.app({}, async (app) => {
    await app.songs(5);
    await app.page("home");
    const home = await app.holds((s) => s.elements.some((e) => e.path.includes("stage-main") && /Vector Choir|Cadence Test|Signal Atlas|Field Notes/.test(e.text ?? "")));
    t.check("library-home-populated", home);

    await app.page("songs");
    const songs = await app.holds((s) => trackRows(s).length >= 5);
    await app.page("albums");
    const albums = await app.holds((s) => s.heading() === "Albums" && cards(s).length >= 2);
    await followCredit(t, app, "album-card-artist", "album-grid-rows", "credit-artist-0", "artist-play");
    await app.page("artists");
    const artists = await app.holds((s) => s.heading() === "Artists" && cards(s).length >= 2);
    t.check("library-tabs-counts", songs && albums && artists, `songs=${songs} albums=${albums} artists=${artists}`);

    const card = cards(await app.tree())[0];
    const artist = card.name.replace(/^Open /, "");
    await app.click(card.key);
    t.check("library-local-artist-page", await app.holds((s) => s.heading() === artist), artist);

    // The header's Play becomes Pause, and moves into the top bar once the page has scrolled past it.
    await app.click("artist-play");
    const pauses = await app.holds((s) => s.byKey("artist-play")?.name === "Pause" && playing(s));
    const away = !(await app.tree()).byKey("hero-bar-play");
    const [x, y] = [700, 400];
    await app.input({ type: "wheel", x, y, dx: 0, dy: -600 });
    const barPlay = await app.holds((s) => s.byKey("hero-bar-play")?.name === `Pause ${artist}`);
    if (barPlay) await app.click("hero-bar-play");
    const barPauses = barPlay && (await app.holds(paused));
    await app.input({ type: "wheel", x, y, dx: 0, dy: 600 });
    const back = await app.holds((s) => !s.byKey("hero-bar-play") && s.byKey("artist-play")?.name === "Play");
    t.check(
      "library-local-artist-header",
      pauses && away && barPauses && back,
      `pauses=${pauses} barEmptyAtTop=${away} barPauses=${barPauses} back=${back}`,
    );

    // Typing on another tab shows the matching songs; a page picked before the search lands stays.
    await app.page("albums");
    await app.type("lib-search-input", "Cairn");
    const one = await app.holds((s) => s.heading() === "Songs" && trackRows(s).length === 1 && /Cairn/.test(trackRows(s)[0].name));
    await app.replace("lib-search-input", "");
    const all = await app.holds((s) => trackRows(s).length >= 5);
    await app.page("albums");
    await app.type("lib-search-input", "Vector");
    await app.page("artists");
    await new Promise((done) => setTimeout(done, 600));
    const stays = (await app.settled()).heading() === "Artists";
    t.check("library-inline-search", one && all && stays, `filtered=${one} cleared=${all} pickedPageStays=${stays}`);

    await app.page("albums");
    await app.replace("lib-search-input", "");
    await app.click((await app.until("album cards", (s) => s.heading() === "Albums" && cards(s)[0])).key);
    const pin = (s) => Boolean(s.byKey(/^side-row-pin-/));
    await app.until("the album", (s) => s.byKey("album-pin"));
    await app.click("album-pin");
    const pinned = await app.holds(pin);
    await app.click("album-pin");
    const unpinned = await app.holds((s) => !pin(s));
    t.check("library-album-pin-unpin", pinned && unpinned, `pinned=${pinned} unpinned=${unpinned}`);

    const noMatch = has(/No songs match/i);
    await app.type({ label: "Filter songs" }, "zzz");
    const empty = await app.holds(noMatch);
    await app.key("Escape");
    const cleared = await app.holds((s) => !noMatch(s));
    await app.click({ label: "Sort:" });
    const sorted = await app.holds(has(/Sort: Title/i));
    t.check("library-album-filter-sort", empty && cleared && sorted, `empty=${empty} cleared=${cleared} sorted=${sorted}`);
  });
}

async function emptyLibrary(t) {
  await t.app({ music: t.tmp("empty-music") }, async (app) => {
    await app.local("home");
    t.check("library-empty-state", await app.holds(has(/Add a music folder|No music/i)));
  });
}

// --- Playback ----------------------------------------------------------------------

async function playback(t) {
  // A real window may be unavailable. Let every independent check finish and
  // close its session before the runner records the failure and clears the files.
  const results = await Promise.allSettled([transport(t), steadyStart(t), slowStart(t), missingFile(t)]);
  const failed = results.find((result) => result.status === "rejected");
  if (failed) throw failed.reason;
}

async function transport(t) {
  await t.app({}, async (app) => {
    const first = await app.play(0);
    t.check("playback-start", Boolean(first), first);

    await app.key("Space");
    const stops = await app.holds(paused);
    await app.key("Space");
    const resumes = await app.holds(playing);
    t.check("playback-space-toggle", stops && resumes, `paused=${stops} resumed=${resumes}`);

    const cycle = [];
    for (const want of ["Repeat: all", "Repeat: one", "Repeat: off"]) {
      await app.click("docked-repeat");
      cycle.push(await app.holds((s) => s.byKey("docked-repeat")?.name === want));
    }
    t.check("playback-repeat-cycle", cycle.every(Boolean), cycle.join(" "));

    const level = (s) => s.byKey("docked-volume").range[0];
    const [x, y, w, h] = await app.rect("docked-volume");
    await app.drag([x + w * 0.8, y + h / 2], [x + w * 0.4, y + h / 2]);
    const dragged = await app.holds((s) => Math.abs(level(s) - 0.4) < 0.03);
    const mute = async (act, want) => {
      await act();
      return app.holds((s) => s.byKey("docked-mute").name === want);
    };
    const button = () => app.click("docked-mute");
    const shortcut = () => app.key("m", { ctrl: true });
    const mutes = [await mute(button, "Unmute"), await mute(button, "Mute"), await mute(shortcut, "Unmute"), await mute(shortcut, "Mute")];
    await t.checkLive(app, "playback-volume-dragged", dragged, "the slider does not follow the drag");
    t.check("playback-volume-mute", mutes.every(Boolean), mutes.join(" "));

    const seek = await app.rect("docked-seek");
    await app.click([seek[0] + seek[2] * 0.95, seek[1] + seek[3] / 2]);
    const second = await app.until("the next song", (s) => current(s) && current(s) !== first && current(s), 8000).catch(() => null);
    t.check("playback-natural-advance", second, `${first} -> ${second}`);

    await queue(t, app);
  });
}

/**
 * While a song starts, the button keeps offering Pause, so a quick press never does the opposite.
 * Always in a real window: the headless host never showed the flicker this guards against.
 */
async function steadyStart(t) {
  await t.app({ offscreen: false }, async (app) => {
    const songs = (await app.songs(5)).slice(0, 4);
    const flips = [];
    for (const song of [...songs, ...songs]) {
      const id = song.key.slice("track-".length, -"-play".length);
      await app.click(song.key);
      await app.until("the song to start", (s) => playing(s) && current(s) === `docked-open-${id}`);
      const end = performance.now() + 120;
      for (let tree = await app.tree(); performance.now() < end; tree = await app.tree()) {
        if (!playing(tree)) {
          flips.push(song.name);
          break;
        }
        await app.nextFrame(tree.frame);
      }
      await app.until("playback", playing);
      await app.click("docked-play");
      await app.until("playback to pause", paused);
    }
    t.check("playback-steady-start", flips.length === 0, flips.length ? `the button flipped back in ${flips.length} of 8 starts` : "");
  });
}

/** A song that is slow to load holds nothing up: the newest choice plays, and the slow one never comes back. */
async function slowStart(t) {
  const music = t.tmp("slow-music");
  cpSync(t.options.musicDir, music, { recursive: true });

  await t.app({ music }, async (app) => {
    const songs = await app.songs(5);
    const id = (song) => `docked-open-${song.key.slice("track-".length, -"-play".length)}`;
    const named = (name) => songs.find((s) => s.name.includes(name));
    const slow = named("Beacon");
    const file = audioFiles(music).find((f) => f.includes("Beacon"));

    /** Starts the slow song and acts while it loads. `wanted` must play, before or after the slow file opens. */
    const check = async (name, act, wanted, { whileStuck = true } = {}) => {
      const plays = (s) => playing(s) && current(s) === id(wanted);
      const problems = [];
      const release = holdStart(file);
      try {
        await app.click(slow.key);
        await app.until("the slow song to load", (s) => current(s) === id(slow) && !playing(s));
        await act();
        if (whileStuck && !(await app.holds(plays, 2000))) problems.push(`waits for the slow song: ${current(await app.tree())}`);
      } finally {
        release();
      }
      if (!(await app.holds(plays, 5000))) problems.push(`ended on ${current(await app.tree())}`);
      // The late file opens within this time, and must not take over.
      const end = performance.now() + 400;
      for (let s = await app.tree(); performance.now() < end; s = await app.tree()) {
        if (!plays(s)) problems.push(`then went to ${current(s)} ${s.byKey("docked-play")?.name}`);
        if (toasts(s)) problems.push(`says "${toasts(s)}"`);
        if (problems.length) break;
        await app.nextFrame(s.frame);
      }
      t.check(name, problems.length === 0, list(problems));
      if (playing(await app.tree())) await app.click("docked-play");
      await app.until("playback to pause", paused);
    };

    await check("playback-newest-click-wins", () => app.click(named("Cairn").key), named("Cairn"));
    await check("playback-next-while-loading", () => app.click("docked-next"), named("Meridian"));
    await app.key("q");
    await check("playback-up-next-while-loading", async () => {
      const row = (s) => s.nodes.find((n) => n.key?.startsWith("q-row-") && n.name?.includes("Vantage"))?.key;
      const tap = async (key) => {
        const [x, y] = await app.point(key);
        return { type: "tap", x, y };
      };
      const onRow = await tap(await app.until("the queue", row));
      // Together, so the row still belongs to the queue the first click replaces.
      await app.input([await tap(named("Cairn").key), onRow]);
    }, named("Vantage"));
    await check("playback-play-while-loading", async () => {
      await app.key("Space");
      await app.click("docked-play");
    }, slow, { whileStuck: false });
  });
}

async function queue(t, app) {
  const rows = (s) => s.allByKey(/^q-row-/).map((n) => n.key);
  const settles = (want) => app.holds((s) => want(rows(s)));
  await app.key("q");
  const start = await app.until("the queue", (s) => rows(s).length >= 4 && rows(s));

  await app.click(start[2].replace("q-row-", "q-up-"));
  const moved = await settles((r) => r[1] === start[2] && r[2] === start[1]);

  const before = rows(await app.tree());
  const [a, b] = [await app.rect(before[2]), await app.rect(before[3])];
  await app.drag([a[0] + 40, a[1] + a[3] / 2], [b[0] + 40, b[1] + b[3] / 2], 0.3);
  const dragged = await settles((r) => r.length === before.length && r[3] === before[2] && r[2] === before[3]);

  const last = rows(await app.tree()).at(-1);
  await app.click(last.replace("q-row-", "q-remove-"));
  const removed = await settles((r) => r.length === before.length - 1 && !r.includes(last));

  // A shuffled queue keeps its order: the reorder buttons do nothing.
  await app.click("docked-shuffle");
  const shuffled = await app.until("Shuffled", (s) => has("Shuffled")(s) && rows(s), 3000).catch(() => null);
  let guarded = false;
  if (shuffled) {
    const up = (await app.tree()).element(shuffled[1].replace("q-row-", "q-up-"));
    if (up) await app.click([up.rect[0] + up.rect[2] / 2, up.rect[1] + up.rect[3] / 2]);
    guarded = JSON.stringify(rows(await app.settled())) === JSON.stringify(shuffled);
  }
  await app.click("docked-shuffle");
  const ordered = await app.holds(has("Play order"));

  await app.key("l");
  const lyrics = await app.holds((s) => s.byKey("panel-tab-lyrics") && rows(s).length === 0);
  await app.key("Escape");
  const results = { moved, dragged, removed, guarded, ordered, lyrics };
  t.check("playback-queue-and-panel", Object.values(results).every(Boolean), Object.entries(results).map(([k, v]) => `${k}=${v}`).join(" "));
}

async function missingFile(t) {
  const music = t.tmp("missing-music");
  const [sample] = audioFiles(t.options.musicDir);
  const copy = join(music, basename(sample));
  copyFileSync(sample, copy);
  await t.app({ music }, async (app) => {
    const [song] = await app.songs();
    rmSync(copy);
    await app.click(song.key);
    const notice = await app.until("the notice", (s) => {
      const button = s.element("toast-dismiss");
      return button?.opacity > 0.9 && { tree: s, box: s.elements.find((e) => /^toast-\d/.test(e.key ?? "") && button.path.startsWith(`${e.path}/`)) };
    });
    const [x, y, w, h] = notice.box.target ?? notice.box.rect;
    const [vw, vh] = notice.tree.viewport;
    const cut = croppedText(notice.tree);
    const fits = x >= 0 && y >= 0 && x + w <= vw && y + h <= vh && w <= 361 && h <= 120 && cut.length === 0;
    t.check("playback-error-toast-fits", fits, `${[x, y, w, h].map(Math.round)} ${list(cut)}`);
    await app.click("toast-dismiss");
    t.check("playback-error-toast-dismiss", await app.holds((s) => !s.element("toast-dismiss")));
  });
}

// --- Quitting and starting again ------------------------------------------------------

async function restart(t) {
  const userData = t.tmp("restore-data");
  let before = null;
  await t.app({ userData }, async (app) => {
    before = await app.play(1);
    await app.click("docked-favourite");
    const [x, y, w, h] = await app.rect("docked-seek");
    await app.click([x + w / 2, y + h / 2]);
    await app.click("docked-play");
    await app.until("playback to pause", paused);

    const second = spawn(app.session.bin, [], {
      env: { ...process.env, CADENCE_USER_DATA: userData, CADENCE_SILENT: "1" },
      stdio: "ignore",
    });
    const status = await new Promise((res) => {
      const timer = setTimeout(() => second.kill() && res("still running after 5s"), 5000);
      second.on("exit", (code) => { clearTimeout(timer); res(code); });
    });
    t.check("restart-single-instance", status === 0 && playingStill(await app.tree(), before), `second instance: ${status}`);
  });

  const files = ["cadence-ui.json", "cadence-settings.json"].map((f) => join(userData, f));
  t.check("restart-quit-flush", files.every((f) => existsSync(f)), readdirSync(userData).join(","));
  if (t.options.breakMode === "no-restore") for (const f of files) rmSync(f, { force: true });

  await t.app({ userData, music: null }, async (app) => {
    const restored = await app.holds(
      (s) => current(s) === before && paused(s) && /Remove from Favourite Songs/i.test(s.byKey("docked-favourite")?.name ?? ""),
      5000,
    );
    const tree = await app.tree();
    t.check("restart-restore-state", restored, `before=${before} after=${current(tree)} play=${tree.byKey("docked-play")?.name} favourite=${tree.byKey("docked-favourite")?.name}`);
  });
}

const playingStill = (tree, track) => current(tree) === track;

// --- Favourites and Apple Music playlists ------------------------------------------------

async function playlists(t) {
  await Promise.all([favourites(t), catalogPlaylists(t), catalogArtist(t)]);
}

async function favourites(t) {
  await t.app({}, async (app) => {
    await app.songs(2);
    await app.page("favorites");
    t.check("favorites-empty-state", await app.holds(has(/No favourites yet/i)));

    await app.page("songs");
    const menus = await app.until("song menus", (s) => s.allByKey(/-menu$/).length >= 2 && s.allByKey(/-menu$/));
    const star = menus[0].key.replace(/-menu$/, "-favourite");
    await app.hover(menus[0].key.replace(/-menu$/, "-play"));
    const shown = await app.holds((s) => s.element(star)?.help === "Favourite" && s.opacityOf(s.element(star)) > 0.9);
    if (shown) {
      await app.click(star);
      await app.hover([20, 20]);
      const marked = await app.holds((s) => s.element(star)?.help === "Remove from Favourite Songs" && s.opacityOf(s.element(star)) > 0.9);
      await app.click(star);
      const removed = await app.holds((s) => s.element(star)?.help === "Favourite" && current(s) === "docked-open-none");
      t.check("row-favourite-toggle", marked && removed, `marked=${marked} removed=${removed}`);
    } else t.check("row-favourite-toggle", false, "no favourite on hover");
    for (const menu of menus.slice(0, 2)) {
      await app.click(menu.key);
      const item = await app.until("the Favourite item", (s) => s.nodes.find((n) => n.role === "menu-item" && /Favourite/i.test(n.name ?? "")));
      await app.click(item.key);
      await app.until("the menu to close", (s) => !s.nodes.some((n) => n.role === "menu-item"));
    }
    await app.page("favorites");
    const two = await app.holds((s) => has(/\b2 songs\b/)(s));
    await app.click("fav-play");
    const plays = await app.holds(playing);
    await app.click("docked-favourite");
    const one = await app.holds(has(/\b1 song\b/));
    t.check("favorites-add-play-unfavourite", two && plays && one, `two=${two} playing=${plays} droppedToOne=${one}`);
  });
}

/** Signed out, over the network: Apple Music's public catalogue. */
async function catalogPlaylists(t) {
  await t.app(process.env.CADENCE_FAKE_CATALOG ? { fake: {} } : {}, async (app) => {
    await app.songs();
    await app.service("apple");
    await app.page("browse");
    const open = /^playlist:.*-open$/;
    const found = await app.until("two playlists in Browse", (s) => s.allByKey(open).length >= 2 && s.allByKey(open), 25_000);

    const shown = (s) => {
      const track = s.byKey(/^detail-row-0-/)?.name;
      return track && { heading: s.heading(), track };
    };
    const openList = async (key, previous) => {
      await app.clickSemantic(key);
      return app.until("the playlist's songs", (s) => shown(s) && shown(s).heading !== previous?.heading && shown(s), 18_000);
    };
    const a = await openList(found[0].key);
    if (process.env.CADENCE_FAKE_CATALOG) {
      for (const [key, target] of [["credit-artist-0", "catalog-artist-play"], ["credit-artist-1", "catalog-artist-play"], ["credit-album", "catalog-detail-play"]]) {
        if (!(await followCredit(t, app, `playlist-${key}`, key === "credit-artist-1" ? "detail-row-1-" : "detail-row-0-", key, target))) continue;
        if (key === "credit-album" && await followCredit(t, app, "album-head-artist", "catalog-detail-byline", "credit-artist-0", "catalog-artist-play")) {
          await app.click("topbar-back");
          await app.until("album", (s) => s.element("catalog-detail-byline"));
        }
        await app.click("topbar-back");
        await app.until("back to the playlist", (s) => shown(s)?.heading === a.heading);
      }
    }
    await app.click("topbar-back");
    await app.until("Browse", (s) => s.byKey(open));
    const b = await openList(found[1].key, a);
    t.check("catalog-playlist-switch", a.track !== b.track, `"${a.heading}" (${a.track}) -> "${b.heading}" (${b.track})`);

    await app.service("local");
    await app.until("the local library", (s) => !shown(s));
    await app.click("topbar-back");
    const again = await app.until("the playlist again", shown, 12_000).catch(() => null);
    t.check("catalog-playlist-on-local-platform", again?.heading === b.heading, again?.heading);
  });
}

/** Signed out, over the network: an artist found by search, and what their page lets you change. */
async function catalogArtist(t) {
  const artist = process.env.CADENCE_FAKE_CATALOG ? "Paper Lanterns" : "Queen";
  await t.app(process.env.CADENCE_FAKE_CATALOG ? { fake: {} } : {}, async (app) => {
    await app.songs();
    await app.service("apple");
    await app.type("catalog-search-input", artist);
    const hit = await app.until("the artist in the results", (s) => s.byKey(/^search-row-artist:/), 25_000);
    await app.click(hit.key);
    await app.until("the artist's songs", (s) => s.byKey("catalog-artist-songs"), 25_000);
    const page = await app.settled();
    const order = ["catalog-artist-play", "catalog-artist-songs", "catalog-artist-discography", "catalog-artist-similar"];
    const at = order.map((key) => page.nodes.findIndex((n) => n.key === key));
    const ordered = at.every((place, i) => place > (at[i - 1] ?? -1));
    t.check("catalog-artist-page", page.heading() === artist && ordered, `${page.heading()} ${order.map((key, i) => `${key}@${at[i]}`).join(" ")}`);

    const releases = (s) => s.allByKey(/^album:.*-open$/).map((n) => n.key);
    const songs = (s) => s.nodes.filter((n) => n.key?.startsWith("catalog-track-row-")).length;
    const few = songs(page);
    await app.clickSemantic("catalog-artist-songs-all");
    const all = await app.holds((s) => songs(s) > few);
    const albums = releases(page).join();
    await app.clickSemantic("chip-artist-singles");
    const singles = await app.holds((s) => releases(s).length > 0 && releases(s).join() !== albums);
    const some = releases(await app.settled()).length;
    await app.clickSemantic("catalog-artist-releases-all");
    const more = await app.holds((s) => releases(s).length > some);

    const release = releases(await app.settled())[0];
    await app.clickSemantic(release);
    await app.until("the record", (s) => s.heading() !== artist);
    await app.click("topbar-back");
    const kept = await app.holds((s) => s.heading() === artist && songs(s) > few && releases(s).length > some);
    t.check("catalog-artist-choices", all && singles && more && kept, `allSongs=${all} singles=${singles} allSingles=${more} keptOnReturn=${kept}`);
  });
}

// --- YouTube Music, played by a made-up service ---------------------------------------------

async function youtube(t) {
  await Promise.all([youtubeAccount(t), youtubeSeek(t), youtubeLibrary(t), youtubeErrors(t)]);
}

/**
 * The seek bar with a song from Home, which doesn't say how long it is, and with an ad in front.
 * The page says how long the song is only once the ad is over, and keeps the place to start from.
 */
async function youtubeSeek(t) {
  await t.app({ fake: {} }, async (app) => {
    const place = (s) => s.byKey("docked-seek").range[0];
    const bar = (s) => s.elements.find((e) => e.key === "sub" && e.path.includes("docked-bar"))?.text ?? "";
    const drop = async (from, to) => {
      const [x, y, w, h] = await app.rect("docked-seek");
      await app.drag([x + w * from, y + h / 2], [x + w * to, y + h / 2]);
    };
    // Long enough for the page to answer several times.
    const staysAt = async (to) => {
      const seen = [];
      for (const end = performance.now() + 1500; performance.now() < end; ) {
        const tree = await app.tree();
        seen.push(place(tree));
        await app.nextFrame(tree.frame);
      }
      return { ok: seen.every((at) => at > to - 0.02 && at < to + 0.12), seen: `${Math.min(...seen).toFixed(2)} to ${Math.max(...seen).toFixed(2)}` };
    };

    await app.service("youtube");
    const songs = await app.until("songs on Home", (s) => { const plays = s.nodes.filter(isPlayButton); return plays.length > 1 && plays; }, 15_000);
    await app.click(songs[0].key);
    const first = await app.until("the song", (s) => playing(s) && current(s), 15_000);
    await app.holds((s) => place(s) > 0, 15_000);
    const landed = [];
    for (const [from, to] of [[0.1, 0.6], [0.6, 0.2]]) {
      await drop(from, to);
      landed.push({ to, ...(await staysAt(to)) });
    }
    await t.checkLive(app, "youtube-seek", landed.every((l) => l.ok), landed.map((l) => `${l.to}: ${l.seen}`).join(", "));

    await app.fake("ad", { next: true });
    await app.click(songs[1].key);
    await app.until("the ad", (s) => current(s) !== first && bar(s) === "Ad from YouTube Music", 15_000);
    await app.fake("ad", { on: false });
    const starts = await app.holds((s) => place(s) > 0 && place(s) < 0.2);
    await drop(0.1, 0.5);
    const after = await staysAt(0.5);
    await t.checkLive(app, "youtube-seek-after-ad", starts && after.ok, `starts=${starts} 0.5: ${after.seen}`);

    await app.fake("ad", { on: true });
    await app.until("the ad", (s) => bar(s) === "Ad from YouTube Music");
    await drop(0.5, 0.3);
    const during = await staysAt(0.3);
    await app.fake("ad", { on: false });
    await app.until("the song again", (s) => !/^Ad/.test(bar(s)));
    const then = await staysAt(0.3);
    await t.checkLive(app, "youtube-seek-during-ad", during.ok && then.ok, `during: ${during.seen}, then: ${then.seen}`);
  });
}

/** Signing in and out. The window is the real one; only the service behind it is made up. */
async function youtubeAccount(t) {
  await t.app({ fake: {} }, async (app) => {
    const button = "signin-youtube-music";
    const says = (words) => (s) => s.byKey(button)?.name === words;
    const waiting = says("Waiting for sign-in…");
    const playsOn = async () => playing(await app.tree()) && (await app.fake("state")).view?.visible === false;

    // A song that plays without an account goes on playing through all of it.
    await app.service("youtube");
    await app.click((await app.until("a song on its home page", (s) => s.nodes.find(isPlayButton), 15_000)).key);
    await app.until("the song", (s) => playing(s) && current(s));
    await app.local("sources");
    await app.until("the YouTube Music card", says("Sign in"));

    await app.click(button);
    const opened = await app.holds(waiting, 8000);
    await app.click(button);
    await app.fake("closeSignIn");
    const cancelled = await app.holds(says("Sign in"));
    const left = (await app.fake("state")).windows.length;
    const stayed = openService(await app.tree()) === "Local Files" && (await playsOn());
    t.check("youtube-sign-in-cancelled", opened && cancelled && left === 1 && stayed, `opened=${opened} cancelled=${cancelled} windowsLeft=${left} stayedAndPlaying=${stayed}`);

    // Google says yes: the window goes, and the listener is in YouTube Music, here.
    await app.click(button);
    await app.until("the sign-in window", waiting);
    await app.fake("signIn");
    const inside = await app.holds((s) => /YouTube Music, signed in/.test(s.byKey("side-switcher")?.name ?? "") && s.heading() === "Home" && cards(s).length > 1, 8000);
    const { windows } = await app.fake("state");
    const plays = await playsOn();
    t.check("youtube-sign-in-finishes-itself", inside && windows.every((w) => !w.visible) && plays, `inside=${inside} windows=${JSON.stringify(windows)} stillPlaying=${plays}`);

    await app.page("sources");
    await app.clickSemantic("signout-youtube-music");
    const out = await app.holds((s) => openService(s) === "Local Files" && says("Sign in")(s), 8000);
    const { cookies } = await app.fake("state");
    await app.service("youtube");
    const asks = await app.holds((s) => Boolean(s.byKey("sidebar-signin")) && cards(s).length > 1);
    t.check("youtube-sign-out", out && cookies.length === 0 && asks, `out=${out} cookies=${cookies} openWithoutAccount=${asks}`);
  });
}

/** What a signed-in listener has: their library, lists longer than one reply, search, playback. */
async function youtubeLibrary(t) {
  await t.app({ fake: {} }, async (app) => {
    await app.signedInToYouTube();
    const lists = await app.holds((s) => s.allByKey(/^side-row-playlist-/).length === 3);
    const opens = [];
    for (const [page, seen] of [
      ["songs", (s) => s.heading() === "Songs" && trackRows(s).length > 5],
      ["albums", (s) => s.heading() === "Albums" && has("30 albums")(s) && cards(s).length > 5],
      ["artists", (s) => s.heading() === "Artists" && has("6 artists")(s) && cards(s).length === 6],
    ]) {
      await app.page(page);
      if (!(await app.holds(seen))) opens.push(page);
    }
    t.check("youtube-library", lists && opens.length === 0, `playlists=${lists} empty: ${opens.join(", ") || "none"}`);

    await app.page("liked");
    const count = (s) => Number(/^(\d+) songs/i.exec(s.nodes.find((n) => /^\d+ songs/i.test(n.name ?? ""))?.name ?? "")?.[1] ?? 0);
    const all = await app.until("all 230 liked songs", (s) => count(s) === 230 && s.heading(), 8000).catch(() => null);
    await app.click("catalog-detail-play");
    const plays = await app.holds((s) => playing(s) && current(s), 8000);
    const track = current(await app.tree());
    await app.click("docked-next");
    const next = await app.holds((s) => playing(s) && current(s) !== track, 8000);
    t.check("youtube-liked-songs", all && plays && next, `heading=${all} plays=${plays} next=${next}`);

    const bar = (s) => s.elements.find((e) => e.key === "sub" && e.path.includes("docked-bar"))?.text ?? s.elements.find((e) => e.key === "sub" && e.path.includes("docked-bar"))?.help ?? "";
    await app.fake("ad", { on: true });
    const says = await app.holds((s) => bar(s) === "Ad from YouTube Music");
    await app.fake("ad", { on: false });
    const goes = await app.holds((s) => bar(s) !== "" && !/^Ad/.test(bar(s)));
    t.check("youtube-ad-is-named", says && goes, `says=${says} goes=${goes}`);

    // Elsewhere in Cadence, the bar says whose song this is and leads back there.
    await app.service("local");
    const chip = await app.holds((s) => /^Playing from YouTube Music/.test(s.byKey("docked-from-service")?.name ?? ""));
    await app.click("docked-from-service");
    const back = await app.holds((s) => openService(s) === "YouTube Music" && !s.byKey("docked-from-service"));
    t.check("playing-from-another-service", chip && back, `chip=${chip} back=${back}`);

    await app.type("catalog-search-input", "harbour");
    const hit = await app.until("the artist in the results", (s) => s.byKey(/^search-row-artist:/), 8000).catch(() => null);
    if (hit) await app.click(hit.key);
    const artist = Boolean(hit) && (await app.holds((s) => s.heading() === "Paper Lanterns" && Boolean(s.byKey("catalog-artist-songs"))));
    if (artist) await app.clickSemantic((await app.until("a record", (s) => s.byKey(/^album:.*-open$/))).key);
    const album = artist && (await app.holds((s) => s.heading() !== "Paper Lanterns" && Boolean(s.byKey(/^detail-row-0-/))));
    t.check("youtube-search-artist-album", artist && album, `artist=${artist} album=${album}`);
  });
}

/** YouTube has no public API: a reply that fails or makes no sense must say so and offer another go. */
async function youtubeErrors(t) {
  await t.app({ fake: {} }, async (app) => {
    const problems = [];
    const failsThenLoads = async (what, open, loaded) => {
      await open();
      const retry = await app.until("Try again", (s) => s.nodes.find((n) => n.name === "Try again" && n.key), 8000).catch(() => null);
      if (retry) await app.click(retry.key);
      const loads = await app.holds(loaded, 8000);
      if (!retry || !loads) problems.push(`${what}: said so=${Boolean(retry)} loads on retry=${loads}`);
    };
    await app.service("youtube");
    const record = await app.until("a record on its home page", (s) => s.byKey(/^album:.*-open$/), 15_000);
    await app.fake("fault", { match: "browse MPREb", as: "offline" });
    await failsThenLoads("album, offline", () => app.clickSemantic(record.key), (s) => Boolean(s.byKey(/^detail-row-0-/)));
    await app.fake("fault", { match: "FEmusic_explore", as: "redesign" });
    await failsThenLoads("explore, redesigned", () => app.page("browse"), (s) => s.heading() === "Explore" && cards(s).length > 1);
    await app.fake("fault", { match: "search harbour", as: "busy" });
    await failsThenLoads("search, busy", () => app.type("catalog-search-input", "harbour"), (s) => Boolean(s.byKey(/^search-row-artist:/)));
    t.check("youtube-errors-offer-retry", problems.length === 0, list(problems));

    await app.replace("catalog-search-input", "nothing");
    t.check("youtube-search-no-match", await app.holds(has(/^No (results|matches)/i), 8000));
  });
}

// --- Cache, offline, privacy & streaming playback ----------------------------------------

async function cache(t) {
  await Promise.all([cacheWarmOfflineAndClear(t), cachePrivacyAndDamage(t), streamingPlaylistPlayback(t)]);
}

/** Warm disk cache opens fast even offline, stays private on disk, and clears from Settings. */
async function cacheWarmOfflineAndClear(t) {
  const userData = t.tmp("cache-warm");
  const catalogDir = join(userData, "cache", "catalog");
  const songCount = (tree) => {
    const said = tree.nodes.map((n) => /^([\d,]+) songs\b/i.exec(n.name ?? "")?.[1]).find(Boolean);
    return said ? Number(said.replaceAll(",", "")) : 0;
  };
  await t.app({ userData, fake: { accounts: { apple: "ada" } } }, async (app) => {
    await app.service("apple");
    await app.until("Apple Home", (s) => s.heading() === "Listen Now" && cards(s).length > 1, 15_000);
    await app.until("sidebar playlists", (s) => s.byKey("side-row-playlist-p.hundred"), 10_000);
    await app.click("side-row-playlist-p.hundred");
    await app.until("all 100 songs", (s) => songCount(s) === 100 && !s.byKey("catalog-detail-rest"), 10_000);
    await app.page("songs");
    await app.until("library songs", (s) => s.heading() === "Songs" && trackRows(s).length > 3, 10_000);
    await app.page("home");
    await app.until("home again", (s) => s.heading() === "Listen Now" && cards(s).length > 1, 5000);
  });

  // Verify cache exists, uses owner-only permissions (0700/0600), and stores zero credentials.
  const indexFile = join(catalogDir, "index.json");
  const hasFiles = existsSync(indexFile) && readdirSync(catalogDir).some((f) => f.endsWith(".json") && f !== "index.json");
  let privatePerms = hasFiles;
  let leakedSecret = false;
  if (hasFiles) {
    if ((statSync(catalogDir).mode & 0o077) !== 0) privatePerms = false;
    for (const file of readdirSync(catalogDir)) {
      const full = join(catalogDir, file);
      if ((statSync(full).mode & 0o077) !== 0) privatePerms = false;
      const raw = readFileSync(full, "utf8");
      if (/fake-ada|media-user-token|fake-developer-token/i.test(raw)) leakedSecret = true;
    }
  }
  t.check("cache-disk-private-no-secrets", hasFiles && privatePerms && !leakedSecret, `files=${hasFiles} privatePerms=${privatePerms} leakedSecret=${leakedSecret}`);

  // Warm restart on a slow service: Home, sidebar playlists, and the 100-song playlist open from disk immediately.
  const start = performance.now();
  await t.app({ userData, music: null, fake: { slow: true, accounts: { apple: "ada" } } }, async (app) => {
    const homeReady = await app.holds((s) => s.heading() === "Listen Now" && cards(s).length > 1, 2000);
    const homeMs = Math.round(performance.now() - start);
    const sidebarReady = await app.holds((s) => Boolean(s.byKey("side-row-playlist-p.hundred")), 2000);
    const plAt = performance.now();
    await app.click("side-row-playlist-p.hundred");
    const plReady = await app.holds((s) => songCount(s) === 100 && Boolean(s.byKey(/^detail-row-0-/)), 1500);
    const plMs = Math.round(performance.now() - plAt);
    t.check("cache-warm-restart", homeReady && sidebarReady && plReady && plMs < 1000, `home=${homeReady}(${homeMs}ms) sidebar=${sidebarReady} playlist=${plReady}(${plMs}ms)`);

    // Offline refresh keeps the cached page calmly without wiping it or flashing an error screen.
    await app.fake("fault", { match: "apple GET /v1/me/recommendations", as: "offline" });
    await app.page("home");
    const keptOffline = await app.holds((s) => s.heading() === "Listen Now" && cards(s).length > 1 && !s.byKey("catalog-home-error"), 2000);
    t.check("cache-offline-keeps-page", keptOffline, `keptOffline=${keptOffline}`);

    // Settings → Library reports non-zero cache usage and Clear cache wipes disk + label.
    await app.click("topbar-settings");
    await app.until("Library settings", (s) => s.byKey("set-nav-Library"));
    await app.click("set-nav-Library");
    const showsUsage = await app.holds((s) => {
      const row = s.elements.find((e) => e.path.includes("set-cache") && /of 64 MB used/.test(e.text ?? ""));
      return Boolean(row);
    }, 3000);
    await app.click("set-clear-cache");
    const clearedUi = await app.holds((s) => s.elements.some((e) => e.path.includes("set-cache") && /^Empty\b/.test(e.text ?? "")), 3000);
    const clearedDisk = !existsSync(indexFile) || readdirSync(catalogDir).filter((f) => f.endsWith(".json") && f !== "index.json").length === 0;
    t.check("cache-settings-clear", showsUsage && clearedUi && clearedDisk, `showsUsage=${showsUsage} clearedUi=${clearedUi} clearedDisk=${clearedDisk}`);
  });
}

/** Sign-out purges disk cache, account switches isolate libraries, and damaged cache files rebuild cleanly. */
async function cachePrivacyAndDamage(t) {
  const userData = t.tmp("cache-privacy");
  const catalogDir = join(userData, "cache", "catalog");
  const signedInEntries = () => {
    const indexPath = join(catalogDir, "index.json");
    if (!existsSync(indexPath)) return [];
    try {
      const idx = JSON.parse(readFileSync(indexPath, "utf8"));
      return (idx.entries ?? []).filter((e) => e.key?.bucket && e.key.bucket !== "anon");
    } catch {
      return [];
    }
  };
  await t.app({ userData, fake: { accounts: { apple: "ada" } } }, async (app) => {
    await app.service("apple");
    await app.until("ada sidebar playlists", (s) => s.byKey("side-row-playlist-p.hundred")?.name === "Running", 15_000);
    await app.click("side-row-playlist-p.hundred");
    await app.until("ada playlist songs", (s) => Boolean(s.byKey(/^detail-row-0-/)), 10_000);

    // Sign out of Apple Music: signed-in cache must disappear from memory and disk immediately.
    await app.page("sources");
    await app.until("Apple sign out button", (s) => s.byKey("signout-apple-musickit"), 8000);
    await app.clickSemantic("signout-apple-musickit");
    const signedOut = await app.holds((s) => openService(s) === "Local Files" && !s.byKey("signout-apple-musickit"), 8000);
    // Give the background I/O thread a moment to flush the purge to index.json.
    let purged = false;
    for (let i = 0; i < 30; i++) {
      if (signedInEntries().length === 0) {
        purged = true;
        break;
      }
      await new Promise((r) => setTimeout(r, 100));
    }
    t.check("cache-sign-out-purges", signedOut && purged, `signedOut=${signedOut} remainingSignedIn=${signedInEntries().length}`);
  });

  // Switch to bob in the same profile: must never show ada's playlists.
  await t.app({ userData, music: null, fake: { accounts: { apple: "bob" } } }, async (app) => {
    await app.service("apple");
    const bobList = await app.holds((s) => s.byKey("side-row-playlist-p.hundred")?.name === "bob: Running", 15_000);
    const noAda = await app.holds((s) => s.byKey("side-row-playlist-p.hundred")?.name !== "Running", 2000);
    t.check("cache-account-isolation", bobList && noAda, `bobList=${bobList} noAda=${noAda}`);
  });

  // Corrupt index.json and write an incompatible entry file; startup must ignore and rebuild without error.
  writeFileSync(join(catalogDir, "index.json"), "{truncated-corrupt-json");
  writeFileSync(join(catalogDir, "bogus.json"), JSON.stringify({ version: 999, garbage: true }));
  await t.app({ userData, music: null, fake: { accounts: { apple: "bob" } } }, async (app) => {
    const recovered = await app.holds((s) => s.byKey("side-row-playlist-p.hundred")?.name === "bob: Running", 15_000);
    const calm = toasts(await app.tree()) === "";
    let validIndex = false;
    for (let i = 0; i < 30; i++) {
      try {
        const parsed = JSON.parse(readFileSync(join(catalogDir, "index.json"), "utf8"));
        if (parsed.version === 1 && Array.isArray(parsed.entries) && parsed.entries.length > 0) {
          validIndex = true;
          break;
        }
      } catch {
        /* still rebuilding */
      }
      await new Promise((r) => setTimeout(r, 100));
    }
    t.check("cache-damaged-recovers", recovered && calm && validIndex, `recovered=${recovered} calm=${calm} validIndex=${validIndex}`);
  });
}

/** Play, Shuffle, and Add to queue on partly loaded streaming playlists start immediately and include every song. */
async function streamingPlaylistPlayback(t) {
  const songCount = (tree) => {
    const said = tree.nodes.map((n) => /^([\d,]+) songs\b/i.exec(n.name ?? "")?.[1]).find(Boolean);
    return said ? Number(said.replaceAll(",", "")) : 0;
  };
  const queueCount = (tree) => {
    const txt = tree.elements.find((e) => e.path.includes("queue-count") && /^\d+ songs?$/.test(e.text ?? ""))?.text;
    return txt ? Number(txt.split(" ")[0]) : 0;
  };
  await t.app({ fake: { slow: true, accounts: { apple: "ada" } } }, async (app) => {
    await app.service("apple");
    await app.until("sidebar playlists", (s) => s.byKey("side-row-playlist-p.everything"), 15_000);

    // 1. Play on a partly loaded 1,240-song playlist starts immediately and streams all 1,240 into the queue.
    await app.click("side-row-playlist-p.everything");
    const partial = await app.until("first 25 songs", (s) => s.heading() === "Everything Ever" && Boolean(s.byKey(/^detail-row-0-/)) && songCount(s) < 1240 && s, 10_000);
    const stillStreamingAtClick = Boolean(partial.byKey("catalog-detail-rest")) || songCount(partial) < 1240;
    await app.click("catalog-detail-play");
    const startedEarly = await app.holds((s) => playing(s) && Boolean(current(s)), 4000);
    await app.key("q");
    const fullQueue = await app.holds((s) => queueCount(s) === 1240, 15_000);
    const firstQueued = (await app.tree()).allByKey(/^q-row-/)[0]?.name ?? "";
    const startsAtTrack1 = /Harbour No\. 1\b/.test(firstQueued);
    t.check("streaming-play-full-playlist", stillStreamingAtClick && startedEarly && startsAtTrack1 && fullQueue, `partial=${stillStreamingAtClick} started=${startedEarly} track1=${startsAtTrack1} fullQueue=${fullQueue}`);

    // 2. Shuffle on a partly loaded 100-song playlist starts immediately, keeps shuffle toggle off,
    //    and interleaves songs beyond page 0 (> No. 25) early in the queue.
    await app.click("side-row-playlist-p.hundred");
    const partialHundred = await app.until("first 25 of 100", (s) => s.heading() === "Running" && Boolean(s.byKey(/^detail-row-0-/)) && s, 10_000);
    const hundredPartial = Boolean(partialHundred.byKey("catalog-detail-rest")) || songCount(partialHundred) < 100;
    await app.click("catalog-detail-shuffle");
    const shuffleStarted = await app.holds((s) => playing(s) && Boolean(current(s)), 4000);
    const fullShuffled = await app.holds((s) => queueCount(s) === 100, 10_000);
    const qTree = await app.tree();
    const visibleUpcoming = qTree.allByKey(/^q-row-/).slice(0, 15).map((n) => n.name ?? "");
    const hasLaterPageTrack = visibleUpcoming.some((name) => {
      const m = /No\. (\d+)\b/.exec(name);
      return m && Number(m[1]) > 25;
    });
    const shuffleToggleOff = qTree.byKey("docked-shuffle")?.pressed !== true;
    t.check(
      "streaming-shuffle-uniform",
      hundredPartial && shuffleStarted && fullShuffled && hasLaterPageTrack && shuffleToggleOff,
      `partial=${hundredPartial} started=${shuffleStarted} full=${fullShuffled} laterInTop=${hasLaterPageTrack} toggleOff=${shuffleToggleOff}`,
    );

    // 3. Add to queue on a partly loaded 50-song playlist appends all 50 songs, not just the first 25.
    await app.clickSemantic("side-row-playlist-p.more20");
    await app.until("first 25 of Mix 21", (s) => s.heading() === "Mix 21" && Boolean(s.byKey(/^detail-row-0-/)), 10_000);
    await app.click("catalog-detail-append");
    const appendedAll = await app.holds((s) => queueCount(s) === 150, 10_000);
    t.check("streaming-append-full-playlist", appendedAll, `queueCount=${queueCount(await app.tree())}`);
  });
}

// --- Zoom --------------------------------------------------------------------------------

async function zoom(t) {
  const userData = t.tmp("zoom-data");
  const command = process.platform === "darwin" ? { cmd: true } : { ctrl: true };
  // The app lays out in fewer points the larger it is drawn.
  const percent = (s) => Math.round((1280 / s.viewport[0]) * 100);
  const at = (app, want) => app.holds((s) => percent(s) === want, 2000);
  await t.app({ userData, size: "1280x800" }, async (app) => {
    await app.play(0, { pause: true });
    const steps = [];
    for (const [key, want] of [["=", 110], ["+", 125], ["=", 150], ["=", 175], ["=", 175], ["-", 150], ["0", 100], ["-", 90]]) {
      await app.key(key, command);
      if (!(await at(app, want))) steps.push(`${key} gave ${percent(await app.tree())}, not ${want}`);
    }
    t.check("zoom-keys", steps.length === 0, steps.join("; ") || "110 125 150 175 (most here) 150 100 90");

    const cropped = [];
    for (const [key, times] of [["=", 4], ["-", 5]]) {
      await app.key("0", command);
      for (let i = 0; i < times; i++) await app.key(key, command);
      for (const page of ["home", "songs", "albums"]) {
        await app.page(page);
        cropped.push(...croppedText(await app.settled()));
      }
    }
    t.check("zoom-text-fits", cropped.length === 0, cropped.slice(0, 5).map((c) => JSON.stringify(c)).join(" "));

    // Clicks land where things are drawn, and the keys work while typing. A covered window leaves
    // part of its layout at the old size until it shows again, so there a point means nothing.
    await app.key("0", command);
    await at(app, 100);
    const press = async (key) => ((await app.covered()) ? app.clickSemantic(key) : app.click(key));
    await press("topbar-settings");
    await app.until("Settings", (s) => s.byKey("set-nav-Appearance"));
    await press("set-nav-Appearance");
    await app.until("the Zoom row", (s) => s.byKey("set-zoom-in"));
    await app.reveal("set-zoom-in");
    await press("set-zoom-in");
    const clicked = await at(app, 110);
    await app.key("k", command);
    await app.until("the search field", (s) => s.elements.some((e) => e.focused && e.key === "catalog-search-input"));
    await app.key("=", command);
    const typing = await at(app, 125);
    t.check("zoom-settings-and-typing", clicked && typing, `settings=${clicked} typing=${typing}`);

    // A window without room holds the zoom back, and asking for more there does not lose it.
    await app.resize(720, 480);
    const held = await app.holds((s) => s.viewport[0] === 720, 2000);
    await app.key("=", command);
    await app.resize(1280, 800);
    const returned = await at(app, 125);
    t.check("zoom-small-window", held && returned, `held=${held} returned=${returned}`);
  });
  await t.app({ userData, music: null, size: "1280x800" }, async (app) => {
    const kept = await at(app, 125);
    await app.key("0", command);
    t.check("zoom-restart", kept && (await at(app, 100)), `kept=${kept}`);
  });
}

async function welcome(t) {
  const userData = t.tmp("welcome");
  await t.app({ music: null, userData, fake: {}, size: "720x480" }, async (app) => {
    const opened = await app.holds((s) => s.byKey("welcome-start") && !s.byKey("side-switcher"));
    t.check("welcome-first-run", opened);
    if (!opened) return;
    await app.key("Escape");
    t.check("welcome-skip", await app.holds((s) => s.byKey("find-music") && s.byKey("side-switcher")));
    await app.click("find-music");
    await app.click("welcome-start");
    await app.click("welcome-youtube");
    await app.until("sign-in", (s) => s.byKey("welcome-youtube")?.name === "Waiting for sign-in…", 8000);
    await app.fake("signIn");
    await app.click("room-Grove");
    await app.until("a saved song", (s) => s.byKey("welcome-finish")?.name.startsWith("Play "), 8000);
    await app.click("welcome-finish");
    t.check("welcome-service", await app.holds((s) => playing(s) && /YouTube Music, signed in/.test(s.byKey("side-switcher")?.name ?? ""), 8000));
  });
  await t.app({ userData, fake: {} }, async (app) => {
    await app.until("the player", (s) => s.byKey("side-switcher"));
    t.check("welcome-room-restart", JSON.parse(readFileSync(join(userData, "cadence-ui.json"))).room === "grove");
    await app.songs(2);
    await app.click("topbar-settings");
    await app.click("set-nav-Appearance");
    await app.reveal("welcome-again");
    await app.click("welcome-again");
    await app.call("window.appearance", { reduceMotion: true, awaitFrame: true });
    await app.key("Tab");
    await app.key("Enter");
    t.check("welcome-keyboard", await app.holds((s) => s.byKey("welcome-local")));
    await app.click("welcome-local");
    await app.click("room-Stereo");
    await app.click("welcome-finish");
    t.check("welcome-first-song", await app.holds((s) => playing(s) && current(s) && s.byKey("spin-cover")));
  });
}

// --- Now Playing ---------------------------------------------------------------------------

const STYLES = ["gallery", "verse", "deck", "shore", "atrium"];
/** Their cover fills the room, and everything else lies over it. */
const ROOMS = ["shore", "atrium"];
/** Whether two boxes share more than a point of rounding. */
const collide = ([x, y, w, h], [a, b, c, d]) => Math.min(x + w, a + c) - Math.max(x, a) > 1 && Math.min(y + h, b + d) - Math.max(y, b) > 1;

const inside = ([x, y, w, h], [a, b, c, d]) => x >= a - 1 && y >= b - 1 && x + w <= a + c + 1 && y + h <= b + d + 1;

/** What is wrong with how the open style is laid out: parts missing, cut off, or on one another. */
function layoutProblems(tree, style, column) {
  const live = tree.elements.filter((e) => !e.inert && e.opacity > 0.05 && e.rect[2] > 0);
  const find = (key) => live.find((e) => e.key === key);
  const parts = {
    cover: live.find((e) => e.role === "img" && e.key?.startsWith("cover-")),
    player: find(`npf-player-${style}`),
    column: column && find(column),
    poster: find("npf-poster"),
    title: find("npf-title"),
    "corner buttons": find("npf-corner"),
  };
  const problems = Object.entries({ cover: parts.cover, player: parts.player, ...(column && { [column]: parts.column }) })
    .filter(([, part]) => !part)
    .map(([name]) => `no ${name}`);
  const shown = Object.entries(parts).filter(([, e]) => e);
  const controls = live.filter((e) => ["button", "slider"].includes(e.role) && e.key?.startsWith("floating-"));
  // Atrium's player lies on the page's one sheet of glass, which is larger than the player.
  const glass = style === "atrium" ? tree.elements.find((e) => e.key === "glass" && parts.player && inside(parts.player.rect, e.rect)) : parts.player;
  if (parts.player && !glass) problems.push("no glass under the player");
  for (const [i, a] of controls.entries()) {
    // Deck's player has no glass to stay on: its outer icons line up with its ends, their buttons don't.
    if (style !== "deck" && glass && !inside(a.rect, glass.rect)) problems.push(`${a.key} leaves the player`);
    for (const b of controls.slice(i + 1)) if (collide(a.rect, b.rect)) problems.push(`${a.key} is on ${b.key}`);
  }
  const [w, h] = tree.viewport;
  for (const [i, [name, a]] of shown.entries()) {
    const [x, y, aw, ah] = a.rect;
    if (x < -1 || y < -1 || x + aw > w + 1 || y + ah > h + 1) problems.push(`the ${name} leaves the window: ${a.rect.map(Math.round)}`);
    for (const [other, b] of shown.slice(i + 1)) {
      // Verse keeps the cover in its player.
      if (style === "verse" && name === "cover" && other === "player") continue;
      if (ROOMS.includes(style) && name === "cover") continue;
      if (collide(a.rect, b.rect)) problems.push(`the ${name} is on the ${other}`);
    }
  }
  // What is said in place of lyrics stays in their place.
  for (const e of parts.column ? live.filter((e) => e.path.includes("/lyrics-empty/")) : []) {
    if (e.rect[0] + e.rect[2] > parts.column.rect[0] + parts.column.rect[2] + 1) problems.push(`"${e.text ?? e.key ?? "words"}" runs out of the ${column}`);
  }
  return problems;
}

async function nowPlaying(t) {
  const userData = t.tmp("styles-data");
  const players = (s) => s.elements.filter((e) => /^npf-player-/.test(e.key ?? ""));
  // Not whether it is inert, which everything behind the open menu is.
  const style = (s) => STYLES.find((name) => players(s).some((e) => e.key === `npf-player-${name}` && e.opacity > 0.9));
  const song = (s) => s.byKey(/^floating-open-/)?.key;
  await t.app({ userData, size: "1280x800" }, async (app) => {
    await app.play(0);
    await app.click("docked-fullscreen");
    const first = await app.holds((s) => style(s) === "gallery");

    // The menu shows each style behind it as it is chosen, and stays open for the next one.
    await app.click("npf-style");
    const missed = [];
    for (const want of ["deck", "shore", "atrium", "verse", "gallery"]) {
      await app.click(`npf-style-${want}`);
      if (!(await app.holds((s) => style(s) === want && s.byKey("npf-style-menu")))) missed.push(want);
    }
    await app.key("Escape");
    const closed = await app.holds((s) => !s.byKey("npf-style-menu") && Boolean(s.byKey("npf-back")));
    t.check("now-playing-style-menu", first && missed.length === 0 && closed, `gallery first=${first} not shown: ${missed.join(" ") || "none"} Escape closes only it=${closed}`);

    // One choice right after another ends in the last one, with nothing left of the others.
    await app.click("npf-style");
    for (const want of ["verse", "atrium", "deck", "shore", "gallery", "shore", "atrium", "deck", "verse"]) await app.clickSemantic(`npf-style-${want}`);
    await app.key("Escape");
    const last = await app.holds((s) => style(s) === "verse" && players(s).length === 1);
    for (const _ of STYLES.slice(1)) await app.key("v");
    const round = await app.holds((s) => style(s) === "gallery" && players(s).length === 1);
    t.check("now-playing-style-quick-changes", last && round, `after clicks=${last} after V all the way round=${round}`);

    const problems = [];
    const column = (s) => s.elements.find((e) => /^npf-(lyrics|queue)$/.test(e.key ?? "") && !e.inert)?.key ?? null;
    for (const [w, h] of [[1280, 800], [900, 640], [1720, 1000], [820, 1000]]) {
      await app.resize(w, h);
      for (const want of STYLES) {
        await app.until(want, (s) => style(s) === want);
        const look = async (what) => {
          const seen = await app.settled();
          const found = [...layoutProblems(seen, want, column(seen)), ...croppedText(seen), ...clashingTooltips(seen)];
          problems.push(...found.map((problem) => `${want} ${w}x${h} ${what}: ${problem}`));
        };
        // Without words to show, Verse has the song's name where the lyrics go.
        await app.until("lyrics or the name", (s) => column(s) === "npf-lyrics" || (want === "verse" && s.byKey("npf-poster")));
        await look("with lyrics");
        await app.key("q");
        await app.until("the queue", (s) => column(s) === "npf-queue");
        await look("with the queue");
        await app.key("q");
        await app.key("l");
        await app.until("no column", (s) => column(s) === null);
        await look("alone");
        await app.key("l");
        await app.key("v");
      }
    }
    t.check("now-playing-style-layouts", problems.length === 0, list(problems));

    // Gallery's player has one row of controls under a large cover and two under a small one. A
    // press reaches each of them in both.
    const dead = [];
    for (const [w, h] of [[2560, 1410], [1280, 800]]) {
      await app.resize(w, h);
      await app.until("Gallery", (s) => style(s) === "gallery" && column(s) === "npf-lyrics");
      for (const key of ["shuffle", "repeat", "mute", "favourite"].map((name) => `floating-${name}`)) {
        const was = (await app.tree()).byKey(key)?.name + (await app.tree()).byKey(key)?.states;
        await app.click(key);
        if (!(await app.holds((s) => s.byKey(key) && s.byKey(key).name + s.byKey(key).states !== was))) dead.push(`${key} ${w}x${h}`);
      }
      await app.click("floating-queue");
      if (!(await app.holds((s) => column(s) === "npf-queue"))) dead.push(`floating-queue ${w}x${h}`);
      await app.click("floating-lyrics");
      if (!(await app.holds((s) => column(s) === "npf-lyrics"))) dead.push(`floating-lyrics ${w}x${h}`);
      await app.click("floating-device-trigger");
      if (!(await app.holds((s) => s.byKey("floating-device-trigger-device-0")))) dead.push(`floating-device-trigger ${w}x${h}`);
      await app.key("Escape");
      await app.until("the menu to close", (s) => !s.byKey("floating-device-trigger-device-0"));
    }
    t.check("now-playing-gallery-controls", dead.length === 0, list(dead));

    // In Deck, a cover beside the song that is on plays its own.
    await app.resize(1280, 800);
    for (const _ of [...ROOMS, "deck"]) await app.key("V", { shift: true });
    await app.until("Deck", (s) => style(s) === "deck");
    const before = await app.settled();
    const beside = before.elements.find((e) => e.role === "button" && e.key?.startsWith("cover-") && !e.inert);
    if (beside) await app.click(beside.key);
    const flipped = Boolean(beside) && (await app.holds((s) => Boolean(song(s)) && song(s) !== song(before)));
    t.check("now-playing-deck-plays-a-cover", flipped, `a cover beside=${Boolean(beside)} song changed=${flipped}`);

    // Shore's card rests as the song and its line. The pointer opens it into its controls, and so does the keyboard.
    await app.key("v");
    await app.until("Shore", (s) => style(s) === "shore");
    if ((await app.tree()).byKey("floating-play")?.name === "Play") await app.click("floating-play");
    const seen = (s) => {
      const shuffle = s.byKey("floating-shuffle");
      return shuffle ? s.opacityOf(shuffle) : 0;
    };
    await app.input({ type: "move", x: 1180, y: 300 });
    const shut = await app.holds((s) => seen(s) < 0.05, 4000);
    await app.hover("floating-seek");
    const opened = await app.holds((s) => seen(s) > 0.95, 3000);
    await app.input({ type: "move", x: 1180, y: 300 });
    const again = await app.holds((s) => seen(s) < 0.05, 4000);
    for (let i = 0; i < 12 && seen(await app.tree()) < 0.5; i++) await app.key("Tab");
    const byKeys = await app.holds((s) => seen(s) > 0.95, 3000);
    t.check("now-playing-shore-card", shut && opened && again && byKeys, `at rest=${shut} opens under the pointer=${opened} closes=${again} opens for the keyboard=${byKeys}`);
    await app.key("V", { shift: true });
    await app.until("Deck again", (s) => style(s) === "deck");

    if ((await app.tree()).byKey("floating-play")?.name === "Pause") await app.click("floating-play");
    await app.until("a pause", (s) => s.byKey("floating-play")?.name === "Play");
    const rests = await app.holds((s) => !s.animating, 6000);
    t.check("now-playing-paused-rests", rests);
    await app.key("Escape");
  });
  await t.app({ userData, music: null, size: "1280x800" }, async (app) => {
    await app.until("the last song", (s) => s.byKey("docked-play"));
    await app.click("docked-fullscreen");
    const kept = await app.holds((s) => style(s) === "deck");
    await app.key("Escape");
    await app.click("topbar-settings");
    await app.click("set-nav-Player");
    const agrees = await app.holds((s) => s.byKey("set-now-playing-style-Deck")?.states?.includes("checked"));
    await app.click("set-now-playing-style-Verse");
    await app.click("docked-fullscreen");
    const changed = await app.holds((s) => style(s) === "verse");
    t.check("now-playing-style-restart", kept && agrees && changed, `kept=${kept} Settings agrees=${agrees} and changes it=${changed}`);
  });
}

// --- The beat ------------------------------------------------------------------

/**
 * The liquid keeps the songs' time, as someone who nods along: it surges on every beat of the tempo, evenly and
 * about equally hard, also on beats where nothing is struck, and never for a sound beside the beat. It does so
 * after a pause and a jump too, and never without a rhythm. It rests in a covered window, where the
 * surges are not judged.
 */
async function beat(t) {
  const results = await Promise.allSettled([beatFollowed(t), beatLeftAlone(t), beatOnYouTube(t), beatOnApple(t, 48_000), beatOnApple(t, 96_000), beatLookedUp(t), beatByTempo(t)]);
  const failed = results.find((result) => result.status === "rejected");
  if (failed) throw failed.reason;
}

/**
 * What the app wrote about the liquid since the last call: a line for every bit that it moved, and for a
 * tempo that is found or lost. A line on which a beat pushed it has `pushed`. Needs a build with
 * `tooling` or debug.
 */
function rhythmLog(path) {
  let read = 0;
  let pushes = 0;
  return () => {
    const lines = existsSync(path) ? readFileSync(path, "utf8").split("\n").filter(Boolean) : [];
    const fresh = lines.slice(read).map((line) => {
      const said = JSON.parse(line);
      const pushed = said.pushes > pushes;
      pushes = said.pushes;
      return { ...said, pushed };
    });
    read = lines.length;
    return fresh;
  };
}

const pushed = (lines) => lines.filter((line) => line.pushed);

/** How fast the liquid flowed: its seconds for each real one, over stretches of at least 70 ms. */
function speeds(lines) {
  const found = [];
  let from = lines[0];
  for (const line of lines) {
    if (line.now - from.now < 70) continue;
    found.push({ now: line.now, speed: ((line.flown - from.flown) * 1000) / (line.now - from.now) });
    from = line;
  }
  return found;
}

/**
 * Watches until `count` beats pushed the liquid. `far` is how far off the beat a push may be, in ms, and
 * `behind` how much later than that it may be seen. The first one has to come within `soon` ms, and does
 * not have to be on the beat when it may still be of the place the song was `moved` from. From the first to
 * the last, every beat pushes once, as hard as the one before. After most of
 * them the liquid has to run clearly faster than it drifts, and it may never run so fast that it would
 * look like a jump.
 */
async function surges(fresh, count, { ms = 8000, far = 50, behind = 45, soon = Infinity, moved = false } = {}) {
  const began = Date.now();
  const lines = [];
  while (pushed(lines).length < count && Date.now() - began < ms) {
    await sleep(40);
    lines.push(...fresh().filter((line) => line.now > began));
  }
  await sleep(300);
  const pushes = pushed(lines);
  lines.push(...fresh());
  const off = pushes.map((push) => offBeatMs(push.song));
  const late = pushes.map((push) => push.now - push.beat);
  // A page or a machine that is busy with something else may hide one drum in four.
  const fewOver = (all, limit) => all.filter((ms) => Math.abs(ms) >= limit).length <= Math.floor(count / 4);
  // Every beat once, and none much weaker than the one before. The first may be of where the song was before.
  const kept = pushes.slice(moved ? 1 : 0);
  const beats = kept.map((push) => beatAt(push.song));
  const missed = beats.slice(1).filter((beat, i) => beat !== beats[i] + 1).length;
  const uneven = kept.slice(1).filter((push, i) => Math.abs(push.strength - kept[i].strength) > 0.08).length;
  const steady = missed <= Math.floor(count / 12) && uneven === 0;
  const unstruck = beats.filter(isMissing).length;
  const speed = speeds(lines);
  const drift = 1.15 * (lines.at(-1)?.pace ?? 1);
  const slowest = Math.min(...speed.map((at) => at.speed));
  const fastest = Math.max(...speed.map((at) => at.speed));
  const run = pushes.filter((push) => speed.some((at) => at.now > push.beat + 40 && at.now < push.beat + 300 && at.speed > 1.8 * drift));
  // How long before it is heard the newest sound was known, three times out of four.
  const ahead = lines.map((line) => line.ahead).sort((a, b) => a - b)[Math.floor(lines.length / 4)];
  return {
    ahead,
    ok: steady && pushes.length >= count && pushes[0].now - began < soon && fewOver(off.slice(moved ? 1 : 0), far) && fewOver(late, behind) && run.length > count / 2 && slowest >= 0 && fastest < 18,
    pushes,
    unstruck,
    said: `${pushes.length} pushes, ${missed} times not on the very next beat, ${uneven} uneven, ${unstruck} on beats without a sound, first after ${pushes.length ? Math.round(pushes[0].now - began) : "-"} ms, ${off.map(Math.round).join(" ")} ms from the beat, drawn ${late.map(Math.round).join(" ")} ms after it, ${run.length} seen, speed ${slowest.toFixed(1)} to ${fastest.toFixed(1)} over a drift of ${drift.toFixed(1)}, tempo ${pushes.at(-1)?.tempo}, known ${ahead} ms ahead`,
  };
}

/** Plays the paused song on. Without a window nobody tells the app that it plays, so it is asked. */
async function resumes(app) {
  await app.key("Space");
  await app.until("it to play on", (s) => s.byKey("floating-play")?.name === "Pause");
}

/** After a pause or a jump the beats of the song are still known, and the next one or the one after it pushes. */
const AT_ONCE = { soon: 1500 };
/** So many beats go through the first bars in which drums are missing and others fall beside the beat. */
const THROUGH = { count: 32, ms: 26_000 };

/** Waits for the liquid to come to rest, and counts the beats that pushed it on the way there. */
async function rest(app, fresh, ms = 9000) {
  const began = Date.now();
  let pushes = 0;
  while (Date.now() - began < ms) {
    // Its last move is only written down when the app next wakes.
    await app.tree();
    const moved = fresh();
    pushes += pushed(moved).length;
    if (moved.length === 0) return { ok: pushes === 0, said: `still after ${Date.now() - began} ms, ${pushes} pushes` };
    await sleep(400);
  }
  return { ok: false, said: `still moving after ${ms} ms, ${pushes} pushes` };
}

/** YouTube Music's page copies what it plays. An ad has drums here too, and nothing surges for it. */
async function beatOnYouTube(t) {
  const rhythm = join(t.tmp("beat"), "rhythm.jsonl");
  const fresh = rhythmLog(rhythm);
  await t.app({ fake: { drums: true }, rhythm, size: "1280x800" }, async (app) => {
    await app.service("youtube");
    const songs = await app.until("songs on Home", (s) => { const plays = s.nodes.filter(isPlayButton); return plays.length > 1 && plays; }, 15_000);
    await app.click(songs[0].key);
    await app.until("the song", (s) => playing(s) && current(s), 15_000);
    await app.click("docked-fullscreen");
    // Its page only knows roughly where a song is in its first second. And its sound is known 40 ms before
    // it is heard, which is less than a deep kick takes to be told from a bass.
    const loose = { far: 80, behind: 55 };
    const first = await surges(fresh, 6, { ms: 15_000, ...loose });
    await t.checkLive(app, "beat-youtube", first.ok, first.said);

    await app.fake("ad", { on: true });
    await sleep(700);
    fresh();
    await sleep(5000);
    const during = pushed(fresh()).length;
    await app.fake("ad", { on: false });
    const then = await surges(fresh, 4, { ms: 12_000, ...loose });
    await t.checkLive(app, "beat-youtube-not-in-an-ad", during === 0 && then.ok, `${during} pushes in the ad, then ${then.said}`);

    await app.click("floating-next");
    const next = await surges(fresh, 5, { ms: 15_000, ...loose });
    await t.checkLive(app, "beat-youtube-next-song", next.ok, next.said);
  });
}

/** The answers about songs that the app has on disk, found or not. */
function lookedUp(userData) {
  const path = join(userData, "sideglow-tempo-v1.json");
  return existsSync(path) ? Object.values(JSON.parse(readFileSync(path, "utf8"))) : [];
}

/** The pushes of the next song's first `ms`, after pressing Next. */
async function nextSong(app, fresh, ms) {
  // Far enough into this one for its last beats to be told from the next one's first.
  await app.until("the song to get going", (s) => s.byKey("floating-seek")?.range[0] > 0.08, 8000);
  fresh();
  await app.click("floating-next");
  await app.until("the next song", (s) => s.byKey("floating-play")?.name === "Pause" && s.byKey("floating-seek")?.range[0] < 0.1, 8000);
  await sleep(ms);
  const lines = fresh();
  // The song before it still pushed at first.
  const from = lines.findLastIndex((line, i) => i > 0 && line.song < lines[i - 1].song - 1000);
  return pushed(lines.slice(Math.max(0, from))).filter((push) => push.song >= 0 && push.song < ms);
}

/** The most that one push came sooner or later than the one before did, as a share of the time between them. */
const roughest = (pushes) => {
  const gaps = pushes.slice(1).map((push, i) => push.beat - pushes[i].beat);
  return Math.max(0, ...gaps.slice(1).map((gap, i) => Math.abs(gap / gaps[i] - 1)));
};

/** Apple says where the beats lie, before a song plays: it pulses on them from its first one, also after a new start. */
async function beatLookedUp(t) {
  const userData = t.tmp("tempo-data");
  const rhythm = join(t.tmp("beat"), "rhythm.jsonl");
  const fresh = rhythmLog(rhythm);
  const options = { fake: { drums: true, analysis: true, accounts: { apple: "ada" } }, rhythm, userData, size: "1280x800" };
  await t.app(options, async (app) => {
    await playsOnApple(app);
    await app.click("docked-fullscreen");
    await app.until("the songs to be looked up", () => lookedUp(userData).filter((answer) => answer.known).length >= 2, 8000);
    const pushes = await nextSong(app, fresh, 6000);
    const off = pushes.map((push) => offBeatMs(push.song));
    const beats = pushes.map((push) => beatAt(push.song));
    const every = beats.slice(1).every((beat, i) => beat === beats[i] + 1);
    const ok = pushes[0]?.song < 900 && every && off.filter((ms) => Math.abs(ms) > 60).length <= 1;
    await t.checkLive(app, "beat-looked-up", ok, `first push ${Math.round(pushes[0]?.song ?? -1)} ms into the song, ${off.map(Math.round).join(" ")} ms from the beat, every beat=${every}`);
    await app.until("the third song to be looked up", () => lookedUp(userData).filter((answer) => answer.known).length >= 4, 8000);
  });
  // Nobody can be asked any more, and the third song was never played.
  await t.app({ ...options, fake: { ...options.fake, analysis: false } }, async (app) => {
    await playsOnApple(app);
    await app.click("docked-fullscreen");
    await nextSong(app, fresh, 200);
    const pushes = await nextSong(app, fresh, 3000);
    const off = pushes.map((push) => offBeatMs(push.song));
    await t.checkLive(app, "beat-looked-up-before-a-restart", pushes[0]?.song < 900 && off.filter((ms) => Math.abs(ms) > 60).length <= 1, `first push ${Math.round(pushes[0]?.song ?? -1)} ms into the song, ${off.map(Math.round).join(" ")} ms from the beat`);
  });
}

/**
 * Only a tempo is known, from a stand-in for ReccoBeats: the pulse waits until it is heard where the beats lie, which
 * takes less long than finding the tempo as well, and is on them from its first push. Another song of the same name is not taken for this one, no more is
 * sent than title, artist and ISRC, and with "Listen only" nothing is.
 */
async function beatByTempo(t) {
  const asked = [];
  const server = createServer((request, response) => {
    const url = new URL(request.url, "http://stand-in");
    asked.push(url);
    const title = url.searchParams.get("searchText");
    const artist = url.searchParams.get("artist");
    const number = Number(/No\. (\d+)$/.exec(title ?? "")?.[1] ?? 0) - 1;
    const right = { id: "right", trackTitle: title, artists: [{ name: artist }], durationMs: (30 + (number % 5)) * 1000 };
    const wrong = [{ ...right, trackTitle: `${title} (Live)` }, { ...right, artists: [{ name: "Someone Else" }] }, { ...right, durationMs: 95_000 }].map((song) => ({ ...song, id: "wrong" }));
    const content = url.pathname.endsWith("/track/search")
      ? [...wrong, right, { ...right, durationMs: 60_000 }]
      : (url.searchParams.get("ids") ?? "").split(",").filter((id) => id === "right" || id === "wrong").map((id) => ({ tempo: id === "right" ? BPM : 97, energy: 0.6, danceability: 0.6 }));
    response.setHeader("content-type", "application/json");
    response.end(JSON.stringify({ content }));
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  const userData = t.tmp("tempo-data");
  const rhythm = join(t.tmp("beat"), "rhythm.jsonl");
  const fresh = rhythmLog(rhythm);
  const tempoServer = `http://127.0.0.1:${server.address().port}`;
  try {
    await t.app({ fake: { drums: true, accounts: { apple: "ada" } }, tempoServer, rhythm, userData, size: "1280x800" }, async (app) => {
      await playsOnApple(app);
      await app.click("docked-fullscreen");
      await app.until("the songs to be looked up", () => lookedUp(userData).filter((answer) => answer.known).length >= 2, 8000);
      const right = lookedUp(userData).every((answer) => !answer.known || Math.abs(60_000 / answer.known.period_ms / BPM - 1) < 0.01);
      const sent = new Set(asked.flatMap((url) => [...url.searchParams.keys()]));
      const little = [...sent].every((name) => ["searchText", "artist", "size", "ids"].includes(name));
      t.check("beat-tempo-of-the-right-song", right && little, `right=${right}, sent ${[...sent].join(", ")}`);

      const pushes = await nextSong(app, fresh, 11_000);
      const off = pushes.map((push) => offBeatMs(push.song));
      const last = off.slice(-6);
      const rough = roughest(pushes);
      const ok = pushes[0]?.song < 3000 && Math.abs(off[0]) < 80 && last.every((ms) => Math.abs(ms) < 60) && rough < 0.12;
      await t.checkLive(app, "beat-by-tempo", ok, `first push ${Math.round(pushes[0]?.song ?? -1)} ms into the song, ${off.map(Math.round).join(" ")} ms from the beat, steps of at most ${(rough * 100).toFixed(0)}%, ${pushes.slice(1).map((push, i) => Math.round(push.beat - pushes[i].beat)).join(" ")} ms apart`);

      await app.key("Escape");
      await app.until("the page to close", (s) => s.byKey("docked-fullscreen") && !s.byKey("npf-back"));
      await app.click("topbar-settings");
      await app.click("set-nav-Appearance");
      await app.reveal("set-pulse-tempo-Listen only");
      await app.click("set-pulse-tempo-Listen only");
      await app.until("the choice", (s) => s.byKey("set-pulse-tempo-Listen only")?.states?.includes("checked"));
      await app.click("docked-fullscreen");
      await app.until("Now Playing", (s) => s.byKey("npf-back"));
      const before = asked.length;
      await nextSong(app, fresh, 200);
      const listened = await nextSong(app, fresh, 5000);
      t.check("beat-listen-only", asked.length === before && !(listened[0]?.song < 1000), `${asked.length - before} questions, first push ${Math.round(listened[0]?.song ?? -1)} ms into the song`);
    });
    // YouTube Music's shelves do not say how long a song is. An ad has drums too, and nothing pushes in it.
    const youtube = join(t.tmp("beat"), "rhythm.jsonl");
    const heard = rhythmLog(youtube);
    const data = t.tmp("tempo-youtube");
    await t.app({ fake: { drums: true }, tempoServer, rhythm: youtube, userData: data, size: "1280x800" }, async (app) => {
      await app.service("youtube");
      const songs = await app.until("songs on Home", (s) => { const plays = s.nodes.filter(isPlayButton); return plays.length > 1 && plays; }, 15_000);
      await app.click(songs[0].key);
      await app.until("the song", (s) => playing(s) && current(s), 15_000);
      await app.click("docked-fullscreen");
      await app.until("the song to be looked up", () => lookedUp(data).some((answer) => answer.known), 8000);
      await app.fake("ad", { on: true });
      await sleep(700);
      heard();
      await sleep(3000);
      const during = pushed(heard()).length;
      t.check("beat-by-tempo-not-in-an-ad", during === 0, `${during} pushes in the ad`);
    });
  } finally {
    server.close();
  }
}

/** Opens a playlist of Apple Music and plays it from the first song. Its songs last half a minute. */
async function playsOnApple(app) {
  await app.service("apple");
  await app.until("sidebar playlists", (s) => s.byKey("side-row-playlist-p.hundred"), 15_000);
  await app.click("side-row-playlist-p.hundred");
  await app.until("its songs", (s) => s.heading() === "Running" && s.byKey(/^detail-row-0-/), 10_000);
  await app.click("catalog-detail-play");
  await app.until("the song", (s) => playing(s) && current(s), 15_000);
}

/**
 * Apple Music's page plays the sound itself and tells what it hears through three processes. Here it
 * plays quietly, and it is busy with something else now and then, as the real one is. The surges
 * still have to be on the beat, which takes that a drum is known of before it is heard. A Mac plays at
 * whatever rate its last hi-res song left it at, and that must not matter.
 */
async function beatOnApple(t, rate) {
  const at = rate === 48_000 ? "beat-apple" : `beat-apple-${rate / 1000}k`;
  const rhythm = join(t.tmp("beat"), "rhythm.jsonl");
  const fresh = rhythmLog(rhythm);
  await t.app({ fake: { drums: true, rate, accounts: { apple: "ada" } }, rhythm, size: "1280x800" }, async (app) => {
    await playsOnApple(app);
    await app.click("docked-fullscreen");
    const first = await surges(fresh, THROUGH.count, { ms: THROUGH.ms });
    await t.checkLive(app, at, first.ok && first.unstruck > 1, first.said);
    t.check(`${at}-known-ahead`, first.ahead > 40, `three in four times the newest sound was known at least ${first.ahead} ms before it was heard`);

    await app.key("Space");
    await app.until("a pause", (s) => s.byKey("floating-play")?.name === "Play");
    await sleep(300);
    fresh();
    const paused = await rest(app, fresh);
    t.check(`${at}-pause-is-still`, paused.ok, paused.said);
    await resumes(app);
    const again = await surges(fresh, 3, AT_ONCE);
    await t.checkLive(app, `${at}-after-a-pause`, again.ok, again.said);

    const [x, y, w, h] = await app.rect("floating-seek");
    await app.click([x + w * 0.2, y + h / 2]);
    const jumped = await surges(fresh, 4, { ...AT_ONCE, moved: true });
    await t.checkLive(app, `${at}-after-a-jump`, jumped.ok, jumped.said);

    await app.click("floating-next");
    const next = await surges(fresh, 5, { ms: 12_000 });
    await t.checkLive(app, `${at}-next-song`, next.ok, next.said);
  });
}

/**
 * MusicKit does not answer every seek, and some it loses. The listener must never notice: the song goes
 * on from the new place, it is heard again, and nothing that comes after has to wait for it.
 */
async function appleSeek(t) {
  await t.app({ fake: { drums: true, accounts: { apple: "ada" } } }, async (app) => {
    const place = (s) => s.byKey("docked-seek").range[0];
    const drop = async (to) => {
      const [x, y, w, h] = await app.rect("docked-seek");
      await app.click([x + w * to, y + h / 2]);
    };
    const volume = async () => (await app.fake("applePlayer")).volume;
    const HEARD = 0.7;
    /** The song plays on from there and is heard again, and the bar says so. */
    const playsFrom = async (to, ms) => {
      const began = performance.now();
      let heard = false;
      let said = "";
      while (performance.now() - began < ms) {
        const player = await app.fake("applePlayer");
        const there = [place(await app.tree()), player.place].every((at) => at > to - 0.02 && at < to + 0.02 + (performance.now() - began) / 28_000);
        heard = there && player.volume > HEARD;
        said = `at ${player.place.toFixed(2)} after ${Math.round(performance.now() - began)} ms, volume ${player.volume.toFixed(2)}`;
        if (heard) break;
        await sleep(40);
      }
      // It holds.
      await sleep(700);
      const at = place(await app.tree());
      return { ok: heard && at > to - 0.02 && at < to + 0.25 && (await volume()) > HEARD, said: `${to}: ${said}` };
    };
    const quiet = async () => toasts(await app.tree()) === "";

    await playsOnApple(app);
    await app.holds((s) => place(s) > 0.02, 15_000);

    const results = [];
    for (const [goes, to, ms] of [["unanswered", 0.5, 2000], ["lost", 0.2, 5000], ["slow", 0.6, 3000]]) {
      await app.fake("seeks", { next: [goes] });
      await drop(to);
      const landed = await playsFrom(to, ms);
      results.push({ ...landed, said: `${goes} ${landed.said}` });
    }
    await t.checkLive(app, "apple-seek-always-ends", results.every((r) => r.ok), results.map((r) => r.said).join("; "));

    await app.fake("seeks", { next: ["lost", "slow", "lost", "unanswered", "slow"] });
    for (const to of [0.7, 0.3, 0.8, 0.4, 0.1]) {
      await drop(to);
      await sleep(120);
    }
    const many = await playsFrom(0.1, 4000);
    await t.checkLive(app, "apple-seek-many", many.ok, many.said);

    await app.fake("seeks", {});
    await app.key("Space");
    await app.until("a pause", paused);
    await app.fake("seeks", { next: ["unanswered"] });
    await drop(0.5);
    const still = await app.holds((s) => paused(s) && Math.abs(place(s) - 0.5) < 0.02, 2000);
    await sleep(700);
    const stays = Math.abs(place(await app.tree()) - 0.5) < 0.02;
    await app.key("Space");
    const on = await playsFrom(0.5, 3000);
    await t.checkLive(app, "apple-seek-paused", still && stays && on.ok, `paused there=${still && stays}, then ${on.said}`);

    const before = current(await app.tree());
    await app.fake("seeks", { next: ["lost"] });
    await drop(0.8);
    await sleep(200);
    await app.click("docked-next");
    await app.until("the next song", (s) => playing(s) && current(s) !== before, 8000);
    const started = await playsFrom(0.02, 3000);
    await t.checkLive(app, "apple-seek-then-next", started.ok, started.said);

    const second = current(await app.tree());
    await drop(0.999);
    const ended = await app.holds((s) => playing(s) && current(s) !== second && place(s) < 0.2, 6000);
    t.check("apple-seek-to-the-end", ended && (await volume()) > HEARD, `the next song plays=${ended}`);
    t.check("apple-seek-says-nothing", await quiet(), toasts(await app.tree()));

    // Nothing gets there at all. The song goes on where it was, and the notice is for people.
    await app.fake("seeks", { every: "lost" });
    const from = place(await app.tree());
    await drop(0.9);
    const notice = await app.until("a notice", (s) => toasts(s), 11_000).catch(() => "");
    const plain = /^Apple Music Couldn’t get to that part of the song\. Try again\.$/.test(notice);
    const back = await app.holds((s) => place(s) > from && place(s) < 0.8, 2000);
    await sleep(300);
    await t.checkLive(app, "apple-seek-that-fails", plain && back && (await volume()) > HEARD, `"${notice}" the bar tells where it is=${back} volume=${(await volume()).toFixed(2)}`);
    await app.fake("seeks", {});
    await drop(0.3);
    const works = await playsFrom(0.3, 2000);
    await t.checkLive(app, "apple-seek-works-again", works.ok, works.said);
  });
}

/** What $CADENCE_SYNC says: where the lyrics are, and by its level which place of the made-up song is heard. */
function syncLog(path) {
  const placeOf = (level) => ((level - 0.05) / 0.9) * 40_000;
  const all = () => {
    const lines = existsSync(path) ? readFileSync(path, "utf8").split("\n").slice(0, -1).map((line) => JSON.parse(line)) : [];
    // A look writes its line before it moves the lyrics: `shown` is where they stood until then, `lyrics` where it puts them.
    lines.forEach((line) => (line.shown = line.lyrics));
    lines.forEach((line, i) => (line.lyrics = lines[i + 1]?.shown ?? -1));
    const heard = lines.flatMap((line) => line.heard).map(([at, level]) => ({ at, place: level < 0.03 ? null : placeOf(level) }));
    return { lines, heard: heard.sort((a, b) => a.at - b.at) };
  };
  return {
    /** How far the lyrics are from the sound at each look between two moments, in ms; ahead is more than 0. */
    errors(from, to = Date.now()) {
      const { lines, heard } = all();
      return lines.filter((line) => line.now >= from && line.now < to && line.lyrics >= 0).flatMap((line) => {
        // Frames come in steps of the output's blocks, so the ones around a look say together where the song is.
        const near = heard.filter((h) => h.place !== null && Math.abs(h.at - line.now) < 90).map((h) => h.place - h.at).sort((a, b) => a - b);
        const middle = near[near.length >> 1];
        if (near.length < 4 || near.at(-1) - near[0] > 60) return [];
        return [{ now: line.now, off: line.lyrics - (middle + line.now) }];
      });
    },
    /** When the song is first heard from about `place` ms on, after `from`. */
    firstHeard(from, place) {
      return all().heard.find((h) => h.at > from && h.place !== null && h.place > place - 60 && h.place < place + 700)?.at ?? null;
    },
    /** What was heard after `from` that belongs to neither the old place, which may still ring out for `ms`, nor the new. */
    strays(from, ms, place) {
      return all().heard.filter((h) => h.at > from + ms && h.place !== null && (h.place < place - 60 || h.place > place + (h.at - from) + 100)).length;
    },
    /** The longest time without the song's sound after `from`, and how far the lyrics went in it. */
    silence(from) {
      const { lines, heard } = all();
      const sounds = heard.filter((h) => h.at > from && h.place !== null);
      let best = { ms: 0, moved: NaN };
      sounds.slice(1).forEach((h, i) => {
        // The first frame after it can come late, but says how long the song has gone on again by then.
        const began = sounds[i].at;
        const ends = h.at - (h.place - sounds[i].place);
        if (ends - began <= best.ms) return;
        const within = lines.filter((line) => line.now > began + 60 && line.now < ends - 20 && line.shown >= 0);
        best = { ms: ends - began, moved: within.length > 1 ? within.at(-1).shown - within[0].shown : NaN };
      });
      return best;
    },
    /** Whether the lyrics ever went back or leapt, but for the moments of the listener's own jumps. */
    leaps(from) {
      const lines = all().lines.filter((line) => line.now > from && line.lyrics >= 0);
      return lines.slice(1).filter((line, i) => line.lyrics < lines[i].lyrics - 5 || line.lyrics - lines[i].lyrics > line.now - lines[i].now + 45).length;
    },
  };
}

/** Nine looks in ten are within `most` ms, and so is the middle one. */
function inTime(errors, most = 30) {
  const off = errors.map((e) => Math.abs(e.off)).sort((a, b) => a - b);
  const signed = errors.map((e) => e.off).sort((a, b) => a - b);
  const [middle, ninth] = [signed[signed.length >> 1], off[Math.floor(off.length * 0.9)]];
  return { ok: off.length > 15 && ninth <= most, said: `${Math.round(middle)} ms off, nine in ten within ${Math.round(ninth)} ms (${off.length} looks)` };
}

/**
 * Apple Music through the Music app, with a stand-in for the helper that drives it. The stand-in takes as long as
 * Music does, and its sound says which place in the song it is, so the lyrics are compared with what is heard.
 */
async function appleLossless(t) {
  const dir = t.tmp("music-app");
  const [musicLog, musicScript, sync] = ["commands.jsonl", "script.jsonl", "sync.jsonl"].map((name) => join(dir, name));
  const told = () => (existsSync(musicLog) ? readFileSync(musicLog, "utf8").trim().split("\n").map((line) => JSON.parse(line)) : []);
  const music = (what) => appendFileSync(musicScript, `${JSON.stringify(what)}\n`);
  await t.app({ fake: { words: true, accounts: { apple: "ada" } }, musicLog, musicScript, sync }, async (app) => {
    const heard = syncLog(sync);
    const place = (s) => s.byKey("docked-seek").range[0];
    const lengthMs = () => {
      const id = Number(told().findLast((c) => c.cmd === "play")?.song);
      return (30 + ((id - 1_000_000) % 5)) * 1000 + 480;
    };
    let length = 0;
    const drop = async (to) => {
      const [x, y, w, h] = await app.rect("docked-seek");
      const at = Date.now();
      await app.click([x + w * to, y + h / 2]);
      return at;
    };
    /** Runs `act` and waits until the song is heard from about `ms` on. */
    const until = async (ms, act, patience = 6000) => {
      const from = Date.now();
      await act();
      while (Date.now() - from < patience) {
        const at = heard.firstHeard(from, ms);
        // Heard frames are known ahead of time.
        if (at && at < Date.now()) return { from, took: Math.round(at - from) };
        await sleep(20);
      }
      return { from, took: Infinity };
    };
    /** A press on the bar lands where a pixel is, so the target is what the helper was told. */
    const seekTo = async (to) => {
      const from = Date.now();
      await drop(to);
      await app.until("the seek", () => told().some((c) => c.cmd === "seek" && c.at >= from), 3000);
      const { positionMs: target, at } = told().findLast((c) => c.cmd === "seek");
      return { target, at, ...(await until(target, async () => {})), from };
    };
    /** Without a window nothing draws at rest, so it is asked to, as a window would. */
    const watch = async (ms) => {
      for (const ends = Date.now() + ms; Date.now() < ends; await sleep(20)) await app.nextFrame((await app.tree()).frame);
    };
    const steady = async (ms = 2000) => {
      const from = Date.now();
      await watch(ms);
      return inTime(heard.errors(from));
    };

    await playsOnApple(app);
    t.check("lossless-off-by-default", !told().some((c) => c.cmd === "play"), "the page plays until the switch is on");
    await app.click("topbar-settings");
    await app.click("set-nav-Audio engine");
    await app.reveal("set-apple-lossless");
    await app.click("set-apple-lossless");
    await app.click("topbar-back");
    await app.until("a page", (s) => !s.byKey("set-apple-lossless"));
    await app.click("docked-lyrics");
    const start = await until(400, () => app.click("docked-next"), 8000);
    length = lengthMs();
    await app.until("the lyrics", (s) => s.byKey("panel-tab-lyrics"), 5000);
    await sleep(700);
    const first = await steady();
    await t.checkLive(app, "lossless-in-time", first.ok && /^\d+$/.test(told().find((c) => c.cmd === "play").song), first.said);

    // Music stands still in the middle of the song, once with silence and once with nothing at all.
    const stood = [];
    for (const silent of [true, false]) {
      const from = Date.now();
      music({ stall: 700, silent });
      await watch(1500);
      const { ms, moved } = heard.silence(from);
      const after = await steady(1500);
      stood.push({ ok: ms > 550 && Math.abs(moved) < 60 && after.ok, said: `${silent ? "silence" : "nothing"} for ${Math.round(ms)} ms: the words went ${Math.round(moved)} ms, then ${after.said}` });
    }
    await t.checkLive(app, "lossless-words-wait-in-a-hitch", stood.every((s) => s.ok), stood.map((s) => s.said).join("; "));

    const lostFrom = Date.now();
    music({ lose: 80 });
    music({ stale: true });
    await sleep(600);
    const lost = await steady(1500);
    const calm = heard.leaps(lostFrom) === 0 && playing(await app.tree());
    await t.checkLive(app, "lossless-lost-and-late-news", lost.ok && calm, `${lost.said}, calm=${calm}`);

    const sought = await seekTo(0.5);
    const strays = heard.strays(sought.at, 120, sought.target);
    await sleep(300);
    const there = await steady(1500);
    await t.checkLive(app, "lossless-seek", there.ok && strays === 0 && sought.took < 900, `heard after ${sought.took} ms, ${strays} stray sounds, ${there.said}`);

    for (const to of [0.7, 0.2, 0.6, 0.3]) {
      await drop(to);
      await sleep(70);
    }
    const many = await seekTo(0.4);
    await sleep(300);
    const last = await steady(1200);
    await t.checkLive(app, "lossless-many-seeks", many.took < 1200 && last.ok && Math.abs(place(await app.tree()) - (many.target + Date.now() - many.from - many.took) / length) < 0.03, `heard after ${many.took} ms, ${last.said}`);

    const pressed = Date.now();
    await app.key("Space");
    await app.until("a pause", paused);
    const answered = Date.now() - pressed;
    const at = place(await app.tree());
    const rests = await app.holds((s) => paused(s) && Math.abs(place(s) - at) < 0.01, 1200);
    const resumed = await until(at * length, () => app.key("Space"));
    await sleep(300);
    const on = await steady(1500);
    await t.checkLive(app, "lossless-pause", rests && answered < 250 && resumed.took < 400 && on.ok, `answered after ${answered} ms, rests=${rests}, heard again after ${resumed.took} ms, ${on.said}`);

    // Pressed faster than Music follows. What was asked last counts.
    for (let i = 0; i < 5; i += 1) {
      await app.key("Space");
      await sleep(60);
    }
    const settled = await app.holds(paused, 1200);
    await app.key("Space");
    await app.until("music again", playing);
    await sleep(500);
    const quick = await steady(1200);
    await t.checkLive(app, "lossless-quick-presses", settled && quick.ok, `paused=${settled}, then ${quick.said}`);

    const [song, plays] = [current(await app.tree()), told().filter((c) => c.cmd === "play").length];
    await drop(0.93);
    await app.until("the next song", (s) => playing(s) && current(s) !== song, 8000);
    const changed = Date.now();
    await sleep(900);
    const next = await steady(1500);
    const seamless = told().filter((c) => c.cmd === "play").length === plays;
    await t.checkLive(app, "lossless-next-without-a-gap", next.ok && seamless && heard.leaps(changed + 200) === 0, `${next.said}, Music went on by itself=${seamless}`);

    const before = current(await app.tree());
    const skipped = await until(400, () => app.click("docked-next"));
    await t.checkLive(app, "lossless-next-is-ready", skipped.took < 1300 && current(await app.tree()) !== before, `the song's sound 400 ms in after ${skipped.took} ms; the first song took ${start.took} ms`);

    // Two songs asked for in a row: only the last is heard.
    await app.click("docked-next");
    await sleep(120);
    const asked = await until(400, () => app.click("docked-next"), 8000);
    await sleep(400);
    const right = await steady(1000);
    await t.checkLive(app, "lossless-last-choice-wins", asked.took < 3000 && right.ok && toasts(await app.tree()) === "", `heard after ${asked.took} ms, ${right.said}`);

    // The helper dies: a notice, and the next press starts it again.
    process.kill(told().findLast((c) => c.pid).pid, "SIGKILL");
    await app.until("a notice", (s) => toasts(s) !== "", 5000);
    await app.click("docked-play");
    const again = await app.until("music again", (s) => playing(s) && place(s) > 0, 8000).then(() => true, () => false);
    t.check("lossless-after-a-crash", again, `plays again=${again}`);
  });
  const quit = await (async () => {
    for (let i = 0; i < 40; i += 1) {
      if (told().at(-1)?.cmd === "quit") return true;
      await sleep(50);
    }
    return false;
  })();
  t.check("lossless-lets-go-of-music", quit, `the helper was told to leave=${quit}`);
}

/**
 * The helper itself, with a made-up Music that does not do as it is asked. Each quick way of asking has to give way to the
 * older one within seconds, once, and the right song has to be heard from the right place.
 */
async function losslessHelper(t) {
  const helper = join(REPO_ROOT, "native/target/music-bridge-fake");
  execFileSync(join(REPO_ROOT, "native/scripts/build-music-bridge.sh"), ["--fake-music"]);
  const dir = t.tmp("helper");
  const placeOf = (level) => ((level - 0.05) / 0.9) * 40_000;
  const [FIRST, SECOND, THIRD] = ["1000001", "1000002", "1000003"];

  async function drive(wrong, act) {
    const log = join(dir, `${wrong || "right"}.jsonl`);
    writeFileSync(log, "");
    const child = spawn(helper, [], { env: { ...process.env, FAKE_MUSIC: wrong, CADENCE_FAKE_MUSIC_LOG: log }, stdio: ["pipe", "pipe", "ignore"] });
    let [id, buffer, session] = [0, Buffer.alloc(0), 0];
    const [answers, sounds, events] = [new Map(), [], []];
    child.stdout.on("data", (data) => {
      buffer = Buffer.concat([buffer, data]);
      while (buffer.length >= 5 && buffer.length >= 5 + buffer.readUInt32LE(1)) {
        const size = buffer.readUInt32LE(1);
        const body = buffer.subarray(5, 5 + size);
        if (buffer[0] === 74) {
          const said = JSON.parse(body);
          if (said.ev === "reply") answers.get(said.id)?.(said);
          else events.push({ now: Date.now(), ...said });
        } else {
          for (let at = 16; at < size; at += 8 * 64) sounds.push({ now: Date.now(), session: body.readUInt32LE(0), frame: Number(body.readBigUInt64LE(8)) + (at - 16) / 8, level: body.readFloatLE(at) });
        }
        buffer = buffer.subarray(5 + size);
      }
    });
    const call = (cmd, args = {}) => new Promise((done) => {
      answers.set((id += 1), done);
      child.stdin.write(`${JSON.stringify({ id, cmd, ...args })}\n`);
    });
    const helped = {
      call,
      events,
      asked: () => readFileSync(log, "utf8").split("\n").filter(Boolean).map((line) => JSON.parse(line).asked),
      next: (song) => call("successor", { song, title: `Made up ${song}`, durationMs: (30 + ((Number(song) - 1_000_000) % 5)) * 1000 + 480 }),
      /** Asks, and says when the song is first heard from about `ms` on in the new session. */
      async heard(cmd, args, ms, patience = 9000) {
        const began = Date.now();
        session += 1;
        const mine = session;
        void call(cmd, { ...args, session: mine });
        while (Date.now() - began < patience) {
          const sound = sounds.find((s) => s.session === mine && s.level > 0.03 && Math.abs(placeOf(s.level) - ms) < 150);
          if (sound) return sound.now - began;
          await sleep(10);
        }
        return Infinity;
      },
      /** How far the told places are from the sound at most, in ms, and sounds of a song nobody chose. */
      truth() {
        let [off, strange] = [0, 0];
        for (const sound of sounds) {
          if (sound.level === 0) continue;
          if (sound.level < 0.03) strange += 1;
          const mark = events.findLast((e) => (e.ev === "place" || e.ev === "next") && e.session === sound.session && e.frame <= sound.frame + 1);
          if (mark && sound.level > 0.03) off = Math.max(off, Math.abs(mark.positionMs + ((sound.frame - mark.frame) * 1000) / 44_100 - placeOf(sound.level)));
        }
        return { off: Math.round(off), strange };
      },
    };
    try {
      return await act(helped);
    } finally {
      child.stdin.end();
    }
  }

  /** Everything the listener can ask for, once, and the times that took. */
  const round = async (m) => {
    const took = { start: await m.heard("play", { song: FIRST, positionMs: 0 }, 400) };
    await m.next(SECOND);
    await sleep(4600);
    took.jump = await m.heard("seek", { positionMs: 12_000 }, 12_000);
    await sleep(3400);
    took.next = await m.heard("play", { song: SECOND, positionMs: 0 }, 400);
    await sleep(300);
    took.further = await m.heard("play", { song: THIRD, positionMs: 20_000 }, 20_000);
    await sleep(700);
    return took;
  };
  const said = (took, truth) => `${Object.entries(took).map(([what, ms]) => `${what} ${ms}`).join(", ")} ms, places ${truth.off} ms off, ${truth.strange} strange sounds`;
  const cases = [
    ["", {}],
    ["no-place", { further: 3500 }],
    ["no-song-with-place", { further: 8500 }],
    ["no-skip", { next: 3300 }],
    ["skip-elsewhere", { next: 2500 }],
    ["no-early", { next: 3300 }],
    ["no-jump", { jump: 1500 }],
    ["no-log", { jump: 900, further: 3500 }],
  ];
  const LIMITS = { start: 3500, jump: 500, next: 900, further: 2300 };
  await Promise.all(cases.map(([wrong, slower]) => drive(wrong, async (m) => {
    const took = await round(m);
    const truth = m.truth();
    // Without Music's clock the start of a song that begins with silence can only be guessed.
    const right = (truth.off < 25 || wrong === "no-log") && truth.strange === 0;
    const quick = Object.entries({ ...LIMITS, ...slower }).every(([what, most]) => took[what] < most);
    // The second time it does not try the quick way again.
    let learnt = true;
    if (wrong === "no-jump") learnt = (await m.heard("seek", { positionMs: 9000 }, 9000)) < 700;
    if (wrong === "no-place") learnt = m.asked().filter((a) => a === "set-with-place").length === 1;
    t.check(`helper-${wrong || "as-asked"}`, right && quick && learnt, `${said(took, truth)}, learnt=${learnt}`);
  })));

  // The end of a song, with the next one in place, lost, or another in its stead.
  await Promise.all(["", "no-early", "other-next"].map((wrong) => drive(wrong, async (m) => {
    await m.heard("play", { song: FIRST, positionMs: 0 }, 400);
    await m.next(SECOND);
    await sleep(3400);
    await m.heard("seek", { positionMs: 28_500 }, 28_500);
    const ends = Date.now() + 31_480 - 28_500;
    const how = { "": "next", "no-early": "ended", "other-next": "wrong" }[wrong];
    let news;
    while (!news && Date.now() < ends + 1500) {
      news = m.events.find((e) => e.ev === how);
      await sleep(10);
    }
    await sleep(700);
    const { off } = m.truth();
    const late = news ? news.now - ends : Infinity;
    t.check(`helper-end-${wrong || "as-asked"}`, Math.abs(late) < 700 && off < 25, `"${how}" ${late} ms after the end, places ${off} ms off`);
  })));

  // The app with this helper: the next song is heard in time, also where Music plays another one or none.
  for (const wrong of ["all-well", "other-next", "no-early"]) {
    const sync = join(dir, `${wrong}-sync.jsonl`);
    await t.app({ fake: { words: true, accounts: { apple: "ada" } }, musicBridge: helper, fakeMusic: wrong, sync }, async (app) => {
      const heard = syncLog(sync);
      await playsOnApple(app);
      await app.click("topbar-settings");
      await app.click("set-nav-Audio engine");
      await app.reveal("set-apple-lossless");
      await app.click("set-apple-lossless");
      await app.click("topbar-back");
      await app.click("docked-lyrics");
      const from = Date.now();
      await app.click("docked-next");
      const waits = async (since) => {
        while (!heard.firstHeard(since, 400) && Date.now() - since < 9000) await sleep(30);
        await sleep(600);
      };
      await waits(from);
      // Until the next song is in place.
      await sleep(3000);
      const first = current(await app.tree());
      const [x, y, w, h] = await app.rect("docked-seek");
      await app.click([x + w * 0.92, y + h / 2]);
      await app.until("the next song", (s) => current(s) !== first, 8000);
      const changed = Date.now();
      const second = current(await app.tree());
      await waits(changed - 300);
      const looked = Date.now();
      for (const ends = Date.now() + 1500; Date.now() < ends; await sleep(20)) await app.nextFrame((await app.tree()).frame);
      const after = inTime(heard.errors(looked));
      const tree = await app.tree();
      const took = heard.firstHeard(changed - 300, 400) - changed;
      t.check(`helper-app-${wrong}`, after.ok && took < 3500 && current(tree) === second && playing(tree) && toasts(tree) === "", `the next song 400 ms in ${took} ms after the change, ${after.said}`);
    });
  }
}

/**
 * What the real page heard, played again: starts of songs, where a tempo is not known yet, as they come
 * out of Apple's player, with its levels. From the first push on they are as far apart as the nods of
 * someone who listens, on the beat, whatever the hats and snares do. An organ has none.
 */
async function beatRecorded(t) {
  await recordedStarts(t, false);
  await recordedStarts(t, true);
}

/** With `analysis` Apple says where the beats lie, and nothing has to be waited for. */
async function recordedStarts(t, analysis) {
  const as = analysis ? "beat-recorded-looked-up" : "beat-recorded";
  const rhythm = join(t.tmp("beat"), "rhythm.jsonl");
  const fresh = rhythmLog(rhythm);
  // By when the pulse has to be there, in ms. "Stronger" begins with a voice and strings.
  const songs = [["sicko", null], ["mask-off", 6000], ["heat-waves", 8000], ["stronger", 11_000]];
  const heard = JSON.parse(readFileSync(new URL("./fake-services/apple-heard.json", import.meta.url), "utf8"));
  await t.app({ fake: { drums: true, analysis, recorded: [...songs.map(([name]) => name), "bridge"], accounts: { apple: "ada" } }, rhythm, size: "1280x800" }, async (app) => {
    await playsOnApple(app);
    await app.click("docked-fullscreen");
    const floating = (s) => s.byKey("floating-play")?.name === "Pause";
    for (const [name, by] of songs) {
      const { seconds, everyMs, beatMs, halves } = heard[name];
      const place = await app.until(`${name} to play`, (s) => floating(s) && s.byKey("floating-seek")?.range?.[0], 8000);
      const ends = Date.now() + seconds * 1000 - place * 30_000;
      let covered = false;
      while (Date.now() < ends) {
        covered ||= await app.covered();
        await sleep(Math.min(400, Math.max(0, ends - Date.now())));
      }
      const lines = fresh();
      const hitch = Math.max(0, ...lines.slice(1).map((line, i) => line.now - lines[i].now));
      const pushes = pushed(lines).filter((push) => push.song >= 0 && push.song < seconds * 1000);
      // A head may nod on either half of a bar that is counted fast.
      const beat = halves ? everyMs / 2 : everyMs;
      const off = pushes.map((push) => ((push.song - beatMs + 1.5 * beat) % beat) - beat / 2);
      const gaps = pushes.slice(1).map((push, i) => (push.song - pushes[i].song) / everyMs);
      const even = gaps.filter((gap) => Math.abs(gap - 1) < 0.1).length;
      const late = pushes.map((push) => push.now - push.beat);
      const mostly = (all, fine) => all.filter(fine).length >= 0.85 * all.length;
      const ok = by === null ? pushes.length === 0 : pushes.length >= 5 && pushes[0].song < (analysis ? 1200 : by) && even >= gaps.length - 1 && mostly(off, (ms) => Math.abs(ms) < 60) && mostly(late, (ms) => Math.abs(ms) < 45);
      const said = `${pushes.length} pushes, the first ${Math.round(pushes[0]?.song ?? 0)} ms into it, ${gaps.map((gap) => gap.toFixed(2)).join(" ")} beats apart, ${off.map(Math.round).join(" ")} ms from the beat, drawn ${late.map(Math.round).join(" ")} ms after it, at most ${Math.round(hitch)} ms without a frame`;
      // The window may have been covered for a part of the song only.
      if (covered && !ok) t.check(`${as}-${name}`, false, "the window was covered, so the liquid stood still", { judged: false });
      else await t.checkLive(app, `${as}-${name}`, ok, said);
      await app.click("floating-next");
      await app.until("the next song", (s) => floating(s) && s.byKey("floating-seek").range[0] < 0.1, 8000);
    }
    // From loud drums into the quiet bridge, where little is struck and the pulse goes on at once. In the bridge
    // alone the tempo is hardly found, so enough of the drums has to be heard first.
    await app.until("the loud drums", (s) => s.byKey("floating-seek").range[0] > 0.28, 12_000);
    const [x, y, w, h] = await app.rect("floating-seek");
    await app.click([x + (w * 10) / 30, y + h / 2]);
    fresh();
    let covered = false;
    while ((await app.tree()).byKey("floating-seek").range[0] < 17.5 / 30) {
      covered ||= await app.covered();
      await sleep(200);
    }
    const lines = fresh();
    // Sound that the page sent late, on a very busy Mac, is no fault of the pulse.
    const missed = Math.max(0, ...lines.filter((line) => line.now > lines[0].now + 1500).map((line) => -line.ahead));
    const pushes = pushed(lines).map((push) => Math.round(push.song - 10_000)).filter((ms) => ms > 0);
    const gaps = pushes.slice(1).map((ms, i) => (ms - pushes[i]) / heard.stronger.everyMs);
    // Where the beat is heard again that was only remembered, it is put right in small steps.
    const ok = pushes.length >= 9 && pushes[0] < 2000 && gaps.every((gap) => Math.abs(gap - 1) < 0.1);
    t.check(`${as}-jump-to-a-quiet-place`, ok, covered && !ok ? "the window was covered, so the liquid stood still" : `pushes ${pushes.join(" ")} ms into it, at most ${Math.round(missed)} ms without a sound`, { judged: ok || !(covered || missed > 600) });
  });
}

async function beatFollowed(t) {
  const music = t.tmp("beat-music");
  writeFileSync(join(music, "Drums.wav"), drumSong(60));
  writeFileSync(join(music, "Next.wav"), drumSong(55));
  const userData = t.tmp("beat-data");
  const rhythm = join(t.tmp("beat"), "rhythm.jsonl");
  const fresh = rhythmLog(rhythm);
  await t.app({ music, rhythm, userData, size: "1280x800" }, async (app) => {
    await app.play(0);
    await app.click("docked-fullscreen");
    const first = await surges(fresh, THROUGH.count, { ms: THROUGH.ms });
    const tempo = first.pushes.at(-1)?.tempo ?? 0;
    const right = Math.abs(tempo / BPM - 1) < 0.02 && first.unstruck > 1;
    await t.checkLive(app, "beat-surges-on-the-beat", first.ok && right, first.said);

    await app.key("Space");
    await app.until("a pause", (s) => s.byKey("floating-play")?.name === "Play");
    await sleep(150);
    fresh();
    const paused = await rest(app, fresh);
    t.check("beat-pause-is-still", paused.ok, paused.said);

    await resumes(app);
    const again = await surges(fresh, 3, AT_ONCE);
    await t.checkLive(app, "beat-after-a-pause", again.ok, again.said);

    const [x, y, w, h] = await app.rect("floating-seek");
    await app.click([x + w * 0.503, y + h / 2]);
    const jumped = await surges(fresh, 4, { ...AT_ONCE, moved: true });
    await t.checkLive(app, "beat-after-a-jump", jumped.ok, jumped.said);

    // Both openings should already be in the cache, including the one never played.
    const path = join(userData, "sideglow-beats-v1.json");
    const saved = existsSync(path) ? Object.keys(JSON.parse(readFileSync(path, "utf8")).songs).length : 0;
    t.check("beat-prefetched", saved === 2, `${saved} songs saved before Next`);
    fresh();
    await app.click("floating-next");
    await app.until("next drums", (s) => s.byKey("floating-play")?.name === "Pause" && s.byKey("floating-seek")?.range[0] < 0.1);
    await sleep(1100);
    const next = pushed(fresh()).find((push) => push.song >= 0 && push.song < 1500);
    const firstMs = next && next.song + next.now - next.beat;
    await t.checkLive(app, "beat-first-of-next", firstMs < 400 && Math.abs(offBeatMs(next.song)) < 50,
      `first push drawn ${Math.round(firstMs)} ms into the song, beat at ${Math.round(next?.song)} ms`);

    await app.call("window.appearance", { reduceMotion: true, awaitFrame: true });
    await sleep(300);
    fresh();
    await sleep(2000);
    const reduced = pushed(fresh()).length;
    t.check("beat-not-with-reduce-motion", reduced === 0, `${reduced} pushes in two seconds of drums`);
    await app.call("window.appearance", { reduceMotion: false, awaitFrame: true });

    await app.key("Escape");
    await app.until("the page to close", (s) => s.byKey("docked-fullscreen") && !s.byKey("npf-back"));
    await sleep(100);
    fresh();
    await sleep(1200);
    const closed = pushed(fresh()).length;
    t.check("beat-only-in-now-playing", closed === 0, `${closed} pushes`);

    await app.click("topbar-settings");
    await app.click("set-nav-Appearance");
    await app.reveal("set-background");
    await app.click("set-background");
    await app.click("docked-fullscreen");
    await app.until("Now Playing", (s) => s.byKey("npf-back"));
    const background = await rest(app, fresh);
    t.check("beat-not-on-a-still-background", background.ok, background.said);
  });
}

async function beatLeftAlone(t) {
  const music = t.tmp("still-music");
  writeFileSync(join(music, "Still.wav"), stillSong(60));
  const rhythm = join(t.tmp("beat"), "rhythm.jsonl");
  const fresh = rhythmLog(rhythm);
  await t.app({ music, rhythm, size: "1280x800" }, async (app) => {
    await app.play(0);
    await app.click("docked-fullscreen");
    await sleep(7000);
    const said = fresh().filter((line) => line.pushed || line.tempo > 0);
    t.check("beat-none-without-drums", said.length === 0 && (await app.tree()).byKey("floating-play")?.name === "Pause", `${said.length} pushes or tempos`);
  });
}

// --- The light behind the pages ------------------------------------------------

/** An app with one album, its first song paused, and what the flows about the light need. */
async function lit(t, run) {
  const music = t.tmp("light-music");
  const [song] = audioFiles(t.options.musicDir);
  // One album, long enough to scroll its cover away.
  for (let i = 0; i < 24; i += 1) copyFileSync(song, join(music, `${String(i).padStart(2, "0")} ${basename(song)}`));
  const pictures = t.tmp("light-pictures");

  await t.app({ music, size: "1280x800" }, async (app) => {
    /** What the window shows, once two pictures are alike where `rests`. */
    const picture = async ({ rests = true } = {}) => {
      await app.input({ type: "move", x: 640, y: 4 });
      const file = join(pictures, "window.png");
      let [tree, png] = [];
      for (let i = 0; i < 12; i += 1) {
        const before = png;
        tree = await app.settled(5000);
        await app.snap(file);
        png = readPng(file);
        // The light goes on for a moment after the page stands still, which the tree doesn't know.
        if (!rests || (before && differing(before, png, undefined, 0).share === 0)) break;
        await sleep(200);
      }
      const scale = png.width / tree.viewport[0];
      return { png, tree, region: (rect) => rect.map((v) => Math.round(v * scale)) };
    };
    // Clear of the sidebar, the top bar and the player.
    const PAGE = [240, 68, 1020, 600];
    // All that is not the sidebar or the window's black edge.
    const CONTAINER = [222, 12, 1046, 776];
    const wheel = async (dy) => {
      for (let i = 0; i < 6; i += 1) await app.input({ type: "wheel", x: 760, y: 500, dx: 0, dy: dy / 6 });
      await app.settled(3000);
    };

    const openAlbum = async () => {
      await app.page("albums");
      await app.click((await app.until("the album", (s) => cards(s)[0])).key);
      await app.until("its page", (s) => s.element("album-info"));
    };
    await app.play(0, { pause: true });
    await run({ app, picture, PAGE, CONTAINER, wheel, openAlbum });
  });
}

/**
 * The light behind every page reaches all of its container and stays calm, the sidebar is black, words can be read,
 * and it moves with the music only.
 */
async function light(t) {
  await lit(t, async ({ app, picture, PAGE, CONTAINER, wheel, openAlbum }) => {
    const [dull, hard] = [[], []];
    const look = async (name) => {
      const { png, tree, region } = await picture();
      // The container in 5 by 4 parts, its corners and the player's place included.
      const [x, y, w, h] = [CONTAINER[0], CONTAINER[1], CONTAINER[2] / 5, CONTAINER[3] / 4];
      const parts = Array.from({ length: 20 }, (_, i) => [x + (i % 5) * w, y + Math.floor(i / 5) * h, w, h]);
      const shares = parts.map((part) => colourful(png, region(part)));
      const least = Math.min(...shares);
      if (least < 0.5) dull.push(`${name}: only ${(least * 100).toFixed(0)}% of part ${shares.indexOf(least) + 1} of 20 has colour`);
      // The lower corner across from the light.
      const far = typical(png, region(parts[name === "album" ? 19 : 15]));
      if (far > 0.03) dull.push(`${name}: far from its light the page has ${far.toFixed(3)} of white's light, as if beside it`);
      if (colourful(png, region([12, 560, 190, 200])) > 0) dull.push(`${name}: colour in the sidebar`);
      const foot = tree.element("docked-playerbar").rect[1];
      const words = tree.elements.filter((e) => e.rect[0] > 220 && e.rect[1] > 62 && e.rect[1] + e.rect[3] < foot - 8);
      for (const { text, ratio } of contrasts(png, words, tree.viewport[0])) if (ratio < 4.5) hard.push(`${name}: "${text}" ${ratio.toFixed(1)}:1`);
    };
    for (const page of ["home", "songs", "albums", "artists"]) {
      await app.page(page);
      await look(page);
    }
    await openAlbum();
    await look("album");
    t.check("light-behind-every-page", dull.length === 0, list(dull));
    t.check("light-words-are-readable", hard.length === 0, list(hard));

    // The album and Favourite Songs have the same sleeve position but different colours.
    // Home has the same playing cover as the album but lights it from the other side.
    // Read bare cloth between the history buttons and search on the first available snap.
    for (const [page, change] of [["favorites", "colour"], ["home", "place"]]) {
      const { png, region } = await picture();
      const [x, y] = await app.point(`side-row-${page}`);
      const { frame } = await app.input({ type: "tap", x, y });
      const file = join(t.tmp(`early-${page}`), "early.png");
      const shot = await app.snap(file);
      const { share } = differing(png, readPng(file), region([360, 18, 130, 42]), 1);
      t.check(`light-starts-changing-${change}`, share > 0.1, `${(100 * share).toFixed(1)}% changed by frame +${shot.frame - frame}`);
      await app.click("topbar-back");
      await app.until("the album again", (s) => s.element("album-info"));
    }

    // Beside the title at the right, and the same width among the rows.
    const lightIn = async (rect) => {
      const { png, region } = await picture();
      return typical(png, region(rect));
    };
    const [HEAD, ROWS] = [[900, 80, 330, 160], [900, 450, 330, 200]];
    const [head, rows] = [await lightIn(HEAD), await lightIn(ROWS)];
    await wheel(-900);
    const gone = await lightIn(HEAD);
    await wheel(5000);
    const back = await lightIn(HEAD);
    const levels = `head ${head.toFixed(4)}, rows ${rows.toFixed(4)}, scrolled away ${gone.toFixed(4)}, back ${back.toFixed(4)}`;
    t.check("light-belongs-to-the-head", rows < head * 0.6 && gone < head * 0.6 && Math.abs(back - head) < head * 0.05, levels);

    // Between two pictures some seconds apart, on a page whose words stand still.
    await app.page("home");
    const moved = async (rests) => {
      const { png: before, region } = await picture({ rests });
      await sleep(3000);
      const { png: after } = await picture({ rests: false });
      return differing(before, after, region(PAGE), 1).share;
    };
    const resting = await moved(true);
    await app.click("docked-play");
    await app.until("playback", playing);
    // It sets off as slowly as it comes to rest.
    await sleep(3000);
    const moving = await moved(false);
    await app.click("topbar-settings");
    await app.click("set-nav-Appearance");
    await app.reveal("set-background");
    await app.click("set-background");
    await app.page("home");
    await sleep(4000);
    const still = await moved(false);
    const said = [resting, moving, still].map((share) => `${(share * 100).toFixed(1)}%`);
    // Nothing is drawn behind a window that covers this one.
    await t.checkLive(app, "light-moves-with-the-music", resting < 0.0005 && moving > 0.008 && still < 0.0005, `paused ${said[0]}, playing ${said[1]}, Moving background off ${said[2]}`);
  });
}

/** No part of the picture behind an album is lost while it is out of the window. */
async function lightScroll(t) {
  const command = process.platform === "darwin" ? { cmd: true } : { ctrl: true };
  await lit(t, async ({ app, picture, PAGE, wheel, openAlbum }) => {
    await openAlbum();
    const { png: first, region } = await picture();
    const ways = {
      // A window that shows gives its pictures back after ten seconds of rest.
      "a while": () => sleep(11_000),
      "a resize": async () => {
        await app.resize(1140, 740);
        await app.holds((s) => s.viewport[0] === 1140, 2000);
        await app.settled();
        await app.resize(1280, 800);
        await app.holds((s) => s.viewport[0] === 1280, 2000);
      },
      "a zoom": async () => {
        await app.key("=", command);
        await app.holds((s) => s.viewport[0] < 1280, 2000);
        await app.settled();
        await app.key("0", command);
        await app.holds((s) => s.viewport[0] === 1280, 2000);
      },
    };
    const lost = [];
    for (const [part, away, when] of [["half", 230, "a while"], ["half", 230, "a resize"], ["half", 230, "a zoom"], ["wholly", 900, "a resize"]]) {
      await wheel(-away);
      await ways[when]();
      // The page has to be drawn once while part of it is outside.
      await app.settled();
      await sleep(400);
      await wheel(5000);
      await app.until("the percentage to go", (s) => !s.element("zoom-percentage"));
      await sleep(1200);
      // One picture: taking it draws the window anew, and the next one would show what this one lacks.
      const { png } = await picture({ rests: false });
      const { share, rows } = differing(first, png, region(PAGE));
      if (share > 0.0005) lost.push(`${part} out, back after ${when}: ${(share * 100).toFixed(1)}% differs, rows ${rows}`);
    }
    t.check("light-whole-after-scrolling", lost.length === 0, list(lost));
  });
}

const FLOWS = { welcome, "player-bar": playerBar, overlays, labels, navigate, sidebar: sidebarStyles, covers: coverStyles, "now-playing": nowPlaying, beat, "beat-recorded": beatRecorded, "apple-seek": appleSeek, "apple-lossless": appleLossless, "lossless-helper": losslessHelper, library, playback, restart, playlists, youtube, cache, zoom, light, "light-scroll": lightScroll };

export const ALL_FLOWS = Object.keys(FLOWS);
export const runFlows = (names, flags) => runAll(FLOWS, names, flags);
