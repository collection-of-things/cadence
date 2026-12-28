// Shared measurement library for Sideglow icon saliency study.
import { createCanvas, loadImage } from '/Users/xdd/.t3/worktrees/cadence/t3-liquid-glass-63df40b0a5e5068f/docs/brand/sideglow/kit/canvas.mjs';

export { createCanvas, loadImage };

// sRGB byte -> linear
const LIN = new Float32Array(256);
for (let i = 0; i < 256; i++) { const c = i / 255; LIN[i] = c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4); }

export function oklab(r, g, b) { // r,g,b in 0..1 sRGB
  const R = r <= 0.04045 ? r / 12.92 : Math.pow((r + 0.055) / 1.055, 2.4);
  const G = g <= 0.04045 ? g / 12.92 : Math.pow((g + 0.055) / 1.055, 2.4);
  const B = b <= 0.04045 ? b / 12.92 : Math.pow((b + 0.055) / 1.055, 2.4);
  const l = Math.cbrt(0.4122214708 * R + 0.5363325363 * G + 0.0514459929 * B);
  const m = Math.cbrt(0.2119034982 * R + 0.6806995451 * G + 0.1073969566 * B);
  const s = Math.cbrt(0.0883024619 * R + 0.2817188376 * G + 0.6299787005 * B);
  return [
    0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
  ];
}

// Load image, find tile bbox from alpha, return RGBA of the full image.
export async function loadRGBA(path) {
  const img = await loadImage(path);
  const c = createCanvas(img.width, img.height);
  const g = c.getContext('2d');
  g.drawImage(img, 0, 0);
  const d = g.getImageData(0, 0, img.width, img.height).data;
  return { w: img.width, h: img.height, data: d, canvas: c };
}

// Tile bbox: alpha > 128. Returns {x,y,w,h}.
export function tileBox(im) {
  let x0 = im.w, y0 = im.h, x1 = -1, y1 = -1;
  for (let y = 0; y < im.h; y++) for (let x = 0; x < im.w; x++) {
    if (im.data[(y * im.w + x) * 4 + 3] > 128) {
      if (x < x0) x0 = x; if (x > x1) x1 = x; if (y < y0) y0 = y; if (y > y1) y1 = y;
    }
  }
  return { x: x0, y: y0, w: x1 - x0 + 1, h: y1 - y0 + 1 };
}

// Render the tile content at size px (square), with alpha mask (tile shape).
export function shrinkTile(im, box, px) {
  const c = createCanvas(px, px);
  const g = c.getContext('2d');
  g.imageSmoothingEnabled = true; g.imageSmoothingQuality = 'high';
  g.drawImage(im.canvas ?? null, 0, 0); // no-op guard
  return c;
}

// Draw tile from source image (HTMLImageElement or canvas) into px square.
export function renderTile(src, box, px) {
  const c = createCanvas(px, px);
  const g = c.getContext('2d');
  g.imageSmoothingEnabled = true; g.imageSmoothingQuality = 'high';
  g.drawImage(src, box.x, box.y, box.w, box.h, 0, 0, px, px);
  const d = g.getImageData(0, 0, px, px).data;
  return { w: px, h: px, data: d };
}

// Gaussian blur (separable) on a Float32 plane, sigma in pixels.
export function blurPlane(src, w, h, sigma) {
  const rad = Math.max(1, Math.ceil(sigma * 3));
  const k = new Float32Array(2 * rad + 1);
  let sum = 0;
  for (let i = -rad; i <= rad; i++) { const v = Math.exp(-(i * i) / (2 * sigma * sigma)); k[i + rad] = v; sum += v; }
  for (let i = 0; i < k.length; i++) k[i] /= sum;
  const tmp = new Float32Array(w * h), out = new Float32Array(w * h);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    let a = 0;
    for (let i = -rad; i <= rad; i++) { const xx = Math.min(w - 1, Math.max(0, x + i)); a += src[y * w + xx] * k[i + rad]; }
    tmp[y * w + x] = a;
  }
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    let a = 0;
    for (let i = -rad; i <= rad; i++) { const yy = Math.min(h - 1, Math.max(0, y + i)); a += tmp[yy * w + x] * k[i + rad]; }
    out[y * w + x] = a;
  }
  return out;
}

