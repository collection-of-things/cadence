/**
 * What must hold in Cadence whatever the listener does, and the things a listener can do.
 *
 * Bombadil picks actions at random from the generators below, checks every exported property after
 * each one, and cuts a failing run down to the few steps that matter. `driver.mjs` performs the
 * actions and reports the screen; it makes no judgement of its own.
 *
 * One promise per property: its name is what a failure is reported as. The evidence for each is the
 * feature map (`features/*.md`) or the label of the control itself.
 */

import { always, next, type Formula, type IntoFormula } from "@antithesishq/bombadil";
import { actions, extract, integer, string, weighted, type ActionTemplate } from "@antithesishq/bombadil/external";

/** What an action asked of playback. `was` is what the play button said when it was pressed. */
type Asks = { song: string | null; what: string; was?: string } | null;
/** `name` and `checked` are the control's as it was pressed. */
type Did = { what: string; on?: string; name?: string; checked?: boolean; key?: string; to?: number; ms?: number; bare?: string | null; asks: Asks };
type Player = {
  song: string | null;
  button: string;
  at: number | null;
  length: number;
  volume: number | null;
  muted: boolean;
  repeat: string | null;
  shuffle: boolean | null;
  favourite: boolean;
};
type Row = { key: string; title: string; current: boolean };
type Screen = {
  alive: boolean;
  why?: string;
  panics: string[];
  settled: boolean;
  now: number;
  answeredInMs: number;
  did: Did[];
  asked: { count: number; song: string | null; what: string | null; at: number };
  slow: string | null;
  size: number[];
  heading: string | null;
  nowPlaying: boolean;
  library: { id: string; title: string; artist: string; album: string }[];
  player: Player | null;
  queue: Row[] | null;
  panelOpen: boolean;
  menu: boolean;
  songs: { filter: string; titles: string[] } | null;
  focus: { key: string; role: string } | null;
  controls: { key: string; name: string; role: string }[];
  notices: string[];
  cropped: string[];
  clashing: string[];
};

const screen = extract((s: Screen) => s);
const now = () => screen.current;

/** The one thing done since the last state, or null when it was nothing or several. */
const only = () => (now().did.length === 1 ? now().did[0] : null);

/**
 * Whether nobody asked anything else of playback since `count`, and the player can still be seen.
 * Once that is false, an expectation is void.
 */
const stillWanted = (count: number) => now().player != null && now().asked.count === count;

const seconds = (p: Player) => (p.at ?? 0) * p.length;
const isOn = (song: string) => now().player?.song === song && now().player?.button === "Pause";

/** The song may run out by itself before the next state is read, or while an answer is awaited. */
const nearlyOver = (s: Screen, margin = 2) =>
  s.player !== null && s.player.button === "Pause" && seconds(s.player) + margin >= s.player.length;

/**
 * `met` holds at some point before the first look at the screen later than `limit` seconds from now.
 * Unlike `eventually(…).within(…)`, a long wait between two looks does not count against the app.
 */
function soon(limit: number, met: () => boolean): Formula {
  const start = now().now;
  let done = false;
  return always(() => (done ||= !now().alive || met()) || now().now - start < limit * 1000);
}

/** The screen showed the outcome of everything asked so far, and not a state on its way. */
const atRest = (s: Screen) => s.settled && s.slow === null && s.now - s.asked.at > 50;

/** Holds from the step after `before`, when that step was a single action `expect` has a view on. */
const afterOneStep = (expect: (before: Screen, did: Did) => Formula | boolean): IntoFormula =>
  always(() => {
    const before = now();
    return next(() => {
      const did = only();
      return !before.alive || !now().alive || did === null || expect(before, did);
    });
  });

// --- The app itself ------------------------------------------------------------------

export const appStaysUp = always(() => now().alive);

export const nothingPanics = always(() => now().panics.length === 0);

/** The library is healthy and nothing needs a network, so there is nothing to warn about. */
export const noErrorNotice = always(() => !now().alive || now().notices.length === 0);

export const inputIsAnsweredInASecond = always(() => !now().alive || now().answeredInMs < 1000);

export const textIsNotCutOff = always(() => !now().alive || now().cropped.length === 0);

export const tooltipsDoNotOverlap = always(() => !now().alive || now().clashing.length === 0);

/** With nothing playing and nobody touching it, the window stops drawing. */
export const restsWhenPaused = afterOneStep(
  (before, did) => did.what !== "Wait" || (did.ms ?? 0) < 1500 || before.slow !== null || before.player?.button !== "Play" || now().player?.button !== "Play" || now().settled,
);

// --- Playback --------------------------------------------------------------------------

