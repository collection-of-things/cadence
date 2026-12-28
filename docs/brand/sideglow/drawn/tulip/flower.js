// The flower itself, before any paint: petals as sheets that bend, and where the light falls on them.
// Lengths are hundredths of the tile. x goes right, y goes down, z comes towards you.
const add = (a, b, k = 1) => [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k];
const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const unit = a => { const l = Math.hypot(...a) || 1; return [a[0] / l, a[1] / l, a[2] / l]; };
const keys = (list, v) => { // smooth through evenly spaced keys
  const n = list.length - 1, x = Math.min(n - 1e-6, Math.max(0, v * n)), i = x | 0, f = x - i, p = k => list[Math.min(n, Math.max(0, k))];
  const a = p(i - 1), b = p(i), c = p(i + 1), d = p(i + 2);
  return b + 0.5 * f * (c - a + f * (2 * a - 5 * b + 4 * c - d + f * (3 * (b - c) + d - a)));
};
export const RAD = Math.PI / 180;

// A petal is drawn by hand as three or more lines from claw to tip: one edge, the ribs, the other edge.
// Each point is [x, y, z]. The sheet between them is bent through the lines like wet paper over wires.
export function petal({ lines, inside = 1, tip = 0.68, blunt = 0.42, nicks = [], ruffle = 0, waves = 9, shift = 0, ...rest }) {
  const NV = 90, NU = 44, n = lines.length, P = [];
  for (let j = 0; j <= NV; j++) {
    const v = j / NV, row = [], on = (l, t) => [0, 1, 2].map(m => keys(l.map(q => q[m]), t)), mid = lines[(n - 1) / 2], w = lines.map(l => on(l, v));
    if (v > tip) { // a tulip petal ends round and broad, with only a small point
      const c = (v - tip) / (1 - tip), f = Math.max(0, 1 - c ** 2.3) ** blunt, s = on(mid, v), a = on(mid, tip);
      lines.forEach((l, i) => { if (l === mid) return; const e = on(l, tip), g = on(l, tip - 0.02), b = on(mid, tip - 0.02); for (let m = 0; m < 3; m++) w[i][m] = s[m] + (e[m] - a[m] + (e[m] - a[m] - g[m] + b[m]) * 5 * c * (1 - c)) * f; });
    }
    for (let i = 0; i <= NU; i++) {
      const s = i / NU, u = s * 2 - 1, q = [0, 1, 2].map(m => (n === 3 ? w[0][m] * (1 - s) * (1 - 2 * s) + w[1][m] * 4 * s * (1 - s) + w[2][m] * s * (2 * s - 1) : keys(w.map(e => e[m]), s)));
      const r = ruffle * Math.abs(u) ** 3 * Math.sin(v * waves + shift + u * 1.7) * Math.min(1, v * 3); q[2] += r * 1.6; q[1] += r * 0.45;
      for (const [side, where, deep] of nicks) if (side * u > 0) { const k = deep * Math.exp(-(((v - where) / 0.035) ** 2)) * Math.abs(u) ** 4; for (let m = 0; m < 3; m++) q[m] += (w[(n - 1) / 2][m] - q[m]) * k; }
      row.push(q);
    }
    P.push(row);
  }
  const at = (u, v) => { const x = Math.min(NU - 1e-4, Math.max(0, (u + 1) / 2 * NU)), y = Math.min(NV - 1e-4, Math.max(0, v * NV)), i = x | 0, j = y | 0, e = x - i, f = y - j, z = [0, 0, 0]; for (let m = 0; m < 3; m++) z[m] = (P[j][i][m] * (1 - e) + P[j][i + 1][m] * e) * (1 - f) + (P[j + 1][i][m] * (1 - e) + P[j + 1][i + 1][m] * e) * f; return z; };
  const normal = (u, v) => { const e = 0.05, b = Math.min(0.95, Math.max(0.05, v)), c = Math.min(0.95, Math.max(-0.95, u)), n = unit(cross(add(at(c + e, b), at(c - e, b), -1), add(at(c, b + e), at(c, b - e), -1))); return [n[0] * inside, n[1] * inside, n[2] * inside]; };
  return { ...rest, P, NU, NV, at, normal };
}

