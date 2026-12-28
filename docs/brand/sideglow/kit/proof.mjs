// node kit/proof.mjs <folder> [--quick]
// Draws <folder>/logo.js and writes <folder>/out/*.png and <folder>/proof.png.
// --quick writes only out/tile-1024.png and out/small.png, for looking while you work.
import fs from 'fs';
import path from 'path';
import { pathToFileURL } from 'url';
import { createCanvas, loadImage } from './canvas.mjs';

const kit = path.dirname(new URL(import.meta.url).pathname);
const dir = path.resolve(process.argv[2]);
const quick = process.argv.includes('--quick');
const out = path.join(dir, 'out');
fs.mkdirSync(out, { recursive: true });

export const ROOMS = {
  ember: ['#ff2859', '#ff862c', '#fff2ce'],
  stereo: ['#5e4aff', '#5fa1ff', '#cdf6ff'],
  grove: ['#00957e', '#6dde93', '#f9fcac'],
};
const BLACK = '#050506';

const logo = await import(pathToFileURL(path.join(dir, 'logo.js')).href);
for (const f of ['tile', 'mark', 'mono']) if (typeof logo[f] !== 'function') throw new Error(`logo.js must export ${f}(ctx, S, o)`);
const env = { createCanvas, loadImage: f => loadImage(path.join(dir, f)) };
if (logo.load) await logo.load(env);

const save = (c, name) => fs.writeFileSync(path.join(dir, name), c.toBuffer('image/png'));
const make = (w, h = w) => { const c = createCanvas(w, h); return [c, c.getContext('2d')]; };

// Apple's continuous corner, on a square of side s.
function squircle(g, x, y, s, r = s * 0.2257) {
  const p = [1.52866483, 1.08849296, 0.86840694, 0.63149379, 0.37282383, 0.16905956, 0.07491139];
  const q = [0.07491139, 0.16905956, 0.37282383];
  const corner = (ox, oy, ax, ay, bx, by) => {
    const at = (a, b) => [ox + ax * a * r + bx * b * r, oy + ay * a * r + by * b * r];
    g.lineTo(...at(p[0], 0));
    g.bezierCurveTo(...at(p[1], 0), ...at(p[2], 0), ...at(p[3], q[0]));
    g.bezierCurveTo(...at(p[4], q[1]), ...at(q[1], p[4]), ...at(q[0], p[3]));
    g.bezierCurveTo(...at(0, p[2]), ...at(0, p[1]), ...at(0, p[0]));
  };
  g.beginPath();
  g.moveTo(x + s / 2, y);
  corner(x + s, y, -1, 0, 0, 1);
  corner(x + s, y + s, 0, -1, -1, 0);
  corner(x, y + s, 1, 0, 0, -1);
  corner(x, y, 0, 1, 1, 0);
  g.closePath();
}

const art = new Map();
function tileArt(side, px, room) {
  const key = `${side}/${px}/${room}`;
  if (!art.has(key)) {
    const [c, g] = make(side);
    logo.tile(g, side, { px, room, light: ROOMS[room], ground: BLACK, env });
    art.set(key, c);
  }
  return art.get(key);
}
// The app icon at `px`, on Apple's grid, with the edge and shadow that macOS gives it.
function icon(px, room = 'ember') {
  const [c, g] = make(px);
  const side = px <= 32 ? Math.round(px * 0.875) : Math.round((px * 824) / 1024);
  const at = (px - side) / 2;
  if (px > 32) {
    g.save();
    g.shadowColor = 'rgba(0,0,0,.32)'; g.shadowBlur = px * 0.02; g.shadowOffsetY = px * 0.01;
    g.fillStyle = '#000'; squircle(g, at, at, side); g.fill();
    g.restore();
  }
  g.save();
  squircle(g, at, at, side); g.clip();
  g.drawImage(tileArt(side, px, room), at, at);
  g.restore();
  if (px > 32) {
    const w = Math.max(1, px / 340);
    const rim = g.createLinearGradient(0, at, 0, at + side);
    rim.addColorStop(0, 'rgba(255,255,255,.34)'); rim.addColorStop(0.5, 'rgba(255,255,255,.07)'); rim.addColorStop(1, 'rgba(255,255,255,.2)');
    g.strokeStyle = rim; g.lineWidth = w;
    squircle(g, at + w / 2, at + w / 2, side - w); g.stroke();
  }
  return c;
}
function mark(S, room = 'ember', ground = BLACK) {
  const [c, g] = make(S);
  logo.mark(g, S, { px: S, room, light: ROOMS[room], ground, env });
  return c;
}
function mono(S, ink) {
  const [c, g] = make(S);
  logo.mono(g, S, { px: S, ink, env });
  return c;
}
const enlarge = (g, c, x, y, s) => { g.imageSmoothingEnabled = false; g.drawImage(c, x, y, s, s); g.imageSmoothingEnabled = true; };

const t0 = performance.now();
save(tileArt(1024, 1024, 'ember'), 'out/tile-1024.png');
console.log(`tile at 1024: ${Math.round(performance.now() - t0)} ms`);
{
  const [c, g] = make(1180, 300);
  g.fillStyle = '#2b2b33'; g.fillRect(0, 0, 1180, 300);
  let x = 20;
  for (const px of [128, 64, 32, 16]) { g.drawImage(icon(px), x, 22); x += px + 16; }
  enlarge(g, icon(32), 330, 20, 256); enlarge(g, icon(16), 600, 20, 256);
  enlarge(g, mono(32, '#fff'), 870, 20, 256);
  g.drawImage(mono(32, '#fff'), 1136, 20); g.drawImage(mono(16, '#fff'), 1136, 66);
  save(c, 'out/small.png');
}
if (quick) process.exit(0);

