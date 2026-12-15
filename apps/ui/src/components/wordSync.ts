import type { Delivery } from './lyricDelivery';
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
  /** An entire unspaced phrase may share one timestamp. */
  wrap?: boolean;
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
      ...(letters.length > 1 && UNSPACED.test(body) ? { wrap: true } : {}),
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
 * moves from "i" into "ght" and sustains the ending as one shape.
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
  if (/^[йЙ]/u.test(letter.normalize('NFC'))) return false;
  const base = letter.normalize('NFD').charAt(0).toLowerCase();
  return VOWELS.test(base) && !(first && base === 'y');
};
export type Sound = 'vowel' | 'consonant' | 'silent';
const MARK = /^[\p{P}\p{S}]+$/u;
/** How a letter is sung: punctuation and symbols aren't, so they take none of the word's time. */
export const soundOf = (letter: string, first: boolean): Sound => (MARK.test(letter) ? 'silent' : isVowel(letter, first) ? 'vowel' : 'consonant');

/** A shared accent, timed independently of the fill's last few letters. */
interface Sustain { start: number; end: number; amount: number }

/**
 * One letter's part of the fill. The mask runs from `from` (the edge's
 * leading side meets the letter's lit copy) to `to` (its trailing side has
 * left) along `frames`. The middle of the edge crosses its ink from `reach`
 * to `done`. `own` includes time sustained after the sweep.
 */
export interface LetterSweep {
  from: number;
  to: number;
  reach: number;
  done: number;
  own: number;
  frames: Keyframe[];
  sound: Sound;
  sustain?: Sustain;
}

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
 * letter's before the release of a sustained ending. The soft edge's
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
  // Unvoiced inflections ("loved", "times") keep the stress on the stem.
  // After t/d or a sibilant the ending can be a separate syllable.
  if (english && last >= 3 && boxes[last - 1]!.silentE && sound[last - 2] === 'consonant'
    && sound.slice(0, last - 2).includes('vowel')
    && (/[^td]ed$/.test(word) || (/es$/.test(word) && !/(?:[sxzcg]|ch|sh)es$/.test(word)))) {
    sound[last - 1] = 'consonant';
  }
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
  // "own" describes the sound. For genuinely held words, smoothly gather the
  // ending into a calm, unhurried sweep instead of parking the edge on one
  // letter for seconds. Unheld words keep their full duration.
  const travel = own.slice();
  let nucleus = sound.lastIndexOf('vowel');
  while (nucleus > 0 && sound[nucleus - 1] === 'vowel') nucleus--;
  let tail = nucleus;
  let sustain: Sustain | undefined;
  const holding = holdWeight(duration);
  if (nucleus >= 0 && n > 1) {
    const lead = own.slice(0, nucleus).reduce((a, b) => a + b, 0);
    const spanMs = duration - lead;
    const count = lastSound - nucleus + 1;
    const limit = 260 + Math.min(200, count * 45);
    const width = cuts[lastSound + 1]! - cuts[nucleus]!;
    if (spanMs > 0 && width > 0) {
      const rawMix = 1 - Math.exp(-Math.max(0, spanMs - limit) / 220);
      const reveal = spanMs + Math.min(0, limit + 140 * rawMix - spanMs) * holding;
      // A vowel can own most of the sound without trapping the light on one
      // glyph. Blend toward even travel just enough to keep the fastest part
      // of this ending within twice the slowest speed, measured in px/ms.
      const pace = own.slice(nucleus, lastSound + 1).flatMap((ms, j) => {
        const width = lengths[nucleus + j]!;
        return width > 0 ? [ms / width] : [];
      });
      const excess = Math.max(0, Math.max(...pace) - 2 * Math.min(...pace));
      const mix = Math.max(rawMix * holding, excess / (excess + spanMs / width));
      for (let j = nucleus; j <= lastSound; j++) {
        const share = lengths[j]! / width;
        travel[j] = reveal * ((1 - mix) * own[j]! / spanMs + mix * share);
      }
    }
    // All letters in the ending share one peak and one release. Wait for
    // the last letter to start rising so the shared crest never anticipates it.
    const attack = start + travel.slice(0, lastSound).reduce((a, b) => a + b, 0);
    const amount = holding * Math.min(1, Math.max(0, (end - attack - 120) / 160));
    if (amount > 0) {
      tail = sound.slice(0, nucleus).includes('vowel') ? Math.max(firstSound, nucleus - 1) : firstSound;
      sustain = { start: attack, end, amount };
    }
  }
  let finish = start;
  const begins = travel.map(t => {
    const at = finish;
    finish += t;
    return at;
  });
  const paceOf = (i: number) => (lengths[i]! > 0 && travel[i]! > 0 ? travel[i]! / lengths[i]! : duration / span);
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
    if (c >= v1) return finish + (span + pad - v1 > 0 ? (exit * Math.min(c - v1, span + pad - v1)) / (span + pad - v1) : 0);
    let i = 0;
    while (i < n - 1 && c > cuts[i + 1]!) i++;
    const into = Math.min(Math.max(c - cuts[i]!, 0), lengths[i]!);
    return begins[i]! + (lengths[i]! ? (travel[i]! * into) / lengths[i]! : 0);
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
    return {
      from, to, reach, done: left, own: own[i]!, frames, sound: sound[i]!,
      ...(sustain && i >= tail ? { sustain } : {}),
    };
  });
}

