// Pixel metrics for lyric parity, shared by the Electron and native harnesses.
// Foreground is normalised to an alpha-like ink over a lyric-free background frame of the
// same view, so each app's ambient field cancels out. All geometry is local to the scroller.
const INK = 20;
const GEOM = 85;
const GLOW_R = 16;
const GLOW_THRESH = 1.5;
const SHADOW_THRESH = 1.5;

function lum(r, g, b) { return 0.2126 * r + 0.7152 * g + 0.0722 * b; }

function buildInk(rgba, bg, width, height, rect) {
  const x0 = Math.round(rect[0]);
  const y0 = Math.round(rect[1]);
  const w = Math.max(1, Math.min(width - x0, Math.round(rect[2])));
  const h = Math.max(1, Math.min(height - y0, Math.round(rect[3])));
  const n = w * h;
  const A = new Float32Array(n);
  const R = new Float32Array(n), G = new Float32Array(n), B = new Float32Array(n);
  for (let y = 0; y < h; y++) {
    const row = (y0 + y) * width;
    for (let x = 0; x < w; x++) {
      if (x0 + x < 0 || y0 + y < 0) continue;
      const i = (row + x0 + x) * 4;
      const r = rgba[i], g = rgba[i + 1], b = rgba[i + 2];
      const br = bg[i], bgc = bg[i + 1], bb = bg[i + 2];
      const l = lum(r, g, b), bl = lum(br, bgc, bb);
      const k = y * w + x;
      const d = l - bl;
      A[k] = d >= 0 ? d * 255 / Math.max(8, 255 - bl) : d * 255 / Math.max(8, bl);
      R[k] = (r - br) * 255 / Math.max(8, 255 - br);
      G[k] = (g - bgc) * 255 / Math.max(8, 255 - bgc);
      B[k] = (b - bb) * 255 / Math.max(8, 255 - bb);
    }
  }
  return { w, h, A, R, G, B };
}

function region(ink, rx0, ry0, rx1, ry1, cluster = false) {
  const { w, h, A, R, G, B } = ink;
  const x0 = Math.max(0, Math.min(w, Math.floor(rx0)));
  const y0 = Math.max(0, Math.min(h, Math.floor(ry0)));
  const x1 = Math.max(0, Math.min(w, Math.ceil(rx1)));
  const y1 = Math.max(0, Math.min(h, Math.ceil(ry1)));
  let peak = 0, sum = 0, nInk = 0, sr = 0, sg = 0, sb = 0;
  for (let y = y0; y < y1; y++) {
    const off = y * w;
    for (let x = x0; x < x1; x++) {
      const k = off + x;
      const e = A[k];
      if (e > INK) {
        peak = Math.max(peak, e);
        sum += e;
        nInk++;
        sr += R[k] * e; sg += G[k] * e; sb += B[k] * e;
      }
    }
  }
  if (peak <= 0) {
    return { top: null, bottom: null, left: null, right: null, h: 0, cy: 0, cx: 0, peak: 0, sum: 0, ink: 0, r: 0, g: 0, b: 0, sharp: 0 };
  }
  const gt = Math.max(30, peak * 0.5);
  let gy0 = y0, gy1 = y1;
  if (cluster) {
    const rowMax = [];
    let peakRow = y0;
    for (let y = y0; y < y1; y++) {
      let rm = 0;
      const off = y * w;
      for (let x = x0; x < x1; x++) rm = Math.max(rm, A[off + x]);
      rowMax.push(rm);
      if (rm >= peak) peakRow = y;
    }
    const runs = [];
    for (let i = 0; i < rowMax.length; i++) {
      if (rowMax[i] > gt) {
        if (runs.length && i - runs[runs.length - 1][1] <= 3) runs[runs.length - 1][1] = i;
        else runs.push([i, i]);
      }
    }
    const pick = runs.find(([a, b]) => peakRow - y0 >= a && peakRow - y0 <= b) || runs[0];
    if (pick) { gy0 = y0 + pick[0]; gy1 = y0 + pick[1] + 1; }
  }
  let gx0 = w, gx1 = -1, gsum = 0, gcx = 0, gcy = 0, maxGrad = 0;
  let gymin = h, gymax = -1;
  let csr = 0, csg = 0, csb = 0, cw = 0;
  const coreThr = Math.max(INK, peak * 0.95);
  for (let y = y0; y < y1; y++) {
    const off = y * w;
    for (let x = x0; x < x1; x++) {
      const k = off + x;
      const e = A[k];
      if (e >= coreThr) { csr += R[k] * e; csg += G[k] * e; csb += B[k] * e; cw += e; }
      if (e > gt && y >= gy0 && y < gy1) {
        if (x < gx0) gx0 = x; if (x > gx1) gx1 = x;
        if (y < gymin) gymin = y; if (y > gymax) gymax = y;
        gsum += e;
        gcx += x * e;
        gcy += y * e;
      }
      if (y > y0) {
        const d = Math.abs(e - A[(y - 1) * w + x]);
        if (d > maxGrad) maxGrad = d;
      }
    }
  }
  const gTop = gymin, gBot = gymax;
  if (gx1 < 0) {
    return { top: null, bottom: null, left: null, right: null, h: 0, cy: 0, cx: 0, peak, sum, ink: nInk, r: 0, g: 0, b: 0, sharp: 0 };
  }
  const cr = cw > 0 ? csr / cw : (nInk ? sr / sum : 0);
  const cg = cw > 0 ? csg / cw : (nInk ? sg / sum : 0);
  const cb = cw > 0 ? csb / cw : (nInk ? sb / sum : 0);
  return {
    top: gTop, bottom: gBot, left: gx0, right: gx1, h: gBot - gTop + 1,
    cy: gcy / gsum, cx: gcx / gsum,
    peak, sum, ink: nInk,
    r: cr, g: cg, b: cb,
    sharp: peak > 0 ? maxGrad / peak : 0,
  };
}

