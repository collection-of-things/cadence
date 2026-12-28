// node drawn/compare.mjs <out.html>
// All five drawn icons on one page: large, together in a light and a dark Dock, and at the small sizes.
import fs from 'fs';
import path from 'path';
import { createCanvas, loadImage } from '../kit/canvas.mjs';

const here = path.dirname(new URL(import.meta.url).pathname), dock = path.join(here, '../kit/ref/dock');
const five = [['tulip', 'The tulip'], ['snail', 'The snail'], ['strip', 'The strip'], ['fall', 'The fall'], ['dance', 'The dance']];

function squircle(g, x, y, s, r = s * 0.2257) {
  const p = [1.52866483, 1.08849296, 0.86840694, 0.63149379, 0.37282383, 0.16905956, 0.07491139], q = [0.07491139, 0.16905956, 0.37282383];
  const corner = (ox, oy, ax, ay, bx, by) => {
    const at = (a, b) => [ox + ax * a * r + bx * b * r, oy + ay * a * r + by * b * r];
    g.lineTo(...at(p[0], 0)); g.bezierCurveTo(...at(p[1], 0), ...at(p[2], 0), ...at(p[3], q[0]));
    g.bezierCurveTo(...at(p[4], q[1]), ...at(q[1], p[4]), ...at(q[0], p[3])); g.bezierCurveTo(...at(0, p[2]), ...at(0, p[1]), ...at(0, p[0]));
  };
  g.beginPath(); g.moveTo(x + s / 2, y);
  corner(x + s, y, -1, 0, 0, 1); corner(x + s, y + s, 0, -1, -1, 0); corner(x, y + s, 1, 0, 0, -1); corner(x, y, 0, 1, 1, 0); g.closePath();
}
const url = c => 'data:image/webp;base64,' + c.toBuffer('image/webp', 88).toString('base64');
const load = Object.fromEntries(await Promise.all(five.map(async ([n]) => [n, { large: await loadImage(path.join(here, n, 'large.png')), small: await loadImage(path.join(here, n, 'small.png')), tiny: await loadImage(path.join(here, n, 'tiny.png')) }])));
// `points` picks the drawing that this size uses; the picture has twice the pixels.
function icon(n, points) {
  const px = points * 2, c = createCanvas(px, px), g = c.getContext('2d'), side = Math.round(px * (points <= 32 ? 0.875 : 0.8047)), at = (px - side) / 2;
  let im = points <= 32 ? load[n].tiny : points <= 128 ? load[n].small : load[n].large, w = im.width;
  while (w / 2 >= side) { const h = createCanvas(w / 2, w / 2), q = h.getContext('2d'); q.imageSmoothingQuality = 'high'; q.drawImage(im, 0, 0, w / 2, w / 2); im = h; w /= 2; }
  g.imageSmoothingQuality = 'high'; g.save(); squircle(g, at, at, side); g.clip(); g.drawImage(im, at, at, side, side); g.restore();
  g.strokeStyle = 'rgba(255,255,255,.16)'; g.lineWidth = Math.max(1, px / 340); squircle(g, at + 0.5, at + 0.5, side - 1); g.stroke();
  return url(c);
}
async function app(n) { const im = await loadImage(path.join(dock, n + '.png')), c = createCanvas(128, 128), g = c.getContext('2d'); g.imageSmoothingQuality = 'high'; g.drawImage(im, 0, 0, 128, 128); return url(c); }
const [music, messages] = [await app('Music'), await app('Messages')];
const img = (src, s, alt) => `<img src="${src}" width="${s}" height="${s}" alt="${alt}">`;
const big = ([n, name], s) => `<figure>${img(icon(n, s), s, name)}<figcaption>${name}</figcaption></figure>`;
const bar = cls => `<div class="dock ${cls}">${img(music, 64, 'Apple Music')}${five.map(([n, name]) => img(icon(n, 64), 64, name)).join('')}${img(messages, 64, 'Messages')}</div>`;

fs.writeFileSync(process.argv[2], `<!doctype html><meta charset="utf-8"><title>Five hand-drawn Sideglow icons</title>
<style>
body{margin:0;padding:20px;background:#111114;color:#f2f2f4;font:500 14px/1.4 -apple-system,Inter,sans-serif}
.row{display:flex;flex-wrap:wrap;justify-content:center;gap:4px}
figure{margin:0;text-align:center}figcaption{margin-top:-10px;font-weight:600}
h2{font-size:13px;font-weight:600;color:#a9a9b2;margin:26px 0 8px;text-align:center}
.dock{display:flex;justify-content:center;gap:8px;padding:9px 12px;border-radius:20px;width:max-content;max-width:100%;box-sizing:border-box;margin:0 auto 10px;overflow-x:auto}
.dark{background:#2b2b34}.light{background:#ccd0da}
table{margin:0 auto;border-spacing:14px 2px}td{text-align:center;vertical-align:middle}td:first-child{color:#a9a9b2;font-size:12px;text-align:right}
img{display:inline-block;vertical-align:middle}
</style>
<div class="row">${five.slice(0, 3).map(f => big(f, 224)).join('')}</div>
<div class="row" style="margin-top:12px">${five.slice(3).map(f => big(f, 224)).join('')}</div>
<h2>All five in a Dock</h2>${bar('dark')}${bar('light')}
<h2>Small sizes</h2><table>${[32, 16].map(s => `<tr><td>${s} pt</td>${five.map(([n, name]) => `<td>${img(icon(n, s), s, name)}</td>`).join('')}</tr>`).join('')}</table>`);
console.log(process.argv[2]);
