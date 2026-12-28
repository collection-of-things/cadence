// The table: a sheet of paper, a box of crayons, black over everything, and what was at hand to
// scratch it with. Lengths are in hundredths of the sheet. There is no "light" colour anywhere:
// what is bright is only where the black came off.
export function dice(seed) {
  let a = seed >>> 0;
  const r = () => { a = (a + 0x6d2b79f5) | 0; let t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
  r.in = (a, b) => a + (b - a) * r();
  r.bell = () => (r() + r() + r() + r() - 2) / 1.15;
  return r;
}
export const clamp = (x, a = 0, b = 1) => (x < a ? a : x > b ? b : x);
export const mix = (a, b, t) => a + (b - a) * t;
export const ease = (a, b, x) => { const t = clamp((x - a) / (b - a)); return t * t * (3 - 2 * t); };
const lin = v => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
const gam = v => (v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055);
export const hex = h => [1, 3, 5].map(i => lin(parseInt(h.slice(i, i + 2), 16) / 255));

// Smooth noise on a lattice, 0..1, the same picture at any resolution.
const T = new Float32Array(65536); { const r = dice(99); for (let i = 0; i < 65536; i++) T[i] = r(); }
export function noise(x, y) {
  const i = Math.floor(x), j = Math.floor(y); let e = x - i, f = y - j; e = e * e * (3 - 2 * e); f = f * f * (3 - 2 * f);
  const a = (i & 255) | ((j & 255) << 8), b = ((i + 1) & 255) | ((j & 255) << 8), c = (i & 255) | (((j + 1) & 255) << 8), d = ((i + 1) & 255) | (((j + 1) & 255) << 8);
  return (T[a] + (T[b] - T[a]) * e) * (1 - f) + (T[c] + (T[d] - T[c]) * e) * f;
}
// A line through points, as a hand takes it: rounds the corners, never hits a point exactly.
export function through(pts, step = 0.35) {
  const out = [], n = pts.length;
  for (let i = 0; i + 1 < n; i++) {
    const p = pts[Math.max(0, i - 1)], a = pts[i], b = pts[i + 1], q = pts[Math.min(n - 1, i + 2)];
    const m = Math.max(2, Math.ceil(Math.hypot(b[0] - a[0], b[1] - a[1]) / step));
    for (let k = 0; k < m; k++) { const t = k / m, t2 = t * t, t3 = t2 * t; out.push(a.map((_, z) => 0.5 * (2 * a[z] + (b[z] - p[z]) * t + (2 * p[z] - 5 * a[z] + 4 * b[z] - q[z]) * t2 + (3 * a[z] - p[z] - 3 * b[z] + q[z]) * t3))); }
  }
  out.push(pts[n - 1].slice()); return out;
}

export function sheet(N, { seed = 1, grit = 1 } = {}) {
  const u = N / 100, n2 = N * N, rnd = dice(seed);
  const h = new Float32Array(n2);            // paper: 0 a pit, 1 the top of a grain
  const C = new Float32Array(n2 * 3);        // the crayon
  const K = new Float32Array(n2);            // how thick the black lies
  const paper = hex('#fff2ce');
  for (let y = 0; y < N; y++) for (let x = 0; x < N; x++) {
    const X = x / u / grit, Y = y / u / grit;
    const v = 0.36 * noise(X * 6.1 + Y * 4.4, Y * 6.1 - X * 4.4) + 0.4 * noise(X * 1.7 - Y * 3.4 + 40, X * 3.4 + Y * 1.7) + 0.24 * noise(X * 1.2 + Y * 0.6, Y * 1.2 - X * 0.6 + 70);
    h[y * N + x] = ease(0.27, 0.73, v);
  }
  for (let i = 0; i < n2; i++) for (let k = 0; k < 3; k++) C[i * 3 + k] = paper[k];

  // Where a stroke touches: for every point, how far along it is and how far off the middle.
  const near = new Float32Array(n2), along = new Float32Array(n2), side = new Float32Array(n2), wid = new Float32Array(n2), dirs = new Float32Array(n2), mark = new Int32Array(n2); let id = 0;
  function trace(path, width, room = 1.3) {
    id++; const hit = []; let run = 0, L = 0;
    for (let i = 1; i < path.length; i++) L += Math.hypot(path[i][0] - path[i - 1][0], path[i][1] - path[i - 1][1]);
    for (let i = 1; i < path.length; i++) {
      const [ax, ay] = path[i - 1], [bx, by] = path[i], dx = bx - ax, dy = by - ay, l = Math.hypot(dx, dy); if (l < 1e-6) continue;
      const w0 = width(run / L), w1 = width((run + l) / L), R = Math.max(w0, w1) / 2 * room, a = Math.atan2(dy, dx);
      const x0 = Math.max(0, Math.floor((Math.min(ax, bx) - R) * u)), x1 = Math.min(N - 1, Math.ceil((Math.max(ax, bx) + R) * u)), y0 = Math.max(0, Math.floor((Math.min(ay, by) - R) * u)), y1 = Math.min(N - 1, Math.ceil((Math.max(ay, by) + R) * u));
      for (let y = y0; y <= y1; y++) for (let x = x0; x <= x1; x++) {
        const px = (x + 0.5) / u - ax, py = (y + 0.5) / u - ay, raw = (px * dx + py * dy) / (l * l), t = clamp(raw), ex = px - dx * t, ey = py - dy * t, d = Math.hypot(ex, ey); if (d > R) continue;
        const k = y * N + x;
        if (mark[k] !== id) { mark[k] = id; hit.push(k); near[k] = 1e9; }
        if (d < near[k]) { near[k] = d; along[k] = run + t * l; const w = mix(w0, w1, t) / 2; wid[k] = w; side[k] = (Math.sign(dx * py - dy * px) || 1) * d / w; dirs[k] = a; }
      }
      run += l;
    }
    return [hit, L];
  }

  // A crayon. Lies on the tops of the paper first; the more it is pressed the deeper it gets.
  function crayon(path, { colour, width = 2.2, press = 0.75, black = false, r = rnd }) {
    const sx = r() * 200, sy = r() * 200, taper = black ? t => width * (0.25 + 0.75 * Math.sin(3.1416 * (0.12 + 0.8 * t)) ** 1.5) : () => width, [hit, L] = trace(path, taper, 1.1);
    for (const k of hit) {
      const v = side[k], a = along[k]; const edge = 1 - Math.abs(v) ** 3; if (edge <= 0) continue;
      const streak = noise(a / 5 + sx, v * width * 2.6 + sy), clump = noise(a * 0.9 + sy, v * width * 1.1 + sx);
      const p = press * (0.55 + 0.45 * edge) * Math.min(1, 0.55 + a) * (1 - 0.15 * a / L) + (streak - 0.5) * 0.7 + (clump - 0.5) * 0.35;
      const q = ease(0.62, 0.95, h[k] * 0.75 + p); if (q <= 0) continue;
      if (black) { K[k] = Math.max(K[k], q * (0.85 + 0.35 * streak)); continue; }
      for (let z = 0; z < 3; z++) C[k * 3 + z] += (colour[z] - C[k * 3 + z]) * q * 0.88;
    }
  }
  // Colour in a patch the way a child does: back and forth, one arm angle, getting bored at the end.
  function scribble(cx, cy, rx, ry, turn, opt) {
    const r = opt.r ?? rnd, w = opt.width ?? 2.2, c = Math.cos(turn), s = Math.sin(turn); let side = 1;
    for (let v = -ry; v < ry; v += w * r.in(0.5, 0.95)) {
      const e = Math.sqrt(Math.max(0.03, 1 - (v / ry) ** 2)) * rx, a = -e * r.in(0.8, 1.12) * side, b = e * r.in(0.8, 1.12) * side, v2 = v + r.bell() * 0.7, bow = r.bell() * 0.8 + 0.7;
      crayon(through([[a, v], [(a + b) / 2, (v + v2) / 2 - bow], [b, v2]].map(([x, y]) => [cx + x * c - y * s, cy + x * s + y * c]), 1.5), opt); side = -side;
    }
  }
  // Black over all of it, twice, the second time crossways because it still showed.
  function cover() {
    for (let i = 0; i < n2; i++) { const x = (i % N) / u, y = ((i / N) | 0) / u; K[i] = 0.93 + 0.4 * noise((x + y) * 0.35, (x - y) * 1.9) + 0.12 * h[i]; }
  }

  // Something hard, dragged. It takes the black off the tops; what sits in the pits stays unless
  // it is gone over again. The black it takes piles up at its sides, clogs it, and falls off in bits.
  //   press     how hard; teeth: which parts of its edge touch; chip: how broken the edge is
  //   lift      how it leaves the paper: 0 stops dead, 1 fades away
  function cut(path, { width, press = 1, chip = 0.35, lift = 0.35, land = 0.05, clog = 0.3, drag = 0.9, teeth = null, deep = 0, ridge = 0.5, r = rnd }) {
    const W = typeof width === 'function' ? width : t => width, F = typeof press === 'function' ? press : () => press;
    const sx = r() * 200, sy = r() * 200, over = r.bell() * 0.25, [hit, L] = trace(path, W, 1.0 + 0.5 / Math.max(1, W(0.5)) + 0.12);
    const jobs = [];
    for (const k of hit) {
      const v = side[k], a = along[k], t = a / L, w = wid[k], q = Math.abs(v) * w;
      const f = F(t) * Math.min(1, 0.72 + 0.28 * t / land) * (1 - lift * ease(0.55, 1, t)) * (1 + over * v);
      const line = noise(a / 7 + sx, v * w * 3.1 + sy), fine = noise(a / 3.2 + sy, v * w * 8.5 + sx), lump = noise(a * 1.15 + sx, v * w * 1.5 + sy), edge = noise(a * 2.1 + sy, sx + Math.sign(v) * 9) * 0.6 + noise(a * 0.55 + sx, sy + Math.sign(v) * 5) * 0.4;
      const reach = w * (1 - chip * 0.55 * edge) - 0.05;
      const shoulder = (reach - q) / Math.min(0.34, w * 0.5);
      if (shoulder <= 0 && (a < 0.02 || a > L - 0.02)) continue; // no burr round the ends
      if (shoulder <= 0) { // outside: the burr, pushed over whatever was scratched before
        const b = (1 + shoulder * 0.8) * ridge * 3.2 * Math.max(0, lump + 0.5 * fine - 0.72); if (b > 0.18) jobs.push([k, -b]); continue;
      }
      let bite = f * (teeth ? teeth(v, a) : 1);
      bite *= Math.min(1, 0.35 + 0.65 * shoulder + 0.3 * (h[k] - 0.3));
      const stay = 0.46 * (1 - h[k]) + 0.4 * (line - 0.42) + 0.24 * (fine - 0.5) + clog * 1.5 * Math.max(0, lump - 0.58);
      jobs.push([k, clamp((bite - stay - 0.12) / 0.42)]);
    }
    const from = new Float32Array(jobs.length * 3);
    jobs.forEach(([k, g], i) => { if (g <= 0) return; const d = drag * noise(side[k] * wid[k] * 4 + sx, along[k] / 6), x = clamp(Math.round((k % N) - Math.cos(dirs[k]) * d * u), 0, N - 1), y = clamp(Math.round(((k / N) | 0) - Math.sin(dirs[k]) * d * u), 0, N - 1), j = (y * N + x) * 3; from[i * 3] = C[j]; from[i * 3 + 1] = C[j + 1]; from[i * 3 + 2] = C[j + 2]; });
    jobs.forEach(([k, g], i) => {
      if (g < 0) { K[k] = Math.min(1.4, K[k] + Math.max(0, -g - 0.18) * 1.2); return; }
      K[k] *= 1 - g; if (g > 0.93) K[k] *= 0.3;
      for (let z = 0; z < 3; z++) { const c = mix(C[k * 3 + z], from[i * 3 + z], 0.5 * g); C[k * 3 + z] = mix(c, paper[z], deep * g * ease(0.6, 1, h[k])); }
    });
  }
  // Bits of black wax that came loose and got stuck down again.
  function crumb(x, y, s, r = rnd) {
    const a = r() * 6.3, e = r.in(0.45, 1), c = Math.cos(a), q = Math.sin(a), R = Math.ceil(s * 1.4 * u), o = r() * 90;
    for (let j = -R; j <= R; j++) for (let i = -R; i <= R; i++) {
      const X = Math.round(x * u) + i, Y = Math.round(y * u) + j; if (X < 0 || Y < 0 || X >= N || Y >= N) continue;
      const p = (i * c + j * q) / u / s, z = (j * c - i * q) / u / s / e, d = Math.hypot(p, z) + 0.7 * (noise(p * 2 + o, z * 2 + o) - 0.5); if (d < 0.9) K[Y * N + X] = Math.max(K[Y * N + X], ease(0.9, 0.65, d) * 1.1);
    }
  }
  // Hold it to the window. Thin black over a colour lets the red through last, so nothing goes grey.
  function look(ctx, S) {
    const im = ctx.createImageData(S, S), q = N / S, B = hex('#050506'), ab = [5.2, 8.2, 9.5];
    for (let y = 0; y < S; y++) for (let x = 0; x < S; x++) {
      const s = [0, 0, 0]; let n = 0;
      for (let b = (y * q) | 0; b < (y + 1) * q; b++) for (let c = (x * q) | 0; c < (x + 1) * q; c++) { const k = b * N + c, t = K[k]; n++; if (t > 0.86) { for (let z = 0; z < 3; z++) s[z] += B[z]; continue; } const g = 0.93 + 0.09 * h[k]; for (let z = 0; z < 3; z++) s[z] += B[z] + C[k * 3 + z] * g * Math.exp(-ab[z] * t); }
      const o = (y * S + x) * 4; for (let z = 0; z < 3; z++) im.data[o + z] = Math.round(255 * gam(clamp(s[z] / n))); im.data[o + 3] = 255;
    }
    ctx.putImageData(im, 0, 0);
  }
  return { N, u, h, C, K, rnd, crayon, scribble, cover, cut, crumb, look };
}
