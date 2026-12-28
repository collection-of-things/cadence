// node draw.mjs [folder] [large|small|tiny]
// Water going over an edge, for the few minutes the sun comes in from the side.
import fs from 'fs';
import path from 'path';
import { createCanvas } from '../../kit/canvas.mjs';
import { board, dice, clamp, ease, ground, through } from './board.js';

const here = path.dirname(new URL(import.meta.url).pathname), dir = path.resolve(process.argv[2] ?? here), only = process.argv[3];
const C = { black: '#050506', blood: '#4d0510', crimson: '#c4152f', orange: '#ff5a22', amber: '#ff8c30', clay: '#fff0c8', dusk: ['#0d1a36', '#1c3563', '#2f4f86'] };
// fat: how much bigger the tools are. few: how many cuts, against the large one. wide: how much broader the water.
const SIZES = {
  large: { px: 2048, N: 4096, fat: 1, few: 1, wide: 1 },
  small: { px: 512, N: 2048, fat: 1.7, few: 0.5, wide: 1.14 },
  tiny: { px: 256, N: 1536, fat: 3, few: 0.24, wide: 1.36 },
};

// The two sides of the water, point against point, from the edge to where it goes out.
const SUN = [[20, 7.4], [31, 7.2], [39.4, 10.4], [44.6, 18], [46.4, 29], [47.4, 41.4], [51.4, 43.4], [57, 46.4], [60.4, 53], [61.4, 65], [61.8, 80], [62, 108]];
const LOST = [[18, 12.4], [25, 13.6], [28.8, 18], [30.4, 26], [31.4, 37], [32.6, 46], [35.4, 50.6], [39, 54.6], [41, 61], [41.6, 71], [41.8, 84], [41.6, 108]];

// Rock breaks; it is never cut. Each straight run is snapped again and again.
function broken(P, seed, much = 0.16) {
  const r = dice(seed);
  for (let k = 0; k < 5; k++) P = P.flatMap((a, i) => { const b = P[(i + 1) % P.length], dx = b[0] - a[0], dy = b[1] - a[1], q = r.bell() * much, f = r.in(0.3, 0.7); return [a, [a[0] + dx * f - dy * q, a[1] + dy * f + dx * q]]; });
  return (x, y) => { let c = false; for (let i = 0, j = P.length - 1; i < P.length; j = i++) { const [a, b] = P[i], [d, e] = P[j]; if (b > y !== e > y && x < (d - a) * (y - b) / (e - b) + a) c = !c; } return c; };
}
const CLIFF = broken([[-20, 6], [3, 4.6], [6, 6], [10, 2.6], [15, 1.8], [18, 4.2], [20.6, 4.4], [21.4, 7], [24, 8], [28, 13], [34, 18], [36, 28], [36, 44], [42, 52], [46, 56], [48, 66], [48, 108], [-20, 108]], 4);
// The near bank. The water slides out from behind it.
const BANK = broken([[-20, 5.4], [6, 5.6], [10, 2.8], [15, 2], [18, 4.2], [20, 5], [21.4, 7.4], [22.4, 10], [24.8, 12.4], [26, 15.4], [28.2, 18], [28.6, 23], [30, 30], [-20, 34]], 9, 0.13);