// Measure one rendered tile (RGBA at px). Mask = alpha > 128.
export function measure(tile) {
  const { w, h, data } = tile;
  const N = w * h;
  const L = new Float32Array(N), C = new Float32Array(N), lum = new Float32Array(N);
  const mask = new Uint8Array(N);
  let n = 0, black = 0, bright = 0, csum = 0, lsum = 0;
  const cs = [];
  for (let i = 0; i < N; i++) {
    const r = data[i * 4] / 255, g = data[i * 4 + 1] / 255, b = data[i * 4 + 2] / 255, a = data[i * 4 + 3];
    const m = a > 128 ? 1 : 0; mask[i] = m;
    if (!m) { L[i] = 0; C[i] = 0; lum[i] = 0; continue; }
    n++;
    const [l, aa, bb] = oklab(r, g, b);
    const c = Math.hypot(aa, bb);
    L[i] = l; C[i] = c; lum[i] = 0.2126 * LIN[data[i * 4]] + 0.7152 * LIN[data[i * 4 + 1]] + 0.0722 * LIN[data[i * 4 + 2]];
    const mx = Math.max(r, g, b);
    if (mx < 0.16) black++;
    if (mx > 0.85) bright++;
    csum += c; lsum += l; cs.push(c);
  }
  const blackShare = black / n, brightShare = bright / n;
  // ground = near-black (max ch < 0.16), subject = rest
  let gL = 0, gY = 0, gn = 0, sL = 0, sY = 0, sn = 0, sC = 0;
  for (let i = 0; i < N; i++) {
    if (!mask[i]) continue;
    const r = data[i * 4] / 255, g = data[i * 4 + 1] / 255, b = data[i * 4 + 2] / 255;
    if (Math.max(r, g, b) < 0.16) { gL += L[i]; gY += lum[i]; gn++; }
    else { sL += L[i]; sY += lum[i]; sn++; sC += C[i]; }
  }
  const meanL = lsum / n;
  const contrastL = sn && gn ? sL / sn - gL / gn : (sn ? sL / sn : 0);
  const contrastWCAG = sn && gn ? (Math.max(sY / sn, gY / gn) + 0.05) / (Math.min(sY / sn, gY / gn) + 0.05) : 0;
  // luminance percentiles
  const ls = []; for (let i = 0; i < N; i++) if (mask[i]) ls.push(L[i]);
  ls.sort((a, b) => a - b);
  const pct = (p) => ls[Math.min(ls.length - 1, Math.floor(p * ls.length))];
  cs.sort((a, b) => a - b);
  const cMean = csum / n, cPeak = cs[Math.min(cs.length - 1, Math.floor(0.99 * cs.length))];
  // subject coverage = non-near-black share
  const coverage = sn / n;
  // outline complexity: boundary edges of subject mask / (2*sqrt(pi*A)), normalised so ideal disk = 1
  let P = 0;
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    const i = y * w + x; if (!mask[i] || Math.max(data[i * 4], data[i * 4 + 1], data[i * 4 + 2]) < 41) continue;
    if (x === 0 || !mask[i - 1] || Math.max(data[(i - 1) * 4], data[(i - 1) * 4 + 1], data[(i - 1) * 4 + 2]) < 41) P++;
    if (x === w - 1 || !mask[i + 1] || Math.max(data[(i + 1) * 4], data[(i + 1) * 4 + 1], data[(i + 1) * 4 + 2]) < 41) P++;
    if (y === 0 || !mask[i - w] || Math.max(data[(i - w) * 4], data[(i - w) * 4 + 1], data[(i - w) * 4 + 2]) < 41) P++;
    if (y === h - 1 || !mask[i + w] || Math.max(data[(i + w) * 4], data[(i + w) * 4 + 1], data[(i + w) * 4 + 2]) < 41) P++;
  }
  // digital disk calibration: perimeter/(2 sqrt(pi A)) for a 4-neighbour edge count of a disk
  const diskCal = 1.1284; // empirical for 4-neighbour edge count on raster disk (P ≈ 4*sqrt(A*?)) -> calibrated below
  const complexityRaw = coverage > 0.001 ? P / (2 * Math.sqrt(Math.PI * coverage * n)) : 0;
  // detail survival: compare tile L with blurred (sigma 0.5 px) copy
  const bL = blurPlane(L, w, h, 0.5);
  let hf = 0, varSum = 0;
  for (let i = 0; i < N; i++) if (mask[i]) { hf += Math.abs(L[i] - bL[i]); varSum += Math.abs(L[i] - meanL); }
  hf /= n; varSum /= n;
  const survival = varSum > 1e-6 ? 1 - hf / varSum : 0;
  return {
    n, blackShare, brightShare, contrastL, contrastWCAG, coverage,
    cMean, cPeak, meanL, L10: pct(0.1), L90: pct(0.9), range: pct(0.9) - pct(0.1),
    complexity: complexityRaw, hf, survival,
    P, A: coverage * n,
  };
}

// Calibrate complexity: render a filled disk at px and measure.
export function calibrateDisk(px) {
  const c = createCanvas(px, px), g = c.getContext('2d');
  g.fillStyle = '#fff'; g.beginPath(); g.arc(px / 2, px / 2, px * 0.35, 0, Math.PI * 2); g.fill();
  const d = g.getImageData(0, 0, px, px).data;
  const m = measure({ w: px, h: px, data: d });
  return m.complexity;
}
