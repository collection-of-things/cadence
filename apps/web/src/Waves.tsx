import { useEffect, useRef } from 'react';

/* Layered audio waves for the footer: a handful of phase-drifting sine
   mixtures stroked in the cool palette, each softer than the one in front,
   like a visualiser heard from far away. Dims to a static drawing under
   reduced motion and stops off screen. */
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

    const waves = [
      { color: 'rgba(140, 190, 255, 0.9)', width: 2, amp: 0.16, speed: 1.0, phase: 0 },
      { color: 'rgba(90, 140, 240, 0.55)', width: 1.6, amp: 0.24, speed: 0.72, phase: 2.1 },
      { color: 'rgba(70, 90, 220, 0.38)', width: 1.4, amp: 0.32, speed: 0.55, phase: 4.4 },
      { color: 'rgba(120, 90, 220, 0.25)', width: 1.2, amp: 0.4, speed: 0.4, phase: 6.2 },
    ];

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
      for (const wv of waves) {
        g.beginPath();
        const steps = Math.max(64, Math.round(w / 6));
        for (let i = 0; i <= steps; i++) {
          const x = (i / steps) * w;
          const u = i / steps;
          const envelope = Math.sin(u * Math.PI) ** 1.5;
          const y =
            mid +
            envelope *
              h *
              wv.amp *
              (Math.sin(u * 6.3 + t * wv.speed + wv.phase) * 0.55 +
                Math.sin(u * 11.7 - t * wv.speed * 1.4 + wv.phase * 1.7) * 0.3 +
                Math.sin(u * 25.1 + t * wv.speed * 0.6 + wv.phase * 0.6) * 0.15);
          if (i === 0) g.moveTo(x, y);
          else g.lineTo(x, y);
        }
        g.strokeStyle = wv.color;
        g.lineWidth = wv.width * dpr;
        g.lineCap = 'round';
        g.stroke();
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
