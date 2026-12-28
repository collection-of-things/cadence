// node draw.mjs [large|small|tiny] [out.png] [px] [under]
import fs from 'fs';
import { createCanvas } from '../../kit/canvas.mjs';
import { sheet, hex, through, mix, ease, clamp, noise } from './wax.mjs';

const size = process.argv[2] ?? 'large', S = +(process.argv[4] ?? { large: 2048, small: 512, tiny: 256 }[size]), out = process.argv[3] ?? new URL(size + '.png', import.meta.url).pathname;
const large = size === 'large', tiny = size === 'tiny', N = S * (large ? 2 : 4), fat = { large: 1, small: 1.35, tiny: 2.1 }[size], hard = { large: 1, small: 1.25, tiny: 1.5 }[size];
const s = sheet(N, { seed: 11, grit: { large: 1, small: 1.5, tiny: 1.8 }[size] }), r = s.rnd;
const cream = hex('#fff2ce'), butter = hex('#ffd98a'), orange = hex('#ff862c'), rose = hex('#ff2859'), sea = hex('#4fe3cf');

// ---- the colour, put down first, by somebody who did not know yet
const patch = (x, y, a, b, t, c, o = {}) => s.scribble(x, y, a, b, t, { colour: c, width: 2.3 * Math.sqrt(fat), press: 0.85, ...o });
const thin = { press: 0.62, width: 1.7 * Math.sqrt(fat) };
patch(50, 50, 75, 75, -0.6, orange);
patch(80, 44, 26, 30, -0.9, rose); patch(58, 60, 34, 12, -0.4, rose);
patch(47, 62, 13, 7, -0.4, orange); patch(60, 32, 9, 20, -1.1, rose);
patch(45, 88, 70, 16, -0.12, cream); patch(12, 80, 18, 20, -0.8, cream);
patch(31, 38, 21, 22, -1.0, cream); patch(20, 47, 7, 9, -1.0, butter); patch(36, 57, 13, 5, -0.3, orange, thin); patch(47, 24, 5, 7, -0.9, butter, thin);
patch(88, 30, 12, 14, -0.7, orange); patch(92, 26, 7, 10, -0.7, butter);
patch(74, 91, 14, 4.5, -0.75, orange, thin); patch(38, 84, 7, 4, -0.7, butter);
patch(99, 70, 9, 16, -0.5, cream, { press: 0.8 }); patch(97, 63, 8, 3, -0.6, butter);
patch(13, 85, 17, 6.5, -1.15, sea, thin); patch(9, 80, 6, 4, -0.9, sea);
patch(35, 42, 5.5, 5, 0.4, sea); if (tiny) patch(37, 43, 8, 6.5, 0.4, sea);

// ---- how he is built
const up = -12 * Math.PI / 180, gx = Math.cos(up), gy = Math.sin(up), base = [16, 71];
const rise = a => 0.0042 * Math.max(0, a - 26) ** 2 - 1.1 * Math.sin(clamp(a / 40) * 3.1416);
const at = (a, b) => { b += rise(a); return [base[0] + a * gx + b * gy, base[1] + a * gy - b * gx]; }; // a along him, b off the ground; the hill gets steeper
const curve = tab => a => { for (let i = 1; i < tab.length; i++) if (a <= tab[i][0]) { const t = clamp((a - tab[i - 1][0]) / (tab[i][0] - tab[i - 1][0])); return mix(tab[i - 1][1], tab[i][1], 0.4 * ease(0, 1, t) + 0.6 * t); } return tab.at(-1)[1]; };
const tall = curve([[-6, 1.5], [2, 4], [12, 7], [28, 9], [40, 11], [50, 14.5], [58, 17.4], [66, 17.8], [72, 16.8], [76, 14.6], [79, 10.5], [80, 4]]);