/**
 * Where a sung letter floats to, and stays: the line it's on, and every line
 * sung before it, keep their letters up (lyrics.css holds finished lines
 * here). Nothing pulls a letter back down once it's been sung.
 */
export const REST = 'translateY(-0.12em)';
// The swell blooms gently into a shared crest, then breathes down over the hold.
const SWELL_MS = 520;
const SWELL_MIN_PEAK_MS = 220;
const SWELL_MAX_PEAK_MS = 440;
const SWELL_LIFT = 0.055;
const SWELL_SCALE = 0.045;
const SETTLE_MS = 380;
/** How much of the settle happens before the voice leaves the letter. */
const SETTLE_LEAD_MS = 200;
/** A hold this long or longer breathes all the way down from its peak before settling. */
const BREATHE_MS = 350;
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
const GLOW = 0.36;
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
const OPENER_LIFT_PER_WINDOW = 2.4;
const OPENER_LIFT_MIN_MS = 260;
const OPENER_GLOW = 0.5;
const OPENER_EASE_MS = 400;
/** An opener's glow peaks no later than this before its word ends, and takes at least this long to rise or ease. */
const OPENER_TAIL_MS = 120;
const OPENER_RISE_MIN_MS = 60;
const SWELL_GLOW = 0.6;
const OPENER_SWELL_GLOW = 0.66;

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
 * A held ending's swell, from when the wave enters (`entry <= start`) through
 * its shared crest (`peak`) to when the voice leaves (`done`): it blooms
 * uniformly (no vertical stretching), breathes down softly while held, and
 * settles onto the lifted line together. Optional `shift` (distance in em
 * from the ending's scale anchor) preserves original kerning across adjacent
 * letters as they scale uniformly together.
 */
export function swellPoses(start: number, done: number, grow = true, amount = 1, shift = 0, entry = start) {
  const sung = Math.max(done - start, 1);
  // Shorter holds get a smaller swell.
  const k = Math.min(1, sung / SWELL_MS) * amount;
  const lead = Math.min(SETTLE_LEAD_MS, sung * 0.42);
  const peak = start + Math.max(1, Math.min(sung - lead, Math.max(SWELL_MIN_PEAK_MS, Math.min(SWELL_MAX_PEAK_MS, sung * 0.48))));
  const easing = Math.max(peak, done - lead);
  const b = Math.min(1, (easing - peak) / BREATHE_MS);
  const begin = Math.min(entry, start);
  // Added on top of the letter's ordinary lift (composite: 'add'), so a note
  // barely held moves like any other letter. Uniform scale keeps letterforms
  // undistorted while `shift` keeps kerning intact across a shared ending.
  const pose = (lift: number, size: number) => {
    const move = shift ? `translateY(${-lift * k}em) translateX(${shift * size * k}em)` : `translateY(${-lift * k}em)`;
    return `${move} scale(${1 + (grow ? size : 0) * k})`;
  };
  const frames: (Keyframe & { at: number })[] = [
    { at: begin, transform: pose(0, 0), easing: SPRING },
    { at: peak, transform: pose(SWELL_LIFT, SWELL_SCALE), easing: SWAY },
    ...(easing > peak
      ? [{ at: easing, transform: pose(SWELL_LIFT - 0.02 * b, SWELL_SCALE - 0.015 * b), easing: SPRING }]
      : []),
    { at: done + SETTLE_MS - lead, transform: pose(0, 0) },
  ];
  if (easing <= peak) frames[1]!.easing = SPRING;
  return { frames, peak, begin };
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
 * light follows the voice. Held endings breathe together.
 */
export class SungLine {
  private tracks: Track[] = [];
  private moving: HTMLElement[] = [];
  private glowing: HTMLElement[] = [];
  private filling: HTMLElement[] = [];
  private readonly base: number;
  private startTime: number | undefined;
  private readonly id = String(++serial);
  private out: Animation[] = [];
  private releaseTimer: ReturnType<typeof setTimeout> | undefined;
  /** Where its letters were drawn when it was timed (see moved()). */
  private readonly layout: string;
  /** Easing home after the line ended: a seek cuts it (release(false)). */
  releasing = false;

  /**
   * `after` is when the line before ended, when it ran straight into this
   * one: the line's first word then opens a phrase only if there was a breath
   * between them. Without it (the first line, after a seek) it always does.
   */
  constructor(
    private readonly el: HTMLElement,
    words: Word[],
    private readonly reduced: boolean,
    after?: number,
    english: boolean | null = looksEnglish(words),
    delivery?: ReadonlyMap<Word, Delivery>,
  ) {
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
    // Read layout for the whole line before installing the first animation.
    // Interleaving animate() with offsetWidth forced a style flush per word.
    const measured = Array.from(units, unit => {
      const letters = [...unit.querySelectorAll<HTMLElement>('[data-c]')];
      const targets = letters.length ? letters : [unit];
      const em = parseFloat(getComputedStyle(unit).fontSize) || 0;
      return { unit, targets, em, boxes: this.boxes(targets, unit.hasAttribute('data-wrap')) };
    });
    words.forEach((w, i) => {
      const measurement = measured[i];
      if (!measurement) return;
      const { unit, targets, em, boxes } = measurement;
      // backing vocals follow the lead's words in the list, overlapping them in time
      const prev = words[i - 1];
      const opens = opensPhrase(w, prev ? prev.sourceEnd ?? prev.end : after);
      const sweeps = letterSweeps(w.start, w.end, boxes, edgeEm * em, {
        rtl: unit.hasAttribute('data-rtl'), bleed: bleedEm * em,
        english: english ?? silentEWord(w.text),
        word: w.text.trim().toLowerCase().replace(/[^\p{L}]/gu, ''),
      });
      // Punctuation isn't sung: it rises with the letter it hangs on (the one
      // before it, or after an opening quote), so a "!" is never left behind
      // while its word is up, and lights as the edge reaches it.
      const sounded = targets.map(t => soundOf(t.dataset.t ?? '', false) !== 'silent');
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
      const joined = unit.hasAttribute('data-joined');
      const rhythm = delivery?.get(w) ?? { speed: 0, accent: 0 };
      const x0 = boxes[0]?.x ?? 0;
      const sustainStartIdx = sweeps.findIndex((s) => s.sustain);
      let xAnchor: number | undefined;
      if (sustainStartIdx >= 0 && targets.length > 1 && em > 0) {
        const firstSoundIdx = sounded.findIndex(Boolean);
        let lastSoundIdx = targets.length - 1;
        while (lastSoundIdx > 0 && !sounded[lastSoundIdx]) lastSoundIdx--;
        const firstBox = boxes[sustainStartIdx]!;
        const lastBox = boxes[Math.max(sustainStartIdx, lastSoundIdx)]!;
        // Whole-word sustain blooms gently from its centre; a held suffix
        // anchors at its leading edge so prefix kerning stays locked.
        xAnchor = sustainStartIdx <= firstSoundIdx
          ? (firstBox.x + lastBox.x + lastBox.width) / 2 - x0
          : firstBox.x - x0;
      }
      targets.forEach((t, j) => {
        this.moving.push(t);
        this.glowing.push(t);
        const motion = timing[j]!;
        this.rise(t, w, motion, opens, targets.length === 1, joined, sweeps[j]!, rhythm);
        if (joined) return;
        const sustain = motion.sustain;
        if (sustain) {
          let shift = 0;
          if (xAnchor !== undefined && em > 0) {
            const b = boxes[j]!;
            const edge = sounded[j]
              ? b.x - x0 + b.width / 2
              : b.x - x0 >= xAnchor
                ? b.x - x0
                : b.x - x0 + b.width;
            shift = (edge - xAnchor) / em;
          }
          this.swell(t, sustain, opens, sounded[j]!, motion.reach, shift);
        } else if (targets.length === 1 && sounded[j] && /\p{L}/u.test(w.text) && holdWeight(w.end - w.start) > 0) {
          this.swell(t, { start: w.start, end: w.end, amount: holdWeight(w.end - w.start) }, opens, true, w.start, 0);
        } else {
          // A stressed non-held word gets a whisper-soft buoyant crest so the
          // phrase breathes with the vocal rhythm without stretching or snapping.
          const pulse = Math.max(0, (rhythm.accent - 0.15) / 0.85);
          if (pulse > 0) this.accentFloat(t, motion.reach, w.end, pulse);
        }
      });
    });
  }

  /** Whether its letters have moved since it was timed (a font loaded): it then needs timing afresh. */
  moved() {
    return layoutOf(this.el) !== this.layout;
  }

  /** Each letter's box along the word, read once as the line starts (transforms don't move it). */
  private boxes(targets: HTMLElement[], wrap: boolean) {
    // the first letter sung, past any opening quote: a "Y" there is a consonant
    const first = targets.findIndex((t) => soundOf(t.dataset.t ?? '', false) !== 'silent');
    // An unspaced phrase can wrap. Lay its advances end to end for timing
    // so a new visual row never restarts the sweep.
    let advance = 0;
    return targets.map((t, i) => {
      const width = t.offsetWidth;
      const x = wrap ? advance : t.offsetLeft;
      advance += width;
      const ch = t.dataset.t ?? '';
      return {
        x, width,
        ...(t.dataset.c !== undefined
          ? { sound: soundOf(ch, i === first), silentE: ch.toLowerCase() === 'e', y: ch.toLowerCase() === 'y' }
          : {}),
      };
    });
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
    light: LetterSweep,
    rhythm: Delivery,
  ) {
    const { done } = motion;
    let { reach } = motion;
    const [per, min, max] = whole
      ? [WHOLE_LIFT_PER_WINDOW, WHOLE_LIFT_MIN_MS, WHOLE_LIFT_MAX_MS]
      : opens
        ? [OPENER_LIFT_PER_WINDOW, OPENER_LIFT_MIN_MS, LIFT_MAX_MS]
        : [LIFT_PER_WINDOW, LIFT_MIN_MS, LIFT_MAX_MS];
    const normal = joined ? LIFT_MIN_MS : Math.min(max, Math.max(min, (done - reach) * per));
    const { speed, accent } = rhythm;
    // Keep several neighbouring letters mid-rise together even in brisk passages.
    const floor = whole ? 180 : 240;
    const lift = Math.max(floor, normal * (1 - 0.22 * speed));
    this.add(t, [{ transform: 'none' }, { transform: REST }], joined ? done : reach, lift, { easing: SPRING });
    const afterglow = AFTERGLOW_MS - speed * 240;
    const glowLevel = GLOW + 0.1 * accent * (1 - (motion.sustain?.amount ?? 0));
    // (punctuation moves with its letter but lights when the edge reaches it)
    reach = light.reach;
    const lit = Math.max(light.done, reach + 30);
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
        { at: peak, opacity: OPENER_GLOW + 0.05 * accent, easing: SPRING },
        { at: eased, opacity: glowLevel },
        { at: settled, opacity: glowLevel, easing: SPRING },
        { at: settled + afterglow, opacity: 0 },
      ];
    } else {
      const settled = Math.max(lit, w.end);
      glow = [
        { at: reach, opacity: 0, easing: SWAY },
        { at: lit, opacity: glowLevel },
        { at: settled, opacity: glowLevel, easing: SPRING },
        { at: settled + afterglow, opacity: 0 },
      ];
    }
    const [frames, span] = timed(reach, glow);
    this.add(t, frames, reach, span, { pseudoElement: '::before' });
  }

  /** Subtle vertical buoyancy on a stressed, non-held word. */
  private accentFloat(ch: HTMLElement, reach: number, wordEnd: number, amount: number) {
    const lift = 0.025 * amount;
    const crest = Math.min(wordEnd + 40, reach + Math.max(90, (wordEnd - reach) * 0.5));
    const endAt = Math.max(crest + 120, wordEnd + 180);
    const [frames, span] = timed(reach, [
      { at: reach, transform: 'translateY(0em)', easing: SWAY },
      { at: crest, transform: `translateY(${-lift}em)`, easing: SPRING },
      { at: endAt, transform: 'translateY(0em)' },
    ]);
    this.add(ch, frames, reach, span, { composite: 'add' });
  }

  /** One shared emphasis from the stressed sound through the end of the
   * word. Each letter enters smoothly as the wave reaches it and converges
   * onto one shared crest and release. Punctuation rides the baseline and
   * kerning shift without scaling. */
  private swell(ch: HTMLElement, { start, end, amount }: Sustain, opens: boolean, grow: boolean, reach: number, shift: number) {
    // Roll smoothly out of the letter's lift into the shared crest (never before
    // `reach` and never after `start`), avoiding a lockstep double-bump.
    const gap = Math.max(0, start - reach);
    const entry = start - 220 * (1 - Math.exp(-gap / 240));
    const { frames: poses, peak, begin } = swellPoses(start, end, grow, amount, shift, entry);
    const [lift, span] = timed(begin, poses);
    this.add(ch, lift, begin, span, { composite: 'add' });
    // The light blooms softly with the swell and breathes back down to the
    // word's glow by the time the voice leaves, so a held note never outshines
    // the word after it.
    const bloom = ((opens ? OPENER_SWELL_GLOW : SWELL_GLOW) - GLOW) * amount;
    // (brightness only: nothing about it to snap if the line hands off mid-swell)
    const [light, glow] = timed(begin, [
      { at: begin, opacity: 0, easing: SWAY },
      { at: peak, opacity: bloom, easing: SWAY },
      { at: Math.max(end, peak + 1), opacity: 0 },
    ]);
    this.add(ch, light, begin, glow, { pseudoElement: '::before', composite: 'add' });
  }

  /** All letters share one timeline origin. The lyrics clock already filters
   * provider jitter, so a second speed correction here would trail the voice. */
  sync(position: number, playing: boolean, seeked = false) {
    const t = position - this.base;
    if (!playing) {
      this.startTime = undefined;
      for (const { anim } of this.tracks) {
        if (anim.playState !== 'paused') anim.pause();
        if (anim.currentTime !== t) anim.currentTime = t;
      }
      return;
    }
    const start = Number(document.timeline.currentTime ?? 0) - t;
    // The compositor advances all tracks for free at 1x. Only adjust their
    // shared origin when a real correction has accumulated, or on seek/resume.
    if (!seeked && this.startTime !== undefined && Math.abs(start - this.startTime) < 1) return;
    this.startTime = start;
    for (const { anim, end } of this.tracks) {
      if (!seeked && t >= end && anim.playState === 'finished') continue;
      anim.startTime = start;
    }
  }

  /** The line is over: everything eases home from wherever it is. A seek cuts straight away. */
  release(animate: boolean) {
    const { el } = this;
    if (!animate) {
      if (this.releaseTimer !== undefined) {
        clearTimeout(this.releaseTimer);
        this.releaseTimer = undefined;
      }
      for (const { anim } of this.tracks) anim.cancel();
      for (const a of this.out) a.cancel();
      this.releasing = false;
      if (el.dataset.sing === this.id) el.classList.remove('sing', 'leaving');
      return;
    }
    if (this.releasing) return;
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
    this.releaseTimer = setTimeout(() => {
      this.releaseTimer = undefined;
      if (!this.releasing || el.dataset.sing !== this.id) return; // cut, or sung again since: the new SungLine owns it
      this.releasing = false;
      for (const { anim } of this.tracks) anim.cancel();
      for (const a of out) a.cancel();
      el.classList.remove('sing', 'leaving');
    }, Math.max(RELEASE_MS, fade) + 20);
  }
}