// A sight: who is in front, seen along `dir` (towards the eye). Used for the eye and for the lamp.
export function sight(petals, M, dir, frame) {
  const w = unit(dir), a = frame ? [1, 0, 0] : unit(cross([0, 1, 0], w)), b = frame ? [0, 1, 0] : unit(cross(w, a)), k = M / (frame ? 100 : 170), off = frame ? 0 : M / 2, mid = frame ? [0, 0, 0] : [50, 50, 0];
  const z = petals.map(() => null), all = new Float32Array(M * M).fill(-1e6), who = new Int8Array(M * M).fill(-1), uv = new Float32Array(M * M * 2);
  const put = p => { const q = add(p, mid, -1); return [dot(q, a) * k + off, dot(q, b) * k + off, dot(q, w)]; };
  petals.forEach((p, id) => {
    const own = z[id] = new Float32Array(M * M).fill(-1e6), S = p.P.map(r => r.map(put));
    for (let j = 0; j < p.NV; j++) for (let i = 0; i < p.NU; i++) for (const [A, B, C, ua, ub, uc] of [[S[j][i], S[j][i + 1], S[j + 1][i], [i, j], [i + 1, j], [i, j + 1]], [S[j + 1][i + 1], S[j][i + 1], S[j + 1][i], [i + 1, j + 1], [i + 1, j], [i, j + 1]]]) {
      const D = (B[0] - A[0]) * (C[1] - A[1]) - (C[0] - A[0]) * (B[1] - A[1]); if (Math.abs(D) < 1e-6) continue;
      const x0 = Math.max(0, Math.floor(Math.min(A[0], B[0], C[0]))), x1 = Math.min(M - 1, Math.ceil(Math.max(A[0], B[0], C[0]))), y0 = Math.max(0, Math.floor(Math.min(A[1], B[1], C[1]))), y1 = Math.min(M - 1, Math.ceil(Math.max(A[1], B[1], C[1])));
      for (let y = y0; y <= y1; y++) for (let x = x0; x <= x1; x++) {
        const f = ((x - A[0]) * (C[1] - A[1]) - (C[0] - A[0]) * (y - A[1])) / D, g = ((B[0] - A[0]) * (y - A[1]) - (x - A[0]) * (B[1] - A[1])) / D; if (f < -0.02 || g < -0.02 || f + g > 1.02) continue;
        const d = A[2] + f * (B[2] - A[2]) + g * (C[2] - A[2]), q = y * M + x;
        if (d > own[q]) own[q] = d;
        if (d > all[q]) { all[q] = d; who[q] = id; uv[q * 2] = (ua[0] + f * (ub[0] - ua[0]) + g * (uc[0] - ua[0])) / p.NU * 2 - 1; uv[q * 2 + 1] = (ua[1] + f * (ub[1] - ua[1]) + g * (uc[1] - ua[1])) / p.NV; }
      }
    }
  });
  const look = p => { const s = put(p), x = s[0] | 0, y = s[1] | 0; return x < 0 || y < 0 || x >= M || y >= M ? null : [y * M + x, s[2]]; };
  return { M, all, who, uv, own: z, look };
}

// How much light a place on a petal gives back to the eye, and how much of it came through the petal.
export function lamp(petals, dir) {
  const L = unit(dir), map = sight(petals, 700, L, false);
  return (p, id, u, v) => {
    const at = p.at(u, v), n = p.normal(u, v), seen = n[2] >= 0 ? 1 : -1, hit = dot(n, L) * seen; // + : the side we see is the side it strikes
    let open = 0, c = 0; for (let i = 0; i < 24; i++) { const r = 3.4 * Math.sqrt(i / 24), t = i * 2.4, s = map.look([at[0] + r * Math.cos(t), at[1] + r * Math.sin(t), at[2] + 0.5]); c++; if (!s || map.all[s[0]] < s[1] + 3.5) open++; }
    const lit = open / c;
    return { n, face: n[2] >= 0 ? 'in' : 'out', direct: Math.max(0, hit) * lit, through: Math.max(0, -hit) * lit, lit, edge: 1 - Math.abs(n[2]) };
  };
}
export { add, dot, cross, unit, keys };