// The shell. It has slid back and leans away from the hill.
const apex = at(27, 21), turnIn = tiny ? 2.3 : 2.15, mouth = 0.3, big = 32.5, lean = -0.66;
const whorl = (th, q = 0) => { // th: how far in from the mouth; q: 0 the outside of this turn, 1 its seam with the next
  const rr = big * turnIn ** (-th / 6.2832) * (1 - q * (1 - 1 / turnIn)), f = mouth - th, x = Math.cos(f) * rr * 1.07, y = Math.sin(f) * rr * 0.92;
  return [apex[0] + x * Math.cos(lean) - y * Math.sin(lean), apex[1] + x * Math.sin(lean) + y * Math.cos(lean)];
};
const edge = Array.from({ length: 80 }, (_, i) => whorl(i / 79 * 6.2832));
const inShell = (x, y, m = 0) => { let c = false; for (let i = 0, j = 79; i < 80; j = i++) { const [a, b] = edge[i], [d, e] = edge[j]; if ((b > y) !== (e > y) && x < (d - a) * (y - b) / (e - b) + a) c = !c; } if (c || !m) return c; return edge.some(([a, b]) => Math.hypot(a - x, b - y) < m); };
const wideAt = th => big * turnIn ** (-th / 6.2832) * (1 - 1 / turnIn);
// The light comes from the left and a little above. This is how much of a turn it finds.
const lit = th => 0.5 + 0.5 * Math.cos(mouth - th + lean - (-2.75));

// one more stripe of crayon where his foot will be
s.crayon(through([at(6, 0.6), at(30, 0.2), at(55, 0.2), at(78, 1)], 1), { colour: orange, width: 3.4, press: 0.7 });
s.cover();
if (process.argv[5]) s.K.fill(0);

// ---- the track. Wet and broad where he has just been, then it dries, and further back it is hardly there.
const road = through((tiny
  ? [[112, 66, 9], [101, 72, 9.5], [90, 83, 10], [78, 86, 9.5], [66, 80, 10], [54, 80, 11], [40, 87, 13], [24, 89, 14], [11, 84, 13.5], [9, 75.5, 11], [16, 71, 8.5]]
  : [[111, 60, large ? 5.5 : 7.5], [101, 65.5, large ? 7 : 8], [94, 74, large ? 7.5 : 8.2], [91.5, 83, large ? 6.2 : 7.4], [84.5, 88.5, 7.6], [77, 85.5, 7.4], [71, 78.5, 5.6], [63.5, 75.5, 6.6], [55.5, 79.5, 7], [47, 86, 9.6], [35, 89.5, 12.6], [21.5, 90, 13.6], [10.8, 85, 12.6], [9, 77, 10.4], [14, 72.2, 8.6]]
).concat([[4, 1.6], [12, 1]].map(([a, b], i) => [...at(a, b), 6.5 - i])), 0.4);
const age = i => clamp(1 - i / road.length * 1.12), gaps = [[97, 70, 2.4], [87.5, 88.3, 1.7], [72.5, 80.3, 2.2], [59, 77, 1.5]];
const wet = i => { const [x, y] = road[i]; let f = mix(1.12, large ? 0.76 : 1, ease(0.3, 0.95, age(i))); for (const [a, b, c] of gaps) f -= (large ? 0.5 : 0.16) * ease(c * 1.7, c * 0.4, Math.hypot(x - a, y - b)); return f; };
const go = (from, to, off, w, o = {}) => {
  const a = r.bell() * 0.12, b = r.bell() * 0.12, m = r.bell() * 0.09, p = [], f = r.in(0.82, 1.08);
  for (let i = from; i <= to; i += 2) { const t = (i - from) / (to - from), [x, y, z] = road[i], q = road[Math.min(road.length - 1, i + 1)], c = road[Math.max(0, i - 1)], l = Math.hypot(q[0] - c[0], q[1] - c[1]), n = off + mix(a, b, t) + m * Math.sin(t * 3.1); p.push([x - (q[1] - c[1]) / l * z * n, y + (q[0] - c[0]) / l * z * n, z * w, i]); }
  if (p.length < 4) return; const of = t => p[Math.min(p.length - 1, (t * p.length) | 0)], old = age(from);
  s.cut(p, { width: t => of(t)[2] * (0.35 + 0.65 * Math.min(1, Math.sin(t * 3.1) * 1.9)), press: t => f * wet(of(t)[3]), chip: 0.5, clog: 0.2 + 0.35 * old, lift: 0.3 + 0.3 * old, ...o });
};
const end = road.length - 1;
if (tiny) for (let i = 0; i < 3; i++) go(0, end, 0, 0.95, { press: 1.5, clog: 0.1, chip: 0.2, lift: 0 });
else for (let pass = 0; pass < 10; pass++) for (let i = 0; i < end - 8;) {
  const n = r.in(22, 62) | 0, off = [0, -0.27, 0.27, -0.12, 0.14, 0.02, -0.2, 0.2, -0.33, 0.33][pass];
  if (r() > (large ? 0.4 : 0) * ease(0.45, 0.9, age(i)) || pass < 3) go(i, Math.min(end, i + n), off, r.in(0.26, 0.46)); i += (n * r.in(0.75, 0.95)) | 0;
}

