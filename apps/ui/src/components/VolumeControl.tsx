import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react';
import { session } from '../session';
import { useUi } from '../hooks';
import { SpeakerLevelIcon } from '../icons';
import { withoutMotion } from '../instant';
import './controls.css';

/** Furthest the bar can ever stretch past an end, in px. */
const STRETCH_MAX = 10;

const clamp01 = (n: number) => Math.min(1, Math.max(0, n));

/**
 * Apple's rubber-band: the further past the bound, the less it follows, and
 * it never passes `dimension`.
 */
function rubberband(overshoot: number, dimension: number, constant = 0.55): number {
  const o = Math.abs(overshoot);
  return (Math.sign(overshoot) * o * dimension * constant) / (dimension + constant * o);
}

const reducedMotion = () => typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;

/**
 * Mute button plus a knobless volume bar, after iOS Now Playing. The bar is
 * the handle: it swells when grabbed and the level tracks the pointer 1:1.
 * Dragging past either end stretches it with rubber-band resistance — the
 * speaker is pushed along at the quiet end and swells at the loud end — and
 * it settles home on release. While held, the exact level rides above the
 * end of the fill, and the speaker's waves light up by level.
 *
 * Keyboard changes never set the pressed state, so they land without motion.
 */
export function VolumeControl() {
  const volume = useUi((s) => s.snapshot.volume);
  const muted = useUi((s) => s.snapshot.muted);
  const [pressed, setPressed] = useState(false);
  // The level this control last sent. Snapshots for earlier sends can still
  // arrive while dragging and just after, and the store's own optimistic
  // write makes them indistinguishable from an echo, so the bar shows this
  // through the drag and for a moment after release.
  const [sent, setSent] = useState<number | null>(null);
  const settleTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(settleTimer.current), []);
  // A keyboard volume shortcut (Ctrl+arrows, M) right after a drag is newer
  // than the held drag level, so the bar follows it at once.
  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      const volumeKey = (e.ctrlKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) || e.key === 'm' || e.key === 'M';
      if (!volumeKey || rect.current) return;
      clearTimeout(settleTimer.current);
      setSent(null);
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, []);
  const shown = muted ? 0 : sent ?? volume;
  const pct = Math.round(shown * 100);

  const send = (level: number) => {
    if (level === sent && !muted) return;
    clearTimeout(settleTimer.current);
    setSent(level);
    session.setVolume(level);
  };
  const railRef = useRef<HTMLDivElement>(null);
  const barRef = useRef<HTMLSpanElement>(null);
  const tipRef = useRef<HTMLSpanElement>(null);
  const iconRef = useRef<HTMLSpanElement>(null);
  // Measured once per press so pointer moves never force layout.
  const rect = useRef<DOMRect | null>(null);

  /** Stretch writes go straight to the DOM: no React render per pointer move. */
  const stretch = (overshoot: number) => {
    const bar = barRef.current;
    const tip = tipRef.current;
    const icon = iconRef.current;
    const r = rect.current;
    if (!bar || !tip || !icon || !r || reducedMotion()) return;
    const s = rubberband(overshoot, STRETCH_MAX);
    const k = Math.abs(s) / STRETCH_MAX;
    // Only a live stretch switches its transitions off (motion.css), so a
    // settle still in flight carries on when the bar is grabbed again.
    // Once stretched, the bar tracks the pointer directly until release, even
    // back inside the rail: re-enabling the settle mid-drag would let the
    // bar lag the pointer.
    const vol = railRef.current?.parentElement;
    if (vol && s !== 0) vol.dataset.stretching = '';
    if (s !== 0) bar.style.transformOrigin = s < 0 ? 'right center' : 'left center';
    bar.style.transform = s === 0 ? '' : `scale(${(r.width + Math.abs(s)) / r.width}, ${1 - 0.2 * k})`;
    tip.style.translate = s === 0 ? '' : `${s}px 0`;
    icon.style.transform = s < 0 ? `translateX(${s}px)` : s > 0 ? `scale(${1 + 0.12 * k})` : '';
  };

  const apply = (clientX: number) => {
    const r = rect.current;
    if (!r || r.width === 0) return;
    const x = clientX - r.left;
    send(clamp01(x / r.width));
    stretch(x < 0 ? x : x > r.width ? x - r.width : 0);
  };

  const release = () => {
    if (!rect.current) return;
    // Clearing the inline styles hands the stretch back to the stylesheet's
    // spring, which starts from wherever the bar is on screen.
    const vol = railRef.current?.parentElement;
    if (vol) delete vol.dataset.stretching;
    for (const el of [barRef.current, tipRef.current, iconRef.current]) {
      el?.style.removeProperty('transform');
      el?.style.removeProperty('translate');
    }
    rect.current = null;
    setPressed(false);
    settleTimer.current = setTimeout(() => setSent(null), 600);
  };

  const onPointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || !railRef.current) return;
    e.preventDefault();
    // A release timer from the last drag must not clear this one's level.
    clearTimeout(settleTimer.current);
    e.currentTarget.focus({ preventScroll: true });
    e.currentTarget.setPointerCapture(e.pointerId);
    rect.current = railRef.current.getBoundingClientRect();
    setPressed(true);
    apply(e.clientX);
  };

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const step = e.shiftKey ? 0.1 : 0.05;
    const next =
      e.key === 'ArrowRight' || e.key === 'ArrowUp' ? shown + step
      : e.key === 'ArrowLeft' || e.key === 'ArrowDown' ? shown - step
      : e.key === 'PageUp' ? shown + 0.1
      : e.key === 'PageDown' ? shown - 0.1
      : e.key === 'Home' ? 0
      : e.key === 'End' ? 1
      : null;
    if (next === null) return;
    // The app's own arrow shortcuts (seek, Ctrl+arrow volume) stay out of it.
    e.preventDefault();
    e.stopPropagation();
    // A click then arrows still means the keyboard is driving now: show the
    // readout and focus ring, and land the change without motion.
    document.documentElement.dataset.input = 'keyboard';
    clearTimeout(settleTimer.current);
    setSent(null);
    withoutMotion(() => session.setVolume(clamp01(next)));
  };

  return (
    <div className="vol" data-pressed={pressed || undefined}>
      <button
        className="ctl-btn"
        aria-label={muted ? 'Unmute' : 'Mute'}
        aria-pressed={muted}
        title={muted ? 'Unmute (M)' : 'Mute (M)'}
        // detail 0: Space/Enter on the focused button, which lands without motion.
        onClick={(e) => (e.detail === 0 ? withoutMotion(() => session.toggleMute()) : session.toggleMute())}
      >
        <span ref={iconRef} className="vol-icon">
          <SpeakerLevelIcon size={18} level={shown} muted={muted} />
        </span>
      </button>
      <div
        ref={railRef}
        className="vol-rail"
        role="slider"
        tabIndex={0}
        aria-label="Volume"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={pct}
        aria-valuetext={muted ? 'Muted' : `${pct}%`}
        style={{ '--p': shown }}
        onPointerDown={onPointerDown}
        onPointerMove={(e) => { if (rect.current) apply(e.clientX); }}
        onPointerUp={release}
        onPointerCancel={release}
        onLostPointerCapture={release}
        onKeyDown={onKeyDown}
      >
        <span ref={barRef} className="vol-bar"><span className="vol-fill" /></span>
        <span className="vol-tip-pos">
          <span ref={tipRef} className="vol-tip" aria-hidden="true">{pct}</span>
        </span>
      </div>
    </div>
  );
}
