// node check.mjs <icon.png> [--profile loud|quiet]
// Measures a PNG at 128, 64, 32, 16 px inside its rounded tile and prints
// each number against the target ranges from 09-measures.md.
import { loadRGBA, tileBox, renderTile, measure, calibrateDisk } from './lib.mjs';

const path = process.argv[2];
if (!path) { console.error('usage: node check.mjs <icon.png> [--profile loud|quiet]'); process.exit(2); }
const pi = process.argv.indexOf('--profile');
const profile = pi > 0 ? process.argv[pi + 1] : 'loud';

// Target ranges at 32 px (the size that must survive). [lo, hi]
const RANGES = {
  loud: {
    blackShare: [0.45, 0.65], brightShare: [0.15, 0.30], contrastL: [0.55, 1.0],
    cMean: [0.075, 0.12], cPeak: [0.24, 0.45], coverage: [0.30, 0.50],
    complexity: [1.0, 1.6], detail: [0, 0.08],
  },
  quiet: {
    blackShare: [0.55, 0.70], brightShare: [0.08, 0.16], contrastL: [0.38, 0.50],
    cMean: [0.045, 0.065], cPeak: [0.21, 0.24], coverage: [0.28, 0.40],
    complexity: [1.0, 1.6], detail: [0, 0.07],
  },
};
const R = RANGES[profile] ?? RANGES.loud;

const im = await loadRGBA(path);
const box = tileBox(im);
const cal = {};
for (const px of [128, 64, 32, 16]) cal[px] = calibrateDisk(px);

console.log(`\n${path}   profile=${profile}   tile=${box.w}x${box.h}`);
console.log('px   black  bright  cov    dL    wcag  cMean  cPeak  meanL  L10   L90   cx    detail');
const m32 = {};
for (const px of [128, 64, 32, 16]) {
  const m = measure(renderTile(im.canvas, box, px));
  m.complexity /= cal[px];
  m.detail = 1 - m.survival;
  if (px === 32) Object.assign(m32, m);
  const f = (x, d = 2) => x.toFixed(d);
  console.log(String(px).padEnd(5), f(m.blackShare), ' ', f(m.brightShare), '  ', f(m.coverage), ' ', f(m.contrastL), ' ', f(m.contrastWCAG, 1).padStart(5), ' ', f(m.cMean, 3), ' ', f(m.cPeak, 3), ' ', f(m.meanL), ' ', f(m.L10), ' ', f(m.L90), ' ', f(m.complexity), ' ', f(m.detail, 3));
}
console.log(`\nAt 32 px against ${profile} targets:`);
let pass = 0, total = 0;
for (const [k, [lo, hi]] of Object.entries(R)) {
  const v = m32[k]; const ok = v >= lo && v <= hi; total++; if (ok) pass++;
  console.log(`  ${ok ? 'ok  ' : 'FAIL'} ${k.padEnd(11)} ${v.toFixed(3).padStart(6)}   target ${lo}..${hi}`);
}
console.log(`\n${pass}/${total} in range`);
