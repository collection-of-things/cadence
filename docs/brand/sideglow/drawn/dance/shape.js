// Shapes built like a body: limbs with a width at every joint, in tile units (0..1024, y down).
export function spline(p, step = 4) {
  const out = [], n = p.length;
  for (let i = 0; i < n - 1; i++) {
    const a = p[Math.max(0, i - 1)], b = p[i], c = p[i + 1], d = p[Math.min(n - 1, i + 2)];
    const m = Math.max(2, Math.ceil(Math.hypot(c[0] - b[0], c[1] - b[1]) / step));
    for (let j = 0; j < m; j++) {
      const t = j / m, t2 = t * t, t3 = t2 * t;
      out.push([0, 1].map((k) => 0.5 * (2 * b[k] + (c[k] - a[k]) * t + (2 * a[k] - 5 * b[k] + 4 * c[k] - d[k]) * t2 + (3 * b[k] - a[k] - 3 * c[k] + d[k]) * t3)).concat(b[2] + (c[2] - b[2]) * (t * t * (3 - 2 * t))));
    }
  }
  out.push(p[n - 1]);
  return out;
}
export function drawBody(g, pose) {
  for (const limb of pose.limbs ?? []) for (const [x, y, w] of spline(limb)) { g.beginPath(); g.arc(x, y, w / 2, 0, 7); g.fill(); }
  for (const poly of pose.polys ?? []) { g.beginPath(); poly.forEach(([x, y], i) => (i ? g.lineTo(x, y) : g.moveTo(x, y))); g.closePath(); g.fill(); }
}
