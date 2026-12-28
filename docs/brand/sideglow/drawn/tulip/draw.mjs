// node draw.mjs [folder] [large|small|tiny ...]   Paints the tulip.
import fs from 'fs';
import path from 'path';
import { createCanvas } from '../../kit/canvas.mjs';
import { sight, lamp } from './flower.js';
import { board, dice, ramp, ink, mix, clamp } from './paint.js';
import { PETALS, STEM, LIGHT } from './pose.js';

const here = path.dirname(new URL(import.meta.url).pathname), dir = process.argv[2] ?? here, want = process.argv.slice(3);
const SIZES = { large: { N: 4096, out: 2048, fat: 1 }, trial: { N: 2048, out: 1024, fat: 1 }, small: { N: 1536, out: 512, fat: 1.35 }, tiny: { N: 1024, out: 256, fat: 1.8 } };

// The piles on the palette. Going into the shade: cream, orange, red, deep red, black. There is no brown pile.
const PALE = ramp([[0, '#050406'], [0.12, '#20030a'], [0.24, '#5c0514'], [0.36, '#a80a20'], [0.46, '#e41a2e'], [0.53, '#ff4a26'], [0.6, '#ff862c'], [0.7, '#ffbc70'], [0.8, '#ffdfa8'], [0.92, '#fff0ca'], [1, '#fff2ce']]);
const RED = ramp([[0, '#070305'], [0.15, '#280309'], [0.35, '#7c0518'], [0.6, '#c40c32'], [0.85, '#e8143c'], [1, '#fa2348']]);
// How strong the light still is when it gets there, and how much of it comes through: along [u, v], per petal.
const SHARE = { far: 0.44, low: 0.64, top: 0.76, near: 1.12, loose: 0.92 };
// The loose petal hangs in front of the shadow, so the lamp finds more of its hollow than the model says.
const FIND = { loose: (u, v) => (0.1 + 0.62 * clamp((u + 0.95) * 0.95)) * clamp(v * 2.2 - 0.35) };
const THIN = { far: (u, v) => Math.max(0, 1.12 - 0.85 * Math.abs(u + 1)) * clamp(v * 1.7 - 0.2), low: (u, v) => Math.max(0, 0.95 - 1.7 * (u + 1)) * clamp(v * 2 - 0.4), loose: (u, v) => Math.max(0, 0.9 - 1.5 * (u + 1)) * clamp(v * 3 - 0.6), top: () => 0, near: () => 0 };
const LEAF = ramp([[0, '#060706'], [0.3, '#1c2a12'], [0.6, '#5d7030'], [0.85, '#a9ac54'], [1, '#e9dc92']]);

const see = sight(PETALS, 1024, [0, 0, 1], true), light = lamp(PETALS, LIGHT), DOTS = 1024 / 100;

