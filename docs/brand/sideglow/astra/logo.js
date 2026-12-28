// Still Singing
// An eye shut, a beak wide open and a throat still full of the last song.
// Everything below uses four tools. Distances are in a 1000-unit square.
export const name = 'Still Singing';
export const rooms = true;

const { abs, sqrt, sin, cos, atan2, exp, max, min, floor, PI } = Math;
const clamp = x => max(0, min(x, 1));
const mix = (x, y, t) => x + t * (y - x);
const bell = x => exp(-x * x);

function ease(a, b, x) {
  const t = clamp((x - a) / (b - a));
  return t * t * (3 - 2 * t);
}

function split(b, t) {
  // de Casteljau. Keep the left piece for a perfect join at the tail.
  const a = b.slice(0, 2);
  while (b.length > 2) {
    b = b.slice(0, -2).map((x, i) => mix(x, b[i + 2], t));
    a.push(b[0], b[1]);
  }
  return a;
}

// 1. Shears. The crown and nape run together. The break under the shorter
// bill is the beginning of the very full curve of the throat.
function forms(px) {
  const small = clamp((60 - px) / 44);
  const back = [[40, 820], [250, 640, 130 - 25 * small, 440, 270 - 15 * small, 310 - 22 * small], [340, 220 - 26 * small, 540, 220 - 24 * small]];
  const breast = [[730, 420], [900 + 44 * small, 620, 720 + 11 * small, 860, 520, 910], [320, 960, 40, 820]];
  const tail = split([40, 820, 320, 960, 520, 910], .35);
  const lower = split([520, 910, 320, 960, 40, 820], .65);
  const bill = [
    [610, 90 - 17 * small, 740 + 40 * small, 20 + 12 * small],
    [700 + 43 * small, 180, 550 - 20 * small, 390 + 26 * small],
    [708, 335, 870 + 41 * small, 280 - 42 * small],
    [800, 370 + 20 * small, 730, 420]
  ];
  const gape = [[600, 450, 470, 510], [490, 330, 540, 220 - 24 * small]];
  const lid = [
    [270 - 22 * small, 417 - 25 * small],
    [330, 456 - 30 * small, 405, 445 - 29 * small, 465 + 11 * small, 389 - 19 * small],
    [419 + 25 * small, 477 + 73 * small, 329, 486 + 67 * small, 270 - 22 * small, 417 - 25 * small]
  ];
  return {
    mantle: [...back, [516, 329, 501, 350, 501, 425], [471, 565, 499, 872, ...tail.slice(-2)], [tail[2], tail[3], 40, 820]],
    bird: [...back, ...bill, ...breast.slice(1)],
    breast: [...breast.slice(0, 2), lower.slice(2), [420, 847, 358, 545, 518, 360], [491, 443, 478, 491], [606, 438, 730, 420]],
    beak: [[540, 220 - 24 * small], ...bill, ...gape], lid,
    round: [...back, [496, 372, 524, 453, 730, 420], ...breast.slice(1)]
  };
}

function path(g, curves) {
  for (const a of curves) {
    if (a.length === 2) g.moveTo(...a);
    else if (a.length === 4) g.quadraticCurveTo(...a);
    else g.bezierCurveTo(...a);
  }
  g.closePath();
}

function draw(g, curves, color, hole) {
  g.beginPath();
  path(g, curves);
  if (hole) path(g, hole);
  g.fillStyle = color;
  g.fill('evenodd');
}

// The dark back disappears into the tile. Shift the bright chest towards
// the centre there, and give the flat silhouette a little extra breadth.
function frame(g, S, z, flat = false) {
  g.save();
  g.translate(S * .5, S * .5);
  g.scale(S * z / 1000 * (flat ? 1.063 + .015 * ease(48, 16, S) : 1), S * z / 1000);
  g.translate(flat ? -458 : -521 + ((z - .912) * 560), -475);
}

export function mono(g, S, o) {
  const f = forms(o.px);
  frame(g, S, 1, true);
  draw(g, f.bird, o.ink, f.lid);
  g.restore();
}

export function mark(g, S, o) {
  const f = forms(o.px);
  frame(g, S, 1, true);
  draw(g, f.mantle, o.light[0], f.lid);
  draw(g, f.breast, o.light[1]);
  draw(g, f.beak, o.light[2]);
  g.restore();
}

