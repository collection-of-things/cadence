import type { Word } from './lyricLines';

/**
 * A critically damped spring (no bounce), as a curve: the same shape at any
 * duration, settled to within 0.2% by the end. Letters rise, swell, settle and
 * release on it, as --spring-lyric in motion.css.
 */
export const SPRING = 'linear(0, 0.03, 0.1, 0.19, 0.287, 0.383, 0.473, 0.555, 0.627, 0.69, 0.743, 0.789, 0.827, 0.859, 0.886, 0.907, 0.925, 0.94, 0.952, 0.961, 0.969, 0.975, 0.98, 0.984, 0.987, 0.99, 0.992, 0.994, 0.995, 0.996, 0.997, 0.998, 1)';
/** The light coming up, and the swell breathing between its peak and its hold: a gentle sine. */
const SWAY = 'cubic-bezier(0.37, 0, 0.63, 1)';


const graphemes = (text: string): string[] =>
  typeof Intl.Segmenter === 'function'
    ? [...new Intl.Segmenter(undefined, { granularity: 'grapheme' }).segment(text)].map((s) => s.segment)
    : [...text];

/** One sung word as rendered: its text, the space after it, and its letters when they can move one by one. */
export interface SungUnit {
  /** Index into the line's words, in `[data-w]` order. */
  index: number;
  body: string;
  space: string;
  letters?: string[];
  /** A right-to-left word (never split): its fill sweeps from the right. */
  rtl?: true;
  /** A word of several letters in a script that can't split: it rises once it has all been sung. */
  joined?: true;
}

/** Scripts written without spaces: a line may break between any two of their units. */
const UNSPACED = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}]/u;
/**
 * Scripts whose letters stand on their own, left to right, so a word can be
 * split into letters without changing how it's drawn. Arabic, the Indic
 * scripts and others join or reorder their letters, and right-to-left text
 * would fill backwards: those words rise whole.
 */
const SEPARABLE = /^[\p{Script=Latin}\p{Script=Greek}\p{Script=Cyrillic}\p{Script=Armenian}\p{Script=Georgian}\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}\p{Script=Common}\p{Script=Inherited}]+$/u;

/**
 * A line's words, grouped so syllables of one word ("Some", "thing ") stay
 * on one line: each group runs up to a word that ends in a space, or to a
 * boundary next to Chinese or Japanese text, which has no spaces. Words are
 * split into letters wherever their script allows, so each letter rises as
 * it's sung.
 */
export function sungGroups(words: Word[]): SungUnit[][] {
  const groups: SungUnit[][] = [];
  let group: SungUnit[] = [];
  words.forEach((w, index) => {
    const body = w.text.trimEnd();
    const space = w.text.slice(body.length);
    const letters = graphemes(body);
    group.push({
      index,
      body,
      space,
      ...(letters.length > 1 && SEPARABLE.test(body) ? { letters } : {}),
      ...(isRtl(body) ? { rtl: true as const } : {}),
      ...(letters.length > 1 && !SEPARABLE.test(body) ? { joined: true as const } : {}),
    });
    const next = words[index + 1]?.text ?? '';
    if (space || UNSPACED.test(Array.from(body).at(-1) ?? '') || UNSPACED.test(Array.from(next)[0] ?? '')) {
      groups.push(group);
      group = [];
    }
  });
  if (group.length) groups.push(group);
  return groups;
}

/** Right-to-left scripts: their words fill from the right. */
const RTL = /[\p{Script=Arabic}\p{Script=Hebrew}\p{Script=Syriac}\p{Script=Thaana}\p{Script=Nko}]/u;
export const isRtl = (text: string) => RTL.test(text);

/**
 * Sung consonants are quick and vowels carry the note. Word timing comes a
 * syllable at a time, so inside one the fill gives each consonant at most
 * this long and lets the vowels share the rest: on a held "niiight" the light
 * rests on the "i" while it's held and crosses "ght" as the note releases.
 */
export const CONSONANT_MS = 70;
/** In a held word, each run of vowels before the held one is passed in at most this long. */
const HELD_LEAD_VOWEL_MS = 160;
/** A word is treated as held on its last vowel gradually, from this long to this long. */
const HOLD_FROM_MS = 700;
const HOLD_TO_MS = 1300;
/** How held a word of this length is, 0 to 1: its pacing and its swell grow with it, never switching on at once. */
export const holdWeight = (duration: number) => Math.min(1, Math.max(0, (duration - HOLD_FROM_MS) / (HOLD_TO_MS - HOLD_FROM_MS)));
/** A mark inside a word ("don't", "co-op") is crossed in this long. */
const MARK_MS = 30;
const VOWELS = /^[aeiouyæøœαεηιουωаеёиоуыэюяіїє]$/;
/** Whether a letter is sung as a vowel. A leading "y" is a consonant. */
export const isVowel = (letter: string, first: boolean) => {
  const base = letter.normalize('NFD').charAt(0).toLowerCase();
  return VOWELS.test(base) && !(first && base === 'y');
};
export type Sound = 'vowel' | 'consonant' | 'silent';
const MARK = /^[\p{P}\p{S}]+$/u;
/** How a letter is sung: punctuation and symbols aren't, so they take none of the word's time. */
export const soundOf = (letter: string, first: boolean): Sound => (MARK.test(letter) ? 'silent' : isVowel(letter, first) ? 'vowel' : 'consonant');

/**
 * One letter's part of the fill. The mask runs from `from` (the edge's
 * leading side meets the letter's lit copy) to `to` (its trailing side has
 * left) along `frames`. The voice is on the letter from `reach` to `done`,
 * while the middle of the edge crosses its ink (`own` long): that's when it
 * rises and lights.
 */
