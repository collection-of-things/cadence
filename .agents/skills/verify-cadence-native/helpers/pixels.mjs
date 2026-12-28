/** Reads the PNGs that `snap` writes, and compares two of them. */

import { readFileSync } from "node:fs";
import { inflateSync } from "node:zlib";

const CHANNELS = { 2: 3, 6: 4 };

export function readPng(path) {
  const file = readFileSync(path);
  let [width, height, channels] = [0, 0, 0];
  const data = [];
  for (let at = 8; at < file.length; ) {
    const length = file.readUInt32BE(at);
    const kind = file.toString("latin1", at + 4, at + 8);
    const body = file.subarray(at + 8, at + 8 + length);
    if (kind === "IHDR") {
      [width, height] = [body.readUInt32BE(0), body.readUInt32BE(4)];
      channels = CHANNELS[body[9]];
      if (body[8] !== 8 || !channels || body[12]) throw new Error(`${path}: only plain 8-bit colour is read`);
    } else if (kind === "IDAT") data.push(body);
    at += length + 12;
  }
  const raw = inflateSync(Buffer.concat(data));
  const row = width * channels;
  const pixels = new Uint8Array(row * height);
  for (let y = 0; y < height; y += 1) {
    const filter = raw[y * (row + 1)];
    for (let x = 0; x < row; x += 1) {
      const left = x >= channels ? pixels[y * row + x - channels] : 0;
      const up = y ? pixels[(y - 1) * row + x] : 0;
      const corner = y && x >= channels ? pixels[(y - 1) * row + x - channels] : 0;
      const nearest = () => {
        const [a, b, c] = [Math.abs(up - corner), Math.abs(left - corner), Math.abs(left + up - 2 * corner)];
        return a <= b && a <= c ? left : b <= c ? up : corner;
      };
      const guess = [0, left, up, (left + up) >> 1][filter] ?? nearest();
      pixels[y * row + x] = raw[y * (row + 1) + 1 + x] + guess;
    }
  }
  return { width, height, channels, pixels, at: (x, y) => pixels.subarray((y * width + x) * channels, (y * width + x) * channels + 3) };
}

/** The share of a part of two pictures that differs by more than `levels`, and the rows it lies in. */
export function differing(a, b, [x, y, w, h] = [0, 0, a.width, a.height], levels = 6) {
  if (a.width !== b.width || a.height !== b.height) return { share: 1, rows: null };
  let [count, first, last] = [0, Infinity, -1];
  for (let py = y; py < y + h; py += 1) {
    for (let px = x; px < x + w; px += 1) {
      const [one, two] = [a.at(px, py), b.at(px, py)];
      if (one.every((level, i) => Math.abs(level - two[i]) <= levels)) continue;
      count += 1;
      first = Math.min(first, py);
      last = py;
    }
  }
  return { share: count / (w * h), rows: count ? [first, last] : null };
}

const linear = (level) => (level <= 10.31 ? level / 255 / 12.92 : ((level / 255 + 0.055) / 1.055) ** 2.4);
const luminance = ([r, g, b]) => 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);

/**
 * How well each text of the page is told from what is really behind it in the picture. The ground is
 * read from the rows at the very top and foot of a line, which letters leave free. `elements` are the
 * tree's, in points of a window `width` wide. Returns `{text, size, ratio, path}`, worst first.
 */
export function contrasts(png, elements, width) {
  const scale = png.width / width;
  const found = [];
  for (const { text, color, rect: [x, y, , h], textSize, textStyle, opacity, layerOpacity, path } of elements) {
    if (!text?.trim() || !color || !textSize || opacity * (layerOpacity ?? 1) < 0.99) continue;
    const [left, right] = [x, x + textSize[0]].map((v) => Math.round(v * scale));
    const rows = [y * scale, (y + h) * scale - 1].map(Math.round);
    if (left < 0 || right > png.width || rows[0] < 0 || rows[1] >= png.height || right - left < 4) continue;
    const ground = rows.flatMap((row) => Array.from({ length: right - left }, (_, i) => png.at(left + i, row)));
    ground.sort((a, b) => luminance(a) - luminance(b));
    // Commas and tall letters may reach into these rows, so not the very brightest.
    const under = ground[Math.floor(ground.length * 0.6)];
    const [r, g, b, a] = [1, 3, 5, 7].map((at) => Number.parseInt(color.slice(at, at + 2) || "ff", 16));
    const ink = [r, g, b].map((level, i) => (level * a + under[i] * (255 - a)) / 255);
    const [hi, lo] = [luminance(ink), luminance(under)].sort((m, n) => n - m);
    found.push({ text, size: textStyle.size, weight: textStyle.weight, ratio: (hi + 0.05) / (lo + 0.05), under: [...under], path });
  }
  return found.sort((a, b) => a.ratio - b.ratio);
}

/** The share of a part of the picture that has a colour, however dark, and is neither black nor grey. */
export function colourful(png, [x, y, w, h]) {
  let count = 0;
  for (let py = y; py < y + h; py += 1) {
    for (let px = x; px < x + w; px += 1) {
      const level = png.at(px, py);
      if (Math.max(...level) - Math.min(...level) > 6) count += 1;
    }
  }
  return count / (w * h);
}

/** The light in the middle one of all the pixels in a part of the picture, 0 to 1. */
export function typical(png, [x, y, w, h]) {
  const all = [];
  for (let py = y; py < y + h; py += 2) for (let px = x; px < x + w; px += 2) all.push(luminance(png.at(px, py)));
  return all.sort((a, b) => a - b)[all.length >> 1];
}