// 2. A lamp high on the right. Measure the silhouette along rays from
// the breastbone, then lift the surface into a dome under that outline.
// All the light and shade go onto one exposure scale before adding colour.
function outline(round) {
  const table = new Float32Array(4096);
  let prev = round[0];
  for (const arc of round.slice(1)) {
    const b = prev.concat(arc);
    for (let i = 0; i <= 6000; i++) {
      const [x, y] = split(b, i / 6000).slice(-2);
      const dx = x - 475, dy = y - 575;
      table[2048 + atan2(dy, dx) * (2048 / PI) & 4095] = sqrt(dx * dx + dy * dy);
    }
    prev = arc.slice(-2);
  }
  return table;
}

// Sample displacement perpendicular to an axis (u, v). Both the bill
// and individual feathers are drawn in their own local coordinates.
function crossSection(curves, x, y, u, v) {
  const table = new Float32Array(1024);
  let last = curves[0];
  let end = 0;
  for (const segment of curves.slice(1)) {
    const points = last.concat(segment);
    for (let i = 0; i <= 2000; i++) {
      const point = split(points, i / 2000);
      const dx = point.at(-2) - x, dy = point.at(-1) - y;
      end = Math.round(dx * u + dy * v);
      table[end] = u * dy - v * dx;
    }
    last = segment.slice(-2);
  }
  return d => {
    if (d <= 0) return table[0];
    if (d >= end) return table[end];
    const index = floor(d);
    return mix(table[index], table[index + 1], d - index);
  };
}

const f0 = forms(256);
const radius = outline(f0.round);
const bone = (...segments) => crossSection([[470, 510], ...segments], 470, 510, .707, -.707);
const top = bone([490, 330, 540, 220], f0.beak[1]);
const innerTop = bone([492, 432, 550, 390], [700, 180, 740, 20]);
const innerBottom = bone([544, 439, 550, 390], f0.beak[3]);
const bottom = bone([600, 450, 730, 420], [800, 370, 870, 280]);

function light(x, y, r, s, h) {
  const u = (x - 475) / r, v = (y - 575) / r;
  const z = sqrt(max(0, 1 - u * u - v * v));
  const key = .87 * u + .149 * z - .05 * v;
  const under = h - bottom(s);
  const jaw = bell((under - 6) / 40) * ease(-34, 30, s) * ease(265, 185, s);
  const crown = bell((x - 491) / 153) * bell((y - 209) / 89);
  const cheek = bell((x - 432) / 197) * bell((y - 386) / 194);
  const chin = ease(271, 559, y) * ease(-117, 112, h);
  const face = .49 * cheek + .255 * crown
    + .42 * crown * bell(4 * z) + .098 * bell(z * 2.1) * bell((x - 217) / 106) * bell((y - 338) / 131);
  const bib = .617 * ease(-.45, .98, key) + .284 * bell(z * 2.09) * ease(.35, .99, u)
    + .174 * bell((x - 667) / 161) * bell((y - 545) / 163) - .412 * jaw;
  return mix(face, bib, chin) * ease(109, 412, x + .62 * (818 - y) * ease(790, 388, y));
}

// On the bill, s is distance from the hinge, h is height across the gap.
// The patch inside lights the edges of both jaws.
function bill(s, h) {
  const d = innerTop(s) - h;
  const b = h - innerBottom(s);
  const along = clamp((h - top(s)) / max(1, innerTop(s) - top(s)));
  const across = clamp((h - innerBottom(s)) / max(1, bottom(s) - innerBottom(s)));
  const inside = .872 + .248 * bell((s - 62 + h * .09) / 61) - .71 * ease(70, 139, s - h * .16);
  const lit = ease(90, 535, s);
  const upper = .043 + .47 * lit + .345 * along + .381 * bell(d / 22) + .162 * bell((h - top(s)) / 9) + .18 * bell(s / 126);
  const lower = .349 + .321 * ease(80, 327, s) + .493 * bell(b / 46) - .224 * ease(.52, 1, across);
  return mix(mix(inside, upper, ease(-2, 3, d)), lower, ease(-3, 2, b)) + .014 * sin((along + across) * 32 + s * .01) + .004 * cos((along + across) * 71 - s * .01);
}

function seed() {
  let n = 125419;
  return () => {
    n ^= n << 13;
    n ^= n >>> 17;
    n ^= n << 5;
    return (n >>> 0) / 4294967296;
  };
}