export interface LetterSweep { from: number; to: number; reach: number; done: number; own: number; frames: Keyframe[]; sound: Sound }

/**
 * Offsets as WAAPI requires them, in place: within 0..1 and never going
 * back, whatever floating point did to them (animate() throws otherwise).
 */
export function ordered<K extends Keyframe>(frames: K[]): K[] {
  let floor = 0;
  for (const k of frames) {
    if (typeof k.offset !== 'number') continue;
    k.offset = floor = Math.min(1, Math.max(floor, k.offset));
  }
  return frames;
}

const SWEEP: Keyframe[] = [{ maskPosition: '100% 0' }, { maskPosition: '0% 0' }];
const SWEEP_RTL: Keyframe[] = [{ maskPosition: '0% 0' }, { maskPosition: '100% 0' }];
/** The soft edge's way in before the voice, and out after it, at the pace of the letter beside it, but no longer than this. */
const APPROACH_MS = 80;
/** How long before the voice reaches a letter, or after it leaves, its soft edge may show. */
const FEATHER_MS = 90;

/**
 * The fill is one soft edge, `edge` wide, crossing the whole word. Its middle
 * is on the first letter's ink as the word starts and leaves the last
 * letter's as it ends, so the light is where the voice is: the soft edge's
 * leading half comes in just before (and its trailing half leaves just after)
 * the word, over at most APPROACH_MS, rather than taking sung time. Each
 * letter (at `x`, `width` wide, in the word's own coordinates) owns the
 * stretch from its start to the next letter's, crossed in the time the voice
 * spends on it, and gets the part of the crossing when the edge is over its
 * lit copy (which reaches `bleed` past its box), with keyframes wherever the
 * edge changes speed, so it passes across letters without a seam.
 */
