// Side one. A record a third of the way out of its square sleeve, and the light comes from that side.
// Two shapes. Everything else here is measure and light.
export const name = 'Side one';
export const rooms = true;

// ---- Measures, in sleeves (the side of the sleeve is 1) ----
const OUT = 1 / 3;        // how far the record is out: less is a secret, half is a D
const DISC = 0.95;        // the record's diameter: it has to fit in the sleeve
const CORNER = 0.036;     // cut card, not a button
const GAP = 0.016;       // the thickness of the card: the record begins behind it
const SLEEVE = 0.58;      // the sleeve in the tile: with the record it spans 0.773, and 0.113 stays black at each side

// ---- Colour, mixed in Oklab ----
const lin = c => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
const gam = c => (c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055);
const clamp = (x, a = 0, b = 1) => Math.max(a, Math.min(b, x));
const mix = (a, b, u) => [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u, a[2] + (b[2] - a[2]) * u];
function lab(hex) {
  const [r, g, b] = [1, 3, 5].map(i => lin(parseInt(hex.slice(i, i + 2), 16) / 255));
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return [0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s];
}
function rgb([L, a, b]) {
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  return [4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s].map(v => gam(clamp(v)) * 255);
}
// How much light there is, 0 to 1, to a colour: black, the first colour gone deep, the room's three.
function ramp(light, ground) {
  const [r, o, p] = light.map(lab);
  const stops = [[0, lab(ground)], [0.2, [r[0] * 0.42, r[1] * 0.52, r[2] * 0.52]], [0.46, r], [0.68, o], [0.95, p], [1, p]];
  const N = 1024, T = [];
  for (let i = 0, j = 0; i <= N; i++) {
    while (j < stops.length - 2 && i / N > stops[j + 1][0]) j++;
    T.push(mix(stops[j][1], stops[j + 1][1], (i / N - stops[j][0]) / (stops[j + 1][0] - stops[j][0])));
  }
  // Round the joints, or the eye finds a line at each.
  const soft = T.map((_, i) => {
    const w = Math.min(48, i, N - i), s = [0, 0, 0];
    for (let q = i - w; q <= i + w; q++) for (let n = 0; n < 3; n++) s[n] += T[q][n];
    return s.map(v => v / (2 * w + 1));
  });
  return t => { const x = clamp(t) * (N - 1), i = Math.floor(x); return mix(soft[i], soft[i + 1], x - i); };
}

// ---- The light ----
// It stands over the mouth of the sleeve, where the record comes out, and falls off to both sides.
// On the sleeve something just above the top edge stops it: so the shadow's edge is crisp there and
// opens out on its way down. 
function onSleeve(u, v, k) {
  const edge = k.top + (k.foot - k.top) * v;
  const width = k.crisp + k.open * v;
  const seen = 0.5 + 0.5 * Math.tanh((1.25 * (u - edge)) / width);
  const lit = seen ** 0.8 / (1 + k.fall * (1 - u) ** 2);
  return Math.max(lit, k.floor * (0.55 + 0.45 * clamp(u / 0.4 + v * 0.5)));
}
const LARGE = { top: 0.54, foot: 0.11, crisp: 0.03, open: 0.28, fall: 0.3, floor: 0.12 };

// On the record: paper at the mouth, then away through the same colours. Small, it stays brighter.
function onRecord(u, small) {
  return small ? 0.72 - 0.26 * u : 0.24 + 0.71 / (1 + (2.5 * u) ** 2);
}

function boxDistance(x, y, a, r) {
  const dx = Math.abs(x - a / 2) - a / 2 + r, dy = Math.abs(y - a / 2) - a / 2 + r;
  return Math.hypot(Math.max(dx, 0), Math.max(dy, 0)) + Math.min(Math.max(dx, dy), 0) - r;
}

// The nearest whole number that also leaves the same whole number above and below in S.
const whole = (v, S) => S - 2 * Math.round((S - v) / 2);

