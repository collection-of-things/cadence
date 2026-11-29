import { useEffect, useRef, useState } from 'react';
import { Shots } from './Shots';
import { getLenis, SMOOTH_LERP } from './smooth';

const APP_W = 1280;
const APP_H = 800;
const QUERY = '(min-width: 901px) and (pointer: fine)';

/**
 * The hero's app window: the real Cadence UI running in browser mock mode
 * (`?cadence_mock=demo`) inside a scaled-down iframe, so visitors can click
 * through the player. Until the visitor clicks into it, wheel gestures keep
 * scrolling the page rather than the app. On narrow or touch viewports this
 * renders the static screenshot instead.
 */
export function HeroApp() {
  const frameRef = useRef<HTMLDivElement>(null);
  const iframeRef = useRef<HTMLIFrameElement>(null);
  const [supported, setSupported] = useState(() => window.matchMedia(QUERY).matches);
  const [live, setLive] = useState(false);
  const engagedRef = useRef(false);

  useEffect(() => {
    const media = window.matchMedia(QUERY);
    const onChange = () => setSupported(media.matches);
    media.addEventListener('change', onChange);
    return () => media.removeEventListener('change', onChange);
  }, []);

  // Size the iframe at a fixed logical layout, scaled to the frame's width.
  useEffect(() => {
    const frame = frameRef.current;
    if (!frame || !supported) return;
    const ro = new ResizeObserver(() => {
      frame.style.setProperty('--s', String(frame.clientWidth / APP_W));
    });
    ro.observe(frame);
    return () => ro.disconnect();
  }, [supported]);

  // Before the visitor clicks into the app, wheel over it scrolls the page.
  // Polled every frame from iframe mount (not its load event): listeners are
  // wired as soon as the demo document is interactive, and the app is marked
  // live once the sidebar has rendered and every image currently in the
  // document has loaded and decoded (a broken image counts as done).
  useEffect(() => {
    const iframe = iframeRef.current;
    if (!iframe || !supported) return;
    let raf = 0;
    let live = false;
    const wired = new WeakSet<Document>();
    const decoding = new WeakSet<HTMLImageElement>();
    const decoded = new WeakSet<HTMLImageElement>();

    const wire = (doc: Document) => {
      if (wired.has(doc)) return;
      wired.add(doc);
      doc.addEventListener(
        'wheel',
        (e) => {
          if (engagedRef.current || e.ctrlKey) return;
          e.preventDefault();
          const delta = e.deltaY * (e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? window.innerHeight : 1);
          const lenis = getLenis();
          // The same call Lenis's own wheel handler makes (scrollTo of
          // targetScroll + delta, non-programmatic): successive events pile
          // onto the one target and glide with the page's lerp.
          if (lenis) lenis.scrollTo(lenis.targetScroll + delta, { programmatic: false, lerp: SMOOTH_LERP });
          else window.scrollBy({ top: delta, behavior: 'instant' });
        },
        { passive: false },
      );
      doc.addEventListener('pointerdown', () => {
        engagedRef.current = true;
      });
    };

    const tick = () => {
      const doc = iframe.contentDocument;
      if (doc && doc.readyState !== 'loading' && doc.location.pathname.endsWith('demo.html')) {
        wire(doc);
        if (doc.querySelector('.sidebar') && doc.images.length > 0) {
          let ready = true;
          for (const img of doc.images) {
            if (!img.complete) {
              ready = false;
              continue;
            }
            if (decoded.has(img)) continue;
            ready = false;
            if (!decoding.has(img)) {
              decoding.add(img);
              (img.decode ? img.decode() : Promise.resolve()).then(
                () => decoded.add(img),
                () => decoded.add(img),
              );
            }
          }
          if (ready) live = true;
        }
      }
      if (live) setLive(true);
      else raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [supported]);

  if (!supported) return <Shots active="home" only={['home']} />;

  return (
    <div
      className="win demo-win"
      ref={frameRef}
      onPointerLeave={() => {
        engagedRef.current = false;
      }}
      data-live={live ? '' : undefined}
    >
      <img className="is-on" src="./shots/home.jpg" alt="" width={1800} height={1125} decoding="async" />
      <iframe
        ref={iframeRef}
        src="./demo.html?cadence_mock=demo"
        title="Cadence, running in the page"
        width={APP_W}
        height={APP_H}
      />
    </div>
  );
}
