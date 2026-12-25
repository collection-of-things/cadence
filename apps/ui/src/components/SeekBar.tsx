import { useEffect, useRef } from 'react';
import { session } from '../session';
import { formatTime } from '../format';
import { positionNow, useUi } from '../hooks';
import { activeCapabilities } from '../routes';
import { msToNextLabel } from './playheadTiming';
import { smoothPlayhead } from './smoothPlayhead';
import './controls.css';

function useCanSeek(): { duration: number; disabled: boolean } {
  const duration = useUi((s) => s.snapshot.durationMs);
  const canSeek = useUi((s) => activeCapabilities(s)?.playback.canSeek ?? true);
  return { duration, disabled: !canSeek || duration <= 0 };
}

/** The smallest move worth a layout and paint. */
const MIN_STEP_PX = 0.25;

/**
 * Bare seek line with interpolated position, used on the player's track box.
 * The fill and input value are written by a rAF loop straight to the DOM, so
 * there is no per-frame React render. The loop runs only while the playhead
 * can move; a clock change, resize or scrub wakes it.
 */
export function SeekBar() {
  const { duration, disabled } = useCanSeek();
  const trackId = useUi((s) => s.snapshot.current?.queueId);
  const wrapRef = useRef<HTMLDivElement>(null);
  const knobRef = useRef<HTMLSpanElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const tipRef = useRef<HTMLDivElement>(null);
  const scrubbing = useRef(false);
  // Width is cached so the frame loop never forces layout; NaN last pixel = repaint.
  const width = useRef(0);
  const painted = useRef(NaN);
  const wake = useRef(() => {});

  useEffect(() => {
    const wrap = wrapRef.current;
    if (!wrap) return;
    width.current = wrap.clientWidth;
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(() => {
      width.current = wrap.clientWidth;
      painted.current = NaN;
      wake.current();
    });
    observer.observe(wrap);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    let raf = 0;
    let previous: { position: number; time: number; revision: number } | undefined;
    painted.current = NaN;
    const loop = (time: number) => {
      raf = 0;
      const input = inputRef.current;
      const wrap = wrapRef.current;
      if (!input || !wrap) return;
      const clock = session.runtime.clock;
      if (scrubbing.current) {
        previous = undefined;
        painted.current = NaN;
        raf = requestAnimationFrame(loop);
        return;
      }
      const pos = smoothPlayhead(positionNow(), time, previous, clock.playing, clock.seekRevision);
      const px = ratioAt(pos) * (width.current || wrap.clientWidth);
      // Paused, the exact resting place matters; playing, skip steps too small to see.
      if (!(Math.abs(px - painted.current) < (clock.playing ? MIN_STEP_PX : Number.MIN_VALUE))) {
        painted.current = px;
        input.value = String(Math.round(pos));
        paintPosition(pos);
      }
      if (clock.playing) {
        previous = { position: pos, time, revision: clock.seekRevision };
        raf = requestAnimationFrame(loop);
      } else {
        previous = undefined;
      }
    };
    wake.current = () => { if (!raf) raf = requestAnimationFrame(loop); };
    const offClock = session.runtime.onClock(() => wake.current());
    wake.current();
    return () => { offClock(); wake.current = () => {}; cancelAnimationFrame(raf); scrubbing.current = false; };
  }, [duration, trackId]);

  const ratioAt = (position: number) => (duration > 0 ? Math.max(0, Math.min(1, position / duration)) : 0);

  const paintPosition = (position: number) => {
    const wrap = wrapRef.current;
    const knob = knobRef.current;
    if (!wrap || !knob) return;
    const ratio = ratioAt(position);
    wrap.style.setProperty('--p', String(ratio));
    knob.style.transform = `translate3d(${ratio * (width.current || wrap.clientWidth)}px, 0, 0)`;
  };

  const commit = () => {
    const input = inputRef.current;
    if (input) session.seek(Number(input.value));
    scrubbing.current = false;
  };

  return (
    <div className={`seek seek-line ${disabled ? 'seek-off' : ''}`}>
      <div
        className="seek-track"
        ref={wrapRef}
        onMouseMove={(e) => {
          const tip = tipRef.current;
          const wrap = wrapRef.current;
          if (!tip || !wrap || duration <= 0) return;
          const r = wrap.getBoundingClientRect();
          const ratio = Math.max(0, Math.min(1, (e.clientX - r.left) / r.width));
          tip.style.left = `${ratio * 100}%`;
          tip.textContent = formatTime(ratio * duration);
          tip.classList.add('on');
        }}
        onMouseLeave={() => tipRef.current?.classList.remove('on')}
      >
        <div className="seek-tip" ref={tipRef} />
        <span className="seek-knob" ref={knobRef} aria-hidden="true" />
        <input
          ref={inputRef}
          type="range"
          className="seek-input"
          aria-label="Seek"
          min={0}
          max={Math.max(1, Math.round(duration))}
          step={250}
          defaultValue={0}
          disabled={disabled}
          onChange={(e) => {
            scrubbing.current = true;
            wake.current();
            paintPosition(Number(e.currentTarget.value));
          }}
          onPointerUp={commit}
          onPointerCancel={() => { scrubbing.current = false; }}
          onKeyDown={(e) => {
            const delta = e.key === 'ArrowRight' || e.key === 'ArrowUp' ? 5000
              : e.key === 'ArrowLeft' || e.key === 'ArrowDown' ? -5000
              : e.key === 'PageUp' ? duration / 10 : e.key === 'PageDown' ? -duration / 10
              : e.key === 'Home' ? -Infinity : e.key === 'End' ? Infinity : 0;
            if (!delta) return;
            e.preventDefault();
            session.seek(Math.max(0, Math.min(duration, positionNow() + delta)));
          }}
          onBlur={() => {
            scrubbing.current = false;
          }}
        />
      </div>
    </div>
  );
}

/** One time label either side of the seek bar, written once a second while playing and on every clock change. */
export function TimeReadout({ part }: { part: 'elapsed' | 'remaining' }) {
  const duration = useUi((s) => s.snapshot.durationMs);
  const ref = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    let timer = 0;
    let last = '';
    const write = () => {
      window.clearTimeout(timer);
      const pos = positionNow();
      const shown = part === 'elapsed' ? pos : Math.max(0, duration - pos);
      const text = part === 'elapsed' ? formatTime(shown) : `\u2212${formatTime(shown)}`;
      if (text !== last && ref.current) ref.current.textContent = last = text;
      if (session.runtime.clock.playing) timer = window.setTimeout(write, msToNextLabel(part, shown));
    };
    write();
    const offClock = session.runtime.onClock(write);
    return () => { offClock(); window.clearTimeout(timer); };
  }, [duration, part]);
  // an hour-long track reserves h:mm:ss up front, so the line never jumps at the hour
  return <span className={`time-readout is-${part}${duration >= 3_600_000 ? ' is-hours' : ''}`} ref={ref} aria-hidden="true" />;
}