export function letterSweeps(
  start: number,
  end: number,
  boxes: { x: number; width: number; sound?: Sound; silentE?: boolean; y?: boolean }[],
  edge: number,
  { rtl = false, bleed = 0, english = true, word = '' } = {},
): LetterSweep[] {
  const n = boxes.length;
  const x0 = boxes[0]?.x ?? 0;
  // the furthest any box reaches: tight kerning can pull a last narrow glyph in under its neighbour
  const span = n ? Math.max(...boxes.map((b) => b.x + b.width)) - x0 : 0;
  const duration = end - start;
  if (!(span > 0) || rtl) {
    // not laid out, or a right-to-left word (never split): even slices
    const step = duration / Math.max(1, n);
    return boxes.map((_, i) => ({
      from: start + step * i,
      to: start + step * (i + 1),
      reach: start + step * i,
      done: start + step * (i + 1),
      own: step,
      frames: rtl ? SWEEP_RTL : SWEEP,
      sound: boxes[i]!.sound ?? 'consonant',
    }));
  }
  const pad = edge / 2 + bleed;
  let edgeAt = 0;
  const cuts = boxes.map((b, i) => (i === 0 ? 0 : (edgeAt = Math.max(edgeAt, b.x - x0))));
  cuts.push(span);
  const lengths = boxes.map((_, i) => Math.max(0, cuts[i + 1]! - cuts[i]!));
  const length = lengths.reduce((a, b) => a + b, 0);
  // Punctuation is crossed in no time (unless the word is nothing else):
  // an opening quote lights with the first letter, a "!" with the last.
  const sound = boxes.map((b) => b.sound ?? 'consonant');
  // A final "e" after a consonant, in a word with an earlier vowel, is
  // mostly silent ("make", "love", "time"): crossed as quickly as a consonant.
  let last = sound.length - 1;
  while (last >= 0 && sound[last] === 'silent') last--;
  // Only in English (the song's language decides; elsewhere, as in
  // "siempre", the final e is sung), held or not ("dance", "once"), and not
  // after a vowel sound ending in "y" ("maybe": the "be" is sung).
  const yGlide = last > 2 && sound[last - 2] === 'vowel' && sound[last - 3] === 'vowel' && boxes[last - 2]!.y === true;
  if (
    english &&
    !SUNG_E.has(word) &&
    last > 1 &&
    boxes[last]!.silentE &&
    sound[last - 1] === 'consonant' &&
    sound.slice(0, last - 1).includes('vowel') &&
    !yGlide
  ) sound[last] = 'consonant';
  const voiced = sound.some((s) => s !== 'silent');
  // A mark inside a word ("don't", "co-op") is passed in a moment rather than
  // none, so the edge glides across it instead of jumping.
  const firstSound = sound.findIndex((x) => x !== 'silent');
  let lastSound = sound.length - 1;
  while (lastSound >= 0 && sound[lastSound] === 'silent') lastSound--;
  const inner = sound.map((x, i) => x === 'silent' && i > firstSound && i < lastSound);
  const heard = sound.map((x, i) => !voiced || x !== 'silent' || inner[i]!);
  const heardLength = lengths.reduce((a, l, i) => a + (heard[i] ? l : 0), 0) || length;
  const own = lengths.map((l, i) => (heard[i] ? (duration * l) / heardLength : 0));
  const vowelLength = lengths.reduce((a, l, i) => a + (sound[i] === 'vowel' ? l : 0), 0);
  if (vowelLength > 0 && sound.some((s) => s === 'consonant')) {
    let left = duration;
    own.forEach((t, i) => {
      if (sound[i] === 'consonant') left -= own[i] = Math.min(t, CONSONANT_MS);
      else if (inner[i]) left -= own[i] = Math.min(t, MARK_MS);
    });
    // A held word is held on its last vowel ("foreveeer", "tonaaaight"): the
    // vowels before it are passed through at speech pace, each run of them
    // ("ou", "ee") at most HELD_LEAD_VOWEL_MS, and the last run gets the rest.
    const runs: number[][] = [];
    sound.forEach((x, i) => {
      if (x !== 'vowel') return;
      const run = runs.at(-1);
      if (run && run.at(-1) === i - 1) run.push(i);
      else runs.push([i]);
    });
    const lengthOf = (run: number[]) => run.reduce((a, i) => a + lengths[i]!, 0);
    let rest = left;
    const holding = holdWeight(duration);
    runs.forEach((run, r) => {
      const share = (left * lengthOf(run)) / vowelLength;
      // phased in from HOLD_FROM_MS to HOLD_TO_MS, so a note a little longer
      // or shorter is paced a little differently, never all at once
      const time = r < runs.length - 1 ? share + (Math.min(share, HELD_LEAD_VOWEL_MS) - share) * holding : share;
      if (r < runs.length - 1) rest -= time;
      const total = r < runs.length - 1 ? time : 0;
      run.forEach((i) => (own[i] = (total * lengths[i]!) / (lengthOf(run) || 1)));
    });
    const held = runs.at(-1)!;
    held.forEach((i) => (own[i] = (rest * lengths[i]!) / (lengthOf(held) || 1)));
  }
  const begins = own.map((_, i) => start + own.slice(0, i).reduce((a, b) => a + b, 0));
  const paceOf = (i: number) => (lengths[i]! > 0 && own[i]! > 0 ? own[i]! / lengths[i]! : duration / span);
  // The voice is heard from the first sung letter to the last: punctuation
  // at either end (an opening quote, a "!") is part of the edge's way in or
  // out, crossed smoothly before or after the word, never in no time at all.
  let firstHeard = own.findIndex((t) => t > 0);
  if (firstHeard < 0) firstHeard = 0;
  let lastHeard = n - 1;
  while (lastHeard > firstHeard && !(own[lastHeard]! > 0)) lastHeard--;
  const v0 = cuts[firstHeard]!;
  const v1 = cuts[lastHeard + 1]!;
  const approach = Math.min(APPROACH_MS, (v0 + pad) * paceOf(firstHeard));
  const exit = Math.min(APPROACH_MS, (span + pad - v1) * paceOf(lastHeard));
  const at = (c: number) => {
    if (c <= v0) return start - (v0 + pad > 0 ? (approach * Math.min(v0 - c, v0 + pad)) / (v0 + pad) : 0);
    if (c >= v1) return end + (span + pad - v1 > 0 ? (exit * Math.min(c - v1, span + pad - v1)) / (span + pad - v1) : 0);
    let i = 0;
    while (i < n - 1 && c > cuts[i + 1]!) i++;
    const into = Math.min(Math.max(c - cuts[i]!, 0), lengths[i]!);
    return begins[i]! + (lengths[i]! ? (own[i]! * into) / lengths[i]! : 0);
  };
  return boxes.map((b, i) => {
    const lo = b.x - x0 - pad;
    const hi = b.x - x0 + b.width + pad;
    const inkFrom = b.x - x0;
    const inkTo = Math.min(b.x - x0 + b.width, span);
    const reach = at(inkFrom);
    const done = at(inkTo);
    // While the voice holds a vowel, the soft edge's leading half would spill
    // onto the next letter long before it's sung (and its trailing half linger
    // on the last). On each letter, the feather shows at most FEATHER_MS
    // before the voice reaches it and after it leaves.
    const when = (c: number) =>
      c < inkFrom ? Math.max(at(c), reach - (FEATHER_MS * (inkFrom - c)) / (inkFrom - lo))
        : c > inkTo ? Math.min(at(c), done + (FEATHER_MS * (c - inkTo)) / (hi - inkTo))
          : at(c);
    const from = when(lo);
    const to = when(hi);
    const steps = (a: number, z: number) => [1, 2, 3].map((k) => a + ((z - a) * k) / 4);
    const marks = [...new Set([lo, ...steps(lo, inkFrom), inkFrom, ...cuts.filter((c) => c > lo && c < hi), inkTo, ...steps(inkTo, hi), hi])]
      .filter((c) => c >= lo && c <= hi)
      .sort((a, z) => a - z);
    // a mark crossed in no time (a second "!") lights at once, and stays lit
    const frames = to > from
      ? marks.map((c) => ({ offset: (when(c) - from) / (to - from), maskPosition: `${(100 * (1 - (c - lo) / (hi - lo))).toFixed(3)}% 0` }))
      : SWEEP;
    ordered(frames);
    // The voice leaves the letter where its own stretch ends: a glyph kerned in
    // under the next one ("To") isn't still sung while that one is.
    const left = at(Math.min(inkTo, cuts[i + 1]!));
    return { from, to, reach, done: left, own: own[i]!, frames, sound: sound[i]! };
  });
}

/**
 * Where a sung letter floats to, and stays: the line it's on, and every line
 * sung before it, keep their letters up (lyrics.css holds finished lines
 * here). Nothing pulls a letter back down once it's been sung.
 */
