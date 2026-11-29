import type { Word } from './lyricLines';

/**
 * A critically damped spring (no bounce), as a curve: the same shape at any
 * duration, settled to within 0.2% by the end. Words rise, swell, settle and
 * release on it, as --spring-lyric in motion.css.
 */
export const SPRING = 'linear(0, 0.03, 0.1, 0.19, 0.287, 0.383, 0.473, 0.555, 0.627, 0.69, 0.743, 0.789, 0.827, 0.859, 0.886, 0.907, 0.925, 0.94, 0.952, 0.961, 0.969, 0.975, 0.98, 0.984, 0.987, 0.99, 0.992, 0.994, 0.995, 0.996, 0.997, 0.998, 1)';
/** The swell breathing between its peak and its hold: a gentle sine. */
const SWAY = 'cubic-bezier(0.37, 0, 0.63, 1)';

/** A note held this long gets the letter swell. */
export const HELD_MS = 1000;

const graphemes = (text: string): string[] =>
  typeof Intl.Segmenter === 'function'
    ? [...new Intl.Segmenter(undefined, { granularity: 'grapheme' }).segment(text)].map((s) => s.segment)
    : [...text];

/** One sung word as rendered: its text, the space after it, and its letters when it's a held note. */
export interface SungUnit {
  /** Index into the line's words, in `[data-w]` order. */
  index: number;
  body: string;
  space: string;
  letters?: string[];
}

/** Scripts written without spaces: a line may break between any two of their units. */
const UNSPACED = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}]/u;

/**
 * A line's words, grouped so syllables of one word ("Some", "thing ") stay
 * on one line: each group runs up to a word that ends in a space, or to a
 * boundary next to Chinese or Japanese text, which has no spaces. Held notes
 * are split into letters, which swell one after another.
 */
export function sungGroups(words: Word[]): SungUnit[][] {
  const groups: SungUnit[][] = [];
  let group: SungUnit[] = [];
  words.forEach((w, index) => {
    const body = w.text.trimEnd();
    const space = w.text.slice(body.length);
    const letters = graphemes(body);
    group.push({ index, body, space, ...(w.end - w.start >= HELD_MS && letters.length > 1 ? { letters } : {}) });
    const next = words[index + 1]?.text ?? '';
    if (space || UNSPACED.test(Array.from(body).at(-1) ?? '') || UNSPACED.test(Array.from(next)[0] ?? '')) {
      groups.push(group);
      group = [];
    }
  });
  if (group.length) groups.push(group);
  return groups;
}

/**
 * Where a sung word floats to, and stays: the line it's on, and every line
 * sung before it, keep their words up (lyrics.css holds finished lines here).
 * Nothing pulls a word back down once it's been sung.
 */
export const REST = 'translateY(-0.12em)';
/** A held note's letters take this long to settle onto the lifted line, ending with the note. */
const SETTLE_MS = 600;
/** A word drifts up over its own length, within these bounds: slow enough to float, not pop. */
const FLOAT_MIN_MS = 600;
const FLOAT_MAX_MS = 1100;

/** Drift past this is a seek: jump straight there. Anything less is eased out. */
const JUMP_MS = 250;
/** Small drift is closed by running up to 25% fast or slow, never by a jump. */
const MAX_NUDGE = 0.25;
const NUDGE_PER_MS = 1 / 400;
const RELEASE_MS = 600;
/**
 * The fill: a soft-edged mask sweeps the bright copy across. The mask is
 * 2.2 words wide with a soft edge a fifth of the word wide at its centre, so
 * the edge's leading side meets the word as the word starts and its trailing
 * side leaves as the word ends: the light tracks the voice, never behind it.
 */
const SWEEP: Keyframe[] = [{ maskPosition: '100% 0' }, { maskPosition: '0% 0' }];

type Track = { anim: Animation; end: number };
/** Lyrics.tsx's scroll to the next line moves the lines themselves; a sung line leaves that alone. */
export const GLIDE_ID = 'lyric-glide';
let serial = 0;

/**
 * One sung line, animated with WAAPI. Every animation is laid out up front
 * from the word timing, so the browser runs the motion on its own clock;
 * the frame loop only corrects drift, pauses and seeks. Nothing overshoots,
 * and nothing comes back down: each word floats up as it's sung and stays
 * up, a soft glow follows the voice, and held notes swell letter by letter
 * and settle onto the lifted line by the note's end.
 */
export class SungLine {
  private tracks: Track[] = [];
  private moving: HTMLElement[] = [];
  private glowing: HTMLElement[] = [];
  private filling: HTMLElement[] = [];
  private readonly base: number;
  private readonly id = String(++serial);

  constructor(private readonly el: HTMLElement, words: Word[], private readonly reduced: boolean) {
    this.base = words[0]?.start ?? 0;
    // a line sung again (a seek back) drops whatever its last release left running
    for (const a of el.getAnimations({ subtree: true })) if (a.id !== GLIDE_ID) a.cancel();
    el.dataset.sing = this.id;
    el.classList.add('sing');
    const units = el.querySelectorAll<HTMLElement>('[data-w]');
    words.forEach((w, i) => {
      const unit = units[i];
      if (!unit) return;
      if (unit.querySelector('[data-c]')) this.held(unit, w);
      else this.word(unit, w);
    });
  }

