// Fold: one sheet of silk, lit from its side, that turns over itself once.
// The icon is that sheet in space with one lamp beside it, traced by silk.mjs. The mark is what
// you remember of it: the bright hem, and the one lit ridge of cloth that leaves it for the upper right.
export const name = 'Fold';
export const rooms = true;

const art = {};
export async function load(env) {
  for (const room of ['ember', 'stereo', 'grove'])
    for (const file of ['fold', 'fold-32']) art[`${file}-${room}`] = await env.loadImage(`${file}-${room}.webp`);
}

export function tile(ctx, S, o) {
  if (o.px <= 20) { // too few pixels for light on cloth: the mark itself, as large as the tile lets it be
    ctx.fillStyle = o.ground;
    ctx.fillRect(0, 0, S, S);
    ctx.save();
    ctx.translate(S * 0.02, S * -0.03);
    small(ctx, S, [o.light[2], o.light[1], o.light[0]]);
    ctx.restore();
    return;
  }
  const file = o.px <= 44 ? 'fold-32' : 'fold';
  ctx.imageSmoothingEnabled = true;
  ctx.imageSmoothingQuality = 'high';
  ctx.drawImage(art[`${file}-${o.room ?? 'ember'}`], 0, 0, S, S);
}

// The mark, on a square of 100. The hem is the traced one, from its lip to its tail, laid down a little lower and
// wider so that it is an edge before it is a letter.
const HEM = [
  [43.7, 45.6], [37.8, 42.2], [31.7, 39.5], [25.3, 38], [19.2, 38.4], [14.4, 41.2],
  [12.1, 45.8], [13, 51.2], [16.6, 56.2], [21.9, 60], [28, 62.5], [34.6, 64.2],
  [41.1, 65.6], [47.7, 67.3], [53.9, 69.8], [59.2, 73.5], [63, 78.4], [64, 83.8],
  [61.9, 88.5], [57.2, 91.4], [51.1, 92], [44.8, 90.6], [38.5, 88.2],
];
function smooth(points, steps = 12) {
  const at = i => points[Math.max(0, Math.min(points.length - 1, i))], out = [];
  for (let i = 0; i < points.length - 1; i++) {
    const [a, b, c, d] = [at(i - 1), at(i), at(i + 1), at(i + 2)];
    for (let s = 0; s < steps; s++) {
      const t = s / steps;
      out.push([0, 1].map(k => 0.5 * (2 * b[k] + (c[k] - a[k]) * t + (2 * a[k] - 5 * b[k] + 4 * c[k] - d[k]) * t * t + (3 * b[k] - a[k] - 3 * c[k] + d[k]) * t ** 3)));
    }
  }
  return [...out, points.at(-1)];
}
// A line with a round end that is `width(t)` wide at t.
function stroke(ctx, line, width) {
  const n = line.length - 1, left = [], right = [];
  line.forEach((p, i) => {
    const a = line[Math.max(0, i - 1)], b = line[Math.min(n, i + 1)], l = Math.hypot(b[0] - a[0], b[1] - a[1]), w = width(i / n) / 2 / l;
    left.push([p[0] - (b[1] - a[1]) * w, p[1] + (b[0] - a[0]) * w]);
    right.push([p[0] + (b[1] - a[1]) * w, p[1] - (b[0] - a[0]) * w]);
  });
  ctx.beginPath();
  for (const p of [...left, ...right.reverse()]) ctx.lineTo(...p);
  ctx.closePath();
  ctx.fill();
  for (const i of [0, n]) { ctx.beginPath(); ctx.arc(...line[i], width(i / n) / 2, 0, 7); ctx.fill(); }
}
// Cloth from a stretch of hem along a bow to a straight cut at the top.
function cloth(ctx, hem, [k0, end], [start, k1]) {
  ctx.beginPath();
  for (const p of hem) ctx.lineTo(...p);
  ctx.quadraticCurveTo(...k0, ...end);
  ctx.lineTo(...start);
  ctx.quadraticCurveTo(...k1, ...hem[0]);
  ctx.closePath();
  ctx.fill();
}
const hem = smooth(HEM), part = (a, b) => hem.slice(Math.round(a * (hem.length - 1)), Math.round(b * (hem.length - 1)) + 1);
// Thin at the lip, full where it turns towards the lamp.
const width = t => { const s = Math.exp(-(((t - 0.68) / 0.3) ** 2)), end = t < 0.68 ? 0.4 : 0.52; return 13 * (end + (1 - end) * s); };

function fold(ctx, S, [paper, lit, deep], gap) {
  ctx.save();
  ctx.scale(S / 100, S / 100);
  ctx.fillStyle = deep;
  cloth(ctx, part(0.5, 0.75), [[91, 52], [97, 2]], [[70, 2], [62, 44]]);
  ctx.fillStyle = lit;
  cloth(ctx, part(0.6, 0.75), [[91, 52], [97, 2]], [[82, 2], [74, 50]]);
  ctx.globalCompositeOperation = 'destination-out';
  stroke(ctx, hem, t => width(t) + (gap * 200) / S);
  ctx.globalCompositeOperation = 'source-over';
  ctx.fillStyle = paper;
  stroke(ctx, hem, width);
  ctx.restore();
}

// The same drawing on a grid of 16, for 16 pixels: every line and every gap is at least two of them.
const HEM16 = smooth([[6.9, 5.7], [5.2, 4.6], [3, 4.2], [1.3, 5.4], [1.5, 7.6], [3.4, 9.1], [6, 9.8], [8.6, 10.3], [10.5, 11.4], [11, 13.2], [9.6, 14.7], [7.4, 14.9], [5.4, 14.3]]);
function small(ctx, S, [paper, lit, deep]) {
  ctx.save();
  ctx.scale(S / 16, S / 16);
  const foot = (a, b) => [[9.9, 6.9], [12, 7.8], [13.9, 9.6]].slice(a, b);
  ctx.fillStyle = deep;
  cloth(ctx, foot(0, 3), [[15.7, 6], [16, 0]], [[11.6, 0], [11.4, 4.6]]);
  ctx.fillStyle = lit;
  cloth(ctx, foot(1, 3), [[15.7, 6], [16, 0]], [[13.6, 0], [13.2, 5]]);
  ctx.fillStyle = paper;
  stroke(ctx, HEM16, () => 2);
  ctx.restore();
}

export function mark(ctx, S, o) {
  const [deep, lit, paper] = o.light;
  if (S <= 20) small(ctx, S, [paper, lit, deep]);
  else fold(ctx, S, [paper, lit, deep], Math.max(1.4, S * 0.03));
}

export function mono(ctx, S, o) {
  if (S <= 20) small(ctx, S, [o.ink, o.ink, o.ink]);
  else fold(ctx, S, [o.ink, o.ink, o.ink], Math.max(2, S * 0.036));
}
