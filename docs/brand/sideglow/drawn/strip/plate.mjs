// A plate, a film of black ink, and what takes the ink away again.
// Lengths are in hundredths of the plate. ink[] is how thick the film is: 0 is bare, 1.2 is black.
import { createCanvas, ImageData } from '../../kit/canvas.mjs';

export function dice(seed) {
  let a = seed >>> 0;
  const r = () => { a = (a + 0x6d2b79f5) | 0; let t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
  r.in = (a, b) => a + (b - a) * r();
  r.bell = () => (r() + r() + r() + r() - 2) / 1.15;
  return r;
}
export const clamp = (x, a = 0, b = 1) => (x < a ? a : x > b ? b : x);
export const ease = (a, b, x) => { const t = clamp((x - a) / (b - a)); return t * t * (3 - 2 * t); };
export const mix = (a, b, t) => a + (b - a) * t;

export function noise(seed) {
  const r = dice(seed), T = Float32Array.from({ length: 65536 }, r);
  return (x, y) => {
    const i = Math.floor(x), j = Math.floor(y); let f = x - i, g = y - j; f = f * f * (3 - 2 * f); g = g * g * (3 - 2 * g);
    const at = (p, q) => T[((q & 255) << 8) | (p & 255)];
    return mix(mix(at(i, j), at(i + 1, j), f), mix(at(i, j + 1), at(i + 1, j + 1), f), g);
  };
}

export function line(points, n = 14) { // a curve through the points; anything after x, y is carried along
  const out = [], P = [points[0], ...points, points.at(-1)];
  for (let i = 1; i < P.length - 2; i++) for (let k = 0; k < n; k++) {
    const t = k / n; out.push(P[i].map((_, c) => { const [a, b, d, e] = [P[i - 1][c], P[i][c], P[i + 1][c], P[i + 2][c]]; return 0.5 * (2 * b + (d - a) * t + (2 * a - 5 * b + 4 * d - e) * t * t + (3 * b - a - 3 * d + e) * t ** 3); }));
  }
  out.push(points.at(-1)); return out;
}

const lin = v => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
const gam = v => (v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055);
const rgb = h => [1, 3, 5].map(i => lin(parseInt(h.slice(i, i + 2), 16) / 255));
const toLab = ([r, g, b]) => { const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b), m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b), s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b); return [0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s, 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s]; };
const fromLab = ([L, a, b]) => { const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3, m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3, s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3; return [4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s, -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s].map(v => clamp(v)); };
function ramp(stops) { // the colour of the paper seen through more and more ink
  const S = stops.map(([t, h]) => [t, toLab(rgb(h))]), n = 1024, out = new Float32Array(n * 3);
  for (let i = 0; i < n; i++) { const t = (i / (n - 1)) * 1.25; let k = 0; while (k < S.length - 2 && S[k + 1][0] < t) k++; const f = clamp((t - S[k][0]) / (S[k + 1][0] - S[k][0])); out.set(fromLab([0, 1, 2].map(c => mix(S[k][1][c], S[k + 1][1][c], f))), i * 3); }
  return out;
}

export function plate(N, seed, inks) {
  const u = N / 100, ink = new Float32Array(N * N).fill(1.25), spot = new Float32Array(N * N), dark = new Float32Array(N * N), n1 = noise(seed + 1), n2 = noise(seed + 2), n3 = noise(seed + 3);
  const each = (x0, y0, x1, y1, f) => { for (let y = Math.max(0, (y0 * u) | 0); y < Math.min(N, y1 * u); y++) for (let x = Math.max(0, (x0 * u) | 0); x < Math.min(N, x1 * u); x++) { const k = y * N + x, v = f(x / u, y / u, ink[k], k); if (v !== undefined) ink[k] = clamp(v, 0, 1.25); } };

  // Lay the paper on, press, peel. Thin ink keeps to the high places of the paper; thick ink goes everywhere.
  function pull(S) {
    const A = ramp(inks.fur), B = ramp(inks.eye), im = new ImageData(S, S), q = N / S;
    for (let y = 0; y < S; y++) for (let x = 0; x < S; x++) {
      const s = [0, 0, 0]; let c = 0;
      for (let b = (y * q) | 0; b < (y + 1) * q; b++) for (let a = (x * q) | 0; a < (x + 1) * q; a++) {
        const k = b * N + a, X = a / u, Y = b / u, t = ink[k];
        const h = 0.5 * n1(X * 5.2, Y * 5.2) + 0.3 * n2(X * 11, Y * 11) + 0.2 * n3(X * 2, Y * 2) - 0.5;
        const v = clamp(t + h * inks.tooth * ease(0, 0.12, t) * (1 - ease(0.85, 1.15, t)), 0, 1.25), i = Math.min(1023, Math.round((v / 1.25) * 1023)) * 3;
        for (let m = 0; m < 3; m++) s[m] += mix(mix(A[i + m], B[i + m], spot[k]), A[3069 + m], dark[k]); c++;
      }
      const o = (y * S + x) * 4; for (let m = 0; m < 3; m++) im.data[o + m] = Math.round(255 * gam(s[m] / c)); im.data[o + 3] = 255;
    }
    const C = createCanvas(S, S); C.getContext('2d').putImageData(im, 0, 0); return C;
  }
  return { N, u, ink, spot, dark, each, pull };
}
