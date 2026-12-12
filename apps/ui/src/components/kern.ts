/**
 * Kerning for words split into letters. Each letter is its own box so it can
 * rise on its own, and the browser kerns only within a box: "To" or "AV"
 * would open up. This puts each pair's kerning back as a margin, measured
 * once per font and pair, in em so it holds at any lyric size.
 */
const cache = new Map<string, number>();
let ctx: CanvasRenderingContext2D | null | undefined;

/** The kerning between `a` and `b`, in px: how much closer they sit together than apart. */
export const pairKern = (measure: (text: string) => number, a: string, b: string) => measure(a + b) - measure(a) - measure(b);

export function kernLetters(root: ParentNode) {
  ctx ??= document.createElement('canvas').getContext('2d');
  if (!ctx) return;
  const c = ctx;
  // Read every word's font first, then measure and write: interleaving
  // style reads with margin writes would restyle the page once per word.
  const words = [...root.querySelectorAll<HTMLElement>('.split')].flatMap((word) => {
    const letters = [...word.querySelectorAll<HTMLElement>('[data-c]')];
    if (letters.length < 2) return [];
    const cs = getComputedStyle(letters[0]!);
    const size = parseFloat(cs.fontSize);
    if (!size) return [];
    const face = `${cs.fontStyle} ${cs.fontWeight} ${cs.fontSize}`;
    return [{ letters, size, face, family: cs.fontFamily }];
  });
  const writes: [HTMLElement, string][] = [];
  for (const { letters, size, face, family } of words) {
    c.font = `${face} ${family}`;
    c.fontKerning = 'normal';
    const font = c.font;
    letters.forEach((el, i) => {
      if (i === 0) return;
      const a = letters[i - 1]!.dataset.t ?? '';
      const b = el.dataset.t ?? '';
      const key = `${font}|${a}|${b}`;
      let em = cache.get(key);
      if (em === undefined) {
        em = pairKern((text) => c.measureText(text).width, a, b) / size;
        // A fallback font stands in until the lyric font (the stack's first)
        // has loaded the faces these two letters need: measure, don't keep.
        if (document.fonts?.check(`${face} ${family.split(',')[0]}`, a + b) ?? true) cache.set(key, em);
      }
      const margin = Math.abs(em) < 0.002 ? '' : `${em.toFixed(4)}em`;
      if (el.style.marginInlineStart !== margin) writes.push([el, margin]);
    });
  }
  for (const [el, margin] of writes) el.style.marginInlineStart = margin;
}