function draw({ N, fat, few, wide }) {
  const B = board(N, 11), r = dice(1931), G = ground(77), G2 = ground(78);
  const S = through(SUN, 130), O = through(LOST, 130), M = S.length - 1;
  const at = (t, v) => { const q = clamp(t) * (M - 0.001), i = q | 0, f = q - i, k = (v * wide + 1) / 2, p = j => [O[j][0] + (S[j][0] - O[j][0]) * k, O[j][1] + (S[j][1] - O[j][1]) * k], a = p(i), b = p(i + 1); return [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]; };
  const LONG = 116;

  // --- the picture -------------------------------------------------------
  // the last blue, dragged across with the broad scraper, less and less of it lower down
  B.night = true;
  for (let i = 0, n = 420 * Math.sqrt(few); i < n; i++) {
    const x = r.in(-14, 104), y = -4 + 62 * r() ** 1.5, l = r.in(9, 24), a = -0.42 + r.bell() * 0.12, p = [];
    if (r() > 1.2 - y / 48) continue;
    for (let j = 0; j <= 8; j++) p.push([x + Math.cos(a) * l * j / 8, y + Math.sin(a) * l * j / 8 + r.bell() * 0.1 + Math.sin(j / 8 * 3) * 0.6]);
    B.cut(p, { width: r.in(1.4, 3.6), press: r.in(0.17, 0.31) * (1 - y / 120), attack: 0.15, leave: 0.5, lean: 0, chips: 0.9, torn: 0.7 });
  }
  B.night = false;
  B.fill(CLIFF);

  // The water. Every cut runs down it. How hard the blade goes in depends on one thing only:
  // how near the sunny side it is. Bare clay, then orange, then red, then nothing.
  const cuts = [];
  for (let i = 0, n = 2500 * few, tries = 0; i < n && tries < n * 20; tries++) {
    const t = r.in(-0.02, 0.97), v = r.in(-1.02, 1.02), rope = G(v * 3.1 + 20, t * 5) - 0.5, thread = G2(v * 8 + 5, t * 4), s = v + rope * 0.5;
    if (r() > ease(-1.05, -0.1, s) * 0.94 + 0.03) continue; // the lost side
    if (thread < (fat > 2 ? 0.2 : fat > 1 ? 0.31 : 0.4) - 0.05 * v && r() < 0.93) continue; // black left between the ropes
    if (r() < ease(0.76, fat > 2 ? 1.2 : 0.97, t + rope * 0.14)) continue; // it lets go at the bottom
    cuts.push({ t, v, tone: s > 0.3 ? (thread < (fat > 1 ? 0.3 : 0.49) ? 0.76 : 0.97 + 0.1 * s) : s > -0.25 ? 0.72 + 0.3 * (s - 0.1) : 0.5 + 0.35 * (s + 0.4) }); i++;
  }
  cuts.sort((a, b) => a.tone - b.tone);
  for (const { t, v, tone } of cuts) {
    const l = r.in(4, 13) * (0.6 + 0.4 * fat) * (v > 0.9 ? 0.7 : 1), v1 = v + r.bell() * 0.05, p = [];
    for (let i = 0; i <= 10; i++) { const k = i / 10, T = t + l / LONG * (k - 0.3); if (T >= 0 && T <= 1) p.push(at(T, v + (v1 - v) * k)); }
    if (p.length > 2) B.cut(p, { width: r.in(0.3, 0.85) * fat, press: clamp(tone + r.bell() * 0.07, 0.17, 1.08), attack: 0.3, leave: 0.55, lean: r.in(-0.3, 0.5) });
  }

  B.fill(BANK);

  // off the ledge a sheet is thrown clear; it tears into threads, and the threads fall straight
  if (fat < 2) for (const [x, y, out, up, drop, w, d] of [[49, 42.6, 11.5, 1.6, 7, 1.7, 1.05], [50, 42.4, 12.6, 1.9, 12, 1.3, 1.05], [49.6, 42.2, 14, 2.3, 9, 1, 1], [51, 42.6, 14.6, 2, 21, 0.75, 1], [52, 43, 12.4, 1.2, 27, 0.8, 0.95], [52, 42.6, 16.6, 2.3, 15, 0.5, 0.8]])
    B.cut(through([[x, y], [x + out * 0.4, y - up * 0.6], [x + out * 0.78, y + 2.6], [x + out * 0.95, y + 8], [x + out, y + 8 + drop * 0.5], [x + out + 0.2, y + 8 + drop]], 60), { width: w * fat, press: d, attack: 0.15, leave: 0.95, lean: 0.2, fade: 0.8 });

  // mist: the wide scraper again, flat, skimming off sideways and a little up, wind in it.
  // [x, y, length, rise, width, touch]
  const PULLS = [[40, 96, 34, 3, 5, 0.8], [42, 90, 38, 7, 5, 0.9], [44, 99, 50, 9, 6, 0.95], [46, 94, 48, 11, 6, 1.1], [48, 88, 40, 9, 5.5, 1.1], [50, 97, 46, 13, 5, 1], [51, 91.5, 50, 15, 6.5, 1.2], [53, 85, 40, 12, 5, 1.1], [54, 94, 44, 16, 4.6, 1.05], [56, 80, 32, 10, 4, 0.95], [58, 88, 42, 17, 5, 0.95], [58, 75, 22, 8, 2.8, 0.8]];
  for (const [i, [x, y, l, up, w, f]] of PULLS.entries()) {
    if (fat > 2 && ![3, 6, 7].includes(i)) continue;
    const p = []; for (let j = 0; j <= 16; j++) { const k = j / 16; p.push([x + l * k, y - up * k ** 1.5 + Math.sin(k * 3.6 + i) * 0.8]); }
    B.skim(p, { width: w * (fat > 2 ? 1.3 : 1), touch: f * (fat > 2 ? 0.95 : 0.88), fade: 0.5 });
  }

  // wet rock on the dark side: four skims down the faces nearest the water, just into the red
  if (fat < 2) for (const [P, w, f, d] of [[[[30, 22], [29, 31], [29.6, 42]], 2.4, 0.98, 0.42], [[[26, 27], [24.6, 33], [24.4, 40]], 2, 0.86, 0.32], [[[33, 50], [36.6, 58], [37.6, 70]], 3, 0.98, 0.42], [[[32, 60], [33, 68], [32.6, 78]], 2, 0.86, 0.3]])
    B.skim(through(P, 20), { width: w, touch: f, depth: d, spread: 1.2 });

  // a bird, crossing. four cuts.
  { const x = 84, y = 31, c = (p, w, d) => B.cut(through(p.map(q => [x + q[0] * 0.42, y + q[1] * 0.42]), 14), { width: w, press: d, attack: 0.3, leave: 0.6, lean: 0.2 });
    if (fat < 1.5) { c([[0, 0], [1.4, -1.7], [3.4, -2]], 0.36, 1); c([[0, 0], [-1.2, -1.3], [-2.7, -1.1]], 0.3, 0.8); c([[0.7, -0.2], [-0.2, 0.3], [-1.1, 0.9]], 0.32, 1); } }
  return B;
}

for (const [name, s] of Object.entries(SIZES)) {
  if (only && only !== name) continue;
  const t = Date.now(), B = draw(s), c = createCanvas(s.px, s.px); B.show(c.getContext('2d'), s.px, C);
  fs.writeFileSync(path.join(dir, name + '.png'), c.toBuffer('image/png')); console.log(name, Date.now() - t, 'ms');
}