// 3. A comb. Cut a broad furrow along a curved shaft, then pick out
// individual barbs where the light rakes across the breast and crown.
function comb(S, step) {
  const paint = new Float32Array(S * S);
  const rand = seed();
  function quill(b, width, strength, fine = false) {
    const [x, y] = b;
    const vx = b[6] - x, vy = b[7] - y;
    const L = sqrt(vx * vx + vy * vy);
    const u = vx / L, v = vy / L;
    const rail = crossSection([b.slice(0, 2), b.slice(2)], x, y, u, v);
    const x0 = max(0, floor((min(x, b[2], b[4], b[6]) - width - 521) / step + S * .5));
    const x1 = min(S, Math.ceil((max(x, b[2], b[4], b[6]) + width - 521) / step + S * .5));
    const y0 = max(0, floor((min(y, b[3], b[5], b[7]) - width - 475) / step + S * .5));
    const y1 = min(S, Math.ceil((max(y, b[3], b[5], b[7]) + width - 475) / step + S * .5));
    const phase = rand() * PI;
    for (let j = y0; j < y1; j++) for (let i = x0; i < x1; i++) {
      const dx = 521 + (i + .5 - S * .5) * step - x, dy = 475 + (j + .5 - S * .5) * step - y;
      const d = dx * u + dy * v;
      if (d <= 0 || d >= L) continue;
      const t = d / L;
      const swell = sin(t * PI);
      const edge = width * (.63 + .64 * t) * swell ** .75;
      const h = dy * u - dx * v - rail(d);
      if (abs(h) > edge + step) continue;
      const z = h / max(1, edge);
      const z0 = z + .08 * sin(t * 9 + phase) * t;
      const bands = sin(17 * z0 + phase + 6 * t) + .74 * cos(z0 * 24 - phase + t * 4) + .5 * sin(z0 * 35 + phase * .3 - 6 * t);
      const ridge = .82 * bell((z0 + .31) / .26) + .34 * bell((z0 + .5) / .062);
      const side = ridge - .53 * bell((z0 - .19) / .63);
      const light = fine ? bell(z * 1.47) : side + .13 * bands * bell(z * 1.49);
      paint[j * S + i] += strength * light * swell ** .7 * ease(edge + step, edge - step, abs(h));
    }
  }
  // From the crown back towards the nape
  quill([535, 237, 449, 210, 316, 241, 220, 389], 30, .24);
  quill([503, 250, 427, 220, 338, 243, 228, 360], 13, .16, true);
  quill([496, 271, 368, 241, 273, 319, 207, 433], 33, .13);

  // Below the eye
  quill([468, 418, 412, 477, 327, 465, 247, 438], 18, .088, true);

  // Across the throat
  quill([484, 481, 416, 596, 317, 665, 187, 697], 69, .123);
  quill([503, 507, 474, 604, 315, 755, 179, 744], 60, .188);
  quill([529, 488, 502, 615, 378, 798, 202, 819], 43, .135, true);
  quill([555, 468, 500, 650, 505, 764, 265, 880], 104, .19);

  quill([586, 449, 618, 651, 549, 844, 360, 919], 59, .173);
  quill([610, 419, 691, 571, 668, 745, 512, 884], 46, .19);
  quill([615, 435, 713, 564, 687, 755, 575, 801], 13, .072, true);
  quill([641, 412, 717, 513, 786, 706, 562, 861], 66, .123);
  quill([681, 424, 778, 539, 789, 679, 636, 839], 23, .167);
  quill([706, 405, 811, 544, 757, 715, 721, 752], 16, .098);
  const tips = new Float32Array(S * S);
  // Run the comb along the shaft. Lift it on the outer edge.
  function plume(curve, width, power, spacing, overhang = false) {
    const variation = seed();
    const profile = [];
    for (let i = 0; i <= 360; i++) {
      profile.push(split(curve, i / 360).slice(-2));
    }
    function at(t, h) {
      const i = min(359, max(0, floor(t * 360)));
      const [x, y] = profile[i], [x1, y1] = profile[i + 1];
      const f = t * 360 - i;
      const u = x1 - x, v = y1 - y;
      const k = width * h / sqrt(u * u + v * v);
      return [x + u * f - v * k, y + v * f + u * k];
    }
    function hair(t, z, s, r, shine) {
      const side = sin(PI * clamp(t + .1));
      const curl = (rand() - .5) * .21;
      const len = max(5, Math.floor((s * 442 + width * .7) / step));
      for (let m = 0; m < len; m++) {
        const f = m / len;
        const h = z * (.16 + .85 * f ** .67 + curl * f * (1 - f)) * (.47 + .63 * side);
        const [x, y] = at(t + s * f, h);
        const X = (x - 521) / step + S * .5 - .5, Y = (y - 475) / step + S * .5 - .5;
        const radius = max(1, r * (1 - f * .45) / step);
        const opacity = sin(f * PI) ** .73 * min(1, r / step);
        for (let j = Math.ceil(Y - radius); j <= Y + radius; j++) for (let i = Math.ceil(X - radius); i <= X + radius; i++) {
          const w = 1 - ((j - Y) ** 2 + (i - X) ** 2) / (radius * radius);
          if (w <= 0 || i < 0 || i >= S || j < 0 || j >= S) continue;
          const k = j * S + i, a = w * opacity;
          paint[k] += a * (shine - .33 * paint[k]);
          if (overhang) tips[k] += a * .28 * (1 - tips[k]);
        }
      }
    }
    for (let sign of [-1, 1]) for (let i = 0; i < spacing; i++) {
      const t = (i + rand()) * .75 / spacing;
      const z = sign * (.57 + rand() * .65);
      const s = min(1 - t, (.11 + rand() * .28) * (1.17 - .43 * t));
      const r = .43 + rand() * .98;
      const shine = power * (rand() - .37) * (.51 + variation() * .85);
      for (let j = 0; j < 5; j++)
        hair(t + j * .004, z * (.78 + .31 * rand()), s * (.8 + .21 * rand()), r * (.48 + .72 * rand()), shine * (.62 + .55 * rand()));
    }
  }
  plume([536, 232, 423, 218, 329, 257, 248, 356], 17, .205, 40, true);
  plume([508, 516, 467, 607, 339, 707, 174, 737], 36, .102, 15);
  plume([539, 507, 513, 628, 477, 752, 285, 877], 42, .13, 27);
  plume([624, 452, 692, 583, 640, 795, 475, 898], 46, .115, 40);
  plume([596, 443, 642, 501, 630, 576, 624, 647], 29, .103, 36);
  plume([496, 489, 420, 578, 351, 605, 308, 637], 20, .056, 17);
  plume([703, 427, 773, 535, 748, 649, 663, 789], 33, .162, 74, true);
  plume(split([720, 420, 891, 620, 716, 824, 520, 904], .675), 23, .14, 103, true);
  return { paint, tips };
}