export const REST = 'translateY(-0.12em)';
/**
 * In a held note (see holdWeight), a letter the voice stays on swells, from
 * nothing at SWELL_MIN_OWN_MS to fully at SWELL_FULL_OWN_MS: its bloom peaks this soon after it's reached (or by
 * 60% of its time left, never sooner than SWELL_MIN_PEAK_MS), holds, and
 * settles onto the lifted line once the note ends. A letter with less time
 * on it, like the quick consonants around the held vowel, rises like any
 * other: a swell squeezed into a few hundred ms would read as a jab.
 */
const SWELL_MIN_OWN_MS = 400;
const SWELL_FULL_OWN_MS = 600;
/** How much a letter swells for how long the voice stays on it, 0 to 1, growing with it rather than switching on. */
const swellOf = ({ own }: LetterSweep) => Math.min(1, Math.max(0, (own - SWELL_MIN_OWN_MS) / (SWELL_FULL_OWN_MS - SWELL_MIN_OWN_MS)));
const SWELL_MS = 600;
const SWELL_MIN_PEAK_MS = 280;
const SETTLE_MS = 350;
/** How much of the settle happens before the voice leaves the letter. */
const SETTLE_LEAD_MS = 200;
/** A hold this long or longer breathes all the way down from its peak before settling. */
const BREATHE_MS = 250;
/**
 * A letter rises over about three times as long as the edge takes to cross
 * it, so several neighbours are always mid-rise together: the word's top edge
 * reads as one smooth slope following the voice, never a staircase. A quick
 * syllable lifts briskly, a drawn-out one drifts up, within these bounds.
 */
const LIFT_PER_WINDOW = 3;
const LIFT_MIN_MS = 320;
const LIFT_MAX_MS = 900;
/**
 * A word that rises whole (one letter, or a script that can't split) has
 * the whole word as its window, so it rises over about its own length
 * instead: up by the time it's sung, not trailing behind it.
 */
const WHOLE_LIFT_PER_WINDOW = 1.2;
const WHOLE_LIFT_MIN_MS = 200;
const WHOLE_LIFT_MAX_MS = 600;
/** A letter's light, once its voice moves on: it fades as the next word's comes up. */
const AFTERGLOW_MS = 700;
const GLOW = 0.42;
/**
 * A word after a breath (a rest this long, or the start of a line or of the
 * backing vocals) opens a phrase. It lands: its letters rise a little more
 * crisply, and its light comes up brighter and eases back to the usual glow,
 * marking where the singer starts again. Words inside a phrase carry on from
 * each other at the gentler pace.
 */
const BREATH_MS = 220;
/** A word starting this long before the previous one ends is another voice (backing vocals, after the lead's words): it opens its own phrase. */
const VOICE_OVERLAP_MS = 100;
const OPENER_LIFT_PER_WINDOW = 2;
const OPENER_LIFT_MIN_MS = 220;
const OPENER_GLOW = 0.62;
const OPENER_EASE_MS = 400;
/** An opener's glow peaks no later than this before its word ends, and takes at least this long to rise or ease. */
const OPENER_TAIL_MS = 120;
const OPENER_RISE_MIN_MS = 60;
const SWELL_GLOW = 0.82;
const OPENER_SWELL_GLOW = 0.92;

/** Drift past this is a seek: jump straight there. Anything less is eased out. */
const JUMP_MS = 250;
/** Small drift is closed by running up to 25% fast or slow, never by a jump. */
const MAX_NUDGE = 0.25;
const NUDGE_PER_MS = 1 / 400;
const RELEASE_MS = 600;
// Production CSS can turn 810ms into .81s. WAAPI always needs milliseconds.
export function lyricDurationMs(value: string): number {
  const time = value.trim();
  const amount = parseFloat(time);
  if (!Number.isFinite(amount) || amount < 0) return 810;
  return time.endsWith('ms') ? amount : time.endsWith('s') ? amount * 1000 : 810;
}
/** The edge's width, and how far a lit letter reaches past its box, in em when lyrics.css doesn't say. */
const EDGE_EM = 0.45;
const BLEED_EM = 0.1;

/**
 * Whether a word opens a phrase, given when the singing before it ended
 * (`before`: the previous word, or the previous line's last word when this
 * line ran straight on from it; undefined at the start or after a seek). It
 * does after a breath, and when it comes in over that singing: another voice,
 * like backing vocals or the next singer in a duet.
 */
export const opensPhrase = (w: Word, before: number | undefined) =>
  before === undefined || w.start - before >= BREATH_MS || w.start < before - VOICE_OVERLAP_MS;

/** A CSS transition or animation (the stylesheet's), rather than one of ours. */
const cssDriven = (a: Animation) =>
  (typeof CSSTransition !== 'undefined' && a instanceof CSSTransition) || (typeof CSSAnimation !== 'undefined' && a instanceof CSSAnimation);

type Track = { anim: Animation; end: number; target: HTMLElement; pseudo: string | null | undefined };
/** Lyrics.tsx's scroll to the next line moves the lines themselves; a sung line leaves that alone. */
export const GLIDE_ID = 'lyric-glide';
let serial = 0;

/** Keyframes placed at times (ms) rather than offsets, over `from`..the last time. */
const timed = (from: number, frames: (Keyframe & { at: number })[]): [Keyframe[], number] => {
  const span = Math.max(1, frames.at(-1)!.at - from);
  return [ordered(frames.map(({ at, ...k }) => ({ ...k, offset: (at - from) / span }))), span];
};

/**
 * A held letter's swell, from when the voice reaches it (`start`) to when it
 * leaves (`done`): it blooms to its peak, breathes down a little while held,
 * and settles onto the lifted line, starting before the voice moves on so
 * two held vowels never swell at once. A shorter hold swells less, and
 * breathes down less the less time there is, so the pose never jumps.
 */