export function tile(ctx, S, o) {
  const colour = ramp(o.light, o.ground), ground = lab(o.ground);
  // Whole pixels: the four edges of the sleeve are sharp at every size.
  const a = whole(SLEEVE * S, S), small = o.px <= 32;
  const out = small ? Math.round(a * 0.36) : a * OUT;
  const x0 = small ? Math.floor((S - a - out) / 2) : Math.round((S - a - out) / 2), y0 = (S - a) / 2;
  const r = small ? 0.6 : a * CORNER;
  // Small, the dark part is narrower and a little less dark, so that the square stays whole.
  const k = small ? { ...LARGE, top: 0.4, foot: 0.03, floor: 0.17 } : LARGE;
  const gap = o.px <= 16 ? 0 : Math.max(1, Math.round(a * GAP));
  const R = (a * DISC) / 2, cx = x0 + a + out - R, cy = y0 + a / 2;
  const image = ctx.createImageData(S, S), d = image.data;
  let seed = 7;
  const random = () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32;
  };
  const grain = o.px > 64 ? 1.3 : 0;
  for (let j = 0; j < S; j++) for (let i = 0; i < S; i++) {
    const x = i + 0.5, y = j + 0.5;
    let c = ground;
    const inDisc = clamp(0.5 - (Math.hypot(x - cx, y - cy) - R)) * clamp(x - x0 - a - gap + 0.5);
    if (inDisc > 0) {
      c = mix(c, colour(onRecord(clamp((x - x0 - a - gap) / (out - gap)), small)), inDisc);
    }
    const inSleeve = clamp(0.5 - boxDistance(x - x0, y - y0, a, r));
    if (inSleeve > 0) c = mix(c, colour(onSleeve(clamp((x - x0) / a), clamp((y - y0) / a), k)), inSleeve);
    const q = rgb(c), n = (random() + random() - 1) * grain, at = (j * S + i) * 4;
    d[at] = q[0] + n; d[at + 1] = q[1] + n; d[at + 2] = q[2] + n; d[at + 3] = 255;
  }
  ctx.putImageData(image, 0, 0);
}

// ---- Flat ----
// What is lit, and nothing else: the sleeve up to the edge of its shadow, and the record. The shadow's
// edge ends in the sleeve's lower corner, so three corners are there and the eye puts in the fourth.
const EDGE = 0.4;
function shapes(ctx, S, { size, lit, record, dark, gap }) {
  const fine = S <= 64, fit = v => (fine ? Math.round(v) : v);
  const a = fine ? whole(S * size, S) : S * size, g = gap ? Math.max(1, fit(a * 0.09)) : 0, out = fit(a * (gap ? 0.4 : OUT));
  const x = fit((S - a - out) / 2), y = (S - a) / 2, R = (a * DISC) / 2;
  ctx.save();
  ctx.beginPath(); ctx.rect(gap ? x + a + g : x + a / 2, 0, S, S); ctx.clip();
  ctx.fillStyle = record;
  ctx.beginPath(); ctx.arc(x + a + out - R, y + a / 2, R, 0, Math.PI * 2); ctx.fill();
  ctx.restore();
  ctx.save();
  ctx.beginPath(); ctx.roundRect(x, y, a, a, Math.max(a * CORNER, 0.6)); ctx.clip();
  if (dark) { ctx.fillStyle = dark; ctx.fillRect(x, y, a, a); }
  ctx.fillStyle = lit;
  ctx.beginPath(); ctx.moveTo(x + a * EDGE, y); ctx.lineTo(x + a, y); ctx.lineTo(x + a, y + a); ctx.lineTo(x, y + a); ctx.fill();
  ctx.restore();
}
// Beside the name: paper where it is lit, the middle colour on the record, and the first colour gone
// deep where the light does not reach.
export function mark(ctx, S, o) {
  const [L, a, b] = lab(o.light[0]);
  const dark = `rgb(${rgb([L * 0.5, a * 0.62, b * 0.62]).map(Math.round).join(' ')})`;
  shapes(ctx, S, { size: 0.7, lit: o.light[2], record: o.light[1], dark });
}
// In one colour the dark part is not there, and a gap parts the two lit ones.
export function mono(ctx, S, o) {
  shapes(ctx, S, { size: 0.64, lit: o.ink, record: o.ink, gap: true });
}
