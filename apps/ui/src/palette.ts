import { useEffect, useState } from 'react';

import { fromHsl, toHsl, type Rgb } from './color';

export type { Rgb } from './color';

export const DEFAULT_PALETTE: Rgb[] = [
  [72, 88, 150],
  [38, 44, 78],
  [18, 20, 34],
];

const cache = new Map<string, Promise<Rgb[] | null>>();

/**
 * Extract up to three representative hues for the artwork theme.
 * Returns null when the image cannot be sampled (tainted, missing, decode fail).
 */
export function extractPalette(url: string): Promise<Rgb[] | null> {
  let p = cache.get(url);
  if (!p) {
    p = sample(url).catch(() => null);
    cache.set(url, p);
  }
  return p;
}

/** The palette of a cover, or the default until it is sampled or when there is no cover. */
export function useArtworkPalette(url: string | undefined): Rgb[] {
  const [palette, setPalette] = useState<Rgb[]>(DEFAULT_PALETTE);
  useEffect(() => {
    let live = true;
    if (!url) {
      setPalette(DEFAULT_PALETTE);
      return;
    }
    void extractPalette(url).then((result) => {
      if (live) setPalette(result ?? DEFAULT_PALETTE);
    });
    return () => {
      live = false;
    };
  }, [url]);
  return palette;
}

async function sample(url: string): Promise<Rgb[] | null> {
  const img = new Image();
  img.decoding = 'async';
  // Ask for CORS so the canvas stays readable: without it every remote or
  // cadence-art:// cover taints the canvas and sampling silently fails.
  img.crossOrigin = 'anonymous';
  await new Promise<void>((resolve, reject) => {
    img.onload = () => resolve();
    img.onerror = () => reject(new Error('decode'));
    img.src = url;
  });
  const size = 24;
  const canvas = document.createElement('canvas');
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext('2d', { willReadFrequently: true });
  if (!ctx) return null;
  ctx.drawImage(img, 0, 0, size, size);
  return paletteFromPixels(ctx.getImageData(0, 0, size, size).data);
}

/** Rank hue groups by coverage, then keep distinct colors for the background. */
export function paletteFromPixels(data: Uint8ClampedArray): Rgb[] | null {
  const bucketWidth = 15;
  const buckets = new Map<number, { weight: number; rgb: Rgb }>();
  for (let i = 0; i + 3 < data.length; i += 4) {
    const rgb: Rgb = [data[i]!, data[i + 1]!, data[i + 2]!];
    const [hue] = toHsl(rgb);
    const chroma = (Math.max(...rgb) - Math.min(...rgb)) / 255;
    if (chroma < 0.08 || data[i + 3]! < 128) continue;

    // Favor areas of color over isolated vivid pixels. Pastels still count.
    const weight = 0.5 + chroma;
    const key = Math.floor(hue / bucketWidth);
    const bucket = buckets.get(key) ?? { weight: 0, rgb: [0, 0, 0] };
    const total = bucket.weight + weight;
    bucket.rgb = [
      (bucket.rgb[0] * bucket.weight + rgb[0] * weight) / total,
      (bucket.rgb[1] * bucket.weight + rgb[1] * weight) / total,
      (bucket.rgb[2] * bucket.weight + rgb[2] * weight) / total,
    ];
    bucket.weight = total;
    buckets.set(key, bucket);
  }

  const ranked = [...buckets.values()].sort((a, b) => b.weight - a.weight);
  const strongest = ranked[0];
  if (!strongest) return null;
  const selected: Rgb[] = [];
  const hues: number[] = [];
  for (const { rgb, weight } of ranked) {
    if (selected.length === 3 || weight < strongest.weight * 0.12) break;
    const [hue, saturation, lightness] = toHsl(rgb);
    if (hues.some((other) => {
      const distance = Math.abs(hue - other);
      return Math.min(distance, 360 - distance) < 38;
    })) continue;
    hues.push(hue);
    selected.push(fromHsl([hue, Math.max(saturation, 0.35), Math.min(0.72, Math.max(lightness, 0.38))]));
  }
  return selected.length ? selected : null;
}
