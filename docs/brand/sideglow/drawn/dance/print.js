// A kitchen-table reduction print. Blocks are masks (1 = lino left standing), cut with a knife and
// two gouges, rolled with stiff ink and rubbed down by hand with the back of a spoon.
import { createCanvas } from '../../kit/canvas.mjs';
import { drawBody } from './shape.js';

export const rng = (s) => () => { s = (s + 0x6d2b79f5) | 0; let t = Math.imul(s ^ (s >>> 15), 1 | s); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const lin = (v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
const enc = (v) => (v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055);
const hex = (h) => [1, 3, 5].map((i) => lin(parseInt(h.slice(i, i + 2), 16) / 255));

export function noise(N, cell, seed, stretch = 1) {
  const r = rng(seed), gx = Math.ceil(N / (cell * stretch)) + 2, gy = Math.ceil(N / cell) + 2;
  const v = Float32Array.from({ length: gx * gy }, r), out = new Float32Array(N * N), s = (t) => t * t * (3 - 2 * t);
  for (let y = 0; y < N; y++) {
    const fy = y / cell, iy = fy | 0, ty = s(fy - iy);
    for (let x = 0; x < N; x++) {
      const fx = x / (cell * stretch), ix = fx | 0, tx = s(fx - ix), k = iy * gx + ix;
      out[y * N + x] = (v[k] * (1 - tx) + v[k + 1] * tx) * (1 - ty) + (v[k + gx] * (1 - tx) + v[k + gx + 1] * tx) * ty;
    }
  }
  return out;
}

// The knife: walk the edge of a drawn shape and turn it into short straight cuts.
export function knife(pose, tol = 4) {
  const N = 1100, o = 38, c = createCanvas(N, N), g = c.getContext('2d');
  g.translate(o, o); g.fillStyle = '#000'; drawBody(g, pose);
  const d = g.getImageData(0, 0, N, N).data, at = (x, y) => (x >= 0 && y >= 0 && x < N && y < N && d[(y * N + x) * 4 + 3] > 127 ? 1 : 0);
  const next = new Map(), key = (x, y) => y * (N + 1) + x, add = (a, b) => { const l = next.get(a); l ? l.push(b) : next.set(a, [b]); };
  for (let y = 0; y < N; y++) for (let x = 0; x < N; x++) if (at(x, y)) {
    if (!at(x, y - 1)) add(key(x, y), key(x + 1, y));
    if (!at(x + 1, y)) add(key(x + 1, y), key(x + 1, y + 1));
    if (!at(x, y + 1)) add(key(x + 1, y + 1), key(x, y + 1));
    if (!at(x - 1, y)) add(key(x, y + 1), key(x, y));
  }
  const loops = [];
  while (next.size) {
    const start = next.keys().next().value, l = []; let k = start;
    do { l.push([(k % (N + 1)) - o, Math.floor(k / (N + 1)) - o]); const n = next.get(k), t = n.pop(); if (!n.length) next.delete(k); k = t; } while (k !== start && next.has(k));
    if (l.length > 60) loops.push(l);
  }
  const dp = (p) => {
    if (p.length < 3) return p;
    const [a, b] = [p[0], p[p.length - 1]], L = Math.hypot(b[0] - a[0], b[1] - a[1]) || 1; let m = 0, i = 0;
    for (let j = 1; j < p.length - 1; j++) { const e = Math.abs((b[0] - a[0]) * (a[1] - p[j][1]) - (a[0] - p[j][0]) * (b[1] - a[1])) / L; if (e > m) { m = e; i = j; } }
    return m <= tol ? [a, b] : [...dp(p.slice(0, i + 1)).slice(0, -1), ...dp(p.slice(i))];
  };
  return loops.map((l) => { const h = l.length >> 1; return [...dp(l.slice(0, h + 1)).slice(0, -1), ...dp(l.slice(h)).slice(0, -1)]; });
}
export function fillLoops(g, loops) {
  g.beginPath();
  for (const l of loops) { l.forEach(([x, y], i) => (i ? g.lineTo(x, y) : g.moveTo(x, y))); g.closePath(); }
  g.fill('evenodd');
}

// The gouge: noses in thin, swells, and lifts out with a torn blunt end.
export function gouge(g, x, y, a, len, w, r, bend = 0, lift = 0.62) {
  const n = Math.max(4, Math.round(len / 16)), L = [], R = [], peak = 0.55 + r() * 0.25; let tw = 0;
  for (let i = 0; i <= n; i++) {
    const t = i / n, k = a + bend * (t - 0.5); tw += (r() - 0.5) * 0.12;
    const u = t < peak ? Math.sin((t / peak) * 1.5708) ** 0.8 : 1 - ((t - peak) / (1 - peak)) ** (lift > 0.7 ? 1.5 : 2.6) * lift, h = (w / 2) * u * (1 + tw * 0.5);
    const px = x + Math.cos(k) * len * t, py = y + Math.sin(k) * len * t, sx = -Math.sin(k), sy = Math.cos(k);
    L.push([px + sx * h, py + sy * h]); R.push([px - sx * h, py - sy * h]);
  }
  const tip = [x + Math.cos(a + bend / 2) * (len + w * (r() * 0.4 - 0.12) * (lift > 0.7 ? 0.3 : 1)), y + Math.sin(a + bend / 2) * (len + w * (r() * 0.4 - 0.12) * (lift > 0.7 ? 0.3 : 1))];
  g.beginPath(); [...L, tip, ...R.reverse()].forEach(([p, q], i) => (i ? g.lineTo(p, q) : g.moveTo(p, q))); g.closePath(); g.fill();
}

// A block to cut: starts fully standing or fully cleared.
export function block(N, full = true) {
  const c = createCanvas(N, N), g = c.getContext('2d');
  g.scale(N / 1024, N / 1024); g.fillStyle = '#000'; if (full) g.fillRect(0, 0, 1024, 1024);
  return { c, g, cut: (f) => { g.globalCompositeOperation = 'destination-out'; f(g); g.globalCompositeOperation = 'source-over'; } };
}

// The press: fibres in the paper, a spoon that never rubs quite evenly, ink that squeezes to the edge.
export function press(N, paper, layers, { seed = 5, salt = 0.7 } = {}) {
  const S = N / 1024, img = new Float32Array(N * N * 3), base = hex(paper);
  const fine = noise(N, 2.1 * S, seed), mid = noise(N, 6 * S, seed + 1), fibre = noise(N, 1.6 * S, seed + 2, 9), spoon = noise(N, 80 * S, seed + 3, 2.3);
  for (let i = 0; i < N * N; i++) { const t = 1 - 0.05 * (fibre[i] - 0.5) - 0.05 * (mid[i] - 0.5); for (let k = 0; k < 3; k++) img[i * 3 + k] = base[k] * t; }
  layers.forEach((l, li) => {
    const c = createCanvas(N, N), g = c.getContext('2d'), [dx, dy, rot] = l.off ?? [0, 0, 0];
    g.translate(N / 2 + dx * S, N / 2 + dy * S); g.rotate((rot * Math.PI) / 180); g.scale(1.02, 1.02); g.drawImage(l.block.c, -N / 2, -N / 2); // the lino is a little bigger than the paper
    const m = g.getImageData(0, 0, N, N).data;
    const b = createCanvas(N, N), q = b.getContext('2d'); q.filter = `blur(${3.2 * S}px)`; q.drawImage(c, 0, 0); const near = q.getImageData(0, 0, N, N).data;
    const ink = hex(l.ink), dark = hex(l.edge ?? l.ink), roll = noise(N, 26 * S, seed + 20 + li, 5), rough = noise(N, 3.4 * S, seed + 40 + li), crumb = noise(N, 11 * S, seed + 60 + li);
    for (let i = 0; i < N * N; i++) {
      const a = m[i * 4 + 3] / 255, e = near[i * 4 + 3] / 255; if (a + e < 0.02) continue;
      // the edge follows the lino's crumb, not the drawing
      const f = Math.min(1, Math.max(0, (a * 0.45 + e * 0.55 + (rough[i] - 0.5) * 0.42 + (crumb[i] - 0.5) * 0.4 - 0.5) * 5 + 0.5)); if (!f) continue;
      const u = li * 7919 + i, tooth = fine[u % (N * N)] * 0.5 + mid[i] * 0.3 + fibre[i] * 0.2, rub = l.load + (spoon[(i + li * N * 311) % (N * N)] - 0.5) * 0.34 * salt + (roll[i] - 0.5) * 0.12;
      const hold = Math.min(1, Math.max(0, (rub - tooth) * 9 + (e < 0.93 ? 1.2 : 0)));
      const rim = Math.max(0, 1 - Math.abs(e - 0.78) / 0.2) * 0.4, body = 1 + (roll[i] - 0.5) * 0.14 + (mid[i] - 0.5) * 0.07, al = f * hold;
      for (let k = 0; k < 3; k++) { const v = (ink[k] * (1 - rim) + dark[k] * rim) * body; img[i * 3 + k] += (v - img[i * 3 + k]) * al; }
    }
  });
  const c = createCanvas(N, N), g = c.getContext('2d'), o = g.createImageData(N, N);
  for (let i = 0; i < N * N; i++) { for (let k = 0; k < 3; k++) o.data[i * 4 + k] = Math.round(255 * enc(Math.min(1, Math.max(0, img[i * 3 + k])))); o.data[i * 4 + 3] = 255; }
  g.putImageData(o, 0, 0);
  return c;
}
