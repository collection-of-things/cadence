// node drawn/look.mjs <folder> [out.png]
// Shows a drawn icon where it will live. The folder holds large.png (1024 or 2048 square, filled to
// all four edges; the corners are cut here), and if they were drawn: small.png (used from 128 px down)
// and tiny.png (from 32 px down). Writes <folder>/look.png and <folder>/icon-1024.png.
import fs from 'fs';
import path from 'path';
import { createCanvas, loadImage } from '../kit/canvas.mjs';

const here = path.dirname(new URL(import.meta.url).pathname), kit = path.join(here, '../kit');
const dir = path.resolve(process.argv[2]), out = process.argv[3] ?? path.join(dir, 'look.png');
const art = {};
for (const k of ['large', 'small', 'tiny']) if (fs.existsSync(path.join(dir, k + '.png'))) art[k] = await loadImage(path.join(dir, k + '.png'));
if (!art.large) throw new Error('large.png is missing');
const make = (w, h = w) => { const c = createCanvas(w, h), g = c.getContext('2d'); g.imageSmoothingQuality = 'high'; return [c, g]; };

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
// Halve again and again, so that a large picture shrinks without losing strokes at random.
function shrink(im, to) {
  let c = im, w = im.width;
  while (w / 2 >= to) { const [n, g] = make(w / 2); g.drawImage(c, 0, 0, w / 2, w / 2); c = n; w /= 2; }
  return c;
}
function icon(px) {
  const [c, g] = make(px), side = px <= 32 ? Math.round(px * 0.875) : Math.round((px * 824) / 1024), at = (px - side) / 2;
  const im = px <= 32 && art.tiny ? art.tiny : px <= 128 && art.small ? art.small : art.large;
  if (px > 32) { g.save(); g.shadowColor = 'rgba(0,0,0,.32)'; g.shadowBlur = px * 0.02; g.shadowOffsetY = px * 0.01; g.fillStyle = '#000'; squircle(g, at, at, side); g.fill(); g.restore(); }
  g.save(); squircle(g, at, at, side); g.clip(); g.drawImage(shrink(im, side), at, at, side, side); g.restore();
  if (px > 32) {
    const w = Math.max(1, px / 340), rim = g.createLinearGradient(0, at, 0, at + side);
    rim.addColorStop(0, 'rgba(255,255,255,.34)'); rim.addColorStop(0.5, 'rgba(255,255,255,.07)'); rim.addColorStop(1, 'rgba(255,255,255,.2)');
    g.strokeStyle = rim; g.lineWidth = w; squircle(g, at + w / 2, at + w / 2, side - w); g.stroke();
  }
  return c;
}

const W = 2000, H = 1500, [c, g] = make(W, H);
g.fillStyle = '#17171b'; g.fillRect(0, 0, W, H);
const say = (s, x, y) => { g.fillStyle = 'rgba(255,255,255,.55)'; g.font = '500 20px Inter'; g.fillText(s, x, y); };
fs.writeFileSync(path.join(dir, 'icon-1024.png'), icon(1024).toBuffer('image/png'));
g.drawImage(icon(1024), 0, 0, 1000, 1000);
say('In the Dock, 128 px', 1020, 60);
const row = ['Music', 'Podcasts', null, 'Photos', 'Messages', 'TV', 'Notes'];
for (const [y, fill] of [[78, '#26262e'], [262, '#c9ccd6']]) {
  g.fillStyle = fill; g.beginPath(); g.roundRect(1020, y, 950, 166, 34); g.fill();
  for (let i = 0; i < row.length; i++) g.drawImage(row[i] ? await loadImage(path.join(kit, 'ref/dock', row[i] + '.png')) : icon(128), 1030 + i * 134, y + 19, 128, 128);
}
say('In the Dock, 64 px', 1020, 470);
for (const [x, fill] of [[1020, '#26262e'], [1500, '#c9ccd6']]) {
  g.fillStyle = fill; g.beginPath(); g.roundRect(x, 486, 468, 82, 18); g.fill();
  for (let i = 0; i < row.length; i++) g.drawImage(row[i] ? await loadImage(path.join(kit, 'ref/dock', row[i] + '.png')) : icon(64), x + 8 + i * 65, 495, 64, 64);
}
say('256, 128, 64, 32, 16 px; then 32 and 16 px enlarged', 1020, 612);
{ let x = 1020; for (const px of [256, 128, 64, 32, 16]) { g.drawImage(icon(px), x, 630 + (256 - px) / 2); x += px + 18; } g.imageSmoothingEnabled = false; g.drawImage(icon(32), 1620, 660, 170, 170); g.drawImage(icon(16), 1805, 660, 170, 170); g.imageSmoothingEnabled = true; }
say('Beside the five that exist', 1020, 925);
for (const [i, n] of ['sleeve', 'caustic', 'pastel', 'fold', 'astra'].entries()) g.drawImage(await loadImage(path.join(here, '..', n, 'out/icon-1024.png')), 1020 + i * 158, 940, 156, 156);
g.drawImage(icon(156), 1810, 940);
say('Two places at full size (1:1 from large.png)', 30, 1040);
{ const im = art.large, s = 440, k = im.width / 1024; for (const [i, [x, y]] of [[0.5, 0.42], [0.62, 0.7]].entries()) g.drawImage(im, Math.min(im.width - s, x * 1024 * k - s / 2), Math.min(im.height - s, y * 1024 * k - s / 2), s, s, 30 + i * 460, 1056, s, 420); }
say('Over the app, and in colour-blind grey', 1020, 1140);
g.save(); g.beginPath(); g.roundRect(1020, 1156, 560, 320, 16); g.clip(); { const a = await loadImage(path.join(here, 'ref/now-00-first-launch.png')); g.drawImage(a, 1020, 1156, 560, 350); } g.restore(); g.drawImage(icon(256), 1172, 1188);
{ const n = icon(256), q = n.getContext('2d'), d = q.getImageData(0, 0, 256, 256); for (let i = 0; i < d.data.length; i += 4) { const v = 0.2126 * d.data[i] + 0.7152 * d.data[i + 1] + 0.0722 * d.data[i + 2]; d.data[i] = d.data[i + 1] = d.data[i + 2] = v; } q.putImageData(d, 0, 0); g.drawImage(n, 1650, 1188); }
fs.writeFileSync(out, c.toBuffer('image/png'));
console.log(out);