export function swellPoses(start: number, done: number, grow = true, amount = 1) {
  const sung = Math.max(done - start, 1);
  // a shorter hold, or a word only just long enough to count as held, swells less
  const k = Math.min(1, sung / SWELL_MS) * amount;
  const peak = start + Math.max(1, Math.min(sung - SETTLE_LEAD_MS, Math.max(SWELL_MIN_PEAK_MS, Math.min(SWELL_MS, sung * 0.6))));
  const easing = Math.max(peak, done - SETTLE_LEAD_MS);
  const b = Math.min(1, (easing - peak) / BREATHE_MS);
  // Added on top of the letter's ordinary lift (composite: 'add'), so a note
  // barely held moves exactly like any other letter. Without `grow`, a mark
  // beside the swelling letter keeps its height but not its size.
  const pose = (lift: number, size: number) => `translateY(${-lift * k}em) scale(${1 + (grow ? size : 0) * k})`;
  const frames: (Keyframe & { at: number })[] = [
    { at: start, transform: pose(0, 0), easing: SPRING },
    { at: peak, transform: pose(0.08, 0.12), easing: SWAY },
    ...(easing > peak ? [{ at: easing, transform: pose(0.08 - 0.03 * b, 0.12 - 0.04 * b), easing: SPRING }] : []),
    { at: done + SETTLE_MS - SETTLE_LEAD_MS, transform: pose(0, 0) },
  ];
  if (easing <= peak) frames[1]!.easing = SPRING;
  return { frames, peak };
}

/**
 * Each letter's swell timing: a run of vowels ("ou", "ai") is one sustained
 * sound, so its letters settle together when the run ends, but each begins
 * when the fill reaches it, never before. The sounds are the ones the fill
 * was timed by, so a leading "y" or a silent final "e" never joins a run.
 */
export function vowelRuns(sweeps: LetterSweep[]): LetterSweep[] {
  const vowel = sweeps.map((x) => x.sound === 'vowel');
  return sweeps.map((x, j) => {
    if (!vowel[j]) return x;
    let a = j;
    let z = j;
    while (a > 0 && vowel[a - 1]) a--;
    while (z < sweeps.length - 1 && vowel[z + 1]) z++;
    if (a === z) return x;
    const done = sweeps[z]!.done;
    return { ...x, done, own: done - x.reach };
  });
}

/**
 * Whether a song reads as English, the only language whose silent final "e"
 * we can guess at: lyrics come without a language, and in Spanish, Italian,
 * German or French ("gente", "Liebe") the final e is sung. A vote over the
 * whole song, on words that belong to one side only: "me", "in", "so", "la",
 * "die" and the like are common to several of these languages, or to
 * English lyrics, and don't count.
 */
