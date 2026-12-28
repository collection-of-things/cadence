// The board: white clay, then an orange dye, then a crimson dye, then black ink on top.
// Nothing here adds light. A blade goes down through the layers and what it reaches is what shows:
// a light touch finds crimson, a firm one orange, a hard one the bare clay.
// Lengths are in hundredths of the board.

export function dice(seed) {
  let a = seed >>> 0;
  const r = () => { a = (a + 0x6d2b79f5) | 0; let t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
  r.in = (a, b) => a + (b - a) * r();
  r.bell = () => (r() + r() + r() + r() - 2) / 1.15;
  return r;
}
export const clamp = (x, a = 0, b = 1) => (x < a ? a : x > b ? b : x);
export const ease = (a, b, x) => { const t = clamp((x - a) / (b - a)); return t * t * (3 - 2 * t); };
const lin = v => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
const gam = v => (v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055);
const ink = h => [1, 3, 5].map(i => lin(parseInt(h.slice(i, i + 2), 16) / 255));

// Smooth random ground, for anything uneven.
export function ground(seed) {
  const r = dice(seed), M = 256, g = Float32Array.from({ length: M * M }, r);
  return (x, y) => {
    const i = Math.floor(x), j = Math.floor(y); let a = x - i, b = y - j; a = a * a * (3 - 2 * a); b = b * b * (3 - 2 * b);
    const A = (j & 255) * M, B = ((j + 1) & 255) * M, p = i & 255, q = (i + 1) & 255;
    return (g[A + p] * (1 - a) + g[A + q] * a) * (1 - b) + (g[B + p] * (1 - a) + g[B + q] * a) * b;
  };
}

// A smooth line through hand-placed points; every number on the point is carried along.
export function through(pts, n = 60) {
  const o = [], K = pts[0].length;
  for (let i = 0; i + 1 < pts.length; i++) {
    const a = pts[Math.max(0, i - 1)], b = pts[i], c = pts[i + 1], d = pts[Math.min(pts.length - 1, i + 2)], m = Math.ceil(n / (pts.length - 1));
    for (let j = 0; j < m; j++) { const t = j / m, q = []; for (let k = 0; k < K; k++) q.push(0.5 * (2 * b[k] + (c[k] - a[k]) * t + (2 * a[k] - 5 * b[k] + 4 * c[k] - d[k]) * t * t + (3 * b[k] - a[k] - 3 * c[k] + d[k]) * t ** 3)); o.push(q); }
  }
  o.push(pts.at(-1).slice()); return o;
}

export function board(N, seed = 5) {
  const u = N / 100, n2 = N * N, r = dice(seed);
  const D = new Float32Array(n2); // how deep the board has been cut
  const S = new Float32Array(n2), V = new Float32Array(n2), touched = new Int32Array(n2), blue = new Uint8Array(n2); // blue: where the dye under the ink is the sky's
  const g1 = ground(seed + 1), g2 = ground(seed + 2), g3 = ground(seed + 3);
  const pit = (x, y) => 0.5 * g1(x / u * 9, y / u * 9) + 0.32 * g2(x / u * 23, y / u * 23) + 0.18 * g3(x / u * 2.3, y / u * 2.3); // clay is never quite flat

  // One cut. path: [x, y] points. A blade held at a lean: steep wall on one side, torn on the other.
  // fade: how much of the pressure is gone by the end of the cut.
  // attack / leave: how long the point takes to bite and to lift, as a share of the cut.
  function cut(path, { width, press, attack = 0.12, leave = 0.5, lean = 0.3, torn = 0.35, chips = 0, lip = 0.3, chatter = 0.12, fade = 0 }) {
    const L = [0]; for (let i = 1; i < path.length; i++) L.push(L[i - 1] + Math.hypot(path[i][0] - path[i - 1][0], path[i][1] - path[i - 1][1]));
    const all = L.at(-1); if (!(all > 0)) return;
    const face = chips ? Array.from({ length: Math.max(3, Math.round(width / 0.16)) + 2 }, () => (r() < 0.28 ? r.in(0.1, 0.7) : r.in(0.8, 1.1))) : null;
    const wob = r() * 50, wob2 = r() * 50; let n = 0;
    for (let i = 1; i < path.length; i++) {
      const ax = path[i - 1][0] * u, ay = path[i - 1][1] * u, bx = path[i][0] * u, by = path[i][1] * u, dx = bx - ax, dy = by - ay, dd = dx * dx + dy * dy; if (!dd) continue;
      const len = Math.sqrt(dd), R = width * u * 0.8 + 2;
      const x0 = Math.max(0, Math.floor(Math.min(ax, bx) - R)), x1 = Math.min(N - 1, Math.ceil(Math.max(ax, bx) + R)), y0 = Math.max(0, Math.floor(Math.min(ay, by) - R)), y1 = Math.min(N - 1, Math.ceil(Math.max(ay, by) + R));
      for (let y = y0; y <= y1; y++) for (let x = x0; x <= x1; x++) {
        const f = clamp(((x - ax) * dx + (y - ay) * dy) / dd), px = x - ax - f * dx, py = y - ay - f * dy, dist = Math.hypot(px, py); if (dist > R) continue;
        const side = (dx * py - dy * px) / len >= 0 ? 1 : -1, at = L[i - 1] + (f * len) / u, t = at / all;
        const swell = Math.min(1, 0.25 + 0.75 * t / attack) * Math.min(1, (Math.max(0, 1 - t) / leave) ** 0.72);
        const hand = 1 + chatter * (2 * g2(at * 1.9 + wob, wob2) - 1) + 0.12 * Math.sin(at * 0.9 + wob);
        const half = width * u * 0.5 * swell * hand; if (half < 0.35) continue;
        const h = pit(x, y);
        const v = side * dist / half + (h - 0.5) * torn * (side > 0 ? 2.4 : 0.9);
        const a = Math.abs(v); if (a > 1.45) continue;
        let d;
        if (a < 1) {
          const wall = v < lean ? (v + 1) / (lean + 1) * 2.6 : (1 - v) / (1 - lean) * 1.5;
          d = press * (1 - fade * t * t) * Math.min(1, 0.35 + wall) * (0.72 + 0.28 * swell) * (0.93 + 0.14 * h);
          if (face) { const q = (v * 0.5 + 0.5) * (face.length - 2), k = q | 0; d *= (face[k] + (face[k + 1] - face[k]) * (q - k)) * (0.82 + 0.36 * g1(at * 0.7 + wob, v * width * 3.1 + wob2)); if (h < 0.3 * chips) d *= 0.35; }
        } else d = -lip * press * (1.45 - a) * (side > 0 ? 1 : 0.35) * (h + 0.3); // what came out of the groove lies on its edge
        const k = y * N + x;
        if (!V[k]) { V[k] = 1; touched[n++] = k; S[k] = d; } else if (d > S[k]) S[k] = d;
      }
    }
    for (let i = 0; i < n; i++) { const k = touched[i], d = S[k]; V[k] = 0; if (d > 0) blue[k] = out.night ? 1 : 0; D[k] = d > 0 ? Math.max(D[k], d) + 0.12 * Math.min(D[k], d) : Math.max(0, D[k] * (1 + 1.5 * d)); if (D[k] > 1.25) D[k] = 1.25; }
  }

  // The wide scraper held flat and hardly pressed. It skims: only the high grains of the clay
  // come bare, and fewer of them the further the hand goes.
  function skim(path, { width, touch, spread = 1.6, depth = 1, fade = 0 }) {
    const L = [0]; for (let i = 1; i < path.length; i++) L.push(L[i - 1] + Math.hypot(path[i][0] - path[i - 1][0], path[i][1] - path[i - 1][1]));
    const all = L.at(-1), a0 = r() * 90, b0 = r() * 90, seen = new Map();
    for (let i = 1; i < path.length; i++) {
      const [ax, ay] = path[i - 1], [bx, by] = path[i], len = L[i] - L[i - 1], nx = -(by - ay) / len, ny = (bx - ax) / len, m = Math.ceil(len * u * 1.5);
      for (let j = 0; j < m; j++) {
        const s = L[i - 1] + len * j / m, t = s / all, W = width * u * (1 + (spread - 1) * t), n = Math.ceil(W * 1.5), X = (ax + (bx - ax) * j / m) * u, Y = (ay + (by - ay) * j / m) * u;
        const force = touch * Math.min(1, t / 0.16) * (1 - t) ** 0.9;
        for (let q = 0; q <= n; q++) {
          const v = q / n * 2 - 1, x = (X + nx * v * W / 2) | 0, y = (Y + ny * v * W / 2) | 0; if (x < 0 || y < 0 || x >= N || y >= N) continue;
          const k = y * N + x; if (seen.has(k)) continue; seen.set(k, 1);
          const streak = g1(s * 0.16 + a0, v * width * 1.3 + b0) * 0.6 + g2(s * 0.3 + b0, v * width * 4 + a0) * 0.4;
          const over = pit(x, y) * 0.55 + streak * 0.75 - 1.12 + force * (1 - v * v) ** 0.6 * 0.72;
          if (over > 0) { D[k] = Math.max(D[k], depth * (1 - fade * t) * Math.min(1.05, 0.8 + over * 3)); blue[k] = 0; }
        }
      }
    }
  }

  // A filled black shape; the edge follows the clay.
  function fill(inside) { for (let y = 0; y < N; y++) for (let x = 0; x < N; x++) { const k = y * N + x; if (D[k] && inside((x + (pit(x, y) - 0.5) * 0.35 * u) / u, (y + (pit(y, x) - 0.5) * 0.35 * u) / u)) D[k] = 0; } }

  function show(ctx, size, C) {
    const K = ['black', 'blood', 'crimson', 'orange', 'amber', 'clay'].map(k => ink(C[k])), night = C.dusk.map(ink), im = ctx.createImageData(size, size), q = N / size;
    const at = [0.13, 0.32, 0.52, 0.72, 0.9], soft = 0.045;
    for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) {
      const s = [0, 0, 0]; let n = 0;
      for (let b = Math.floor(y * q); b < (y + 1) * q; b++) for (let c = Math.floor(x * q); c < (x + 1) * q; c++) {
        const d0 = D[b * N + c]; n++;
        if (d0 <= 0) { for (let m = 0; m < 3; m++) s[m] += K[0][m]; continue; }
        const h = pit(c, b), d = d0 + (h - 0.5) * 0.2 + (g3(c / u * 0.35, b / u * 0.35) - 0.5) * 0.12; // dyes went on by hand
        let p = K[0].slice(); const sky = blue[b * N + c];
        for (let l = 0; l < 5; l++) { const e = clamp((d - at[l]) / soft + 0.5); if (!e) break; for (let m = 0; m < 3; m++) p[m] += ((sky ? night[Math.min(l, 2)] : K[l + 1])[m] - p[m]) * e; }
        const v = 0.9 + 0.2 * h; for (let m = 0; m < 3; m++) s[m] += p[m] * v;
      }
      const o = (y * size + x) * 4; for (let m = 0; m < 3; m++) im.data[o + m] = Math.round(255 * gam(clamp(s[m] / n))); im.data[o + 3] = 255;
    }
    ctx.putImageData(im, 0, 0);
  }
  const out = { N, u, D, r, cut, skim, fill, show, night: false };
  return out;
}
