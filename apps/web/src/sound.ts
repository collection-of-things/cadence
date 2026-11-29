import { useSyncExternalStore } from 'react';

const KEY = 'cadence-web-sound';
let on = true;
try {
  on = localStorage.getItem(KEY) !== 'off';
} catch {
  // storage refused: keep the default for this visit
}
const listeners = new Set<() => void>();
let ctx: AudioContext | null = null;

type Tick = 'press' | 'tab' | 'on';
const VOICE: Record<Tick, [freq: number, gain: number, ms: number]> = {
  press: [1750, 0.05, 42],
  tab: [1250, 0.045, 55],
  on: [2300, 0.05, 70],
};

/** A short synthesised tick: a sine that drops in pitch and dies in a few hundredths of a second. */
export function tick(kind: Tick = 'press') {
  if (!on) return;
  try {
    ctx ??= new AudioContext();
    if (ctx.state === 'suspended') void ctx.resume();
    const [freq, gain, ms] = VOICE[kind];
    const t = ctx.currentTime;
    const osc = ctx.createOscillator();
    const amp = ctx.createGain();
    osc.type = 'sine';
    osc.frequency.setValueAtTime(freq, t);
    osc.frequency.exponentialRampToValueAtTime(freq * 0.55, t + ms / 1000);
    amp.gain.setValueAtTime(0.0001, t);
    amp.gain.exponentialRampToValueAtTime(gain, t + 0.004);
    amp.gain.exponentialRampToValueAtTime(0.0001, t + ms / 1000);
    osc.connect(amp).connect(ctx.destination);
    osc.start(t);
    osc.stop(t + ms / 1000 + 0.01);
  } catch {
    // no audio device or context: stay silent
  }
}

export function setSound(next: boolean) {
  on = next;
  try {
    localStorage.setItem(KEY, next ? 'on' : 'off');
  } catch {
    // not persisted
  }
  listeners.forEach((l) => l());
  if (next) tick('on');
}

export function useSound() {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => on,
    () => true,
  );
}

/** One listener for the page: every link, button and tab ticks when pressed. */
export function bindClickSounds() {
  const down = (e: PointerEvent) => {
    if (e.button !== 0) return;
    const el = (e.target as Element | null)?.closest('a, button, [role="slider"]');
    if (!el || el.hasAttribute('data-quiet')) return;
    tick(el.getAttribute('role') === 'tab' ? 'tab' : 'press');
  };
  document.addEventListener('pointerdown', down);
  return () => document.removeEventListener('pointerdown', down);
}