/** The song chosen last is the one that plays, unless its own file is the one held up. */
export const chosenSongPlays = always(() => {
  if (!now().alive || !now().did.some((d) => d.asks?.song)) return true;
  const { count, song } = now().asked;
  if (song === null) return true;
  return soon(5, () => !stillWanted(count) || now().slow === song || isOn(song));
});

/** A song that was waiting for its file plays once the file is there. */
export const slowSongPlaysInTheEnd = always(() => {
  if (!now().alive || !now().did.some((d) => d.what === "LetGo")) return true;
  const { count, song } = now().asked;
  if (song === null || now().player?.song !== song) return true;
  return soon(5, () => !stillWanted(count) || now().slow === song || now().player?.button === "Pause" || now().player?.song !== song);
});

export const playButtonToggles = afterOneStep((before, did) => {
  const was = before.player;
  if (did.asks?.what !== "toggle" || !was?.song || nearlyOver(before)) return true;
  const { count } = now().asked;
  // While a song is on its way the button offers Play, and the press changes nothing: it plays.
  const wanted = did.asks.was === "Pause" ? "Play" : "Pause";
  return soon(5, () => !stillWanted(count) || now().player?.button === wanted || now().player?.song !== was.song || now().slow === was.song);
});

export const pausedStaysPaused = afterOneStep((before, did) => {
  const is = now().player;
  if (did.asks?.what !== "toggle" || did.asks.was !== "Pause" || is?.button !== "Play" || nearlyOver(before)) return true;
  const { count } = now().asked;
  return next(() => {
    const still = now().player;
    if (!still) return true;
    return always(
      () => !now().alive || !stillWanted(count) || (now().player?.button === "Play" && now().player?.song === is.song && Math.abs(seconds(now().player!) - seconds(still)) < 0.3),
    );
  });
});

/** The button says Pause only while the song really moves on. */
export const playingSongMoves = always(() => {
  const was = now().player;
  if (!now().alive || was?.button !== "Pause") return true;
  const { count } = now().asked;
  return soon(4, () => !stillWanted(count) || now().player?.button !== "Pause" || now().player?.song !== was.song || now().player?.at !== was.at);
});

export const songChangesOnlyWhenAskedOrOver = always(() => {
  const before = now();
  return next(() => {
    if (!before.alive || !now().alive || !before.player?.song || !now().player) return true;
    const asked = now().asked;
    if (now().now - asked.at < 5000 || before.slow !== null || now().slow !== null) return true;
    return now().player?.song === before.player.song || nearlyOver(before, (now().now - before.now) / 1000 + 1.5);
  });
});

/** Next and Previous follow the order Up Next shows. */
export const nextFollowsUpNext = afterOneStep((before, did) => {
  if (did.asks?.what !== "next" || !before.queue || before.player?.shuffle || nearlyOver(before)) return true;
  const i = before.queue.findIndex((r) => r.current);
  const following = before.queue[i + 1] ?? (before.player?.repeat === "all" ? before.queue[0] : null);
  if (i < 0 || !following || before.queue[i].title !== before.player?.song) return true;
  const { count } = now().asked;
  return soon(5, () => !stillWanted(count) || now().slow === following.title || isOn(following.title));
});

/** Previous starts the song over, or goes one back within its first three seconds. */
export const previousFollowsUpNext = afterOneStep((before, did) => {
  if (did.asks?.what !== "previous" || !before.queue || before.player?.shuffle || before.player?.button !== "Pause" || nearlyOver(before)) return true;
  const i = before.queue.findIndex((r) => r.current);
  if (i < 1 || before.queue[i].title !== before.player.song) return true;
  const at = seconds(before.player);
  if (at > 2 && at < 4) return true;
  const wanted = at < 2 ? before.queue[i - 1].title : before.queue[i].title;
  const { count } = now().asked;
  return soon(5, () => !stillWanted(count) || now().slow === wanted || (isOn(wanted) && seconds(now().player!) < 3));
});

export const seekGoesWhereDropped = afterOneStep((before, did) => {
  const [was, is] = [before.player, now().player];
  if (did.asks?.what !== "seek" || did.what !== "Slide" || !was?.song || is?.song !== was.song || before.slow !== null || did.to! > 85 || nearlyOver(before)) return true;
  const off = seconds(is) - (did.to! / 100) * is.length;
  return off > -1 && off < 2;
});

export const volumeGoesWhereDropped = afterOneStep(
  (_, did) => did.what !== "Slide" || !did.on?.endsWith("-volume") || now().player?.volume == null || Math.abs(now().player!.volume! - did.to! / 100) < 0.04,
);

