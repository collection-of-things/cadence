// Generates tests/fixtures/word-timeline-fixture.json using the Electron app's real SungLine
// keyframes. It is not part of the apps' test suites; run it explicitly with vitest when the
// TypeScript word-motion implementation changes.
import { writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { describe, it } from 'vitest';
import { lyricDelivery } from '../../../../apps/ui/src/components/lyricDelivery';
import { looksEnglish, SPRING, SungLine } from '../../../../apps/ui/src/components/wordSync';
import type { Word } from '../../../../apps/ui/src/components/lyricLines';

type MockEl = {
  dataset: Record<string, string | undefined>;
  classList: { add(...c: string[]): void; remove(...c: string[]): void; has(c: string): boolean };
  offsetLeft: number;
  offsetWidth: number;
  children: MockEl[];
  attrs: Set<string>;
  classes: Set<string>;
  anims: any[];
  hasAttribute(name: string): boolean;
  querySelectorAll(sel: string): MockEl[];
  getAnimations(): any[];
  animate(frames: any[], options?: any): any;
};

function makeEl(opts: { text?: string; left?: number; width?: number; attrs?: string[]; classes?: string[]; children?: MockEl[]; letter?: boolean } = {}): MockEl {
  const classes = new Set<string>(opts.classes ?? []);
  const attrs = new Set(opts.attrs ?? []);
  const anims: any[] = [];
  const el: MockEl = {
    dataset: {
      ...(opts.text !== undefined ? { t: opts.text } : {}),
      ...(opts.letter ? { c: '' } : {}),
    },
    classList: {
      add: (...c) => c.forEach((x) => classes.add(x)),
      remove: (...c) => c.forEach((x) => classes.delete(x)),
      has: (c) => classes.has(c),
    },
    offsetLeft: opts.left ?? 0,
    offsetWidth: opts.width ?? 16,
    children: opts.children ?? [],
    attrs,
    classes,
    anims,
    hasAttribute: (name) => attrs.has(name),
    querySelectorAll(sel: string) {
      const all: MockEl[] = [];
      const visit = (node: MockEl) => {
        for (const child of node.children) {
          const isW = child.attrs.has('data-w');
          const isC = child.dataset.c !== undefined;
          if ((sel === '[data-w]' && isW) || (sel === '[data-c]' && isC) || (sel === '[data-c], [data-w]:not(.split)' && (isC || (isW && !child.classes.has('split'))))) all.push(child);
          visit(child);
        }
      };
      visit(el);
      return all;
    },
    getAnimations() {
      return [...anims, ...el.children.flatMap((c) => c.getAnimations())];
    },
    animate(frames, options = {}) {
      const rec = { target: el, frames, options, playState: 'paused', currentTime: 0, startTime: null, id: '', cancel() {}, pause() {}, persist() {} };
      anims.push(rec);
      return rec;
    },
  };
  return el;
}

function buildLine(words: Word[]) {
  let x = 0;
  const units = words.map((word) => {
    const body = word.text.trimEnd();
    const letters = [...body];
    if (letters.length === 1) {
      const unit = makeEl({ text: body, left: x, width: 16, attrs: ['data-w'] });
      x += 24;
      return unit;
    }
    const chs = letters.map((ch) => {
      const c = makeEl({ text: ch, left: x, width: 16, letter: true });
      x += 16;
      return c;
    });
    x += 8;
    return makeEl({ children: chs, attrs: ['data-w'], classes: ['split'] });
  });
  return makeEl({ children: units });
}

function spring(progress: number) {
  const values = [0, 0.03, 0.1, 0.19, 0.287, 0.383, 0.473, 0.555, 0.627, 0.69, 0.743, 0.789, 0.827, 0.859, 0.886, 0.907, 0.925, 0.94, 0.952, 0.961, 0.969, 0.975, 0.98, 0.984, 0.987, 0.99, 0.992, 0.994, 0.995, 0.996, 0.997, 0.998, 1];
  if (!(progress > 0)) return 0;
  if (progress >= 1) return 1;
  const at = progress * (values.length - 1);
  const i = Math.floor(at);
  const p = at - i;
  return values[i]! + (values[i + 1]! - values[i]!) * p;
}

function cubicBezier(x1: number, y1: number, x2: number, y2: number, x: number) {
  if (x <= 0) return 0;
  if (x >= 1) return 1;
  const curve = (t: number, a: number, b: number) => 3 * (1 - t) ** 2 * t * a + 3 * (1 - t) * t ** 2 * b + t ** 3;
  const derivative = (t: number, a: number, b: number) => 3 * (1 - t) ** 2 * a + 6 * (1 - t) * t * (b - a) + 3 * t ** 2 * (1 - b);
  let t = x;
  for (let i = 0; i < 8; i++) {
    const err = curve(t, x1, x2) - x;
    if (Math.abs(err) < 1e-7) return curve(t, y1, y2);
    const slope = derivative(t, x1, x2);
    if (Math.abs(slope) < 1e-7) break;
    t = Math.min(1, Math.max(0, t - err / slope));
  }
  let lo = 0, hi = 1;
  for (let i = 0; i < 40; i++) {
    t = (lo + hi) / 2;
    if (curve(t, x1, x2) < x) lo = t; else hi = t;
  }
  return curve(t, y1, y2);
}

function easingValue(easing: string | undefined, progress: number) {
  if (!easing || easing === 'linear') return progress;
  if (easing === SPRING || easing.startsWith('linear(')) return spring(progress);
  if (easing.startsWith('cubic-bezier')) return cubicBezier(0.37, 0, 0.63, 1, progress);
  if (easing.startsWith('steps(1')) return progress <= 0 ? 0 : 1;
  return progress;
}

function offsets(frames: any[]) {
  return frames.map((f, i) => typeof f.offset === 'number' ? f.offset : i / Math.max(1, frames.length - 1));
}

function evalKeyframes(frames: any[], options: any, localTime: number, read: (frame: any) => any, mix: (a: any, b: any, p: number) => any) {
  const delay = Number(options.delay ?? 0);
  const duration = Math.max(1, Number(options.duration ?? 0));
  const progress = Math.min(1, Math.max(0, (localTime - delay) / duration));
  const offs = offsets(frames);
  if (progress <= 0) return read(frames[0]);
  if (progress >= 1) return read(frames[frames.length - 1]);
  let index = 0;
  for (let i = 1; i < frames.length; i++) {
    if (offs[i]! <= progress) index = i;
    else break;
  }
  const a = frames[index]!;
  const b = frames[Math.min(frames.length - 1, index + 1)]!;
  const span = offs[Math.min(frames.length - 1, index + 1)]! - offs[index]!;
  if (span <= 0) return read(b);
  const raw = (progress - offs[index]!) / span;
  const eased = easingValue(a.easing ?? options.easing, raw);
  return mix(read(a), read(b), eased);
}

function parseTransform(transform: string | undefined) {
  if (!transform || transform === 'none') return { y: 0, x: 0, scale: 1 };
  const y = /translateY\((-?[\d.]+)em\)/.exec(transform)?.[1];
  const x = /translateX\((-?[\d.]+)em\)/.exec(transform)?.[1];
  const scale = /scale\((-?[\d.]+)\)/.exec(transform)?.[1];
  return { y: Number(y ?? 0), x: Number(x ?? 0), scale: Number(scale ?? 1) };
}

function evalLine(el: MockEl, words: Word[], position: number, base: number, targets: MockEl[]) {
  const local = position - base;
  const out = targets.map(() => ({ fill: 0, mask: 100, y: 0, x: 0, scale: 1, glow: 0 }));
  const index = new Map(targets.map((target, i) => [target, i]));
  for (const anim of el.getAnimations()) {
    const targetIndex = index.get(anim.target);
    if (targetIndex === undefined) continue;
    const target = out[targetIndex]!;
    if (anim.options.pseudoElement === '::after') {
      const mask = evalKeyframes(anim.frames, anim.options, local, (f) => parseFloat(String(f.maskPosition)), (a, b, p) => a + (b - a) * p);
      target.mask = mask;
      target.fill = 1 - mask / 100;
    } else if (anim.options.pseudoElement === '::before') {
      const opacity = evalKeyframes(anim.frames, anim.options, local, (f) => Number(f.opacity ?? 0), (a, b, p) => a + (b - a) * p);
      target.glow += opacity;
    } else {
      const pose = evalKeyframes(
        anim.frames,
        anim.options,
        local,
        (f) => parseTransform(String(f.transform)),
        (a, b, p) => ({ y: a.y + (b.y - a.y) * p, x: a.x + (b.x - a.x) * p, scale: a.scale + (b.scale - a.scale) * p }),
      );
      target.y += pose.y;
      target.x += pose.x;
      target.scale *= pose.scale;
    }
  }
  return out.map((target) => ({ ...target, glow: Math.min(1, target.glow) }));
}

function flattenTargets(el: MockEl) {
  return el.querySelectorAll('[data-c], [data-w]:not(.split)');
}

describe('generate word timeline fixture', () => {
  it('writes the fixture', () => {
    const previousStyle = globalThis.getComputedStyle;
    const previousDocument = globalThis.document;
    globalThis.getComputedStyle = (() => ({
      fontSize: '32px',
      transform: 'none',
      opacity: '0',
      getPropertyValue: (prop: string) => (prop === '--t-lyric' ? '810ms' : prop === '--lyric-edge' ? '0.45' : prop === '--lyric-bleed' ? '0.1' : ''),
    })) as unknown as typeof getComputedStyle;
    globalThis.document = { timeline: { currentTime: 0 } } as unknown as Document;
    try {
      const lineWords: Word[][] = [
        [
          { text: 'Her ', start: 0, end: 200 },
          { text: 'sweet ', start: 200, end: 420 },
          { text: 'love ', start: 420, end: 940 },
          { text: 'endures ', start: 1100, end: 2500 },
        ],
        [
          { text: 'through ', start: 3000, end: 3400 },
          { text: 'the ', start: 3400, end: 3600 },
          { text: 'night', start: 3600, end: 5200 },
        ],
      ];
      const all = lineWords.flat();
      const english = looksEnglish(all);
      const delivery = lyricDelivery(lineWords.map((words) => ({ time: words[0]!.start, text: '', words })));
      const lines = lineWords.map((words) => {
        const el = buildLine(words);
        const sung = new SungLine(el as unknown as HTMLElement, words, false, undefined, english, delivery);
        void sung;
        return { el, words, base: words[0]!.start, targets: flattenTargets(el) };
      });
      const frames: any[] = [];
      for (let position = 0; position <= 5200; position += 1000 / 60) {
        frames.push({
          time: Number(position.toFixed(6)),
          lines: lines.map((line) => evalLine(line.el, line.words, position, line.base, line.targets)),
        });
      }
      const here = dirname(fileURLToPath(import.meta.url));
      writeFileSync(
        join(here, 'fixtures', 'word-timeline-fixture.json'),
        JSON.stringify({ lines: lineWords, frames }, (_key, value) => (typeof value === 'number' ? Number(value.toFixed(6)) : value)),
      );
    } finally {
      globalThis.getComputedStyle = previousStyle;
      globalThis.document = previousDocument;
    }
  });
});
