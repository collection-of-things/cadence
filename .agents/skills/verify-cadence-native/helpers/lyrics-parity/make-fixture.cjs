// Builds a compact native regression fixture from an Electron parity run.
// Usage: node make-fixture.cjs <case> <panel|now> <WxH> <outFile>
const fs = require('node:fs');
const path = require('node:path');
const [caseName, mode, size, outFile] = process.argv.slice(2);
const root = path.resolve(__dirname, '../../../../../verify-runs/native/sing-lyrics/parity-out');
const dir = path.join(root, `electron-${caseName}-${mode}-${size}`);
const trace = JSON.parse(fs.readFileSync(path.join(root, 'traces', `${caseName}.json`), 'utf8'));
const metrics = JSON.parse(fs.readFileSync(path.join(dir, 'metrics.json'), 'utf8'));
const r = (v) => (typeof v === 'number' ? Math.round(v * 10) / 10 : v);
const r0 = (v) => (typeof v === 'number' ? Math.round(v) : v);
const m = (x) => ({
  cy: r(x.cy), cx: r(x.cx), top: x.top, bottom: x.bottom, peak: r0(x.peak),
  r: r0(x.r), g: r0(x.g), b: r0(x.b), sharp: r(x.sharp),
});
const curve = metrics.frames.map((f) => ({
  lines: f.lines.map((l) => ({ i: l.i, a: l.a, s: l.s, m: m(l.m) })),
  words: f.words.map((w) => ({
    l: w.l, w: w.w, sp: w.sp, t: w.t, m: m(w.m),
    fl: w.fl, fr: w.fr,
    glL: r(w.glL), shL: r(w.shL),
  })),
}));
fs.mkdirSync(path.dirname(outFile), { recursive: true });
fs.writeFileSync(outFile, JSON.stringify({ case: caseName, mode, size: metrics.size, dt: metrics.dt, trace, curve }));
console.log('wrote', outFile, (fs.statSync(outFile).size / 1024).toFixed(0) + ' KB');