const tapped = (did: Did, key: string) => did.what === "Tap" && did.on === `${did.on?.split("-")[0]}-${key}` && /^(docked|floating)-/.test(did.on!);

/** Choosing a level unmutes, and it is still so at the next look unless that step was about the sound too. */
const aboutSound = (did: Did) => did.what === "Restart" || did.key === "m" || /-(mute|volume)$/.test(did.on ?? "");
export const volumeUnmutes = afterOneStep((_, did) => {
  if (did.what !== "Slide" || !did.on?.endsWith("-volume") || did.to! < 5) return true;
  return next(() => now().did.some(aboutSound) || now().player?.muted !== true);
});

// A toggle goes from what its button said as it was pressed, which the last look may predate.
// They answer within a second, a song on its way included.

export const muteToggles = afterOneStep((_, did) => {
  if (!tapped(did, "mute")) return true;
  const wanted = did.name === "Mute";
  return soon(1, () => !now().player || now().did.some(aboutSound) || now().player!.muted === wanted);
});

export const repeatGoesRound = afterOneStep((_, did) => {
  const was = did.name?.replace("Repeat: ", "");
  if (!tapped(did, "repeat") || !was) return true;
  const order = ["off", "all", "one"];
  const wanted = order[(order.indexOf(was) + 1) % 3];
  const { count } = now().asked;
  return soon(1, () => !stillWanted(count) || now().player?.repeat === wanted);
});

export const shuffleToggles = afterOneStep((_, did) => {
  if (!tapped(did, "shuffle") || did.checked === undefined) return true;
  const { count } = now().asked;
  return soon(1, () => !stillWanted(count) || now().player?.shuffle === !did.checked);
});

export const favouriteToggles = afterOneStep((before, did) => {
  const was = before.player;
  if (!tapped(did, "favourite") || !was?.song || nearlyOver(before, 3)) return true;
  const wanted = /^Add/.test(did.name ?? "");
  return soon(1, () => !now().player || now().player!.favourite === wanted || now().player!.song !== was.song);
});

// --- Up Next ---------------------------------------------------------------------------

/** One row is marked as the current one, and it is the song in the player. */
export const upNextMarksTheCurrentSong = always(() => {
  const agrees = () => {
    const { queue, player } = now();
    if (!queue || !player?.song) return true;
    const marked = queue.filter((r) => r.current);
    return marked.length === 1 && marked[0].title === player.song;
  };
  return !now().alive || agrees() || soon(3, () => !now().alive || agrees());
});

const keys = (rows: Row[] | null) => (rows ?? []).map((r) => r.key).join();

/** A queue edit changes exactly the rows it names. */
const queueBecomes = (edit: (rows: Row[], i: number) => Row[], button: string) =>
  afterOneStep((before, did) => {
    if (did.what !== "Tap" || !did.on?.startsWith(`q-${button}-`) || !before.queue || !atRest(before)) return true;
    const i = before.queue.findIndex((r) => r.key === did.on!.slice(`q-${button}-`.length));
    if (i < 0) return true;
    const wanted = keys(edit(before.queue, i));
    const { count } = now().asked;
    return soon(2, () => !stillWanted(count) || !now().panelOpen || keys(now().queue) === wanted);
  });

const swap = (rows: Row[], i: number, j: number) => rows.map((r, k) => (k === i ? rows[j] : k === j ? rows[i] : r));

export const removeTakesOneRowOut = queueBecomes((rows, i) => rows.filter((_, k) => k !== i), "remove");
export const moveUpSwapsWithTheRowAbove = queueBecomes((rows, i) => swap(rows, i, i - 1), "up");
export const moveDownSwapsWithTheRowBelow = queueBecomes((rows, i) => swap(rows, i, i + 1), "down");

export const draggingKeepsEveryRow = afterOneStep((before, did) => {
  if (did.what !== "Drag" || !before.queue || !atRest(before)) return true;
  const sorted = (rows: Row[]) => rows.map((r) => r.key).sort().join();
  const { count } = now().asked;
  return soon(2, () => !stillWanted(count) || !now().queue || sorted(now().queue!) === sorted(before.queue!));
});

/** The song whose menu an item belongs to. */
const songOfMenu = (did: Did) => now().library.find((s) => did.on?.includes(s.id))?.title ?? null;

export const addToQueueGoesLast = afterOneStep((before, did) => {
  const song = songOfMenu(did);
  if (did.name !== "Add to queue" || !song || !before.queue || !atRest(before)) return true;
  const { count } = now().asked;
  return soon(2, () => !stillWanted(count) || !now().queue || (now().queue!.length === before.queue!.length + 1 && now().queue!.at(-1)!.title === song));
});

