// The dancer as a skeleton with meat on it. Body frame: the standing hoof is 0,0, y goes down, he is about 900 tall.
const rot = (p, a) => { const c = Math.cos((a * Math.PI) / 180), s = Math.sin((a * Math.PI) / 180); return [p[0] * c - p[1] * s, p[0] * s + p[1] * c]; };
const mid = (a, b, t = 0.5) => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
const aim = (a, b) => (Math.atan2(b[1] - a[1], b[0] - a[0]) * 180) / Math.PI;

// Facing left, poll at 0,0: long and heavy, a deep round cheek, a short jaw, a fat blunt nose.
const HEAD = [[36, -36], [-8, -62], [-70, -58], [-134, -38], [-186, -40], [-228, -46], [-260, -26], [-272, 10], [-262, 44], [-232, 62], [-208, 60], [-214, 72], [-196, 90], [-162, 90], [-128, 80], [-96, 88], [-52, 110], [-4, 104], [36, 64], [52, 8]];
// An ear is a spine that can flop past the middle: narrow at the base, widest past half way.
function ear(len, bend) {
  const W = [[0, 15], [0.2, 23], [0.42, 32], [0.62, 35], [0.8, 27], [0.93, 14], [1, 3]], L = [], R = []; let x = 0, y = 0, a = 0, last = 0;
  for (const [t, w] of W) { const d = (t - last) * 250 * len; x += Math.cos(a) * d; y += Math.sin(a) * d; last = t; const n = [-Math.sin(a), Math.cos(a)]; L.push([x - n[0] * w, y - n[1] * w]); R.unshift([x + n[0] * w, y + n[1] * w]); if (t >= 0.4 && t < 0.8) a += (bend * Math.PI) / 360; }
  return [...L, ...R];
}

function hoof(a, b, s = 1) {
  const k = aim(a, b);
  return [[-12, -23], [30, -36], [62, -44], [64, 40], [28, 32], [-12, 23]].map((p) => { const q = rot([p[0] * s, p[1] * s], k); return [b[0] + q[0], b[1] + q[1]]; });
}
export function dancer(p, place, f = 0) {
  const { hip, chest, neck, head } = p, limbs = [], polys = [];
  const across = p.tip ?? 0, sh = [rot([-62, 0], across), rot([62, 0], across)].map((q) => [chest[0] + q[0], chest[1] - 34 + q[1]]);
  const roll = p.roll ?? 0, hp = [rot([-44, 0], roll), rot([44, 0], roll)].map((q) => [hip[0] + q[0], hip[1] + 24 + q[1]]);
  const waist = p.waist ?? mid(hip, chest);
  limbs.push([[...hip, p.rump ?? 200], [...waist, p.w ?? 128], [...chest, p.cw ?? 176]]);
  limbs.push([[...hp[0], 150], [...hp[1], 150]], [[...sh[0], 92], [...sh[1], 92]]);
  limbs.push([[...chest, 130], [...neck, 96], [head.x, head.y, 104]]);
  const leg = (h, k, a, e, s) => { limbs.push([[...h, 146], [...mid(h, k, 0.5), 112], [...k, 70], [...mid(k, a, 0.55), 48], [...a, 36]]); polys.push(e ?? hoof(k, a, s)); };
  leg(hp[p.stand ?? 0], p.knee, [p.ankle?.[0] ?? 0, p.ankle?.[1] ?? -52], [[-20, -58], [20, -58], [44, 0], [-44, 0]].map(([x, y]) => [x + 0, y]));
  leg(hp[1 - (p.stand ?? 0)], p.knee2, p.foot2, null, 1);
  for (const [i, arm] of [p.left, p.right].entries()) { limbs.push([[...sh[i], 92], [...mid(sh[i], arm[0], 0.55), 74], [...arm[0], 58], [...mid(arm[0], arm[1], 0.5), 46], [...arm[1], 36]]); polys.push(hoof(arm[0], arm[1], 0.92)); }
  const put = (q) => { let [x, y] = head.flip ? [-q[0], q[1]] : q; [x, y] = rot([x, y], head.a); const s = head.s ?? 1; return [head.x + x * s, head.y + y * s]; };
  polys.push(HEAD.map(put));
  // Ears are set in the picture, not in the head, so they can be thrown about.
  for (const [a, len, bend, ox = 6] of head.ears) { const o = put([ox, -36]); polys.push(ear(len, bend).map((q) => { const e = rot(q, a); return [o[0] + e[0], o[1] + e[1]]; })); }
  if (p.tail) limbs.push(p.tail);
  const at = ([x, y]) => { const q = rot([x * place.s, y * place.s], place.a); return [place.x + q[0], place.y + q[1]]; };
  return { limbs: limbs.map((l) => l.map(([x, y, w]) => [...at([x, y]), w * place.s + f])), polys: polys.map((q) => q.map(at)) };
}
