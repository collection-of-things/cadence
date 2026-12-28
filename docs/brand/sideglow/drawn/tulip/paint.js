// The table: a black board with some tooth, thick paint that is nearly dry, and bristle brushes that have
// seen better days. A brush is a bundle of tufts. Every bristle has its own load, its own bit of colour, its own
// moment of touching down and letting go. Paint has thickness, and the lamp on the left rakes across it.
export function dice(seed) {
  let a = seed >>> 0;
  const r = () => { a = (a + 0x6d2b79f5) | 0; let t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
  r.in = (a, b) => a + (b - a) * r();
  r.bell = () => (r() + r() + r() + r() - 2) / 1.15;
  return r;
}
export const clamp = (x, a = 0, b = 1) => (x < a ? a : x > b ? b : x);
const lin = v => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
const gam = v => (v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055);
export const ink = h => [1, 3, 5].map(i => lin(parseInt(h.slice(i, i + 2), 16) / 255));
const lab = c => { const l = Math.cbrt(0.4122 * c[0] + 0.5363 * c[1] + 0.0515 * c[2]), m = Math.cbrt(0.2119 * c[0] + 0.6807 * c[1] + 0.1074 * c[2]), s = Math.cbrt(0.0883 * c[0] + 0.2817 * c[1] + 0.63 * c[2]); return [0.2105 * l + 0.7936 * m - 0.0041 * s, 1.978 * l - 2.4286 * m + 0.4506 * s, 0.0259 * l + 0.7828 * m - 0.8087 * s]; };
const rgb = q => { const l = (q[0] + 0.3963 * q[1] + 0.2158 * q[2]) ** 3, m = (q[0] - 0.1056 * q[1] - 0.0639 * q[2]) ** 3, s = (q[0] - 0.0895 * q[1] - 1.2915 * q[2]) ** 3; return [4.0767 * l - 3.3077 * m + 0.231 * s, -1.2685 * l + 2.6098 * m - 0.3413 * s, -0.0042 * l - 0.7034 * m + 1.7076 * s].map(v => Math.max(0, v)); };
export const mix = (a, b, t) => { const p = lab(a), q = lab(b); return rgb(p.map((v, i) => v + (q[i] - v) * t)); };
export const ramp = stops => { const s = stops.map(([t, h]) => [t, ink(h)]); return x => { x = clamp(x, s[0][0], s[s.length - 1][0]); let i = 0; while (i < s.length - 2 && x > s[i + 1][0]) i++; return mix(s[i][1], s[i + 1][1], (x - s[i][0]) / (s[i + 1][0] - s[i][0])); }; };

function noise(rnd, n = 256) { // smooth value noise that repeats
  const g = Float32Array.from({ length: n * n }, rnd), m = n - 1;
  return (x, y) => { const i = Math.floor(x), j = Math.floor(y), a = x - i, b = y - j, e = a * a * (3 - 2 * a), f = b * b * (3 - 2 * b), A = g[(j & m) * n + (i & m)], B = g[(j & m) * n + ((i + 1) & m)], C = g[((j + 1) & m) * n + (i & m)], D = g[((j + 1) & m) * n + ((i + 1) & m)]; return (A + (B - A) * e) * (1 - f) + (C + (D - C) * e) * f; };
}

export function board(N, { seed = 5, black = '#050506', grit = 1 } = {}) {
  const u = N / 100, rnd = dice(seed), K = ink(black), P = new Float32Array(N * N * 3), H = new Float32Array(N * N), T = new Float32Array(N * N), n1 = noise(rnd), n2 = noise(rnd), n3 = noise(rnd);
  for (let y = 0; y < N; y++) for (let x = 0; x < N; x++) {
    const X = x / u / grit, Y = y / u / grit, k = y * N + x;
    // black gesso put on with a wide brush, a bit slanted, then rubbed: long low ridges and small pits
    T[k] = clamp(0.5 + 1.0 * ((n1(X * 1.1 + Y * 0.3, Y * 6.5 - X * 0.9) - 0.5) * 0.7 + (n2(X * 7.5, Y * 7.5) - 0.5) * 0.75 + (n3(X * 3, Y * 3) - 0.5) * 0.45));
    P[k * 3] = K[0]; P[k * 3 + 1] = K[1]; P[k * 3 + 2] = K[2];
  }
  // One stroke is one film of paint, not a row of hairs. path: [{x, y, w, c}] in hundredths.
  // wet 1 is fat smooth paint with hardly a line in it, wet 0 is a brush that was nearly empty.
  // The hairs stick together in a few fat bunches; the gaps between them open as the paint runs out.
  const W = new Float32Array(N * N), D0 = new Float32Array(N * N), V0 = new Float32Array(N * N), G0 = new Int32Array(N * N), mark = new Int32Array(N * N); let id = 0;
  const step01 = x => { x = clamp(x); return x * x * (3 - 2 * x); };
  function stroke(path, { wet = 0.6, load = 1, rag = 0.12, split = 0.1, thick = 1, other = null, keep = null, turn = 0.1, smear = 0.4, lumps = 1, blunt = 1, green = false, r = rnd } = {}) {
    if (path.length < 4) return;
    id++;
    const S = [0]; for (let i = 1; i < path.length; i++) S.push(S[i - 1] + Math.hypot(path[i].x - path[i - 1].x, path[i].y - path[i - 1].y));
    const L = S[S.length - 1]; if (L < 0.5) return;
    const wide = Math.max(...path.map(p => p.w)), at = r.in(0.35, 0.65), way = (r() < 0.5 ? -1 : 1) * turn * r.in(0.6, 1.2), ph = r() * 200, ph2 = r() * 200;
    // the wrist turns once, somewhere in the middle
    const T0 = path.map((p, i) => { const q = path[Math.max(0, i - 2)], e = path[Math.min(path.length - 1, i + 2)], l = Math.hypot(e.x - q.x, e.y - q.y) || 1; return [(e.x - q.x) / l, (e.y - q.y) / l]; });
    const C = path.map((p, i) => { const t = S[i] / L, k = way * p.w * Math.exp(-(((t - at) / 0.13) ** 2)); return [p.x - T0[i][1] * k, p.y + T0[i][0] * k, p.w / 2 * (1 - 0.5 * Math.abs(way) * Math.exp(-(((t - at - 0.1) / 0.1) ** 2)))]; });
    // lay the ribbon down: every point learns how far along (d) and how far across (v) it is
    const pix = [], e = 1.12;
    for (let i = 0; i < path.length - 1; i++) {
      const q = (j, v) => [(C[j][0] - T0[j][1] * C[j][2] * v) * u, (C[j][1] + T0[j][0] * C[j][2] * v) * u, S[j], v], A = q(i, -e), B = q(i, e), E = q(i + 1, -e), F = q(i + 1, e);
      for (const [a, b, c] of [[A, B, E], [F, B, E]]) {
        const D = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]); if (Math.abs(D) < 1e-6) continue;
        for (let y = Math.max(2, Math.floor(Math.min(a[1], b[1], c[1]))); y <= Math.min(N - 3, Math.ceil(Math.max(a[1], b[1], c[1]))); y++) for (let x = Math.max(2, Math.floor(Math.min(a[0], b[0], c[0]))); x <= Math.min(N - 3, Math.ceil(Math.max(a[0], b[0], c[0]))); x++) {
          const f = ((x - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (y - a[1])) / D, g = ((b[0] - a[0]) * (y - a[1]) - (x - a[0]) * (b[1] - a[1])) / D; if (f < -0.001 || g < -0.001 || f + g > 1.001) continue;
          const k = y * N + x; if (mark[k] === id) continue; mark[k] = id; pix.push(k);
          D0[k] = a[2] + f * (b[2] - a[2]) + g * (c[2] - a[2]); V0[k] = a[3] + f * (b[3] - a[3]) + g * (c[3] - a[3]); G0[k] = i;
        }
      }
    }
    const many = Math.max(2, Math.min(5, Math.round(1.6 + wide * 0.42 + r.bell() * 0.6))), bunch = [];
    let run = 0; for (let i = 0; i < many; i++) { const w = r.in(0.55, 1.5); bunch.push({ a: run, w }); run += w; }
    for (const h of bunch) { h.c = ((h.a + h.w / 2) / run) * 2 - 1; h.h = h.w / run; h.gap = r.in(0.0, 0.3); h.load = 1 + r.bell() * 0.2; h.end = 1 - rag * r.in(0.1, 1.5) * (0.6 + 0.7 * Math.abs(h.c)); h.lum = 1 + r.bell() * 0.05; h.mix = r(); h.fine = r.in(0.7, 2.6); }
    const lump = Array.from({ length: Math.round(lumps * r.in(0.4, 2.2)) }, () => ({ v: r.in(-0.8, 0.8), d: L * r.in(0.08, 0.6), l: L * r.in(0.12, 0.4), s: r.in(0.09, 0.2) }));
    const fresh = new Float32Array(pix.length * 3), film = new Float32Array(pix.length), high = new Float32Array(pix.length);
    pix.forEach((k, n) => {
      const d = D0[k], v = V0[k], i = G0[k], t = d / L, x = (k % N) / u, y = ((k / N) | 0) / u, half = C[i][2];
      if (keep && !keep(x, y, (n1(v * wide * 1.4 + ph, d * 0.1) - 0.5))) return;
      const vv = (v + 0.1 * (n1(d * 0.09 + ph, 3.3) - 0.5)) / (1 + split * t), across = vv * wide;
      let g = bunch[0], near = 9; for (const h of bunch) { const q = Math.abs(vv - h.c) - h.h; if (q < near) { near = q; g = h; } }
      const gap = clamp(1 + (near + g.gap * g.h * 0.8) * wide / 0.5); // 0 in the bunch, 1 in the gap beside it
      const dry = clamp((1 - wet) * 0.62 + (t - 0.12 - 0.5 * wet) * (1.45 - 0.55 * wet)), s1 = across + 1.3 * n2(across * 0.6 + ph, d * 0.025), hairs = n1(s1 * 1.5 * g.fine + ph, d * 0.05) * 0.62 + n3(s1 * 4.6 + ph2, d * 0.13) * 0.38, scratch = n2(s1 * 9 + ph2, d * 0.4);
      const k1 = 1.18 * load * g.load - dry * (0.22 + 0.95 * hairs + 0.22 * scratch + 0.5 * (1 - T[k]) + 0.75 * gap) - Math.max(0, t - g.end + 0.16 * (hairs - 0.5)) * 13;
      const side = (1 - Math.abs(v) - 0.06 * (n1(d * 0.55 + ph, v > 0 ? 7 : 19) - 0.1) - 0.09 * dry * hairs) * half, head = d - blunt * half * 0.75 * (1 - Math.sqrt(Math.max(0, 1 - Math.min(1, v * v)))) - 0.35 * n1(across * 1.1 + ph, 5);
      let cov = step01((k1 - 0.24) / 0.16) * step01(side / 0.13) * step01(head / 0.16); if (cov < 0.01) return;
      let up = (1 - dry) * (0.75 + 0.5 * Math.exp(-(((side - 0.32) / 0.2) ** 2)) + 0.55 * Math.exp(-head / 0.8) + 0.5 * (n1(d * 0.3 + ph, across * 0.55 + ph2) - 0.5) + 0.1 * hairs) + dry * (0.2 + 0.75 * hairs + 0.25 * scratch) - 0.3 * gap * (0.25 + dry);
      for (const z of lump) { const q = (vv - z.v) * wide / z.s, a = d - z.d; if (Math.abs(q) > 4 || a < -0.6 || a > z.l) continue; const f = a < 0 ? 0 : 1 - a / z.l; up += f * (0.4 * Math.exp(-((Math.abs(q) - 1.6) ** 2) * 2) - 0.6 * Math.exp(-q * q)) + 0.8 * Math.exp(-q * q * 0.5 - (a / 0.35) ** 2); cov *= 1 - 0.55 * f * Math.exp(-q * q * 1.6) * (0.3 + dry); }
      const f = clamp((d - S[i]) / (S[i + 1] - S[i] || 1)), m = clamp(g.mix * 0.8 + 0.5 * (n2(s1 * 0.7 + ph2, d * 0.06) - 0.4)) * 0.6, back = r.in(1.2, 1.8) * 0 + 1.5;
      // wet paint underneath comes along with the brush
      const bx = Math.round((k % N) - T0[i][0] * back * u), by = Math.round(((k / N) | 0) - T0[i][1] * back * u), kb = bx < 0 || by < 0 || bx >= N || by >= N ? k : by * N + bx, pull = smear * W[k] * (0.25 + 0.75 * n2(s1 * 1.1 + ph, d * 0.12)) * Math.min(1, 0.35 + t) * (0.35 + 0.65 * Math.exp(-side / 0.7));
      for (let z = 0; z < 3; z++) { let c = path[i].c[z] + (path[i + 1].c[z] - path[i].c[z]) * f; if (other) c += (other[z] - c) * m; c *= g.lum; fresh[n * 3 + z] = c + ((P[k * 3 + z] + P[kb * 3 + z]) / 2 - c) * pull; }
      { const R = fresh[n * 3], G = fresh[n * 3 + 1], Q = fresh[n * 3 + 2]; if (!green && R > 1e-3 && G > Q && R > G) { const warm = clamp((1 - Q / R - 0.45) * 3), most = R * (0.02 + 0.9 * clamp((R - 0.45) / 0.5)); if (G > most) fresh[n * 3 + 1] = G + (Math.max(most, Q * 0.8) - G) * warm; } } // orange dragged into black turns red on the way, not brown
      film[n] = cov; high[n] = Math.max(0, up) * thick; W[k] = W[k] * (1 - cov) + cov * (1 - 0.8 * dry);
    });
    pix.forEach((k, n) => { const c = film[n]; if (!c) return; for (let z = 0; z < 3; z++) P[k * 3 + z] += (fresh[n * 3 + z] - P[k * 3 + z]) * c; H[k] += (H[k] * 0.3 + high[n] - H[k]) * c; });
  }
  const settle = f => { for (let k = 0; k < W.length; k++) W[k] *= f; }; // paint left standing
  function lift(ctx, S, { relief = 0.5 } = {}) {
    const im = ctx.createImageData(S, S), q = N / S, e = Math.max(1, Math.round(0.05 * u));
    for (let y = 0; y < S; y++) for (let x = 0; x < S; x++) {
      const s = [0, 0, 0]; let n = 0;
      for (let b = Math.floor(y * q); b < (y + 1) * q; b++) for (let c = Math.floor(x * q); c < (x + 1) * q; c++) {
        const k = b * N + c, l = b * N + Math.max(0, c - e), rr = b * N + Math.min(N - 1, c + e), up = Math.max(0, b - e) * N + c, dn = Math.min(N - 1, b + e) * N + c;
        const slope = clamp((H[rr] - H[l]) * 0.85 + (H[dn] - H[up]) * 0.5, -0.9, 0.9), g = 1 + relief * slope; // the side that faces the lamp is lighter
        const tint = Math.max(0, P[k * 3] - P[k * 3 + 2] * 1.6) / (P[k * 3] + 1e-4); // colour in shade goes redder, never browner
        for (let z = 0; z < 3; z++) s[z] += P[k * 3 + z] * (g < 1 && z ? g ** (1 + 1.3 * tint) : g); n++;
      }
      const o = (y * S + x) * 4; for (let z = 0; z < 3; z++) im.data[o + z] = Math.round(255 * gam(clamp(s[z] / n))); im.data[o + 3] = 255;
    }
    ctx.putImageData(im, 0, 0);
  }
  return { N, u, P, H, T, n1, n2, rnd, stroke, settle, lift };
}
