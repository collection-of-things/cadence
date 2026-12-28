// node expose.mjs   makes light-<room>.webp (1024) and small-<room>.webp (256).
// One lamp, one piece of glass, one sheet of black paper, one long exposure. Nothing here draws a line.
import { Worker, isMainThread, parentPort, workerData } from 'worker_threads';
import fs from 'fs';
import path from 'path';
import { meter, expose, develop, ROOMS } from './bench.mjs';

// The glass: a thin bent sheet with one long dent in its back. Found on contact sheets, not calculated.
const glass = {
  front: { c: [0, 0, -0.040288, 0.008457, -0.041791, -0.047758, -0.073408, 0.017851, -0.023418, 0, 0, 0] },
  back: {
    c: [0, 0, -0.085249, -0.039758, 0.086327, 0.109115, 0.032089, 0.036403, 0.05323, 0, 0, 0],
    g: [[0.252196, -0.456811, 0.473105, 0.422683, 0.738426, 0.715493]],
  },
  th: 0.4, n: 1.52, disp: 0.034,
  ap: { rx: 1, ry: 1, soft: 0.68 },
};
const lamp = { ax: 0.473358, ay: 0.053236, w: 0.0035 };       // 27 degrees off to the side, half a degree wide
const paper = { d: 3.573099, tx: 0.838522, ty: -0.352928 };  // turned well away, so the light rakes across it
const roll = 3.1521;
const P = { ...glass, lamp, paper };
const RAYS = Number(process.argv[2] ?? 240e6);

const camera = (zoom = 1.04, dx = 0, dy = 0) => { const c = meter(P, zoom, roll); return { ...c, cx: c.cx + dx * c.h, cy: c.cy + dy * c.h }; };

if (isMainThread && process.argv[1].endsWith('expose.mjs')) {
  const { createCanvas } = await import('../kit/canvas.mjs');
  const here = path.dirname(new URL(import.meta.url).pathname), cores = 9;
  const shot = (S, cam, p, rays) => Promise.all(Array.from({ length: cores }, (_, i) => new Promise((ok, no) =>
    new Worker(new URL(import.meta.url), { workerData: { p, cam, S, N: rays / cores, seed: 11 + i } }).on('message', ok).on('error', no))))
    .then(parts => parts.reduce((a, b) => { for (let i = 0; i < a.length; i++) a[i] += b[i]; return a; }));
  const print = (buf, S, name, o) => {
    for (const room of Object.keys(ROOMS)) {
      const c = createCanvas(S, S), g = c.getContext('2d'), im = g.createImageData(S, S);
      develop(buf, S, { room, ...o }, im.data);
      g.putImageData(im, 0, 0);
      fs.writeFileSync(path.join(here, `${name}-${room}.webp`), c.toBuffer('image/webp', 96));
    }
  };
  const big = await shot(1024, camera(1.0, 0.12, 0.08), P, RAYS);
  const small = await shot(256, camera(0.98, 0.13, 0.075), { ...P, lamp: { ...lamp, w: 0.006 } }, RAYS / 20);
  print(big, 1024, 'light', { ev: 1.12, grain: 0.04 });
  print(small, 256, 'small', { ev: 1.75, grain: 0 });
  if (process.env.NEGATIVE) fs.writeFileSync(process.env.NEGATIVE, Buffer.from(big.buffer));
} else if (!isMainThread && workerData?.p) {
  const { p, cam, S, N, seed } = workerData;
  const b = expose(p, cam, S, N, seed);
  parentPort.postMessage(b, [b.buffer]);
}
