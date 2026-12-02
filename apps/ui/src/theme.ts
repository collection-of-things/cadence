import type { CSSProperties } from 'react';
import { fromHsl, toHsl, type Rgb } from './color';
import { DEFAULT_PALETTE } from './palette';

/** CSS colour variables the shell derives from the playing artwork. */
export interface Theme {
  /** Vivid accent for play buttons, progress and the current row. */
  acc: Rgb;
  /** Text colour on top of `acc`. */
  accInk: Rgb;
  /** Three artwork tones for the ambient wash. */
  amb1: Rgb;
  amb2: Rgb;
  amb3: Rgb;
  /** Four shader colours drawn from the artwork. */
  field: [Rgb, Rgb, Rgb, Rgb];
}

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** The palette as a non-empty list, falling back to the default when sampling failed. */
function swatchesOf(palette: Rgb[]): [Rgb, ...Rgb[]] {
  const [head, ...rest] = palette.length ? palette : DEFAULT_PALETTE;
  return head ? [head, ...rest] : [[72, 88, 150]];
}

/**
 * Turn an artwork palette into the shell's colours. The most saturated
 * swatch becomes the accent, pushed into a lightness band that reads on
 * near-black; the deep tones follow the most common artwork hues. A fixed
 * `accent` (Settings, Appearance) replaces the artwork's own.
 */
export function themeFromPalette(palette: Rgb[], accent?: Rgb): Theme {
  const swatches = swatchesOf(palette);
  const [first, second = first, third = second] = swatches;
  const vivid = swatches.reduce((best, c) => (toHsl(c)[1] > toHsl(best)[1] ? c : best), first);
  const [h, s, l] = toHsl(accent ?? vivid);
  const acc = fromHsl([h, clamp(s, 0.5, 0.9), clamp(l, 0.6, 0.72)]);
  const accInk = fromHsl([h, 0.6, 0.07]);
  const amb1 = tint(first, 0.23);
  const amb2 = tint(second, 0.22);
  const amb3 = tint(third, 0.22);
  const field: Theme['field'] = [amb1, amb2, tint(vivid, 0.38), amb3];
  return { acc, accInk, amb1, amb2, amb3, field };
}

/** Keep an artwork hue visible on dark surfaces while holding text contrast. */
function tint(color: Rgb, lightness: number): Rgb {
  const [hue, saturation] = toHsl(color);
  return fromHsl([hue, clamp(saturation, 0.25, 0.65), lightness]);
}

const css = ([r, g, b]: Rgb) => `rgb(${r} ${g} ${b})`;

/** Write a theme onto :root so every surface (and every portal) picks it up. */
export function applyTheme(theme: Theme, root: HTMLElement = document.documentElement): void {
  root.style.setProperty('--acc', css(theme.acc));
  root.style.setProperty('--acc-ink', css(theme.accInk));
  root.style.setProperty('--amb1', css(theme.amb1));
  root.style.setProperty('--amb2', css(theme.amb2));
  root.style.setProperty('--amb3', css(theme.amb3));
}

/** Put the cover’s accent and three background colors on its album or playlist page. */
export function pageTheme(palette: Rgb[], accent?: Rgb): CSSProperties {
  const theme = themeFromPalette(palette, accent);
  return {
    '--acc': css(theme.acc),
    '--acc-ink': css(theme.accInk),
    '--page-tint': css(theme.amb1),
    '--page-tint-2': css(theme.amb2),
    '--page-tint-3': css(theme.amb3),
  };
}
