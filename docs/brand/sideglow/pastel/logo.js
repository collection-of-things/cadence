// One ear up: a hare asleep in the dark, and one ear in the light.
// The picture is drawn stroke by stroke in draw.mjs, with the sticks, crayon and thumb in hand.js.
import { dice } from './hand.js';
import { CUT, snip } from './form.js';

export const name = 'One ear up';
export const rooms = true;
const art = {};
export async function load(env) {
  for (const room of ['ember', 'stereo', 'grove']) for (const size of ['large', 'small', 'tiny']) art[`${room}-${size}`] = await env.loadImage(`hare-${room}-${size}.png`);
}

// Cut paper. A slit parts the ear along the back from the body; in one colour a second one parts the light from the dark.
function paper(ctx, S, [body, ear, lit], { slit, line = 0, eye = 0, every = 4 }) {
  const r = dice(5), k = S / 100;
  ctx.save(); ctx.scale(k, k); ctx.lineJoin = 'round';
  const clear = gap => { ctx.globalCompositeOperation = 'destination-out'; ctx.lineWidth = gap * 2; ctx.stroke(); ctx.globalCompositeOperation = 'source-over'; };
  const piece = (p, ink, gap) => { snip(ctx, p, r, every); if (gap) clear(gap); ctx.fillStyle = ink; ctx.fill(); };
  piece(CUT.laid, body);
  piece(CUT.body, body, slit);
  piece(CUT.ear, ear);
  piece(CUT.lit, lit, line);
  if (eye !== null) { snip(ctx, CUT.eye, r, 2.5); ctx.globalCompositeOperation = 'destination-out'; ctx.fill(); if (eye) { ctx.lineWidth = eye; ctx.stroke(); } }
  ctx.restore();
}
const fit = px => (px < 24 ? { slit: 3.6, eye: null, every: 7 } : px < 40 ? { slit: 2.8, eye: 1.8, every: 6 } : { slit: 1.9 });
export function mark(ctx, S, o) { paper(ctx, S, o.light, fit(o.px)); }
export function mono(ctx, S, o) { paper(ctx, S, [o.ink, o.ink, o.ink], { ...fit(o.px), line: o.px < 24 ? 0 : o.px < 40 ? 2.6 : 1.7 }); }

export function tile(ctx, S, o) {
  ctx.fillStyle = o.ground; ctx.fillRect(0, 0, S, S);
  ctx.imageSmoothingEnabled = true; ctx.imageSmoothingQuality = 'high';
  ctx.drawImage(art[`${o.room}-${o.px > 160 ? 'large' : o.px > 32 ? 'small' : 'tiny'}`], 0, 0, S, S);
}
