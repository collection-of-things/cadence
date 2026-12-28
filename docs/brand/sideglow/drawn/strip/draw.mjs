// node draw.mjs [folder] [large|small|tiny|trial] [wipe]
import fs from 'fs';
import path from 'path';
import { plate, line, noise, dice, clamp, ease, mix } from './plate.mjs';

const here = path.dirname(new URL(import.meta.url).pathname), dir = process.argv[2] ?? here, only = process.argv[3], CLOTH = +(process.argv[4] ?? 25);
// One black ink on pale paper. Bare paper is cream, a thin film is orange, and it is red only where it turns to black.
const inks = {
  tooth: 0.15,
  fur: [[0, '#fff2ce'], [0.2, '#ffebc0'], [0.34, '#ffc274'], [0.52, '#ff862c'], [0.68, '#f4303c'], [0.78, '#7a0b22'], [0.88, '#050506'], [1.25, '#050506']],
  eye: [[0, '#fbf8d2'], [0.2, '#ebe79a'], [0.42, '#b9bd5c'], [0.66, '#5d6a2c'], [0.92, '#12180c'], [1.1, '#050506']],
};

// The eye, in its own measure
const IN = [42.8, 55.4], OUT = [66, 45.2], EYE = [54.8, 48.2];
const lid = (x, y) => {
  const ex = OUT[0] - IN[0], ey = OUT[1] - IN[1], l = Math.hypot(ex, ey), a = ((x - IN[0]) * ex + (y - IN[1]) * ey) / l / l, b = ((y - IN[1]) * ex - (x - IN[0]) * ey) / l;
  if (a < 0 || a > 1) return -Math.min(9, 6 * Math.hypot(b, (a < 0 ? -a : a - 1) * l));
  return Math.min(b + 7.3 * Math.sin(Math.PI * a ** 0.92) ** 0.75, 8.6 * Math.sin(Math.PI * a ** 1.05) ** 0.8 - b);
};

const track = pts => { // how far along a stroke a place is, and how far to the side of it
  const L = line(pts, 10), len = [0]; for (let i = 1; i < L.length; i++) len.push(len[i - 1] + Math.hypot(L[i][0] - L[i - 1][0], L[i][1] - L[i - 1][1]));
  const xs = L.map(p => p[0]), ys = L.map(p => p[1]), box = [Math.min(...xs) - 3, Math.min(...ys) - 3, Math.max(...xs) + 3, Math.max(...ys) + 3];
  return { box, at: (x, y) => { let best = 1e9, a = 0, b = 0; for (let i = 1; i < L.length; i++) { const [p, q] = L[i - 1], dx = L[i][0] - p, dy = L[i][1] - q, l = len[i] - len[i - 1]; if (!l) continue; const v = clamp(((x - p) * dx + (y - q) * dy) / l / l), d = Math.hypot(x - p - v * dx, y - q - v * dy); if (d < best) { best = d; a = (len[i - 1] + v * l) / len.at(-1); b = Math.sign((y - q) * dx - (x - p) * dy) * d; } } return [a, b]; } };
};