function wordFill(ink, rect, em) {
  const { w, h, A } = ink;
  const x0 = Math.max(0, Math.floor(rect[0] - 0.12 * em));
  const x1 = Math.min(w, Math.ceil(rect[0] + rect[2] + 0.12 * em));
  const y0 = Math.max(0, Math.round(rect[1]));
  const y1 = Math.min(h, Math.round(rect[1] + rect[3]));
  let peak = 0;
  const col = new Float32Array(Math.max(0, x1 - x0));
  for (let y = y0; y < y1; y++) {
    const off = y * w;
    for (let x = x0; x < x1; x++) {
      const e = A[off + x];
      if (e > col[x - x0]) col[x - x0] = e;
      if (e > peak) peak = e;
    }
  }
  if (peak < 185) return { fl: -1, fr: -1, fw: 0 };
  const thr = 0.5 * (peak + 174);
  let fl = -1, fr = -1;
  for (let x = 0; x < col.length; x++) {
    if (col[x] >= thr) { if (fl < 0) fl = x0 + x; fr = x0 + x; }
  }
  return { fl, fr, fw: fl >= 0 ? fr - fl + 1 : 0 };
}

function profiles(ink, rect, m) {
  const { w, h, A } = ink;
  const out = { gl: [], glL: 0, glW: 0, sh: [], shL: 0, shW: 0 };
  if (m.top === null) return out;
  const x0 = Math.max(0, Math.round(rect[0]));
  const x1 = Math.min(w, Math.round(rect[0] + rect[2]));
  if (x1 <= x0) return out;
  const mean = (y, neg) => {
    if (y < 0 || y >= h) return null;
    let s = 0;
    const off = y * w;
    for (let x = x0; x < x1; x++) {
      const v = A[off + x];
      s += neg ? Math.max(0, -v) : Math.max(0, v);
    }
    return s / (x1 - x0);
  };
  const side = (a, b) => a === null ? (b ?? 0) : b === null ? a : Math.min(a, b);
  const gp = [], sp = [];
  const rtop = Math.round(rect[1]), rbot = Math.round(rect[1] + rect[3]);
  for (let d = 1; d <= GLOW_R; d++) {
    const up = rtop - d, down = rbot + d;
    gp.push(side(mean(up, false), mean(down, false)));
    sp.push(side(mean(up, true), mean(down, true)));
  }
  let gw = 0, sw = 0;
  for (let d = 0; d < GLOW_R; d++) {
    if (gp[d] > GLOW_THRESH) gw = d + 1;
    if (sp[d] > SHADOW_THRESH) sw = d + 1;
  }
  const pick = (p) => [0, 1, 3, 7, 11, 15].map((i) => Math.round(p[i] * 1000) / 1000);
  out.gl = pick(gp);
  out.glL = Math.round((gp.slice(0, 8).reduce((a, v) => a + v, 0) / 8) * 1000) / 1000;
  out.glW = gw;
  out.sh = pick(sp);
  out.shL = Math.round((sp.slice(0, 8).reduce((a, v) => a + v, 0) / 8) * 1000) / 1000;
  out.shW = sw;
  return out;
}

function r3(v) { return Math.round(v * 1000) / 1000; }

function roundMetrics(m) {
  const out = {};
  for (const k of ['top', 'bottom', 'left', 'right', 'h', 'cy', 'cx', 'peak', 'sum', 'ink', 'r', 'g', 'b', 'sharp']) {
    const v = m[k];
    out[k] = v === null ? null : (['top', 'bottom', 'left', 'right', 'h', 'ink'].includes(k) ? v : r3(v));
  }
  return out;
}