// ---- the shell. One ribbon with the flat of the coin. It swells into the light, thins, and is lost.
const far = 6.2832 * (tiny ? 1.8 : 2.3);
const open = th => (tiny ? 0.72 : 0.76) * ease(0.12, 0.86, lit(th)) + (th > 5 ? (tiny ? 0.2 : 0.1) : 0) + 0.12 * ease(9, 13, th);
const coil = (a, b, u, w, o) => { const p = []; for (let th = a; th <= b; th += 0.05) p.push(whorl(th, 0.05 + open(th) * u)); const n = b - a, f = o.press; s.cut(p, { width: t => Math.max(tiny ? 1.6 : 0.8 * fat, wideAt(a + t * n) * open(a + t * n) * w), chip: tiny ? 0.25 : 0.4, clog: tiny ? 0.1 : 0.3, lift: 0.25, ...o, press: t => f * (tiny ? 1 : mix(0.5, 1, ease(0.1, 0.4, lit(a + t * n) + 0.25 * noise((a + t * n) * 5, u * 9) - 0.1))) }); };
for (let pass = 0; pass < 9; pass++) { const u = [0.5, 0.26, 0.74, 0.18, 0.82, 0.5, 0.36, 0.64, 0.5][pass]; for (let th = r.in(0.35, 1.15); th < far - 0.5;) { const n = r.in(1.6, 3.4); coil(th, Math.min(far, th + n), u + r.bell() * 0.05, r.in(0.36, 0.5), { press: r.in(0.9, 1.15) * hard }); th += n * 0.82; } }
// How it grew: a few places where it stopped, waited and went on. Black again, with the corner of the crayon.
const grew = large ? [[1.5, 0.12, 0.62, 0.5, 0.3], [2.02, 0.08, 0.8, 0.75, 0.4], [2.2, 0.3, 0.72, 0.4, 0.36], [3.25, 0.08, 0.55, 0.6, 0.34], [4, 0.1, 0.66, 0.5, 0.3], [8.2, 0.12, 0.7, 0.45, 0.34]] : [];
for (const [th, a, b, w, k] of grew) s.crayon(through([0, 0.2, 0.45, 0.75, 1].map(t => whorl(th + k * Math.sin(t * 1.65) + r.bell() * 0.008, mix(a, b, t))), 0.25), { black: true, width: w * 1.7, press: 0.56 });
// The lost side: the edge of it found twice, thin and red, and not found again.
if (!tiny) for (const [a, b, u, w] of [[0.02, 0.62, 0.05, 1.3], [0.12, 0.5, 0.13, 0.9], [0.74, 1.25, 0.05, 1.2]]) { const p = []; for (let th = a; th < b; th += 0.04) p.push(whorl(th, u)); s.cut(p, { width: t => w * fat ** 0.5 * (0.5 + 0.5 * Math.sin(t * 3.1)), press: 0.78 * hard, clog: 0.5, lift: 0.6 }); }

