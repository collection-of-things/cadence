// node draw.mjs [folder] [name]   draws the hare stroke by stroke and saves it for logo.js
import fs from 'fs';
import path from 'path';
import { createCanvas } from '../kit/canvas.mjs';
import { sheet, shape, dice, ink } from './hand.js';
import { EAR, BODY, LAID, trace, along } from './form.js';

const out = process.argv[2] ?? path.dirname(new URL(import.meta.url).pathname), only = process.argv[3];
// Three drawings of one animal. The smaller the picture, the blunter the stick.
const SIZE = { large: { N: 2048, S: 1024, fat: 1, push: 0 }, small: { N: 1024, S: 256, fat: 1.7, push: 0.16 }, tiny: { N: 512, S: 128, fat: 3, push: 0.4 } };
const ROOMS = { ember: ['#7e0a22', '#ff2859', '#ff862c', '#fff2ce'], stereo: ['#2415a0', '#5e4aff', '#5fa1ff', '#cdf6ff'], grove: ['#00483f', '#00957e', '#6dde93', '#f9fcac'] };

function draw(room, { N, S, fat, push }) {
  const [deep, red, mid, paper] = ROOMS[room].map(ink), black = ink('#050506'), r = dice(23), s = sheet(N, { seed: 11, tooth: fat });
  const big = fat === 1, few = n => Math.max(2, Math.round(n / fat ** 1.2));
  const [ear, body, laid] = [EAR, BODY, LAID].map(p => shape(createCanvas, N, g => trace(g, p)));
  const wander = (v, n, j) => along(v, n).map(p => ({ x: p.x + r.bell() * j, y: p.y + r.bell() * j }));
  const shade = (c, j = 0.08) => { const k = 1 + r.bell() * j; return c.map(v => v * k); };
  const at = (line, t) => { const f = Math.min(0.9999, Math.max(0, t)) * (line.length - 1), i = f | 0, q = f - i; return { x: line[i].x + (line[i + 1].x - line[i].x) * q, y: line[i].y + (line[i + 1].y - line[i].y) * q }; };
  const pull = (p, o) => s.pull(p, { r, ...o, width: o.width * fat ** 0.75, press: o.press + push });

  // The ear, as a hand goes over it: from root to tip, side by side. a = 0 is the edge that faces the lamp.
  const front = along([[56, 66], [61.5, 51], [73.5, 37], [80.3, 20], [79, 3]], 80), back = along([[44, 67], [37.2, 53], [36.6, 38], [44.7, 20.7], [59.5, 9], [79, 3]], 80);
  const rib = (a, t0, t1, drift = 0) => { const n = 14, p = []; for (let i = 0; i <= n; i++) { const t = t0 + (t1 - t0) * i / n, b = a + drift * i / n, f = at(front, t), k = at(back, t); p.push({ x: f.x + (k.x - f.x) * b + r.bell() * 0.08, y: f.y + (k.y - f.y) * b + r.bell() * 0.08 }); } return p; };
  const inEar = { keep: (x, y) => (y / s.u > 60 ? 1 : ear.px(x, y)), slack: 0.1 };
  const go = (a, t0, t1, colour, width, press, o = {}) => pull(rib(a, t0, t1, r.bell() * 0.05), { colour: shade(colour, colour === paper ? 0.03 : 0.08), width, press, ...inEar, ...o });

  // The body: long curves that lie inside each other. d = how deep under the back, t = 0 the nose, 1 the rump.
  const top = along([[90.6, 87], [90.6, 82], [87, 75.5], [79.5, 68], [69, 61.5], [56, 57.6], [40, 58.2], [22, 62], [4, 70], [-10, 84]], 120);
  const fur = (d, t0, t1) => { const n = 16, p = []; for (let i = 0; i <= n; i++) { const q = at(top, t0 + (t1 - t0) * i / n), k = 1 - d / 56; p.push({ x: 52 + (q.x - 52) * k + r.bell() * 0.08, y: 109 + (q.y - 109) * k + r.bell() * 0.08 }); } return p; };
  const coat = (d, t0, t1, colour, width, press, o = {}) => pull(fur(d, t0, t1), { colour: shade(colour), width, press, keep: body.px, slack: 0.1, ...o });

  // The face: every pull starts at the muzzle and runs back. b = 0 is the brow, 1 the jaw.
  const brow = along([[91.4, 81.5], [87.2, 75.6], [79.5, 68.2], [69, 61.7], [56, 57.7], [42, 58]], 80), jaw = along([[89.6, 92], [83.6, 96], [74, 98], [63, 99.4], [51, 99], [40, 96]], 80);
  const face = (b, t0, t1) => { const n = 14, p = []; for (let i = 0; i <= n; i++) { const t = t0 + (t1 - t0) * i / n, f = at(brow, t), k = at(jaw, t), c = b + 0.09 * Math.sin(b * 3.1) * Math.sin(t * 3); p.push({ x: f.x + (k.x - f.x) * c + r.bell() * 0.08, y: f.y + (k.y - f.y) * c + r.bell() * 0.08 }); } return p; };
  const cheek = (b, t0, t1, colour, width, press, o = {}) => pull(face(b, t0, t1), { colour: shade(colour), width, press, keep: body.px, slack: 0.1, ...o });

  // 1. Crayon first. Nothing will stick where the ear folds in at its root.
  for (let i = 0; i < 4; i++) s.pull(wander([[47.6 - i * 0.45, 64], [46.6 - i * 0.4, 54], [49 - i * 0.2, 43], [54, 33]].slice(0, 4 - (i >> 1)), 40, 0.06), { colour: deep.map(v => v * 0.25), width: 1.15 * fat ** 0.5, press: 1.1, waxy: true, dry: 0.9, r });

  // 2. The ear asleep: a few pulls in the dark and one line along its top.
  const inLaid = (a, b) => Math.min(laid.px(a, b), -body.px(a, b));
  for (let i = 0; i < few(7); i++) { const q = i / few(7); pull(wander([[40, 60 + q * 7], [26, 51.5 + q * 10], [11, 46 + q * 12], [-6, 47 + q * 9]], 30, 0.08), { colour: shade(deep), width: 2.2, press: 0.5 - q * 0.2, keep: inLaid }); }
  pull(wander([[38.5, 60.5], [27, 51.2], [12, 45.2], [-4, 46]], 30, 0.08), { colour: red, width: 0.9, press: 0.66, dry: 0.95 });

  // 3. The coat: dark red on the back, few and long, and then only paper. Red on the face, where some light still reaches.
  for (let i = 0; i < few(15); i++) { const q = (i + r()) / few(15), t = r.in(0.42, 0.56); coat(1.2 + q * 34, t, t + r.in(0.22, 0.4), deep, r.in(1.6, 2.9), 0.6 - q * 0.24); }
  for (let i = 0; i < few(12); i++) { const b = (i + 0.5) / few(12); cheek(b, r.in(0.02, 0.1), r.in(0.75, 1) - b * 0.2, deep, 3, 0.74 - b * 0.2); }
  for (let i = 0; i < few(12); i++) { const b = (i + 0.3) / few(12); cheek(b * 0.92, r.in(0.02, 0.1), r.in(0.62, 0.9) - b * 0.38, red, r.in(1.7, 2.7), 0.86 - b * 0.34); }
  for (let i = 0; i < few(6); i++) { const b = 0.05 + i / few(6) * 0.3; cheek(b, r.in(0.01, 0.05), 0.78 - b * 1.1, mid, r.in(1.6, 2.3), 0.95 - b * 0.9); }

  for (const [b, t1] of [[0.3, 0.98], [0.37, 0.94], [0.45, 0.98], [0.53, 0.86], [0.61, 0.66]]) cheek(b, r.in(0.08, 0.16), t1, red, 2.4, 0.95 - b * 0.4, { dry: 0.7 });

  // 4. The ear awake. The broad side of the stick, then the thumb, then long pulls, hotter towards the lamp.
  for (let i = 0; i < few(8); i++) { const a = (i + 0.5) / few(8); go(a, r.in(0, 0.06), 0.97, a > 0.86 ? deep : a > 0.52 ? red : mid, 6, a > 0.86 ? 0.6 : 0.78, { dry: 0.4 }); }
  if (big) for (let i = 0; i < 9; i++) s.thumb(rib(r.in(0.3, 0.8), r.in(0.2, 0.5), r.in(0.6, 0.85), 0.16), { width: r.in(4, 7), grip: 0.4, r });
  for (let i = 0; i < few(7); i++) { const a = 0.98 - i / few(7) * 0.3; go(a, r.in(0.05, 0.25), r.in(0.7, 0.95), i % 3 ? deep : red, r.in(1.6, 2.6), 0.62); }
  for (let i = 0; i < few(11); i++) { const a = 0.86 - i / few(11) * 0.42; go(a, r.in(0.02, 0.3), r.in(0.66, 0.98), red, r.in(1.8, 2.9), r.in(0.66, 0.82)); }
  for (let i = 0; i < few(13); i++) { const a = 0.72 - i / few(13) * 0.5; go(a, r.in(0.03, 0.34), r.in(0.62, 0.98), mid, r.in(1.7, 2.9), 0.92 - a * 0.36); }
  for (let i = 0; i < few(11); i++) { const a = 0.46 - i / few(11) * 0.42; go(a, r.in(0.16, 0.32), r.in(0.7, 0.99), paper, r.in(1.6, 2.7), 1.0 - a * 0.95); }

  // Fur of the skull drawn up over the foot of the ear, so that the one grows out of the other.
  for (let i = 0; i < few(9); i++) { const x = 43 + i / few(9) * 13; pull(wander([[x + 7, 66.4 - i * 0.15], [x + 2, 64.2], [x - 3, 63.4], [x - 9, 64.4]], 14, 0.12), { colour: i % 3 === 2 ? red : deep, width: r.in(1.4, 2.2), press: 0.85, dry: 0.95 }); }
  for (let i = 0; i < few(5); i++) { const x = 46 + i / few(5) * 9; pull(wander([[x + 4, 66.5], [x + 1.5, 62], [x + 1, 56]], 12, 0.1), { colour: i % 2 ? mid : red, width: 1.4, press: 0.8, dry: 0.98 }); }

  // 5. The corner of the stick, pressed hard, down the ear and over the brow in one light.
  for (const [a, t0, t1, w] of [[0.05, 0.2, 0.7, 2.3], [0.03, 0.42, 0.99, 2.5], [0.12, 0.2, 0.9, 2.1]]) go(a, t0, t1, paper, w, 1.25, { dry: 0.35, tooth: 0.35 });
  const either = (x, y) => Math.max(ear.px(x, y), body.px(x, y));
  const run = [[71.5, 38], [64.5, 46.5], [58.4, 54.4], [57, 59], [61, 60.6], [69, 63.2], [78.6, 69.2], [85.8, 76.8], [89.6, 83]];
  s.pull(wander(run, 70, 0.05), { colour: paper, width: 2.1 * fat ** 0.6, press: 1.2 + push, dry: 0.5, tooth: 0.35, keep: either, slack: 0.3, r });
  s.pull(wander(run.slice(3).map(([x, y]) => [x - 0.5, y + 1]), 50, 0.06), { colour: paper, width: 1.5 * fat ** 0.6, press: 0.8 + push, dry: 0.95, keep: either, r });

  // 6. Asleep: one quiet line in the fur. Then the mouth, and three whiskers.
  s.pull(wander([[59.4, 75.2], [64.4, 77.2], [70, 78.2], [76.6, 78]], 24, 0.03), { colour: black, width: big ? 1.5 : 1.35 * fat ** 0.8, press: 2.2, dry: 0.25, tooth: 0.2, r });
  s.pull(wander([[91.6, 84.8], [88.4, 86], [86.2, 88.6], [82.6, 90.4]], 16, 0.04), { colour: black, width: 1 * fat ** 0.5, press: 1.8, dry: 0.5, r });
  if (big) for (const l of [[[86, 86.6], [91, 87.4], [96, 89.6]], [[84.8, 88.2], [90, 90.6], [94, 94.4]], [[82.6, 89.4], [86.4, 93], [88.6, 97.4]]]) s.pull(wander(l, 14, 0.03), { colour: mid, width: 0.3, press: 0.85, dry: 0.8, r });
  if (big) s.crumbs(64, 54, { colour: paper, count: 9, wide: 3.5, size: 0.1, r });

  const c = createCanvas(S, S); s.lift(c.getContext('2d'), S, 3); return c;
}
for (const [k, z] of Object.entries(SIZE)) for (const room of Object.keys(ROOMS)) {
  if (only && !`${room}-${k}`.includes(only)) continue;
  const t = performance.now(); fs.writeFileSync(path.join(out, `hare-${room}-${k}.png`), draw(room, z).toBuffer('image/png')); console.log(room, k, Math.round(performance.now() - t), 'ms');
}