export const playNextGoesAfterTheCurrentSong = afterOneStep((before, did) => {
  const song = songOfMenu(did);
  if (did.name !== "Play next" || !song || !before.queue || !atRest(before) || nearlyOver(before, 3)) return true;
  const { count } = now().asked;
  return soon(2, () => {
    const queue = now().queue;
    if (!stillWanted(count) || !queue) return true;
    return queue.length === before.queue!.length + 1 && queue[queue.findIndex((r) => r.current) + 1]?.title === song;
  });
});

// --- Getting around ------------------------------------------------------------------------

const PAGES = ["Songs", "Albums", "Artists", "Favourite Songs"];

export const sidebarOpensItsPage = afterOneStep(
  (_, did) => did.what !== "Tap" || !did.on?.startsWith("side-row-") || !PAGES.includes(did.name!) || !now().settled || now().heading === did.name,
);

export const backReturnsToThePageBefore = always(() => {
  const start = now();
  return next(() => {
    const opened = only();
    if (!start.alive || !start.settled || start.nowPlaying || !start.heading || !opened?.on?.startsWith("side-row-") || !now().settled || now().heading === start.heading) return true;
    return next(() => only()?.what !== "Tap" || only()?.on !== "topbar-back" || !now().settled || now().heading === start.heading);
  });
});

/** One press closes one layer: the menu, then Up Next, then Now Playing. Focus never slides into a text field. */
export const escapeClosesOneLayer = afterOneStep((before, did) => {
  if (did.what !== "Press" || did.key !== "Escape" || !before.settled || !now().settled) return true;
  const is = now();
  if (is.focus?.role === "field" && before.focus?.role !== "field") return false;
  if (before.menu) return !is.menu && is.panelOpen === before.panelOpen && is.nowPlaying === before.nowPlaying;
  if (before.focus?.role === "field") return true;
  if (before.queue) return is.queue === null && is.nowPlaying === before.nowPlaying;
  return !before.nowPlaying || !is.nowPlaying;
});

/** A click on the bare part of the player bar or a panel does nothing to the page under it. */
export const clicksDoNotFallThrough = afterOneStep((before, did) => {
  if (did.what !== "TapAt" || !did.bare || before.menu || !atRest(before) || nearlyOver(before)) return true;
  const is = now();
  return is.heading === before.heading && is.player?.song === before.player?.song && is.player?.button === before.player?.button && is.nowPlaying === before.nowPlaying;
});

/** Words as the library's search index splits them: letters and digits, accents and case ignored. */
const words = (text: string) => text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean);

/** Every typed word starts a word of the title, the artist or the album, as the index matches. */
const matches = (song: Screen["library"][number], filter: string) =>
  filter.split(/\s+/).filter(Boolean).every((typed) => {
    const parts = words(typed);
    return [song.title, song.artist, song.album].some((field) => {
      const all = words(field);
      return all.some((_, i) => parts.every((part, k) => (k === parts.length - 1 ? all[i + k]?.startsWith(part) : all[i + k] === part)));
    });
  });

export const songsFilterShowsWhatMatches = always(() => {
  const agrees = () => {
    const { songs, library } = now();
    // A word with no letters or digits in it means nothing to the index.
    if (!songs || songs.filter.split(/\s+/).some((typed) => typed && words(typed).length === 0)) return true;
    const matching = library.filter((s) => matches(s, songs.filter)).map((s) => s.title);
    return matching.sort().join() === [...songs.titles].sort().join();
  };
  return !now().alive || agrees() || soon(2, () => !now().alive || agrees());
});

// --- Quitting and starting again -----------------------------------------------------------------

const restarted = (check: (was: Player, is: Player) => boolean) =>
  afterOneStep((before, did) => {
    const was = before.player;
    if (did.what !== "Restart" || !was?.song || before.slow !== null || nearlyOver(before, 3)) return true;
    // What was asked just before quitting may still have been on its way.
    if (before.now - before.asked.at < 1000) return true;
    return now().player !== null && check(was, now().player!);
  });

export const restartKeepsTheSong = restarted((was, is) => is.song === was.song);
export const restartStaysQuiet = restarted((_, is) => is.button === "Play");
export const restartKeepsTheVolume = restarted((was, is) => was.volume === null || is.volume === null || Math.abs(is.volume - was.volume) < 0.02);
export const restartKeepsRepeatAndShuffle = restarted(
  (was, is) => was.repeat === null || is.repeat === null || (is.repeat === was.repeat && is.shuffle === was.shuffle),
);
export const restartKeepsFavourites = restarted((was, is) => is.favourite === was.favourite);

