// node drawn/dance/draw.mjs [outDir] [only]
import fs from 'fs';
import path from 'path';
import { dancer } from './body.js';
import { rng, knife, fillLoops, gouge, block, press } from './print.js';

const here = path.dirname(new URL(import.meta.url).pathname), dir = process.argv[2] ?? here, only = process.argv[3];

// All the weight on one leg, the hip shoved out over it with a hand on it, shoulders tipped the other way,
// one arm flung up, the free foot crossing in front.
const pose = {
  hip: [-46, -296], rump: 212, waist: [36, -390], w: 172, chest: [48, -488], cw: 170, neck: [62, -574], tip: 18, roll: 14,
  knee: [-44, -152], knee2: [190, -250], foot2: [84, -118],
  left: [[-136, -566], [-222, -704]], right: [[214, -424], [344, -396]],
  head: { x: 88, y: -644, a: -20, s: 1.08, flip: 1, ears: [[-80, 0.92, 14], [-140, 1.02, -96]] },
};
const donkey = {
  limbs: [
    [[182, 800, 86], [240, 806, 80], [294, 798, 94]],
    [[178, 790, 64], [146, 736, 52], [130, 700, 58]],
    [[130, 702, 60], [96, 732, 48], [76, 756, 46]],
  ],
  polys: [
    [[116, 692], [90, 636], [94, 570], [124, 602], [140, 690]],
    [[136, 694], [142, 632], [176, 568], [186, 630], [164, 706]],
    [[144, 812], [182, 812], [174, 900], [148, 900]], [[196, 820], [218, 820], [213, 892], [196, 892]],
    [[260, 816], [286, 816], [281, 892], [262, 892]], [[298, 800], [340, 786], [334, 840], [332, 902], [306, 902]],
  ],
};
const grow = (p, f) => ({ limbs: p.limbs.map((l) => l.map(([x, y, w]) => [x, y, w + f])), polys: p.polys });
const outline = (g, loops, w) => { g.lineWidth = w; g.lineJoin = 'bevel'; g.beginPath(); for (const l of loops) { l.forEach(([x, y], i) => (i ? g.lineTo(x, y) : g.moveTo(x, y))); g.closePath(); } g.stroke(); };
const shape = (g, p) => { g.beginPath(); p.forEach(([x, y], i) => (i ? g.lineTo(x, y) : g.moveTo(x, y))); g.closePath(); g.fill(); };