// 4. Film. Mix the room colours in linear light. A little light scatters
// from the open mouth and the throat. Focus stays on the bill.
function palette(o) {
  const decode = s => s.slice(1).match(/../g).map(i => {
    const v = parseInt(i, 16) / 255;
    return v < .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4;
  });
  const encode = x => 255 * (x < .0031308 ? 12.92 * x : 1.055 * x ** (1 / 2.4) - .055);
  const [a, b, c] = o.light.map(decode);
  const base = decode(o.ground);
  const dark = { ember: '#87001c', stereo: '#30118e', grove: '#005355' }[o.room];
  const hot = decode({ ember: '#ff501d', stereo: '#576aff', grove: '#29bd73' }[o.room]);
  const sunny = decode({ ember: '#ffc449', stereo: '#61d7ff', grove: '#b8fb77' }[o.room]);
  const tint = decode({ ember: '#300016', stereo: '#180c52', grove: '#062234' }[o.room]);
  const stops = [
    [0, base], [.119, tint], [.25, decode(dark)], [.43, a], [.58, hot],
    [.72, b], [.85, sunny], [.985, c], [1.16, [1, 1, 1]]
  ];
  const ramp = new Float32Array(3 * 4096);
  let next = 1;
  for (let i = 0; i < 4096; i++) {
    const v = i / 3300;
    if (v > stops[next][0] && next + 1 < stops.length) next++;
    const [l, lo] = stops[next - 1], [h, hi] = stops[next];
    for (let j = 0; j < 3; j++) ramp[3 * i + j] = encode(mix(lo[j], hi[j], clamp((v - l) / (h - l))));
  }
  return ramp;
}

function diffuse(a, S, r) {
  const b = new Float32Array(a.length);
  const scan = (input, output) => {
    for (let j = 0; j < S; j++) {
      const row = j * S;
      let sum = 0;
      for (let i = 0; i < r; i++) sum += input[row + i];
      for (let i = 0; i < S; i++) {
        if (i + r < S) sum += input[row + i + r];
        if (i > r) sum -= input[row + i - 1 - r];
        output[j + S * i] = sum / (2 * r + 1);
      }
    }
  };
  scan(a, b);
  scan(b, a);
}