save(icon(1024), 'out/icon-1024.png');
save(mark(1024), 'out/mark-1024.png');
save(mono(1024, '#000'), 'out/mono-1024.png');

const [c, g] = make(2000, 2330);
g.fillStyle = '#17171b'; g.fillRect(0, 0, 2000, 2330);
const say = (s, x, y, size = 20, fill = 'rgba(255,255,255,.55)', weight = 500) => {
  g.fillStyle = fill; g.font = `${weight} ${size}px Inter`; g.fillText(s, x, y);
};
say(logo.name ?? path.basename(dir), 50, 66, 38, '#fff', 700);
g.drawImage(icon(1024), 20, 70, 900, 900);

say('In the Dock, at 128 px', 980, 60);
for (const [y, fill, us] of [[80, '#26262e', 'ember'], [272, '#c9ccd6', 'ember']]) {
  g.fillStyle = fill; g.beginPath(); g.roundRect(980, y, 970, 172, 34); g.fill();
  const row = ['Music', 'Podcasts', null, 'Photos', 'Messages', 'TV', 'Notes'];
  for (let i = 0; i < row.length; i++) {
    const im = row[i] ? await loadImage(path.join(kit, 'ref/dock', row[i] + '.png')) : icon(128, us);
    g.drawImage(im, 995 + i * 136, y + 22, 128, 128);
  }
}
say('256, 128, 64, 32, 16 px, each drawn for its size', 980, 490);
{
  let x = 980;
  for (const px of [256, 128, 64, 32, 16]) { g.drawImage(icon(px), x, 510 + (256 - px) / 2); x += px + 24; }
  enlarge(g, icon(32), 1590, 540, 176); enlarge(g, icon(16), 1780, 540, 176);
}
say('The mark in the three rooms, flat', 980, 810);
['ember', 'stereo', 'grove'].forEach((r, i) => {
  g.fillStyle = BLACK; g.beginPath(); g.roundRect(980 + i * 200, 830, 186, 186, 22); g.fill();
  g.drawImage(mark(130, r), 1008 + i * 200, 858);
});
g.fillStyle = '#fff2ce'; g.beginPath(); g.roundRect(1580, 830, 186, 186, 22); g.fill();
g.drawImage(mono(130, '#050506'), 1608, 858);
say('One colour', 1784, 850, 18);
[['#ececf0', '#000'], ['#1d1d22', '#fff']].forEach(([bar, ink], i) => {
  g.fillStyle = bar; g.beginPath(); g.roundRect(1784, 866 + i * 64, 166, 48, 10); g.fill();
  g.drawImage(mono(32, ink), 1800, 874 + i * 64); g.drawImage(mono(16, ink), 1850, 882 + i * 64);
  say('9:41', 1886, 898 + i * 64, 20, ink, 600);
});

// In the app's own window. The screenshot is at 1x; the sidebar beside it is redrawn at 3x.
const app = await loadImage(path.join(kit, 'ref/app-home.png'));
say('Beside the name in the app, 3x', 50, 1085);
g.save(); g.beginPath(); g.roundRect(50, 1105, 700, 420, 24); g.clip();
g.drawImage(app, 0, 0, 233, 140, 50, 1105, 699, 420);
g.fillStyle = BLACK; g.fillRect(50, 1105 + 110, 440, 122);
g.drawImage(mark(96), 50 + 48, 1105 + 138);
g.fillStyle = 'rgba(255,255,255,.96)'; g.font = '770 57px Inter'; g.letterSpacing = '-2.7px'; g.fillText('Sideglow', 50 + 160, 1105 + 208); g.letterSpacing = '0px';
g.restore();
say('In the window, 1x', 790, 1085);
g.save(); g.beginPath(); g.roundRect(790, 1105, 1160, 660, 24); g.clip();
g.drawImage(app, 0, 0, 1160, 660, 790, 1105, 1160, 660);
g.fillStyle = BLACK; g.fillRect(790 + 12, 1105 + 44, 40, 38);
g.drawImage(mark(32), 790 + 16, 1105 + 46);
g.restore();
say('On the welcome, large, on black', 50, 1575);
g.save(); g.beginPath(); g.roundRect(50, 1595, 700, 690, 24); g.clip();
g.fillStyle = BLACK; g.fillRect(50, 1595, 700, 690);
g.drawImage(mark(400), 200, 1650);
g.fillStyle = 'rgba(255,255,255,.96)'; g.font = '770 78px Inter'; g.letterSpacing = '-3.7px'; g.textAlign = 'center'; g.fillText('Sideglow', 400, 2190); g.textAlign = 'left'; g.letterSpacing = '0px';
g.restore();
say('The app icon in each room (only if the concept can)', 790, 1815);
if (logo.rooms !== false) ['ember', 'stereo', 'grove'].forEach((r, i) => g.drawImage(icon(384, r), 780 + i * 390, 1850));
save(c, 'proof.png');
console.log(`proof: ${path.join(dir, 'proof.png')}`);
