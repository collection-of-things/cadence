import Lenis from 'lenis';
import 'lenis/dist/lenis.css';

/** Lenis's default wheel lerp, kept in one place so the hero's wheel
 *  forwarder can hand Lenis the same motion it would produce itself. */
export const SMOOTH_LERP = 0.1;

let lenis: Lenis | null = null;

/**
 * Smooth scrolling for the whole landing page: one Lenis instance on the
 * window, driving itself (autoRaf) and taking over the #anchor nav links.
 * Started once at app mount; the returned cleanup destroys it. When the
 * visitor prefers reduced motion nothing is created, so scrolling stays
 * native and instant.
 */
export function startSmoothScroll(): () => void {
  if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return () => {};
  lenis = new Lenis({ autoRaf: true, lerp: SMOOTH_LERP });
  // Lenis's own anchors option races the browser's fragment jump (it doesn't
  // preventDefault), so anchor links are routed through scrollTo by hand.
  // scrollTo subtracts the root's scroll-padding-top, landing under the nav.
  const onClick = (e: MouseEvent) => {
    const a = (e.target as Element | null)?.closest?.('a[href^="#"]');
    if (!(a instanceof HTMLAnchorElement) || new URL(a.href).pathname !== location.pathname) return;
    const el = document.getElementById(decodeURIComponent(a.hash.slice(1)));
    if (!el) return;
    e.preventDefault();
    history.pushState(null, '', a.hash);
    if (!lenis) return;
    // scrollTo resolves elements against lenis's animated scroll, which lags
    // a native scroll (e.g. a scrollIntoView before the click). Sync it first.
    lenis.scrollTo(window.scrollY, { immediate: true, force: true });
    lenis.scrollTo(el);
  };
  document.addEventListener('click', onClick);
  return () => {
    document.removeEventListener('click', onClick);
    lenis?.destroy();
    lenis = null;
  };
}

/** The live Lenis instance, or null when smooth scrolling is off. */
export function getLenis(): Lenis | null {
  return lenis;
}
