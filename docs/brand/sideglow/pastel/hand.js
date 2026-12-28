// The table: a sheet of black sugar paper and the four things that touch it.
// Everything in the picture is made of these marks. Lengths are in hundredths of the sheet.

export function dice(seed) {
  let a = seed >>> 0;
  const r = () => { a = (a + 0x6d2b79f5) | 0; let t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
  r.in = (a, b) => a + (b - a) * r();
  r.bell = () => (r() + r() + r() + r() - 2) / 1.15;
  r.pick = l => l[(r() * l.length) | 0];
  return r;
}
const clamp = (x, a = 0, b = 1) => (x < a ? a : x > b ? b : x);
const lin = v => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
const gam = v => (v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055);
export const ink = h => [1, 3, 5].map(i => lin(parseInt(h.slice(i, i + 2), 16) / 255));

function soften(src, n, r) { // box blur, both ways; only the paper's tooth uses it, never the picture
  const t = new Float32Array(n * n), o = new Float32Array(n * n), w = 2 * r + 1;
  for (const [a, b, sx, sy] of [[src, t, 1, n], [t, o, n, 1]]) for (let j = 0; j < n; j++) {
    let s = 0; const at = i => a[((i + n) % n) * sx + j * sy];
    for (let i = -r; i <= r; i++) s += at(i);
    for (let i = 0; i < n; i++) { b[i * sx + j * sy] = s / w; s += at(i + r + 1) - at(i - r); }
  }
  return o;
}

export function sheet(N, { tooth: grit = 1, seed = 7, black = '#050506' } = {}) {
  const u = N / 100, n2 = N * N, rnd = dice(seed);
  // Tooth: 0 is the bottom of a pit, 1 the top of a grain. Evened out, so that a stick
  // pressed with p touches exactly the share p of the paper.
  const grain = r => { const f = new Float32Array(n2); for (let i = 0; i < n2; i++) f[i] = rnd(); r = Math.max(1, Math.round(r)); return soften(soften(f, N, r), N, r); };
  const fine = grain(0.05 * u * grit), mid = grain(0.11 * u * grit), wide = grain(0.55 * u * grit);
  const spread = f => { let s = 0; for (let i = 0; i < n2; i += 7) s += (f[i] - 0.5) ** 2; return Math.sqrt(s / (n2 / 7)); };
  const a = 0.6 / spread(fine), b = 0.62 / spread(mid), c = 0.24 / spread(wide);
  const h = new Float32Array(n2);
  for (let i = 0; i < n2; i++) h[i] = (fine[i] - 0.5) * a + (mid[i] - 0.5) * b + (wide[i] - 0.5) * c;
  // a few hairs in the pulp
  for (let k = 0; k < 900; k++) {
    let x = rnd() * N, y = rnd() * N, d = rnd() * 6.3; const up = rnd() < 0.6 ? 0.9 : -0.9;
    for (let i = rnd.in(1, 4) * u; i > 0; i--) { x += Math.cos(d); y += Math.sin(d); d += rnd.bell() * 0.12; const q = ((y | 0) * N + (x | 0)); if (x > 0 && y > 0 && x < N && y < N) h[q] += up; }
  }
  const sample = Float32Array.from({ length: 60000 }, () => h[(rnd() * n2) | 0]).sort();
  for (let i = 0; i < n2; i++) { let lo = 0, hi = 59999; const v = h[i]; while (lo < hi) { const m = (lo + hi) >> 1; if (sample[m] < v) lo = m + 1; else hi = m; } h[i] = lo / 60000; }

  const P = new Float32Array(n2 * 3), wax = new Float32Array(n2), full = new Float32Array(n2), seen = new Int32Array(n2);
  const K = ink(black); for (let i = 0; i < n2; i++) { const v = 0.75 + 0.5 * h[i]; for (let k = 0; k < 3; k++) P[i * 3 + k] = K[k] * v; }
  let id = 0;

  // One pull of a stick. path: points {x, y}. width: how much of the stick touches.
  // tilt: the angle the stick is held at, so a pull along it is thin and a pull across it is broad.
  function pull(path, { colour, width, press, tilt = null, keep = null, slack = 0, dry = 0.5, start = 0.06, waxy = false, chip = 0.3, streak = 5, tooth = 0.5, r = rnd }) {
    id++;
    const len = []; let L = 0;
    for (let i = 1; i < path.length; i++) { const d = Math.hypot(path[i].x - path[i - 1].x, path[i].y - path[i - 1].y); len.push(d); L += d; }
    if (!L) return;
    const half = (width * u) / 2, step = 0.62, across = Math.max(2, Math.ceil((2 * half) / 0.62));
    // The face of the stick is chipped: the same places miss all the way along.
    const face = new Float32Array(across + 1); let e = r.bell() * 0.4, e2 = 0;
    const slow = 1 / Math.max(3, 0.55 * u);
    for (let i = 0; i <= across; i++) { e += (r.bell() * 0.9 - e) * slow * 2; e2 = e2 * 0.72 + r.bell() * 0.42; face[i] = Math.max(0, 1 + chip * (e * 1.3 + e2 * 1.35)); }
    // Where the stick catches: long thin runs along the pull, and clumps that are shorter and wider.
    const net = (along, across) => { const w = Math.ceil(L / along) + 3, n = Array.from({ length: w * (Math.ceil(width / across) + 3) }, r), ox = r(), oy = r();
      return (d, v) => { const X = d / along + ox, Y = (v * 0.5 + 0.5) * width / across + oy, i = X | 0, j = Y | 0, e = X - i, f = Y - j, A = n[j * w + i], B = n[j * w + i + 1], C = n[(j + 1) * w + i], E = n[(j + 1) * w + i + 1]; return (A + (B - A) * e) * (1 - f) + (C + (E - C) * e) * f; }; };
    const runs = net(streak, 0.17 * grit), clumps = net(streak * 0.36, 0.5 * grit);
    const lean = r.bell() * 0.3, over = r.bell() * 0.3, tremble = r() * 9;
    let run = 0;
    for (let s = 0; s < len.length; s++) {
      const p = path[s], q = path[s + 1], dl = len[s]; if (!dl) continue;
      const dx = (q.x - p.x) / dl, dy = (q.y - p.y) / dl, steps = Math.ceil((dl * u) / step);
      let nx = -dy, ny = dx; if (tilt !== null) { nx = Math.cos(tilt); ny = Math.sin(tilt); }
      for (let i = 0; i < steps; i++) {
        const f = i / steps, t = (run + f * dl) / L, x = (p.x + (q.x - p.x) * f) * u, y = (p.y + (q.y - p.y) * f) * u;
        const at = run + f * dl;
        const force = press * Math.min(1, 0.6 + t / start) * (1 - dry * t ** 2.4) * (1 + 0.06 * Math.sin(t * 17 + tremble));
        const taper = Math.min(1, 0.7 + 4 * t) * Math.min(1, 0.45 + 2.2 * (1 - t));
        for (let j = 0; j <= across; j++) {
          const v = (j / across) * 2 - 1; if (Math.abs(v) > taper) continue;
          const px = (x + nx * v * half) | 0, py = (y + ny * v * half) | 0;
          if (px < 0 || py < 0 || px >= N || py >= N) continue;
          const k = py * N + px; if (seen[k] === id) continue; seen[k] = id;
          if (keep && keep(px, py) < -slack - 0.5 * (h[k] - 0.5) - over) continue;
          let c = force * face[j] * (1 + lean * v);
          if (!waxy) c *= (1 - 0.93 * wax[k]) * (1 - 0.18 * full[k]);
          const g = 0.5 + ((h[k] - 0.5) * tooth + (runs(at, v) - 0.5) * 0.95 + (clumps(at, v) - 0.5) * 0.6) * 1.05;
          const a = clamp((g - 1 + c) / 0.24);
          if (a <= 0) continue;
          for (let m = 0; m < 3; m++) P[k * 3 + m] += (colour[m] * (0.86 + 0.2 * h[k]) - P[k * 3 + m]) * a;
          if (waxy) wax[k] = Math.max(wax[k], a); else full[k] = Math.min(1, full[k] + 0.4 * a);
        }
      }
      run += dl;
    }
  }

  // A thumb. It picks up what lies under it and puts it down further on, thinner each time.
  // Thin colour goes redder, never grey. The ridges of the skin show, and it leaves a dirty edge.
  function thumb(path, { width = 5, grip = 0.55, hold = 0.985, r = rnd } = {}) {
    const R = Math.round((width * u) / 2), D = 2 * R + 1, C = new Float32Array(D * D * 3), hue = r() * 6; let first = true;
    const stepLen = Math.max(1, R * 0.045);
    for (let s = 0; s + 1 < path.length; s++) {
      const p = path[s], q = path[s + 1], dl = Math.hypot(q.x - p.x, q.y - p.y) * u, m = Math.ceil(dl / stepLen), dirx = (q.x - p.x) * u / (dl || 1), diry = (q.y - p.y) * u / (dl || 1);
      for (let i = 0; i < m; i++) {
        const f = i / m, T = (s + f) / (path.length - 1), cx = Math.round((p.x + (q.x - p.x) * f) * u), cy = Math.round((p.y + (q.y - p.y) * f) * u), g = grip * Math.min(1, (1 - T) * 3) * Math.min(1, 0.3 + T * 6);
        for (let y = -R; y <= R; y++) for (let x = -R; x <= R; x++) {
          const d = Math.hypot(x, y) / R; if (d > 1) continue;
          const X = cx + x, Y = cy + y; if (X < 0 || Y < 0 || X >= N || Y >= N) continue;
          const k = Y * N + X, c = ((y + R) * D + x + R) * 3;
          const side = -x * diry + y * dirx;
          const ridge = 0.8 + 0.2 * Math.sin(side / (0.16 * u) + hue + 2.2 * Math.sin(d * 2.5));
          const w = g * ridge * Math.min(1, (1 - d) * 2.6 * (0.6 + 0.8 * h[k])) * (0.06 + 0.94 * h[k] * h[k]) * 1.5 * (1 - 0.8 * wax[k]);
          for (let z = 0; z < 3; z++) {
            if (first) { C[c + z] = P[k * 3 + z]; continue; }
            const was = P[k * 3 + z];
            P[k * 3 + z] = was + (C[c + z] - was) * w * 0.22;
            C[c + z] = (C[c + z] * hold + was * (1 - hold)) * [0.9994, 0.996, 0.992][z];
          }
        }
        first = false;
      }
    }
  }

  // Dust that falls off a hard stroke and stays where it lands.
  function crumbs(x, y, { colour, count = 20, fall = 6, wide = 3, size = 0.12, r = rnd }) {
    for (let i = 0; i < count; i++) {
      const X = (x + r.bell() * wide) * u, Y = (y + Math.abs(r.bell()) * fall) * u, s = Math.max(0.6, size * u * r.in(0.3, 1.3)), a = r.in(0.35, 0.95);
      for (let b = -Math.ceil(s); b <= s; b++) for (let c = -Math.ceil(s); c <= s; c++) if (b * b + c * c < s * s * r.in(0.6, 1.2)) {
        const px = (X + c) | 0, py = (Y + b) | 0; if (px < 0 || py < 0 || px >= N || py >= N) continue;
        const k = (py * N + px) * 3; for (let m = 0; m < 3; m++) P[k + m] += (colour[m] - P[k + m]) * a;
      }
    }
  }

  function lift(ctx, S, left = 0) { // hold the sheet up: average down to S and hand it to a canvas
    const im = ctx.createImageData(S, S), q = N / S;
    for (let y = 0; y < S; y++) for (let x = 0; x < S; x++) {
      const s = [0, 0, 0]; let n = 0;
      for (let b = (y * q) | 0; b < (y + 1) * q; b++) for (let c = (x * q) | 0; c < (x + 1) * q; c++) { let e = c + Math.round(left * u); if (e >= N) e = 2 * N - 1 - e; const k = (b * N + e) * 3; s[0] += P[k]; s[1] += P[k + 1]; s[2] += P[k + 2]; n++; }
      const o = (y * S + x) * 4; for (let m = 0; m < 3; m++) im.data[o + m] = Math.round(255 * gam(clamp(s[m] / n))); im.data[o + 3] = 255;
    }
    ctx.putImageData(im, 0, 0);
  }
  return { N, u, h, P, wax, pull, thumb, crumbs, lift };
}

// Distance to the edge of a shape, in hundredths; positive inside.
export function shape(createCanvas, N, trace) {
  const M = 512, c = createCanvas(M, M), g = c.getContext('2d'), pad = 1; g.scale(M / 100, M / 100); g.fillStyle = '#fff'; trace(g); g.fill();
  const d = g.getImageData(0, 0, M, M).data, big = 1e4;
  const field = inside => {
    const f = new Float32Array(M * M); for (let i = 0; i < M * M; i++) f[i] = (d[i * 4 + 3] > 127) === inside ? big : 0;
    const at = (x, y) => (x < 0 || y < 0 || x >= M || y >= M ? big : f[y * M + x]);
    for (let y = 0; y < M; y++) for (let x = 0; x < M; x++) f[y * M + x] = Math.min(f[y * M + x], at(x - 1, y) + 1, at(x, y - 1) + 1, at(x - 1, y - 1) + 1.414, at(x + 1, y - 1) + 1.414);
    for (let y = M - 1; y >= 0; y--) for (let x = M - 1; x >= 0; x--) f[y * M + x] = Math.min(f[y * M + x], at(x + 1, y) + 1, at(x, y + 1) + 1, at(x + 1, y + 1) + 1.414, at(x - 1, y + 1) + 1.414);
    return f;
  };
  const I = field(true), O = field(false), k = 100 / M;
  const read = (x, y) => { const X = clamp(x / k, 0, M - 1.01), Y = clamp(y / k, 0, M - 1.01), i = X | 0, j = Y | 0, a = X - i, b = Y - j, v = (p, q) => I[q * M + p] - O[q * M + p]; return k * ((v(i, j) * (1 - a) + v(i + 1, j) * a) * (1 - b) + (v(i, j + 1) * (1 - a) + v(i + 1, j + 1) * a) * b); };
  const s = 100 / N; read.px = (x, y) => read(x * s, y * s);
  return read;
}