// Flames: one stroke each. [u at the claw, v start, u at the end, v end, width in u, how it bows, how wet]
const FLAMES = {
  far: [[-0.1, 0.12, -0.34, 0.86, 0.34, -0.08, 0.3]],
  low: [[0.05, 0.3, -0.02, 0.9, 0.4, 0.06, 0.35]],
  top: [[-0.08, 0.02, -0.06, 0.93, 0.44, 0.12, 0.6], [0.44, 0.08, 0.52, 0.66, 0.24, 0.06, 0.2]],
  near: [[0.02, 0.01, -0.04, 0.94, 0.5, 0.1, 0.55], [-0.42, 0.02, -0.5, 0.74, 0.36, -0.03, 0.95], [-0.76, 0.04, -0.82, 0.46, 0.2, 0.02, 0.4], [0.5, 0.02, 0.5, 0.86, 0.34, 0.03, 0.5]],
  loose: [[0.0, 0.02, -0.04, 0.9, 0.44, 0.1, 0.85], [0.5, 0.16, 0.56, 0.8, 0.3, 0.05, 0.4]],
};
// The paint under them: [u, v] to [u, v], how wide, how wet, and how light where it lies in the shade.
const BODY = {
  far: [[-0.62, 0.05, -0.64, 0.96, 0.6, 0.7, 0.3], [0.1, 0.2, 0.08, 0.95, 0.56, 0.2, 0.2], [0.66, 0.3, 0.68, 0.94, 0.4, 0.3, 0.13]],
  low: [[-0.52, 0.2, -0.56, 0.97, 0.52, 0.75, 0.24], [0.1, 0.3, 0.06, 0.97, 0.5, 0.3, 0.3], [0.62, 0.35, 0.62, 0.96, 0.46, 0.1, 0.34]],
  top: [[-0.72, 0.06, -0.74, 0.96, 0.46, 0.55, 0.36], [-0.2, 0.18, -0.18, 0.97, 0.52, 0.3], [0.34, 0.14, 0.38, 0.98, 0.6, 0.95], [0.84, 0.2, 0.86, 0.96, 0.26, 0.4, 0.4]],
  near: [[-0.76, 0.08, -0.78, 0.98, 0.5, 1], [-0.34, 0.14, -0.34, 0.99, 0.46, 0.4], [0.1, 0.26, 0.08, 0.97, 0.44, 0.25], [0.46, 0.14, 0.46, 0.99, 0.38, 0.45], [0.82, 0.1, 0.82, 0.97, 0.36, 0.3]],
  loose: [[-0.7, 0.26, -0.72, 0.97, 0.54, 0.85, 0.64], [-0.22, 0.24, -0.26, 0.97, 0.5, 0.35, 0.5], [0.22, 0.3, 0.18, 0.96, 0.4, 0.5], [0.66, 0.08, 0.68, 0.97, 0.7, 1]],
};
// Lips: [side, from v, to v (1 is the tip), width, colour above, colour at the tip, how wet]
const LIPS = {
  far: [[-1, 0.3, 0.95, 4, '#ff7a28', '#ffb25c', 0.75]],
  low: [[-1, 0.42, 0.985, 3.6, '#ff862c', '#ff7a28', 0.8]],
  top: [[1, 0.5, 0.97, 1.8, '#ff862c', '#ffbc70', 0.15]],
  near: [[-1, 0.3, 0.93, 2.6, '#fff2ce', '#ffd596', 0.7]],
  loose: [[-1, 0.3, 0.99, 3, '#ffa04a', '#ffcf94', 0.5]],
};
// Seen from across the room: fewer, fatter, and the back of the flower goes out.
const ROOM = {
  flames: { far: [], low: [], top: [[-0.05, 0.02, 0, 0.9, 0.62, 0.12, 0.9]], near: [[0.06, 0.01, 0.02, 0.92, 0.62, 0.1, 0.9], [-0.42, 0.02, -0.48, 0.66, 0.42, -0.03, 1]], loose: [[-0.08, 0.02, -0.1, 0.84, 0.56, 0.1, 1], [0.52, 0.12, 0.56, 0.7, 0.34, 0.04, 1]] },
  body: { far: [[-0.4, 0.05, -0.4, 0.95, 0.9, 0.8, 0.16]], low: [[-0.1, 0.25, -0.1, 0.96, 1, 0.8, 0.16]], top: [[-0.4, 0.06, -0.4, 0.96, 0.9, 1, 0.4], [0.5, 0.14, 0.52, 0.97, 0.8, 1]], near: [[-0.62, 0.08, -0.62, 0.98, 0.76, 1], [-0.1, 0.16, -0.1, 0.99, 0.6, 1], [0.46, 0.14, 0.46, 0.99, 0.46, 0.9], [0.82, 0.1, 0.82, 0.97, 0.4, 0.9]], loose: [[-0.6, 0.26, -0.62, 0.97, 0.7, 1, 0.62], [0.1, 0.24, 0.08, 0.96, 0.6, 1], [0.64, 0.08, 0.66, 0.97, 0.74, 1]] },
};