function develop(g, S, step, o, values) {
  const ramp = palette(o);
  const photo = g.createImageData(S, S), data = photo.data;
  const noise = seed();
  const { px } = o;
  const focus = S >= 200;
  const out = focus ? values.slice() : null;
  const scatter = focus ? new Float32Array(values.length) : null;
  if (focus) {
    for (let k = 0; k < values.length; k++) {
      const x = 521 + (k % S + .5 - S * .5) * step, y = 475 + ((k / S | 0) + .5 - S * .5) * step;
      const peak = bell((x - 773) / 128) * bell((y - 532) / 157) + 1.25 * bell((x - 507) / 60) * bell((y - 450) / 86);
      scatter[k] = peak * ease(.65, 1.04, values[k]);
    }
    for (let i = 0; i < 3; i++) {
      diffuse(out, S, max(1, Math.round(3.6 / step)));
      diffuse(scatter, S, max(1, Math.round(34 / step)));
    }
  }
  for (let k = 0; k < values.length; k++) {
    let v = values[k];
    if (focus) {
      const x = 521 + (k % S + .5 - S * .5) * step, y = 475 + ((k / S | 0) + .5 - S * .5) * step;
      const soft = .53 * bell((x - 613) / 245) * bell((y - 876) / 146)
        + .62 * bell((x - 201) / 153) * bell((y - 418) / 212)
        + .31 * bell((x - 854) / 94) * bell((y - 510) / 117);
      v = mix(v, out[k], soft * ease(160, 600, px)) + .26 * scatter[k] * (1 - .82 * ease(.05, 1.03, v));
    }
    const index = min(4095, max(0, floor(3300 * v))) * 3;
    const grit = (noise() + noise() - 1) * (4 * ease(0, .275, v)) * ease(48, 430, px);
    for (let c = 0; c < 3; c++) data[4 * k + c] = ramp[index + c] + grit;
    data[k * 4 + 3] = 255;
  }
  g.putImageData(photo, 0, 0);
}

export function tile(g, S, o) {
  const { px } = o;
  // In a 16-pixel Dock icon the drawable tile is 14 pixels wide.
  // Each digit sets the exposure of one pixel, with A for the hottest.
  if (S === 14) {
    const dots = [
      '          3   ',
      '        273   ',
      '       178    ',
      '    134692    ',
      '   24558   64 ',
      '  245 69 898  ',
      '  34  8A973   ',
      '  244544688   ',
      '  234456798   ',
      '  233456786   ',
      ' 2223455672   ',
      '1222344563    ',
      '  1223331     ',
      '              '
    ];
    const shades = [0, .094, .199, .304, .424, .508, .637, .77, .868, .958, 1.08];
    const exposure = Array.from(dots.join(''), x => x === ' ' ? 0 : shades[parseInt(x, 16)]);
    return develop(g, S, 1, o, exposure);
  }

  const f = forms(px);
  const sc = .912 + .069 * clamp((106 - px) / 90);
  const step = 1000 / (S * sc);
  const mask = curves => {
    g.clearRect(0, 0, S, S);
    frame(g, S, sc);
    draw(g, curves, 'white');
    g.restore();
    return g.getImageData(0, 0, S, S).data;
  };

  const body = mask(f.round), beak = mask(f.beak), eye = mask(f.lid);
  const values = new Float32Array(S * S);
  const small = ease(224, 16, px);
  const { paint, tips } = S > 86 && px >= 106 ? comb(S, step) : {};
  for (let j = 0; j < S; j++) for (let i = 0; i < S; i++) {
    const k = j * S + i, a = k * 4 + 3;
    const x = 521 - (sc - .912) * 560 + (i + .5 - S * .5) * step, y = 475 + (j + .5 - S * .5) * step;
    const r = radius[2048 + atan2(y - 575, x - 475) * (2048 / PI) & 4095];
    const s = (x - 470) * .707 - (y - 510) * .707, h = (x - 470) * .707 + (y - 510) * .707;
    let v = 0;
    const cover = body[a] / 255;
    const fringe = tips ? tips[k] : 0;
    if (cover || fringe) {
      const lift = .136 + .11 * ease(530, 315, x) - .13 * bell((x - 418) / 150) * bell((y - 339) / 104);
      v = (light(x, y, r, s, h) + lift * small) * mix(cover, 1, fringe);
    }
    if (paint) v += paint[k] * ease(.00, .217, v);
    if (beak[a]) {
      const glow = mix(bill(s, h), 1.085, ease(72, 25, px));
      v = mix(v, glow, (beak[a] / 255) ** mix(.7, 1, ease(16, 48, px)));
    }
    v *= 1 - (eye[a] / 255) ** mix(.57, 1, ease(16, 60, px));
    values[k] = v;
  }
  develop(g, S, step, o, values);
}