// --- What a listener can do -------------------------------------------------------------------------

/** Mostly one thing at a time, sometimes before the last one is done, sometimes in the same instant. */
const pace = string({ Regexp: "calm|calm|hurried|hurried|with the next" });

const tap = (pattern: RegExp) =>
  actions(() => now().controls?.filter((c) => pattern.test(c.key) && c.role !== "slider").map((c) => ({ Tap: { on: c.key, pace } })) ?? []);

const PLAYER = /^(docked|floating)-/;
const SONG = /^track-.*-play$/;
const QUEUE = /^q-|^panel-tab/;
const GO = /^side-|^topbar-|^npf-|^card-|^artist-|^album-/;
const known = [PLAYER, SONG, QUEUE, GO];

const anythingElse = actions(
  () => now().controls?.filter((c) => !known.some((p) => p.test(c.key)) && c.role !== "slider").map((c) => ({ Tap: { on: c.key, pace } })) ?? [],
);

const otherClicks = actions(() =>
  (now().controls ?? []).flatMap((c): ActionTemplate[] =>
    c.role === "row" || SONG.test(c.key) || /^q-row-/.test(c.key) ? [{ DoubleTap: { on: c.key, pace } }, { RightClick: { on: c.key, pace: "calm" } }] : [],
  ),
);

const shortcuts = actions((): ActionTemplate[] => [
  ...[" ", "q", "l", "v", "m", "Escape", "ArrowLeft", "ArrowRight"].map((key) => ({ Press: { key, pace } })),
  { Press: { key: "ArrowRight", shift: true, pace } },
  { Press: { key: "ArrowUp", ctrl: true, pace } },
  { Press: { key: "ArrowDown", ctrl: true, pace } },
]);

const focusKeys = actions((): ActionTemplate[] => [
  ...["Tab", "Enter", "ArrowUp", "ArrowDown", "Home", "End", "PageDown", "Backspace"].map((key) => ({ Press: { key, pace } })),
  { Press: { key: "Tab", shift: true, pace } },
  { Press: { key: "a", cmd: true, pace } },
]);

/** Into whatever field has focus. Pieces of real names too, or a filter would never match. */
const typing = actions(() => {
  if (now().focus?.role !== "field") return now().controls?.filter((c) => c.role === "field").map((c) => ({ Tap: { on: c.key, pace } })) ?? [];
  return [
    { Type: { text: string({ Text: [1, 12] }), pace: "calm" } },
    { Type: { text: string({ Regexp: "[a-z ]{1,3}" }), pace: "calm" } },
    { Type: { text: string({ CharSet: ["Cairn", "north", "vector", "Signal"].map((Literal) => ({ Literal })) }), pace: "calm" } },
  ];
});

const sliding = actions(() =>
  (now().controls ?? []).filter((c) => /^(docked|floating)-(seek|volume)$/.test(c.key)).map((c) => ({ Slide: { on: c.key, from: integer([2, 98]), to: integer([0, 100]), pace } })),
);

const draggingRows = actions(() => {
  const rows = (now().controls ?? []).filter((c) => /^q-row-/.test(c.key));
  return rows.flatMap((a) => rows.filter((b) => b !== a).map((b) => ({ Drag: { from: a.key, to: b.key, pace: "calm" } })));
});

const anywhere = actions((): ActionTemplate[] => [{ TapAt: { x: integer([1, 99]), y: integer([1, 99]), pace: "calm" } }, { Wheel: { x: integer([5, 95]), y: integer([15, 80]), by: integer([40, 600]), pace } }]);

const time = actions(() => [{ Wait: { ms: integer([100, 900]) } }, { Wait: { ms: integer([1500, 3000]) } }]);

const slowSongs = actions(() =>
  !now().alive ? [] : now().slow !== null ? [{ LetGo: {} }] : now().library.map((s) => ({ SlowSong: { title: s.title } })),
);

const window = actions((): ActionTemplate[] => [{ Resize: { width: integer([720, 1500]), height: integer([520, 950]) } }, { Resize: { width: 1280, height: 820 } }]);

const restart = actions(() => [{ Restart: {} }]);

export const listener = weighted([
  [20, tap(SONG)],
  [20, tap(PLAYER)],
  [12, tap(QUEUE)],
  [10, tap(GO)],
  [6, anythingElse],
  [6, otherClicks],
  [12, shortcuts],
  [5, focusKeys],
  [5, typing],
  [6, sliding],
  [3, draggingRows],
  [5, anywhere],
  [6, time],
  [6, slowSongs],
  [2, window],
  [1, restart],
]);