function draw(N, k) {
  const P = plate(N, 1974, inks), { each, dark } = P, r = dice(82 * 977 + 5), n = noise(82 * 31 + 9), cloth = noise(CLOTH * 31 + 3), thread = noise(CLOTH * 31 + 4);

  // The gap of the door. Straight, and it knows nothing about him.
  const lean = r.in(0.32, 0.4), mid = k.mid + r.in(-0.8, 0.8), half = k.half * r.in(0.96, 1.05), bow = r.in(-0.7, 0.7);
  const raw = (x, y) => x - (mid - lean * (y - 48) + bow * ((y - 50) / 50) ** 2);

  // Where he begins: the top of his head, then the ear, going out through the right side of the light.
  const top = line([[20, 58], [30, 47.5], [40, 37], [50, 26], [59.5, 15.4], [67, 7], [71.4, 3.2], [74, 5.4], [78.4, 11.6], [83, 20], [90, 34]], 14);
  const E = Float32Array.from({ length: 1002 }, (_, i) => { const x = i / 10; if (x <= 20) return 58; for (let j = 1; j < top.length; j++) if (top[j][0] >= x) return mix(top[j - 1][1], top[j][1], (x - top[j - 1][0]) / (top[j][0] - top[j - 1][0] || 1)); return 32 + x - 90; });
  const edge = x => { const X = clamp(x * 10, 0, 999.9), i = X | 0; return mix(E[i], E[i + 1], X - i); };
  const him = (x, y) => (y - edge(x)) * 0.76 + (n(x * 0.4, 12) - 0.5) * 0.35 + (n(x * 0.16, 31) - 0.5) * 1.1;
  const jog = (x, y) => { const s = y + 0.3 * (x - 50); return k.bend * (1.5 * Math.exp(-(((s - 34) / 5.5) ** 2)) - 1.1 * Math.exp(-(((s - 50) / 9) ** 2)) + 1.9 * Math.exp(-(((s - 71) / 9) ** 2))); };

  // 1. The rag, once. It bites where he starts and runs out of pressure on his chest.
  each(0, 0, 100, 100, (x, y, t, at) => {
    const c = raw(x, y) + jog(x, y), e = him(x, y); if (e < -0.5 || c < -half - 1 || c > half + 5) return;
    const q = c + (cloth(y * 0.03, 5) - 0.5) * 1.2;
    const broad = cloth(q * 0.3 + 50, y * 0.016), some = thread(q * 0.9 + 50, y * 0.024 + 9), thin = cloth(q * 2.6 + 90, y * 0.035 + 30), fine = thread(q * 7 + 90, y * 0.07 + 60);
    const run = 0.3 * broad + 0.35 * some + 0.25 * thin + 0.1 * fine;
    let f = 0.03 + 0.3 * k.dirt * ease(0.54, 0.8, run) + 0.05 * fine;
    // the raggy side: the cloth lay flat in some places and lifted in others
    const w = k.rag * 8.5 * ease(0.34, 0.74, cloth(y * 0.055 + 7, 71)), pull = 0.45 * some + 0.4 * thin + 0.15 * fine, near = (c - half + w) / (w + 0.4);
    if (near > -0.4) f += (0.5 * ease(-0.1, 0.7, near + (pull - 0.5) * 1.5) + 0.7 * ease(0.55, 1.35, near + (pull - 0.5) * 2)) * ease(-0.4, 0.2, near) * ease(0.2, 2.2, w);
    // the end of the wipe
    const far = clamp((0.45 * cloth(q * 0.34 + 11, 3) + 0.37 * thread(q * 0.95 + 11, 5) + 0.18 * cloth(q * 3 + 11, 7) - 0.26) / 0.46), stop = mix(k.fade, 112, far ** 1.5) + 5 * (some - 0.5);
    f += 0.45 * ease(stop - 22, stop, y) + 0.9 * ease(stop - 5, stop + 6, y) + 0.42 * ease(76, 101, y);
    // the door: pale straight to black
    const over = w * 0.35 * ease(0.45, 0.8, pull), wob = (cloth(y * 0.3, 40) - 0.5) * 0.3;
    dark[at] = Math.max(ease(0.1, -0.1, c + half + wob), ease(-0.1, 0.12, c - half - over), ease(0.14, -0.1, e));
    return clamp(f, 0, 1.25);
  });

  // 2. Down inside the ear it is only dim. It opens towards the right and the door cuts it off.
  if (k.inside) {
    const hairs = k.hairs.map(track);
    each(50, 4, 96, 44, (x, y, t) => {
      const c = raw(x, y) + jog(x, y), e = him(x, y); if (e < 0 || c > half + 5) return;
      const d = Math.min(e - 4.4, (33 - y + 0.16 * (x - 62)) * 0.62, (x - 57 + 0.55 * (y - 24)) * 0.62) + (cloth(c * 0.8 + 20, y * 0.05) - 0.5) * 3.4;
      let s = k.inside * (0.7 + 0.1 * cloth(c * 2 + 9, y * 0.06)) * ease(-1.5, 6.5, d);
      hairs.forEach((h, i) => { if (x < h.box[0] || x > h.box[2] || y < h.box[1] || y > h.box[3]) return; const [a, b] = h.at(x, y), W = k.hair * (0.75 - 0.5 * a) * (0.8 + 0.5 * n(a * 5 + i * 9, 4)); s *= 1 - 0.92 * ease(W, W * 0.35, Math.abs(b)) * ease(1, 0.7, a) * ease(0, 0.08, a); });
      return clamp(t + s, 0, 1.25);
    });
  }

  // 3. Where the cloth had to go round the eye, and down his cheek.
  k.folds.forEach(([W, dirt, ...pts], i) => {
    const h = track(pts);
    each(...h.box, (x, y, t) => {
      const [a, b] = h.at(x, y), w = W * k.fat * (0.35 + 0.85 * Math.sin(Math.PI * a ** 0.8)); if (Math.abs(b) > w) return;
      const s = 0.5 * cloth(b * 1.1 + i * 11, a * 1.6 + i) + 0.5 * thread(b * 3.2 + i * 7, a * 2.2);
      return clamp(t + dirt * ease(w, w * 0.25, Math.abs(b)) * ease(0, 0.22, a) * ease(1, 0.6, a) * (0.15 + 1.1 * ease(0.3, 0.72, s)), 0, 1.25);
    });
  });

  // 4. The side of his nose, one push of an inky thumb. The light cuts it off like everything else.
  if (k.him) {
    const L = line([[12, 73, 5.4], [20, 73.4, 5], [27, 73.6, 4.2], [32, 72.4, 2.9], [35.6, 71, 1.5]], 10);
    each(4, 60, 48, 88, (x, y, t) => {
      let d = -9; for (const [a, b, w] of L) d = Math.max(d, w * k.nose - Math.hypot(x - a, y - b));
      d += (n(x * 0.22, y * 0.22 + 9) - 0.5) * 1.4; const up = ease(74, 69, y), c = raw(x, y) + jog(x, y), rub = n(c * 0.9 + 40, y * 0.05);
      const film = 0.6 + 0.12 * rub + 0.5 * ease(1.5, 5, y - 71.5 + 0.25 * (x - 30)) + 0.35 * ease(2.6, 0.6, Math.hypot((x - 32.5) * 0.55, y - 72.6));
      return Math.max(t, film * ease(-0.12 - 1.48 * up, 0.14 + 1.26 * up, d));
    });
  }

  // 5. The eye. The rag round a finger, then the finger. Always the same one: it only ever came out right once.
  const e1 = noise(1974 + 9), e2 = noise(1974 + 10), S = k.eye, box = [k.at[0] - 20 * S, k.at[1] - 17 * S, k.at[0] + 20 * S, k.at[1] + 17 * S];
  const own = f => (x, y, t, at) => f(EYE[0] + (x - k.at[0]) / S, EYE[1] + (y - k.at[1]) / S, t, at);
  each(...box, own((x, y, t, at) => {
    const heavy = 0.5 + 1 * ease(3, -6, y - EYE[1] + (x - EYE[0]) * 0.4), d = ease(-0.05, 0.12, lid(x, y) + heavy * 1.05 + (e1(x * 0.4, y * 0.4) - 0.5) * 0.8);
    if (d >= 1) return 1.2; dark[at] = Math.max(dark[at], d);
  }));
  const T0 = Math.atan2(OUT[1] - IN[1], OUT[0] - IN[0]);
  each(...box, own((x, y, t, at) => {
    const dx = x - EYE[0], dy = y - EYE[1], q = Math.hypot(dx, dy), g = Math.atan2(dy, dx) - T0, gx = Math.cos(g), gy = Math.sin(g);
    const d = lid(x, y) - 0.35 + (e1(x * 0.45, y * 0.45 + 40) - 0.5) * 1.1 + (e2(q * 5, 9 + gx * 2) - 0.5) * 0.6; if (d < -1) return;
    P.spot[at] = ease(-1, 0, d);
    const cloth = e1(q * 1.5 + 20 + gy * 0.5, 30 + gx * 1.6) * 0.45 + e2(q * 4.2, 30 + gx * 2.4) * 0.35 + e1(q * 11, 80 + gy * 3) * 0.2, shade = 0.6 * ease(3.6, 0, d) * ease(2, -7, dy) + 0.62 * ease(-3.5, -11, dx) - 0.1 * ease(2, 7, dy);
    return mix(t, clamp(0.12 + 1.15 * (cloth - 0.42) + shade * k.murk), ease(-0.4, 0.5, d));
  }));
  each(...box, own((x, y, t) => {
    const dx = x - EYE[0], dy = y - EYE[1], q = Math.hypot(dx * 1.03, dy) + (e1(x * 0.2 + 7, y * 0.2) - 0.5) * 1.1, soft = 0.35 + 0.9 * ease(-2, 8, dy - dx), e = q - 7.5 * k.pupil + 0.8 * (e1(x * 1.1, y * 1.1) - 0.5) * soft;
    return lid(x, y) < 0 ? undefined : Math.max(t, 1.22 * ease(soft, -0.4, e));
  }));
  each(...box, own((x, y, t) => {
    const Y = (y - EYE[1] + 2.5) / k.dot, X = (x - EYE[0] - 3.9) / k.dot + 0.38 * Y, d = Math.min(1.15 - Math.abs(X), 2.7 - Math.abs(Y)) + (e1(x * 0.55 + 3, y * 0.55) - 0.5) * 1.1;
    return mix(t, 0.03 + 0.3 * e1(X * 5 + 20, Y * 0.6 + 20) * ease(0, 2.6, Y), ease(-0.3, 0.55, d));
  }));
  return P;
}