  private add(target: HTMLElement, keyframes: Keyframe[], start: number, duration: number, extra: KeyframeAnimationOptions = {}) {
    const anim = target.animate(keyframes, { delay: start - this.base, duration: Math.max(1, duration), fill: 'both', ...extra });
    anim.pause();
    this.tracks.push({ anim, end: start - this.base + Math.max(1, duration) });
  }

  private word(unit: HTMLElement, w: Word) {
    const dur = w.end - w.start;
    this.filling.push(unit);
    // the bright copy sweeps across in time with the voice
    this.add(unit, SWEEP, w.start, dur, {
      pseudoElement: '::after',
      easing: this.reduced ? 'steps(1, jump-start)' : 'linear',
    });
    if (this.reduced) return;
    // it floats up as it's sung, and stays up
    this.moving.push(unit);
    this.glowing.push(unit);
    this.add(unit, [{ transform: 'none' }, { transform: REST }], w.start, Math.min(FLOAT_MAX_MS, Math.max(FLOAT_MIN_MS, dur)), { easing: SPRING });
    // a little light as it's sung, gone shortly after
    const window = dur + 800;
    this.add(unit, [
      { opacity: 0, easing: SPRING },
      { opacity: 0.42, offset: dur / window, easing: SPRING },
      { opacity: 0 },
    ], w.start, window, { pseudoElement: '::before' });
  }

  private held(unit: HTMLElement, w: Word) {
    const letters = [...unit.querySelectorAll<HTMLElement>('[data-c]')];
    const n = letters.length;
    const dur = w.end - w.start;
    // the fill crosses the word over the whole note, in time with the voice;
    // the swell rolls through the letters in its first half
    const slice = (dur * 0.55) / n;
    const fill = dur / n;
    letters.forEach((ch, i) => {
      const start = w.start + slice * i;
      this.filling.push(ch);
      if (this.reduced) {
        // reduced motion: the whole word lights at once, nothing moves
        this.add(ch, SWEEP, w.start, dur, { pseudoElement: '::after', easing: 'steps(1, jump-start)' });
        return;
      }
      this.moving.push(ch);
      this.glowing.push(ch);
      this.add(ch, SWEEP, w.start + fill * i, fill, { pseudoElement: '::after', easing: 'linear' });
      // The swell is over when the note is: each letter settles onto the
      // lifted line by the note's end (a short note's last letters get 900ms
      // in all), level with the words around it.
      const window = Math.max(w.end - start, 900);
      // the swell blooms over 600ms: slow enough to read as a breath, not a pop
      const peak = Math.min(0.45, 600 / window);
      const hold = Math.max(peak + 0.05, (window - SETTLE_MS) / window);
      this.add(ch, [
        { transform: 'none', easing: SPRING },
        { transform: 'translateY(-0.2em) scale(1.12)', offset: peak, easing: SWAY },
        { transform: 'translateY(-0.17em) scale(1.08)', offset: hold, easing: SPRING },
        { transform: REST },
      ], start, window);
      this.add(ch, [
        // the light blooms out with the swell, breathes while the note is held, then pulls in
        { opacity: 0, transform: 'scale(0.96)', easing: SPRING },
        { opacity: 0.82, transform: 'scale(1.02)', offset: peak, easing: SWAY },
        { opacity: 0.7, transform: 'none', offset: hold, easing: SWAY },
        { opacity: 0.18, transform: 'none' },
      ], start, window, { pseudoElement: '::before' });
    });
  }

  /** Keeps every animation on the playhead. Cheap when nothing drifted. */
  sync(position: number, playing: boolean) {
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
      if (anim.playState === 'finished' && t >= end) continue;
      const drift = t - now;
      // a finished animation stays finished whatever its rate: place it again
      if (Math.abs(drift) > JUMP_MS || anim.playState === 'paused' || anim.playState === 'finished') {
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
      return el.classList.remove('sing');
    }
    const from = this.moving.map((u) => getComputedStyle(u).transform);
    const glow = this.glowing.map((u) => getComputedStyle(u, '::before').opacity);
    for (const { anim } of this.tracks) if (anim.effect && (anim.effect as KeyframeEffect).pseudoElement !== '::after') anim.cancel();
    const opts = { duration: RELEASE_MS, easing: SPRING, fill: 'both' as const };
    const out: Animation[] = [];
    // Words stay up: anything still on its way up finishes the float, and
    // lyrics.css then holds the finished line at the same lift.
    this.moving.forEach((u, i) => {
      if (from[i] && from[i] !== 'none') out.push(u.animate([{ transform: from[i]! }, { transform: REST }], { ...opts, easing: SPRING }));
    });
    this.glowing.forEach((u, i) => out.push(u.animate([{ opacity: glow[i] }, { opacity: 0 }], { ...opts, pseudoElement: '::before' })));
    // the bright copy fades as the line dims, rather than the fill snapping off
    this.filling.forEach((u) => out.push(u.animate([{ opacity: 1 }, { opacity: 0 }], { ...opts, duration: 300, pseudoElement: '::after' })));
    setTimeout(() => {
      if (el.dataset.sing !== this.id) return; // sung again since; the new SungLine owns it
      for (const { anim } of this.tracks) anim.cancel();
      for (const a of out) a.cancel();
      el.classList.remove('sing');
    }, RELEASE_MS + 20);
  }
}