export function paint({ N, fat }) {
  const b = board(N, { seed: 11, grit: fat }), rnd = dice(77);
  const far = fat > 1.3, marks = far ? ROOM.body : BODY, licks = far ? ROOM.flames : FLAMES;
  // Walk over a petal: a list of [u, v] becomes what the eye sees; where the petal turns away the brush lifts.
  const walk = (p, id, pts, wide, colour, least = 0.8) => {
    const runs = [[]];
    for (const [u, v, k = 1] of pts) {
      const q = p.at(u, v), X = q[0] * DOTS | 0, Y = q[1] * DOTS | 0, on = X >= 0 && Y >= 0 && X < 1024 && Y < 1024, front = on ? see.own[id][Y * 1024 + X] : -1e6;
      if (on && front > q[2] + 1.8) { if (runs[runs.length - 1].length) runs.push([]); continue; }
      const e = 0.06, a = p.at(Math.max(-1, u - e), v), c = p.at(Math.min(1, u + e), v), span = Math.hypot(c[0] - a[0], c[1] - a[1]) / (Math.min(1, u + e) - Math.max(-1, u - e));
      runs[runs.length - 1].push({ x: q[0], y: q[1], w: Math.max(least * fat, wide * span) * k, c: colour(u, v) });
    }
    return runs.filter(r => r.length > 16);
  };
  const inside = id => (x, y, j) => {  const X = (x + j + (b.n1(x * 0.22, y * 0.22) - 0.5) * 1.3) * DOTS | 0, Y = (y + j + (b.n1(x * 0.22 + 40, y * 0.22) - 0.5) * 1.3) * DOTS | 0; return x > 1.6 && X >= 0 && Y >= 0 && X < 1024 && Y < 1024 && see.own[id][Y * 1024 + X] > -1e5; };
  const line = (u0, v0, u1, v1, bow = 0, n = 26, k = () => 1) => Array.from({ length: n + 1 }, (_, i) => { const t = i / n; return [u0 + (u1 - u0) * t + bow * Math.sin(t * Math.PI), v0 + (v1 - v0) * t, k(t)]; });

  // the stem: up, over, and down into the flower
  const curve = []; for (let i = 0; i < STEM.length - 1; i++) for (let n = 0; n < 40; n++) { const t = n / 40; const g = j => STEM[clamp(j, 0, STEM.length - 1)], c = m => { const [A, B, C, D] = [g(i - 1)[m], g(i)[m], g(i + 1)[m], g(i + 2)[m]]; return B + 0.5 * t * (C - A + t * (2 * A - 5 * B + 4 * C - D + t * (3 * (B - C) + D - A))); }; curve.push([c(0), c(1)]); }
  const rail = (far, w, tone) => curve.map(([x, y], i) => { const a = curve[Math.max(0, i - 1)], c = curve[Math.min(curve.length - 1, i + 1)], l = Math.hypot(c[0] - a[0], c[1] - a[1]) || 1, nx = (c[1] - a[1]) / l, ny = -(c[0] - a[0]) / l, s = (nx * -0.75 + ny * -0.65) * far; const f = 0.82 + 0.3 * Math.min(1, y / 90) + 0.12 * Math.sin(i * 0.0575); return { x: x + nx * s * f, y: y + ny * s * f, w: w * f * (far ? 1.15 : 1), c: LEAF(tone(y / 100) + (far ? 0.22 : 0)) }; });
  b.stroke(rail(0, 5.2, y => 0.22 - 0.12 * y), { green: true, wet: 1, split: 0, turn: 0, rag: 0.01, lumps: 0 });
  b.stroke(rail(0.8, 3.3, y => 0.6 - 0.5 * y), { green: true, wet: 0.9, split: 0.03, turn: 0, rag: 0.05, other: LEAF(0.4) });
  b.stroke(rail(1.4, 1.9, y => 0.97 - 0.95 * y), { green: true, wet: far ? 0.9 : 0.55, split: 0.05, turn: 0.03, rag: 0.2, other: LEAF(0.7) });

  PETALS.forEach((p, id) => {
    b.settle(0.15); // the petal behind has had time to dry a little
    const keep = inside(id), tone = (u, v) => { const l = light(p, id, u, v), G = Math.max(l.through * 0.9, THIN[p.name](u, v)); return { L: Math.max(clamp((0.07 + Math.max(l.direct, FIND[p.name]?.(u, v) ?? 0) * 1.05) * SHARE[p.name]), 0.66 * clamp(G) ** 0.7) }; };
    const smooth = (u, v) => { let s = 0; for (const [a, c] of [[0, 0], [0.12, 0], [-0.12, 0], [0, 0.08], [0, -0.08]]) s += tone(clamp(u + a, -0.97, 0.97), clamp(v + c)).L; return s / 5; };
    // dead colour: cover what is behind, darkly
    for (let i = 0; i < 6; i++) { const u = -0.9 + 1.8 * i / 5; for (const r of walk(p, id, line(u, 0, u * 0.98, 1, 0, 60), 0.56, (a, c) => PALE(Math.min(0.24, smooth(a, c) * (0.16 + 0.3 * clamp((c - 0.86) * 7)))))) b.stroke(r, { wet: 1, rag: 0, split: 0, turn: 0, lumps: 0, keep, thick: 0.25, blunt: 0, smear: 0 }); }
    b.settle(0);
    // the body: a few pulls, set down at the lip and dragged back into the throat, with the black left between them
    for (const [u0, v0, u1, v1, w, wet, shade] of marks[p.name]) {
      const mid = smooth((u0 + u1) / 2, (v0 + v1) / 2), at = (u, v) => shade ? shade * (0.25 + 0.75 * v) : smooth(u, v) * 0.6 + mid * 0.4, o = PALE(clamp((shade ?? mid) * (1 + (rnd.bell() * 0.5 - 0.25) * 0.16)));
      for (const r of walk(p, id, line(u1, Math.min(1, v1 + 0.02), u0, v0, rnd.bell() * 0.04, 110, t => 0.78 + 0.26 * Math.sin(Math.min(1, t * 1.4) * Math.PI / 2)), w, (x, y) => PALE(at(x, y)))) b.stroke(r, { wet, rag: 0.16, split: 0.1, keep, other: o, turn: far ? 0.03 : 0.07, lumps: far ? 0 : 1, r: rnd });
    }
    b.settle(0.8);
    // the flames: a loaded brush, once each
    const swell = t => (t < 0.35 ? 0.5 + 0.55 * Math.sin(t / 0.35 * Math.PI / 2) : 1.05 - 0.8 * ((t - 0.35) / 0.65) ** 1.5), dim = { far: 0.42, low: 0.5 }[p.name];
    for (const [u0, v0, u1, v1, w, bow, wet] of licks[p.name]) for (const r of walk(p, id, line(u0, v0, u1, v1, bow, 110, swell), w, (a, c) => RED(dim ? dim * (0.4 + 0.6 * c) : clamp(smooth(a, c) * 0.98 + 0.06)))) b.stroke(r, { wet, load: 1.1, split: 0.16, rag: 0.26, keep, thick: 1.3, smear: 0.28, turn: far ? 0.03 : 0.1, lumps: far ? 0 : 1.2, r: rnd });
    // the lip, where the petal is thinnest: one stroke down the side
    for (const [side, v0, round, w, c0, c1, wet] of LIPS[p.name]) {
      const pts = Array.from({ length: 111 }, (_, i) => [side * 0.94, v0 + (round - v0) * (i / 110) ** 0.85, 1]);
      for (const r of walk(p, id, pts, 0.1, () => ink(c0))) b.stroke(r.map((q, i) => { const t = i / (r.length - 1); return { ...q, w: w * fat ** 0.5 * (0.3 + 0.75 * Math.sin(Math.min(1, t * 1.5) * Math.PI / 2) - 0.6 * t ** 3), c: mix(ink(c0), ink(c1), t) }; }), { wet, split: 0.05, rag: 0.12, keep, thick: 1.3, smear: 0.3, turn: 0.05, r: rnd });
    }
  });
  return b;
}
for (const name of want.length ? want : ['large', 'small', 'tiny']) {
  const s = SIZES[name], t = Date.now(), b = paint(s), c = createCanvas(s.out, s.out); b.lift(c.getContext('2d'), s.out);
  fs.writeFileSync(path.join(dir, name + '.png'), c.toBuffer('image/png')); console.log(name, Date.now() - t, 'ms');
}
