// Caustic. The icon is an exposure: light through one piece of glass onto black paper (see expose.mjs).
// The mark is the one thing you remember of it: the edge.
export const name = 'Caustic';
export const rooms = true;

const prints = {};
export async function load(env) {
  await Promise.all(['ember', 'stereo', 'grove'].flatMap(room => ['light', 'small'].map(async kind => {
    prints[`${kind}-${room}`] = await env.loadImage(`${kind}-${room}.webp`);
  })));
}

export function tile(ctx, S, o) {
  ctx.fillStyle = o.ground; ctx.fillRect(0, 0, S, S);
  let im = prints[`${o.px <= 128 ? 'small' : 'light'}-${o.room}`], w = im.width;
  ctx.imageSmoothingEnabled = true; ctx.imageSmoothingQuality = 'high';
  // step down by halves, so that small icons get every ray
  while (w > S * 2) {
    const c = o.env.createCanvas(w / 2, w / 2), g = c.getContext('2d');
    g.imageSmoothingQuality = 'high'; g.drawImage(im, 0, 0, w / 2, w / 2); im = c; w /= 2;
  }
  ctx.drawImage(im, 0, 0, S, S);
}

// The icon's edge, let run on until a tile cuts it off. Half of the tile is lit, half is nothing.
// In parts of the tile, top to foot. The second line is where the brightest light ends behind it.
const EDGE = [[0.88, -0.02], [0.88, 0.26, 0.71, 0.34, 0.51, 0.48], [0.31, 0.62, 0.24, 0.74, 0.24, 1.02]];
const GLOW = [[0.81, -0.02], [0.81, 0.26, 0.48, 0.34, 0.28, 0.48], [0.08, 0.62, 0.14, 0.74, 0.14, 1.02]];

// Fills the tile up to a line, from its left side or from a second line.
function lit(ctx, S, fill, [start, ...curves], from) {
  const m = S <= 20 ? 1 : S <= 48 ? Math.round(S * 0.06) : S * 0.06, k = S - 2 * m;
  ctx.save();
  ctx.translate(m, m); ctx.scale(k, k);
  ctx.beginPath(); ctx.roundRect(0, 0, 1, 1, 0.22); ctx.clip();
  ctx.fillStyle = fill;
  ctx.beginPath(); ctx.moveTo(...(from ? from[0] : [-1, -0.02])); ctx.lineTo(...start);
  for (const c of curves) ctx.bezierCurveTo(...c);
  if (from) {
    const [top, [a, b, c, d, x, y], [e, f, g, h, u, v]] = from; // the same line, foot to top
    ctx.lineTo(u, v); ctx.bezierCurveTo(g, h, e, f, x, y); ctx.bezierCurveTo(c, d, a, b, ...top);
  } else ctx.lineTo(-1, 1.02);
  ctx.closePath(); ctx.fill();
  ctx.restore();
}

export function mark(ctx, S, o) {
  lit(ctx, S, o.light[0], EDGE);
  lit(ctx, S, o.light[2], EDGE, GLOW);
}

// The same drawing in one colour: all of the light, and the edge where it stops.
export function mono(ctx, S, o) {
  lit(ctx, S, o.ink, EDGE);
}