const ENGLISH = new Set(['the', 'you', 'your', "you're", "i'm", "it's", "don't", "can't", 'and', 'my', 'we', 'love', 'baby', 'what', 'that', 'when', 'just', 'with', 'never', 'yeah', 'know', 'like', 'all', 'this', 'are', 'was', 'be', 'got', 'feel']);
const OTHER = new Set(['que', 'el', 'los', 'las', 'del', 'por', 'con', 'una', 'und', 'der', 'das', 'ich', 'nicht', 'dich', 'mich', 'che', 'non', 'il', 'di', 'per', 'sono', 'je', 'est', 'les', 'et', 'pas', 'une', 'mais', 'y', 'mi', 'tu', 'te', 'yo', 'es', 'ist', 'du', 'ti', 'amor', 'corazón']);
const tokens = (words: Word[]) =>
  words.map((w) => w.text.trim().toLowerCase().replace(/[\u2018\u2019\u02bc]/g, "'").replace(/[^\p{L}']/gu, '')).filter(Boolean);
/** English words whose final e is sung, whatever the rule says. */
const SUNG_E = new Set(['karaoke', 'recipe', 'cafe', 'coyote', 'finale', 'sesame', 'apostrophe', 'catastrophe', 'epitome', 'anemone', 'ukulele', 'guacamole', 'tamale', 'hyperbole', 'macrame', 'kamikaze', 'karate']);
/** Words whose final e is silent, used when a song's language can't be told. */
const SILENT_E = new Set(['dance', 'chance', 'once', 'since', 'change', 'strange', 'house', 'else', 'sense', 'edge', 'time', 'love', 'life', 'home', 'fire', 'more', 'here', 'mine', 'alone', 'gone', 'come', 'some', 'done', 'one', 'made', 'make', 'take', 'face', 'place', 'gave', 'hope', 'stone', 'shine', 'smile', 'while', 'side', 'ride', 'line', 'name', 'same', 'came', 'save', 'wave', 'night-time', 'sure', 'care', 'there', 'where', 'whole', 'before', 'inside', 'outside', 'goodbye']);
export const silentEWord = (text: string) => SILENT_E.has(text.trim().toLowerCase().replace(/[^\p{L}-]/gu, ''));
/** English, not English, or null when the song gives no sign either way. */
export const looksEnglish = (words: Word[]): boolean | null => {
  let english = 0;
  let other = 0;
  // each word once: a hook repeated through every chorus doesn't decide it
  for (const t of new Set(tokens(words))) {
    if (ENGLISH.has(t)) english++;
    else if (OTHER.has(t)) other++;
  }
  return english === other ? null : english > other;
};

/** A line's letter boxes (positions don't include transforms). */
const layoutOf = (el: HTMLElement) =>
  [...el.querySelectorAll<HTMLElement>('[data-c], [data-w]:not(.split)')].map((t) => `${t.offsetLeft},${t.offsetWidth}`).join(' ');

/**
 * One sung line, animated with WAAPI. Every animation is laid out up front
 * from the word timing, so the browser runs the motion on its own clock;
 * the frame loop only corrects drift, pauses and seeks. Nothing overshoots,
 * and nothing comes back down: each letter floats up as the fill reaches it
 * and stays up, while the letters still to come wait on the line. A soft
 * light follows the voice, and held notes swell letter by letter.
 */
export class SungLine {
  private tracks: Track[] = [];
  private moving: HTMLElement[] = [];
  private glowing: HTMLElement[] = [];
  private filling: HTMLElement[] = [];
  private readonly base: number;
  private readonly id = String(++serial);
  private out: Animation[] = [];
  /** Where its letters were drawn when it was timed (see moved()). */
  private readonly layout: string;
  /** Easing home after the line ended: a seek cuts it (release(false)). */
  releasing = false;

  /**
   * `after` is when the line before ended, when it ran straight into this
   * one: the line's first word then opens a phrase only if there was a breath
   * between them. Without it (the first line, after a seek) it always does.
   */
  constructor(private readonly el: HTMLElement, words: Word[], private readonly reduced: boolean, after?: number, english: boolean | null = looksEnglish(words)) {
    this.base = words[0]?.start ?? 0;
    // a line sung again (a seek back) drops whatever its last release left running
    // (only its own: the line's CSS transitions, like the Now Playing scale
    // spring as it becomes active, carry on)
    for (const a of el.getAnimations({ subtree: true })) if (a.id !== GLIDE_ID && !cssDriven(a)) a.cancel();
    el.dataset.sing = this.id;
    el.classList.remove('leaving');
    el.classList.add('sing');
    const style = getComputedStyle(el);
    const edgeEm = parseFloat(style.getPropertyValue('--lyric-edge')) || EDGE_EM;
    const bleedEm = parseFloat(style.getPropertyValue('--lyric-bleed')) || BLEED_EM;
    const units = el.querySelectorAll<HTMLElement>('[data-w]');
    this.layout = layoutOf(el);
    words.forEach((w, i) => {
      const unit = units[i];
      if (!unit) return;
      // backing vocals follow the lead's words in the list, overlapping them in time
      const prev = words[i - 1];
      const opens = opensPhrase(w, prev ? prev.end : after);
      const letters = [...unit.querySelectorAll<HTMLElement>('[data-c]')];
      const targets = letters.length ? letters : [unit];
      const em = parseFloat(getComputedStyle(unit).fontSize) || 0;
      const sweeps = letterSweeps(w.start, w.end, this.boxes(targets), edgeEm * em, { rtl: unit.hasAttribute('data-rtl'), bleed: bleedEm * em, english: english ?? silentEWord(w.text), word: w.text.trim().toLowerCase().replace(/[^\p{L}]/gu, '') });
      // Punctuation isn't sung: it rises with the letter it hangs on (the one
      // before it, or after an opening quote), so a "!" is never left behind
      // while its word is up, and lights as the edge reaches it.
      const sounded = targets.map((t) => t.dataset.c === undefined || soundOf(t.dataset.t ?? '', false) !== 'silent');
      const anchor = (j: number) => {
        for (let k = j; k >= 0; k--) if (sounded[k]) return k;
        for (let k = j; k < targets.length; k++) if (sounded[k]) return k;
        return j;
      };
      const follows = (j: number): LetterSweep => {
        if (sounded[j] || anchor(j) === j) return sweeps[j]!;
        return sweeps[anchor(j)]!;
      };
      const timing = targets.map((_, j) => follows(j));
      // the fill is one edge along the word, punctuation included
      this.fill(targets, w, sweeps);
      if (this.reduced) return;
      const held = holdWeight(w.end - w.start);
      const joined = unit.hasAttribute('data-joined');
      // A run of vowels ("ou", "ee") is one sustained sound: it swells once,
      // together, rather than letter by letter.
      const swelling = vowelRuns(sweeps);
      targets.forEach((t, j) => {
        this.moving.push(t);
        this.glowing.push(t);
        const sweep = timing[j]!;
        // punctuation rises with its letter but never swells: two boxes growing toward each other close the gap between them
        // how much it swells is down to how long the voice is on this letter; its run sets when it settles
        if (held > 0 && !joined && sounded[j] && swellOf(sweeps[j]!) > 0) this.swell(t, w, sweeps[j]!, swelling[j]!, opens, held * swellOf(sweeps[j]!), targets.length === 1);
        else {
          const a = anchor(j);
          const anchorSwells = !sounded[j] && a !== j && held > 0 && !joined && swellOf(sweeps[a]!) > 0;
          this.rise(t, w, sweep, opens, targets.length === 1, joined, sweeps[j]!, anchorSwells ? swelling[a] : undefined, held * swellOf(sweeps[a]!));
        }
      });
    });
  }

  /** Whether its letters have moved since it was timed (a font loaded): it then needs timing afresh. */
  moved() {
    return layoutOf(this.el) !== this.layout;
  }

  /** Each letter's box along the word, read once as the line starts (transforms don't move it). */
  private boxes(targets: HTMLElement[]) {
    // the first letter sung, past any opening quote: a "Y" there is a consonant
    const first = targets.findIndex((t) => soundOf(t.dataset.t ?? '', false) !== 'silent');
    return targets.map((t, i) => ({
      x: t.offsetLeft,
      width: t.offsetWidth,
      ...(t.dataset.c !== undefined
        ? { sound: soundOf(t.dataset.t ?? '', i === first), silentE: (t.dataset.t ?? '').toLowerCase() === 'e', y: (t.dataset.t ?? '').toLowerCase() === 'y' }
        : {}),
    }));
  }

  private add(target: HTMLElement, keyframes: Keyframe[], start: number, duration: number, extra: KeyframeAnimationOptions = {}) {
    const anim = target.animate(keyframes, { delay: start - this.base, duration: Math.max(1, duration), fill: 'both', ...extra });
    // A finished animation under a later one on the same property (the swell
    // added over a letter's lift) would be removed by the browser, dropping
    // the letter back to the line: keep it; cancel() still ends it.
    anim.persist();
    anim.pause();
    this.tracks.push({ anim, end: start - this.base + Math.max(1, duration), target, pseudo: extra.pseudoElement });
  }

  private fill(targets: HTMLElement[], w: Word, sweeps: LetterSweep[]) {
    targets.forEach((t, i) => {
      const { from, to, frames } = sweeps[i]!;
      this.filling.push(t);
      // reduced motion: the whole word lights at once as it starts, nothing moves
      if (this.reduced) this.add(t, [frames[0]!, frames.at(-1)!], w.start, w.end - w.start, { pseudoElement: '::after', easing: 'steps(1, jump-start)' });
      else this.add(t, frames, from, to - from, { pseudoElement: '::after', easing: 'linear' });
    });
  }

  /**
   * A letter rises as the middle of the fill reaches it, and stays up. A word
   * in a script that can't split (`joined`) rises once it has all been sung,
   * so no letter moves before the voice reaches it.
   */
  private rise(
    t: HTMLElement,
    w: Word,
    motion: LetterSweep,
    opens: boolean,
    whole: boolean,
    joined: boolean,
    light: LetterSweep = motion,
    swelling?: LetterSweep,
    amount = 1,
  ) {
    const { done } = motion;
    let { reach } = motion;
    const [per, min, max] = whole
      ? [WHOLE_LIFT_PER_WINDOW, WHOLE_LIFT_MIN_MS, WHOLE_LIFT_MAX_MS]
      : opens
        ? [OPENER_LIFT_PER_WINDOW, OPENER_LIFT_MIN_MS, LIFT_MAX_MS]
        : [LIFT_PER_WINDOW, LIFT_MIN_MS, LIFT_MAX_MS];
    const lift = joined ? LIFT_MIN_MS : Math.min(max, Math.max(min, (done - reach) * per));
    this.add(t, [{ transform: 'none' }, { transform: REST }], joined ? done : reach, lift, { easing: SPRING });
    if (swelling) {
      // a mark beside a swelling letter rides its height (not its size), so it never hangs below it
      const [frames, span] = timed(swelling.reach, swellPoses(swelling.reach, swelling.done, false, amount).frames);
      this.add(t, frames, swelling.reach, span, { composite: 'add' });
    }
    // (punctuation moves with its letter but lights when the edge reaches it)
    reach = light.reach;
    const lit = Math.max(light.done, reach);
    // Its light comes up while the voice is on it, stays while the word is
    // sung, and fades as the next word's comes up. An opener's comes up
    // brighter and eases back to the usual glow by the end of the word, so it
    // never outshines the word after it.
    let glow: (Keyframe & { at: number })[];
    if (opens && w.end - reach >= OPENER_TAIL_MS + OPENER_RISE_MIN_MS) {
      // Peaks as the voice finishes the letter, but inside the word, and is
      // back to the usual glow by the word's end. A letter reached too late
      // in the word for that takes the usual glow.
      const peak = Math.max(reach + Math.min(OPENER_RISE_MIN_MS, (lit - reach) / 2), Math.min(lit, w.end - OPENER_TAIL_MS));
      const eased = Math.max(peak + OPENER_RISE_MIN_MS, Math.min(peak + OPENER_EASE_MS, w.end));
      const settled = Math.max(eased, lit, w.end);
      glow = [
        { at: reach, opacity: 0, easing: SWAY },
        { at: peak, opacity: OPENER_GLOW, easing: SPRING },
        { at: eased, opacity: GLOW },
        { at: settled, opacity: GLOW, easing: SPRING },
        { at: settled + AFTERGLOW_MS, opacity: 0 },
      ];
    } else {
      const settled = Math.max(lit, w.end);
      glow = [
        { at: reach, opacity: 0, easing: SWAY },
        { at: lit, opacity: GLOW },
        { at: settled, opacity: GLOW, easing: SPRING },
        { at: settled + AFTERGLOW_MS, opacity: 0 },
      ];
    }
    const [frames, span] = timed(reach, glow);
    this.add(t, frames, reach, span, { pseudoElement: '::before' });
  }

  /**
   * A held letter swells while the voice is on it: it blooms, peaks, holds,
   * and settles onto the lifted line as the voice moves on to the next letter,
   * its light easing back to the word's glow.
   */
  private swell(ch: HTMLElement, w: Word, own: LetterSweep, run: LetterSweep, opens: boolean, amount: number, whole: boolean) {
    // the ordinary lift and light, timed by the letter itself as any letter's
    // are, so a barely held note moves exactly like an unheld one...
    this.rise(ch, w, own, opens, whole, false);
    // ...and the swell on top, over its vowel run, as much as the note is held
    const { reach: start, done } = run;
    const { frames: poses, peak } = swellPoses(start, done, true, amount);
    const [lift, span] = timed(start, poses);
    this.add(ch, lift, start, span, { composite: 'add' });
    // The light blooms out with the swell and breathes back down to the
    // word's glow by the time the voice leaves the letter, so a held note
    // never outshines the word after it.
    const bloom = ((opens ? OPENER_SWELL_GLOW : SWELL_GLOW) - GLOW) * amount;
    // (brightness only: nothing about it to snap if the line hands off mid-swell)
    const [light, glow] = timed(start, [
      { at: start, opacity: 0, easing: SPRING },
      { at: peak, opacity: bloom, easing: SWAY },
      { at: Math.max(done, peak + 1), opacity: 0 },
    ]);
    this.add(ch, light, start, glow, { pseudoElement: '::before', composite: 'add' });
  }

  /** Keeps every animation on the playhead. Cheap when nothing drifted. */
  /** `seeked`: the playhead was moved, so everything goes straight there rather than catching up. */
  sync(position: number, playing: boolean, seeked = false) {
    const t = position - this.base;
    // This frame's time: placing an animation by its start time takes effect
    // now, where play() would wait a frame or two and start behind.
    const frame = Number(document.timeline.currentTime ?? 0);
    for (const { anim, end } of this.tracks) {
      const now = Number(anim.currentTime ?? 0);
      if (!playing) {
        if (anim.playState !== 'paused') anim.pause();
        if (Math.abs(now - t) > 1) anim.currentTime = t;
        continue;
      }
      // finished and still behind us: leave it resting on its last frame
      if (!seeked && anim.playState === 'finished' && t >= end) continue;
      const drift = t - now;
      // a finished animation stays finished whatever its rate: place it again
      if (seeked || Math.abs(drift) > JUMP_MS || anim.playState === 'paused' || anim.playState === 'finished') {
        anim.playbackRate = 1;
        anim.startTime = frame - t;
      } else {
        // the lyrics clock eases toward the reported position; follow it by
        // speed, so the sweep never hops
        const rate = 1 + Math.max(-MAX_NUDGE, Math.min(MAX_NUDGE, drift * NUDGE_PER_MS));
        if (Math.abs(anim.playbackRate - rate) > 0.02) anim.updatePlaybackRate(rate);
      }
    }
  }

  /** The line is over: everything eases home from wherever it is. A seek cuts straight away. */
  release(animate: boolean) {
    const { el } = this;
    if (!animate) {
      for (const { anim } of this.tracks) anim.cancel();
      for (const a of this.out) a.cancel();
      this.releasing = false;
      if (el.dataset.sing === this.id) el.classList.remove('sing', 'leaving');
      return;
    }
    this.releasing = true;
    const from = this.moving.map((u) => getComputedStyle(u).transform);
    const glow = this.glowing.map((u) => getComputedStyle(u, '::before').opacity);
    // Motion that will be home (lifted, or dark) within the release's own
    // time, like a held note's settle, runs to its end as scheduled; the rest
    // is taken over from wherever it is.
    // A letter's lift (or its light) is kept only if every layer of it (the
    // ordinary lift and a swell over it) can finish in time; otherwise all of
    // them are taken over together, so no layer is left to snap.
    const motion = this.tracks.filter((x) => x.pseudo !== '::after');
    // already home (finished), or will be within the release
    const fits = ({ anim, end }: Track) =>
      anim.playState === 'finished' || (anim.playState === 'running' && end - Number(anim.currentTime ?? 0) <= RELEASE_MS);
    const blocked = { move: new Set<HTMLElement>(), glow: new Set<HTMLElement>() };
    for (const x of motion) if (!fits(x)) (x.pseudo ? blocked.glow : blocked.move).add(x.target);
    const keep = { move: new Set<HTMLElement>(), glow: new Set<HTMLElement>() };
    for (const x of motion) {
      const group = x.pseudo ? 'glow' : 'move';
      if (blocked[group].has(x.target)) x.anim.cancel();
      else {
        // no more drift correction: it finishes at the song's own pace
        if (x.anim.playState === 'running') x.anim.updatePlaybackRate(1);
        keep[group].add(x.target);
      }
    }
    const opts = { duration: RELEASE_MS, easing: SPRING, fill: 'both' as const };
    const out = this.out;
    // Letters stay up: anything still on its way up finishes the float, and
    // lyrics.css then holds the finished line at the same lift. Letters the
    // voice hadn't reached yet (the next line came in over this one) rise
    // from the line rather than jumping there.
    this.moving.forEach((u, i) => {
      if (!keep.move.has(u)) out.push(u.animate([{ transform: from[i] || 'none' }, { transform: REST }], opts));
    });
    this.glowing.forEach((u, i) => {
      if (!keep.glow.has(u)) out.push(u.animate([{ opacity: glow[i] }, { opacity: 0 }], { ...opts, pseudoElement: '::before' }));
    });
    // The bright copy fades on the line's own colour change (--t-lyric),
    // while the words beneath follow the line's colour: one dim, not two.
    const fade = lyricDurationMs(getComputedStyle(el).getPropertyValue('--t-lyric'));
    el.classList.add('leaving');
    this.filling.forEach((u) => out.push(u.animate([{ opacity: 1 }, { opacity: 0 }], { ...opts, duration: fade, pseudoElement: '::after' })));
    setTimeout(() => {
      if (!this.releasing || el.dataset.sing !== this.id) return; // cut, or sung again since: the new SungLine owns it
      this.releasing = false;
      for (const { anim } of this.tracks) anim.cancel();
      for (const a of out) a.cancel();
      el.classList.remove('sing', 'leaving');
    }, Math.max(RELEASE_MS, fade) + 20);
  }
}