const LIGHT = [-60, 1010], ray = (a, d) => [LIGHT[0] + Math.cos(a) * d, LIGHT[1] + Math.sin(a) * d];
function plate(N, o) {
  const r = rng(o.seed), body = knife(dancer(pose, o.place, o.fat), o.tol);
  const don = knife(grow(donkey, o.fat), o.tol * 0.7).map((l) => l.map(([x, y]) => [330 + o.dx + (x - 330) * o.big, 902 + (y - 902) * o.big]));
  // The far side of `edge` stays standing. Then a few long pushes of the big gouge, always away from the light.
  const ground = (edge, cuts) => {
    const b = block(N);
    b.cut((g) => {
      shape(g, [LIGHT, ...edge.map(([a, d]) => ray(a, d * o.far))]);
      for (const [a, d, len, w] of cuts) gouge(g, ...ray(a, d), a + (r() - 0.5) * 0.03, len, w * o.tool, r, (r() - 0.5) * 0.08, 0.9);
    });
    return b;
  };
  const orange = block(N), red = ground(o.red, o.redCuts), deep = ground(o.deep, o.deepCuts), key = ground(o.black, o.blackCuts);
  orange.cut((g) => { fillLoops(g, don); for (const [x, y, a, l, w] of o.sparks) gouge(g, x, y, a, l, w, r, 0.04); });
  for (const b of [red, deep]) b.cut((g) => fillLoops(g, don));
  const k = key.g; k.fillStyle = '#000';
  fillLoops(k, body);
  shape(k, [[142, 899], [220, 893], [334, 888], [388, 900], [326, 924], [228, 916]].map(([x, y]) => [x + o.dx, y]));
  key.cut((g) => {
    if (o.clear) { g.save(); g.beginPath(); g.rect(0, 0, 1024, 850); g.clip(); outline(g, don, o.clear); g.restore(); }
    fillLoops(g, don);
    if (o.slip) gouge(g, ...o.slip, r, -0.22);
  });
  // Donkey: an eye that is nearly shut, a nostril, the dark side of him.
  k.fillStyle = '#000';
  for (const p of o.marks) shape(k, p);
  return press(N, '#fff2ce', [
    { block: orange, ink: '#ff862c', edge: '#f26a1c', load: 0.92, off: [5, -4, 0.15] },
    { block: red, ink: '#f7283f', edge: '#d81a3c', load: 0.9, off: [-9, 7, -0.3] },
    { block: deep, ink: '#7d0719', edge: '#5a0413', load: 0.92, off: [7, 5, 0.25] },
    { block: key, ink: '#050506', edge: '#050506', load: 0.97, off: [0, 0, 0] },
  ], { seed: o.seed });
}
const marks = [
  [[104, 706], [126, 698], [130, 707], [108, 715]], [[62, 750], [78, 744], [80, 758], [68, 764]],
  [[236, 846], [292, 834], [340, 796], [336, 836], [290, 850]],
  [[158, 680], [177, 616], [178, 638], [166, 696]],
];
// [angle, distance from the light]: the edges are cut in a few straight goes.
const red = [[-1.75, 640], [-1.5, 650], [-1.3, 690], [-1.05, 730], [-0.8, 760], [-0.55, 740], [-0.3, 700], [-0.1, 690], [0.3, 680]];
const deep = [[-1.75, 1010], [-1.35, 1010], [-1.15, 1070], [-1, 1150], [-0.86, 1190], [-0.74, 1180], [-0.6, 1090], [-0.45, 990], [-0.3, 910], [-0.12, 860], [0.3, 840]];
const black = [[-1.75, 1240], [-1.2, 1240], [-1.05, 1290], [-0.92, 1370], [-0.78, 1390], [-0.64, 1310], [-0.48, 1190], [-0.3, 1090], [-0.12, 1040], [0.3, 1010]];
// Each push starts well inside the light, so it is widest where it breaks the edge and dies out in the dark.
const redCuts = [[-1.42, 430, 430, 84], [-0.4, 520, 390, 92], [-0.2, 460, 420, 104], [-0.04, 520, 300, 70]];
const deepCuts = [[-0.56, 700, 470, 50], [-0.3, 640, 420, 64], [-0.13, 640, 330, 44]];
const blackCuts = [[-0.66, 1000, 360, 40], [-0.36, 860, 300, 46]];
const cuts = { red, deep, black, redCuts, deepCuts, blackCuts };
const place = { x: 384, y: 902, s: 0.99, a: 3 };
const art = {
  large: [2048, { ...cuts, seed: 11, tol: 3, fat: 0, place, dx: 0, big: 1, tool: 1, far: 1, sparks: [[-30, 868, -0.16, 150, 34], [-20, 934, -0.12, 190, 40]], slip: [628, 636, 2.93, 190, 20], marks }],
  small: [512, { ...cuts, seed: 11, tol: 4.5, fat: 4, place: { ...place, x: 440 }, dx: 50, big: 1.2, clear: 40, tool: 1.3, far: 1.03, redCuts: redCuts.slice(0, 3), deepCuts: deepCuts.slice(-1), blackCuts: blackCuts.slice(-1), sparks: [], slip: [684, 636, 2.93, 190, 26], marks: [] }],
  tiny: [256, { ...cuts, seed: 11, tol: 7, fat: 10, place: { ...place, x: 476, s: 0.95 }, dx: 88, big: 1.34, clear: 56, tool: 1.6, far: 1.07, redCuts: [redCuts[2]], deepCuts: [], blackCuts: [], sparks: [], marks: [] }],
};
for (const [name, [N, o]] of Object.entries(art)) if (!only || only === name) fs.writeFileSync(path.join(dir, name + '.png'), plate(N, o).toBuffer('image/png'));