const folds = [
  [2.6, 0.3, [50, 34], [42, 40], [37.4, 49], [34, 60], [31, 67]],
  [2.4, 0.34, [66, 33], [70.5, 42], [68.6, 53], [62, 65], [56, 80]],
  [3, 0.32, [43.5, 59], [42.6, 66], [40, 75], [35, 88]],
  [3, 0.3, [52, 61], [51, 68.5], [48, 78], [43, 91]],
  [2.6, 0.32, [60, 59], [58.4, 67], [55, 77], [49.6, 90]],
];
const hairs = [[[56, 28.5], [61, 21], [67.5, 14.5]], [[59, 31], [65, 24], [73.5, 18.5]], [[63, 33], [69.5, 27], [78.5, 23.5]], [[67.5, 34.5], [73, 30.5], [79, 29.5]]];
const full = { him: true, half: 19.6, mid: 51.4, bend: 0.42, inside: 0.88, hair: 1, hairs, nose: 1, eye: 1.1, at: [53.6, 49], pupil: 1, dot: 1, murk: 1, dirt: 1, rag: 1, fade: 76, fat: 1, folds };
const sizes = {
  large: [4096, 2048, full],
  small: [2048, 512, { ...full, half: 20, eye: 1.18, murk: 0.7, dot: 1.2, hair: 1.7, hairs: hairs.slice(0, 3), dirt: 0.6, fade: 77, fat: 1.35, folds: folds.slice(1) }],
  tiny: [1024, 256, { ...full, him: false, half: 20.5, eye: 1.42, at: [51.5, 50.5], murk: 0.2, pupil: 0.95, dot: 1.45, inside: 0, dirt: 0, rag: 0.4, fade: 80, folds: [] }],
  trial: [1024, 512, full],
};
fs.mkdirSync(dir, { recursive: true });
for (const [name, [N, S, k]] of Object.entries(sizes)) if (only ? only === name : name !== 'trial') fs.writeFileSync(path.join(dir, name + '.png'), draw(N, k).pull(S).toBuffer('image/png'));