// ---- the body. The flat of the coin again, long goes that follow him round, close enough to be one thing.
const rows = tiny ? 4 : 7, thick = tiny ? 7 : 3.5;
for (let pass = 0; pass < (tiny ? 2 : 3); pass++) for (let row = 0; row < rows; row++) for (let a = -5 + r() * 4; a < 76;) {
  const f = (row + 0.5 + r.bell() * 0.22) / rows, n = r.in(9, 24), stop = 78.5 - 7 * Math.max(0, f - 0.45) ** 1.7 / 0.36, run = [];
  let last = a;
  for (let x = a; x < Math.min(a + n, stop); x += 0.6) { const H = tall(x), w = Math.min(thick, H * 0.6), p = at(x, 0.3 + w / 2 + Math.max(0, H - 0.3 - w) * f); if (inShell(...p, w / 2 + (tiny ? 1.5 : 0.7))) { if (run.length > 5) break; run.length = 0; continue; } run.push([...p, w]); last = x; }
  if (run.length > 5) s.cut(run, { width: t => run[Math.min(run.length - 1, (t * run.length) | 0)][2] * (0.55 + 0.45 * Math.sin(t * 3.1)), press: t => (0.5 + 0.44 * f + 0.16 * ease(48, 64, a + t * n) + 0.12 * Math.sin(row * 2.4 + pass) ) * hard, chip: 0.5, clog: 0.42 / hard ** 2, lift: 0.4 });
  a = Math.max(a + n * 0.8, last);
}
// the front of him: short goes that lie over the round of the head, from the brow down to the lip
for (const [q, w, f] of [[[[66, 15], [71.5, 14.6], [75.6, 12.4], [77.6, 9.4]], 4.4, 1], [[[74.6, 12], [77.4, 9], [78, 5.6], [76.6, 2.8]], 4.6, 0.95], [[[66, 11.6], [71, 10.8], [75.6, 8]], 4.2, 0.86], [[[69, 8], [73.4, 7], [76.6, 4.4]], 3.8, 0.8], [[[63, 13.6], [69, 13], [73, 11]], 3.6, 0.9]])
  s.cut(through(q.map(z => at(...z)), 0.3), { width: t => w * (0.6 + 0.4 * Math.sin(t * 3.1)), press: f * hard, chip: 0.45, clog: 0.4 / hard ** 2, lift: 0.3, ridge: 0.15 });
// the foot, and its frill where it grips
for (let i = 0; i < 3; i++) s.cut(through([[0, 0.6], [20, 0.3], [45, 0.2], [64, 0.3], [75.5, 1.6]].map(([a, b]) => at(a, b + r.bell() * 0.3)), 0.4), { width: t => (2.2 + 0.7 * Math.sin(t * 9 + i)) * fat ** 0.5, press: 0.95 * hard, chip: 0.5, clog: 0.4 / hard ** 2, lift: 0.1 });
if (!tiny) for (const [a, l, d] of [[17, 5, 0.9], [23.5, 3, 0.6], [34, 6.5, 1.1], [42, 4, 0.8], [47, 6, 1.3], [58, 7, 1], [66.5, 4, 1.3], [70, 4, 0.8]])
  s.cut(through([at(a, 0.3), at(a + l * 0.35, -d), at(a + l * 0.75, -d * 0.8), at(a + l, 0.5)], 0.2), { width: t => fat ** 0.5 * (0.7 + 1.1 * Math.sin(t * 3.1)), press: r.in(0.9, 1.1) * hard, chip: 0.4, lift: 0.3 });

// ---- the feelers: two long ones, feeling for the next bit. The short pair always made a beak, so he keeps them in.
const feel = (pts, w0, w1, knob) => { const p = through(pts, 0.3); for (let i = 0; i < 2; i++) s.cut(p, { width: t => fat ** 0.8 * mix(w0, w1, t ** 0.7), press: hard, chip: 0.4, lift: 0.1 }); if (knob) { const [x, y] = pts.at(-1); s.cut(through([[x - 0.5, y + 0.4], [x + 0.6, y - 0.6]], 0.2), { width: knob * fat ** 0.6, press: 1.2 * hard, lift: 0, chip: 0.4 }); } };
feel([at(65.5, 15), at(67.5, 21), at(71.5, 27), at(72, 34.5)], 4.4, 1.8, 3.2);
feel([at(72, 14), at(76, 18.5), at(81, 21), at(84.5, 26)], 4.2, 1.8, 3.2);

// ---- where the hand slipped, and what fell off
if (large) {
  s.cut(through([[39, 85], [45, 79.5], [48, 74.5]], 0.3), { width: t => 1.1 - 0.7 * t, press: 0.85, lift: 1 });
  for (let i = 0; i < 46; i++) { const [x, y, z] = road[(r() * end) | 0]; s.crumb(x + r.bell() * z * 0.5, y + r.bell() * z * 0.5, r.in(0.12, 0.42)); }
}

const c = createCanvas(S, S); s.look(c.getContext('2d'), S); fs.writeFileSync(out, c.toBuffer('image/png'));
