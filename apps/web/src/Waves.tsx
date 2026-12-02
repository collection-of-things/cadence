import { useEffect, useRef } from 'react';

/* EQ-visualiser bars for the footer: rounded vertical bars mirrored on the
   band's centre line, their levels a slow mixture of sines inside a wide
   centre-weighted envelope — a visualiser heard from far away. Draws one
   static frame under reduced motion and stops off screen. */
export function Waves() {
  const ref = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const canvas = ref.current;
    if (!canvas) return;
    const g = canvas.getContext('2d');
    if (!g) return;

    const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
    let visible = true;
    let frame = 0;
    let last = 0;
    let t = 20;

    const draw = () => {
      const dpr = Math.min(2, window.devicePixelRatio || 1);
      const w = Math.max(2, Math.round(canvas.clientWidth * dpr));
      const h = Math.max(2, Math.round(canvas.clientHeight * dpr));
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w;
        canvas.height = h;
      }
      g.clearRect(0, 0, w, h);
      const mid = h * 0.56;
      const n = Math.round(w / (9 * dpr));
      const bw = (w / n) * 0.5;
      for (let i = 0; i < n; i++) {
        const u = (i + 0.5) / n;
        const x = u * w;
        const envelope = Math.sin(u * Math.PI) ** 0.8;
        const lvl =
          envelope *
          (0.32 +
            0.28 * Math.sin(u * 9 + t * 1.6) +
            0.2 * Math.sin(u * 23 - t * 2.3) +
            0.18 * Math.sin(u * 41 + t * 3.1)) *
          h *
          0.42;
        const grad = g.createLinearGradient(0, mid - lvl, 0, mid + lvl);
        grad.addColorStop(0, 'rgba(140,190,255,0.85)');
        grad.addColorStop(1, 'rgba(70,90,220,0.35)');
        g.fillStyle = grad;
        const bh = Math.max(2 * dpr, lvl);
        g.beginPath();
        g.roundRect(x - bw / 2, mid - bh, bw, bh * 2, bw / 2);
        g.fill();
      }
    };

    const tick = (now: number) => {
      frame = 0;
      if (now - last >= 33) {
        t += Math.min(0.1, (now - (last || now)) / 1000);
        last = now;
        draw();
      }
      if (visible && !still && !document.hidden) frame = requestAnimationFrame(tick);
    };
    const start = () => {
      if (!frame && visible && !still && !document.hidden) {
        last = 0;
        frame = requestAnimationFrame(tick);
      }
    };

    draw();
    start();
    const io = new IntersectionObserver(([e]) => {
      visible = e?.isIntersecting ?? true;
      start();
    });
    io.observe(canvas);
    const ro = new ResizeObserver(draw);
    ro.observe(canvas);
    document.addEventListener('visibilitychange', start);
    return () => {
      io.disconnect();
      ro.disconnect();
      document.removeEventListener('visibilitychange', start);
      if (frame) cancelAnimationFrame(frame);
    };
  }, []);

  return <canvas ref={ref} className="waves" aria-hidden="true" />;
}
