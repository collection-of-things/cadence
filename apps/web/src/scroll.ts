import { useEffect, useRef, useState, type RefObject } from 'react';

type Mode = 'pin' | 'pass' | 'exit';

const clamp = (v: number) => Math.min(1, Math.max(0, v));

/**
 * Scroll progress of an element, 0..1, written to `--p` on the element every
 * frame and returned quantised to `steps` so React only renders on a change.
 * `pin`: from the element's top reaching the viewport top to its bottom
 * reaching the viewport bottom (a tall section with a sticky child).
 * `pass`: from the element entering the viewport to its centre reaching the
 * viewport's centre.
 */
export function useScrollProgress<T extends HTMLElement>(mode: Mode, steps = 100): [RefObject<T | null>, number] {
  const ref = useRef<T>(null);
  const [value, setValue] = useState(0);

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    let frame = 0;
    let shown = -1;
    const still = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    const measure = () => {
      frame = 0;
      const r = el.getBoundingClientRect();
      const vh = window.innerHeight;
      const p =
        mode === 'exit'
          ? clamp(-r.top / Math.max(1, r.height / 2))
          : mode === 'pin'
            ? clamp(-r.top / Math.max(1, r.height - vh))
            : clamp((vh - r.top) / Math.max(1, vh / 2 + r.height / 2));
      // --p eases toward the scroll position so linked motion glides instead of stepping with the wheel.
      shown = shown < 0 || still || Math.abs(p - shown) < 0.0005 ? p : shown + (p - shown) * 0.14;
      el.style.setProperty('--p', shown.toFixed(4));
      setValue(Math.round(p * steps) / steps);
      if (shown !== p) frame = requestAnimationFrame(measure);
    };
    const queue = () => {
      if (!frame) frame = requestAnimationFrame(measure);
    };
    measure();
    window.addEventListener('scroll', queue, { passive: true });
    window.addEventListener('resize', queue);
    return () => {
      window.removeEventListener('scroll', queue);
      window.removeEventListener('resize', queue);
      if (frame) cancelAnimationFrame(frame);
    };
  }, [mode, steps]);

  return [ref, value];
}
