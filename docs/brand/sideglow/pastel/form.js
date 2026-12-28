// The hare, once, in hundredths of the tile. A third number means a corner.
export const EAR = [[43, 65, 1], [37, 53], [36.4, 38], [44.5, 20.5], [59.5, 8.8], [79, 3, 1], [80.5, 20], [73.5, 37], [61.5, 51], [55.5, 64, 1]];
export const BODY = [[-14, 114], [-10, 84], [4, 70], [22, 62], [40, 58], [56, 57.5], [69, 61.5], [79.5, 68], [87, 75.5], [91, 82], [91, 88], [87.4, 92], [83, 96.5], [74, 99], [66, 101], [61, 106], [60, 114]];
export const LAID = [[41, 66, 1], [28, 51], [12, 44], [-6, 45, 1], [-4, 57], [8, 65], [24, 69], [40, 71, 1]];

export function trace(g, p, closed = true) {
  const n = p.length, at = k => (closed ? p[(k + n) % n] : p[Math.max(0, Math.min(n - 1, k))]);
  g.beginPath(); g.moveTo(p[0][0], p[0][1]);
  for (let i = 0; i < (closed ? n : n - 1); i++) {
    const a = at(i - 1), b = at(i), c = at(i + 1), d = at(i + 2);
    const s = b[2] ? [0, 0] : [(c[0] - a[0]) / 6, (c[1] - a[1]) / 6], t = c[2] ? [0, 0] : [(d[0] - b[0]) / 6, (d[1] - b[1]) / 6];
    g.bezierCurveTo(b[0] + s[0], b[1] + s[1], c[0] - t[0], c[1] - t[1], c[0], c[1]);
  }
  if (closed) g.closePath();
}
// The same curve as points, for a hand to follow.
export function along(p, n = 60) {
  const out = [], m = p.length, at = k => p[Math.max(0, Math.min(m - 1, k))];
  for (let i = 0; i < m - 1; i++) for (let j = 0; j < n / (m - 1); j++) {
    const t = j / (n / (m - 1)), a = at(i - 1), b = at(i), c = at(i + 1), d = at(i + 2);
    const f = k => 0.5 * (2 * b[k] + (c[k] - a[k]) * t + (2 * a[k] - 5 * b[k] + 4 * c[k] - d[k]) * t * t + (3 * b[k] - a[k] - 3 * c[k] + d[k]) * t ** 3);
    out.push({ x: f(0), y: f(1) });
  }
  out.push({ x: p[m - 1][0], y: p[m - 1][1] });
  return out;
}

// The mark, cut from the same animal: the head, the ear laid along its back, the ear that is up,
// and one strip of pale paper where the light runs down the ear and over the brow to the nose.
const front = [[69, 1.5, 1], [74.5, 12], [74, 26], [67.5, 39], [60.5, 48], [59.5, 53.5], [66, 56], [77, 60], [87.5, 67], [95, 75.5], [97.5, 82.5]];
const nape = [[45.5, 57], [46, 47], [48, 33], [52.5, 18], [60, 7.5]];
export const CUT = {
  laid: [[50, 66, 1], [40, 53], [27, 48], [12, 48.5], [0, 54.5, 1], [7, 62], [20, 68], [34, 76, 1]],
  body: [...front, [96.5, 89], [91, 93.5], [82, 96], [68, 98], [53, 97], [42, 89.5], [38.5, 78], [41, 66], ...nape],
  ear: [...front.slice(0, 3), [66, 39], [57, 50], [54, 59, 1], [45.5, 60, 1], ...nape.slice(1)],
  lit: [...front, [97, 87.5, 1], [90, 78.5], [79, 70.5], [66, 65.5], [53.5, 61.5], [50.5, 54], [55, 43.5], [62.5, 30.5], [67, 15.5]],
  eye: [[62, 75, 1], [69, 77.6], [76, 77.8], [83, 76, 1], [76, 80.4], [68.5, 80.2]],
};
export function snip(g, p, r, every = 9) { // follow the line with scissors: short straight bites
  const loop = [...p, p[0]], pts = [];
  for (let i = 0; i < p.length; i++) {
    const near = [loop[(i + p.length - 1) % p.length], loop[i], loop[i + 1], p[(i + 2) % p.length]], run = along(near[1][2] ? [near[1], near[1], near[2], near[3]] : near, 60).slice(20, 40);
    const d = Math.hypot(near[2][0] - near[1][0], near[2][1] - near[1][1]), n = Math.max(1, Math.round(d / every));
    for (let k = 0; k < n; k++) { const q = run[Math.min(19, Math.round((k / n) * 20))]; pts.push(near[1][2] && !k ? { x: near[1][0], y: near[1][1] } : { x: q.x + r.bell() * 0.13, y: q.y + r.bell() * 0.13 }); }
  }
  g.beginPath(); pts.forEach((q, i) => (i ? g.lineTo(q.x, q.y) : g.moveTo(q.x, q.y))); g.closePath();
}