// geometry: { scroller, lines, glyphs, words, msg, credit } in window coordinates.
function computeFrame(rgba, bg, width, height, geometry) {
  // Loading and empty states replace the scroller. Retain their message metrics.
  const sc = geometry.scroller ?? [0, 0, width, height];
  const x0 = Math.round(sc[0]), y0 = Math.round(sc[1]);
  const ink = buildInk(rgba, bg, width, height, [x0, y0, sc[2], sc[3]]);
  const local = (r) => [r[0] - x0, r[1] - y0, r[2], r[3]];
  const sw = ink.w, sh = ink.h;
  const visible = (r) => r[1] + r[3] > -8 && r[1] < sh + 8;
  const outLines = [];
  for (const line of geometry.lines) {
    const r = local(line.rect);
    if (!visible(r)) continue;
    const m = region(ink, 0, Math.round(r[1]), sw, Math.round(r[1] + r[3]));
    outLines.push({ i: line.i, a: line.active ? 1 : 0, s: line.sung ? 1 : 0, r: r.map(r3), em: r3(line.em), m: roundMetrics(m) });
  }
  const sungLine = (i) => geometry.lines.some((l) => l.i === i && (l.active || l.sung));
  const outGlyphs = [], outWords = [];
  const glyphRegion = new Map();
  for (const line of geometry.lines) {
    if (!sungLine(line.i)) continue;
    const lineVisible = visible(local(line.rect));
    if (!lineVisible) continue;
    for (const g of line.glyphs) {
      const r = local(g.rect);
      if (!visible(r)) continue;
      const m = region(ink, Math.round(r[0]), Math.ceil(r[1]), Math.round(r[0] + r[2]), Math.ceil(r[1] + r[3]), false);
      glyphRegion.set(g, m);
      outGlyphs.push({ l: g.line, w: g.word, k: g.letter, sp: g.split ? 1 : 0, t: g.text, r: r.map(r3), em: r3(g.em), m: roundMetrics(m) });
    }
    for (const w of line.words) {
      // The word's rendered box is the union of its letters' boxes.
      const gs = line.glyphs.filter((g) => g.word === w.word);
      if (!gs.length) continue;
      let rx = Infinity, ry = Infinity, rr = -Infinity, rb = -Infinity;
      for (const g of gs) {
        const r = local(g.rect);
        rx = Math.min(rx, r[0]); ry = Math.min(ry, r[1]);
        rr = Math.max(rr, r[0] + r[2]); rb = Math.max(rb, r[1] + r[3]);
      }
      const r = [rx, ry, rr - rx, rb - ry];
      if (!visible(r)) continue;
      const m = region(ink, Math.round(r[0]) - 1, Math.round(r[1]), Math.round(r[0] + r[2]) + 1, Math.round(r[1] + r[3]), false);
      const regs = gs.map((g) => glyphRegion.get(g)).filter((rm) => rm && rm.top !== null);
      if (regs.length) {
        let top = Infinity, bottom = -1, left = Infinity, right = -1, wsum = 0, cy = 0, cx = 0;
        for (const rm of regs) {
          top = Math.min(top, rm.top); bottom = Math.max(bottom, rm.bottom);
          left = Math.min(left, rm.left); right = Math.max(right, rm.right);
          const wt = Math.max(rm.sum, 1e-6);
          wsum += wt; cy += rm.cy * wt; cx += rm.cx * wt;
        }
        m.top = top; m.bottom = bottom; m.left = left; m.right = right; m.h = bottom - top + 1;
        m.cy = cy / wsum; m.cx = cx / wsum;
      }
      const fill = wordFill(ink, r, w.em);
      const prof = profiles(ink, r, m);
      outWords.push({
        l: w.line, w: w.word, sp: w.split ? 1 : 0, t: w.text, r: r.map(r3), em: r3(w.em),
        m: roundMetrics(m), fl: fill.fl, fr: fill.fr, fw: fill.fw,
        gl: prof.gl, glL: prof.glL, glW: prof.glW, sh: prof.sh, shL: prof.shL, shW: prof.shW,
      });
    }
  }
  const box = (b) => {
    if (!b) return null;
    const r = local(b.rect);
    const m = region(ink, r[0] - 2, r[1] - 2, r[0] + r[2] + 2, r[1] + r[3] + 2);
    return { t: b.text, r: r.map(r3), m: roundMetrics(m) };
  };
  return { lines: outLines, glyphs: outGlyphs, words: outWords, msg: box(geometry.msg), credit: box(geometry.credit) };
}

module.exports = { computeFrame };
