import { describe, expect, it } from 'vitest';
import { toHsl, type Rgb } from '../color';
import { paletteFromPixels } from '../palette';
import { pageTheme, themeFromPalette } from '../theme';

/** Build an image from flat areas of color with a specified pixel count. */
function pixels(...areas: [Rgb, number][]): Uint8ClampedArray {
  return Uint8ClampedArray.from(areas.flatMap(([rgb, count]) =>
    Array.from({ length: count }, () => [...rgb, 255]).flat()));
}

describe('artwork themes', () => {
  it('keeps pastel blue and pink beside orange in the page and playback washes', () => {
    const palette = paletteFromPixels(pixels(
      [[252, 167, 115], 120],
      [[203, 114, 63], 100],
      [[221, 147, 174], 110],
      [[115, 127, 188], 100],
      [[0, 255, 0], 1],
    ));
    expect(palette).toHaveLength(3);
    if (!palette) throw new Error('Expected a palette');

    const theme = themeFromPalette(palette, [0, 255, 0]);
    const [first, second, , third] = theme.field;
    expect(toHsl(first)[0]).toBeCloseTo(23, -1);
    expect(toHsl(second)[0]).toBeCloseTo(338, -1);
    expect(toHsl(third)[0]).toBeCloseTo(230, -1);
    const wash = pageTheme(palette);
    expect(new Set([wash['--page-tint'], wash['--page-tint-2'], wash['--page-tint-3']]).size).toBe(3);
  });

  it('treats reds on either side of the hue boundary as one color', () => {
    const palette = paletteFromPixels(pixels([[185, 54, 65], 30], [[199, 62, 52], 30]));
    expect(palette).toHaveLength(1);
  });
});
