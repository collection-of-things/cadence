// Deterministic frame clock for the Electron lyric parity harness. Runs before the page's scripts.
(() => {
  const reduced = location.search.includes('parity_reduced=1');
  try {
    const p = JSON.parse(localStorage.getItem('cadence.prefs.v1') || '{}');
    p.movingBackground = false;
    p.lyricsInNowPlaying = true;
    localStorage.setItem('cadence.prefs.v1', JSON.stringify(p));
  } catch {}

  let vt = 0;
  const base = 1700000000000;
  Object.defineProperty(window, '__vt', {
    value: { set(ms) { vt = ms; }, get() { return vt; }, base },
  });
  const nativeNow = performance.now.bind(performance);
  window.__nativeNow = nativeNow;
  Object.defineProperty(performance, 'now', { value: () => vt, configurable: true });
  Date.now = () => base + vt;

  // One manual 60 Hz rAF: the harness flushes each frame's callbacks at its virtual time.
  let nextId = 1;
  const rafQueue = new Map();
  window.requestAnimationFrame = (cb) => { const id = nextId++; rafQueue.set(id, cb); return id; };
  window.cancelAnimationFrame = (id) => { rafQueue.delete(id); };
  window.__flushRaf = (t) => {
    vt = t;
    const cbs = [...rafQueue.values()];
    rafQueue.clear();
    for (const cb of cbs) {
      try { cb(t); } catch (e) { console.error('rAF callback failed', e); }
    }
  };

  // Word timing reads document.timeline.currentTime; put it on the same virtual clock.
  const fakeTimeline = {};
  Object.defineProperty(fakeTimeline, 'currentTime', { get: () => vt, configurable: true });
  try {
    Object.defineProperty(Document.prototype, 'timeline', { configurable: true, get: () => fakeTimeline });
  } catch {
    try { Object.defineProperty(document, 'timeline', { configurable: true, get: () => fakeTimeline }); } catch {}
  }

  // Mark WAAPI animations whose time wordSync drives in virtual-clock coordinates.
  const nativeStart = Object.getOwnPropertyDescriptor(Animation.prototype, 'startTime');
  const nativeCurrent = Object.getOwnPropertyDescriptor(Animation.prototype, 'currentTime');
  if (nativeStart && nativeStart.set && nativeStart.get) {
    Object.defineProperty(Animation.prototype, 'startTime', {
      configurable: true,
      get() { return nativeStart.get.call(this); },
      set(v) {
        if (typeof v === 'number') { this.__ws = true; this.__vtStart = v; this.__vtDirect = undefined; }
        nativeStart.set.call(this, v);
      },
    });
  }
  if (nativeCurrent && nativeCurrent.set && nativeCurrent.get) {
    Object.defineProperty(Animation.prototype, 'currentTime', {
      configurable: true,
      get() { return nativeCurrent.get.call(this); },
      set(v) {
        if (typeof v === 'number') { this.__ws = true; this.__vtDirect = v; }
        nativeCurrent.set.call(this, v);
      },
    });
  }
  let frame = 0;
  window.__setAnimFrame = (f) => { frame = f; };
  const states = new WeakMap();
  const forceStyle = () => {
    for (const el of document.querySelectorAll('[data-lyric]')) {
      const cs = getComputedStyle(el);
      void cs.color; void cs.transform; void cs.translate; void cs.opacity; void cs.filter;
      for (const child of el.querySelectorAll('.w, .ch, .lyric-bg')) {
        const cc = getComputedStyle(child);
        void cc.color; void cc.transform; void cc.translate; void cc.opacity;
        void getComputedStyle(child, '::before').opacity;
        void getComputedStyle(child, '::after').maskPosition;
        void getComputedStyle(child, '::after').opacity;
      }
    }
    void document.documentElement.offsetHeight;
  };

  // ---- CSS transitions on lyric elements, emulated deterministically ----
  // Chromium's paused/seeked transitions on lyric ancestors leave composited glyph masks stale,
  // so the harness disables those transitions in CSS and evaluates the same 810 ms/400 ms
  // --spring-lyric curves here, writing the animated values as inline styles.
  const SPRING = [0, 0.03, 0.1, 0.19, 0.287, 0.383, 0.473, 0.555, 0.627, 0.69, 0.743, 0.789, 0.827, 0.859, 0.886, 0.907, 0.925, 0.94, 0.952, 0.961, 0.969, 0.975, 0.98, 0.984, 0.987, 0.99, 0.992, 0.994, 0.995, 0.996, 0.997, 0.998, 1];
  const spring = (p) => {
    if (p <= 0) return 0;
    if (p >= 1) return 1;
    const at = p * (SPRING.length - 1);
    const i = Math.floor(at);
    return SPRING[i] + (SPRING[i + 1] - SPRING[i]) * (at - i);
  };
  // Use Chromium's colour conversion without an 8-bit canvas round trip.
  const colorProbe = document.createElement('span');
  colorProbe.hidden = true;
  const parseColor = (str) => {
    if (!colorProbe.isConnected) document.body.append(colorProbe);
    colorProbe.style.color = `oklab(from ${str} l a b / alpha)`;
    const value = getComputedStyle(colorProbe).color;
    const [l, a, b, alpha = 1] = value.slice(6, -1).split(/[\s/]+/).map(Number);
    return [l, a, b, alpha];
  };
  const mixColor = (a, b, k) => {
    const aa = a[3], ab = b[3];
    const alpha = aa + (ab - aa) * k;
    if (alpha <= 1e-6) return [0, 0, 0, 0];
    const ch = (i) => (a[i] * aa * (1 - k) + b[i] * ab * k) / alpha;
    return [ch(0), ch(1), ch(2), alpha];
  };
  const colorStr = ([l, a, b, alpha]) => `oklab(${l} ${a} ${b} / ${alpha})`;
  const mixFilter = (a, b, k) => {
    if (a.type === b.type) {
      if (a.type === 'blur') return { type: 'blur', r: a.r + (b.r - a.r) * k };
      if (a.type === 'drop') return { type: 'drop', blur: a.blur + (b.blur - a.blur) * k, a: a.a + (b.a - a.a) * k };
      return { type: 'none' };
    }
    if (a.type === 'none') {
      if (b.type === 'blur') return { type: 'blur', r: b.r * k };
      if (b.type === 'drop') return { type: 'drop', blur: b.blur * k, a: b.a * k };
      return { type: 'none' };
    }
    if (b.type === 'none') {
      if (a.type === 'blur') return { type: 'blur', r: a.r * (1 - k) };
      if (a.type === 'drop') return { type: 'drop', blur: a.blur * (1 - k), a: a.a * (1 - k) };
      return { type: 'none' };
    }
    return b; // Incompatible filter lists do not start a CSS transition.
  };
  const filterStr = (f) => {
    if (f.type === 'blur') return f.r < 0.005 ? 'none' : `blur(${f.r.toFixed(4)}px)`;
    if (f.type === 'drop') return `drop-shadow(0px 0px ${f.blur.toFixed(4)}px rgba(0,0,0,${f.a.toFixed(5)}))`;
    return 'none';
  };
  const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
  const mixVal = (a, b, k, kind) => {
    if (kind === 'color') return mixColor(a, b, k);
    if (kind === 'filter') return mixFilter(a, b, k);
    return a + (b - a) * k;
  };
  const evalProp = (prop, t) => {
    if (!prop) return null;
    if (prop.dur <= 0) return prop.to;
    const p = Math.max(0, Math.min(1, (t - prop.start) / prop.dur));
    return mixVal(prop.from, prop.to, spring(p), prop.kind);
  };
  const elemStates = new WeakMap();
  const stateOf = (el, kind) => {
    let s = elemStates.get(el);
    if (!s) { s = { kind, props: {}, last: {} }; elemStates.set(el, s); }
    return s;
  };
  const aim = (s, name, target, t, dur, kind) => {
    const prev = s.props[name];
    if (prev && same(prev.to, target)) return;
    const cur = prev ? evalProp(prev, t) : null;
    if (!prev || cur === null || dur <= 0) {
      s.props[name] = { from: target, to: target, start: t, dur: 0, kind };
    } else {
      s.props[name] = { from: cur, to: target, start: t, dur, kind };
    }
  };
  const emulate = (t) => {
    const scroller = document.querySelector('.lyrics-scroll');
    if (!scroller) return;
    const scrollerHover = scroller.matches(':hover');
    const nowPlaying = !!scroller.closest('.npf-lyrics');
    const lines = [...scroller.querySelectorAll('[data-lyric]')];
    const pState = new Map();
    for (const p of lines) {
      const s = stateOf(p, 'p');
      const key = `${p.className}|${p.matches(':hover') ? 1 : 0}|${scrollerHover ? 1 : 0}`;
      if (s.key !== key) {
        const oldColor = p.style.color;
        p.style.removeProperty('color');
        const targetColor = parseColor(getComputedStyle(p).color);
        p.style.color = oldColor;
        aim(s, 'color', targetColor, t, 810, 'color');
        s.key = key;
      }
      const curColor = evalProp(s.props.color, t);
      pState.set(p, { state: s, color: curColor });
      const active = p.classList.contains('active');
      const hovered = p.matches(':hover');
      let scale = 1;
      if (nowPlaying && active && !reduced) scale = 1.04;
      aim(s, 'scale', scale, t, 810, 'num');
      const curScale = evalProp(s.props.scale, t);
      if (curScale !== 1 || scale !== 1) p.style.transform = `scale(${curScale.toFixed(5)})`;
      else p.style.removeProperty('transform');
      let filter = { type: 'none' };
      if (nowPlaying && !reduced) {
        const wt = p.classList.contains('wt');
        if (active && !wt) filter = { type: 'none' };
        else if (active && wt) filter = { type: 'drop', blur: 14, a: 0.4 };
        else if (scrollerHover) filter = { type: 'none' };
        else if (p.classList.contains('p1')) filter = { type: 'none' };
        else if (p.classList.contains('past')) filter = { type: 'blur', r: 1.2 };
        else if (p.classList.contains('d1')) filter = { type: 'none' };
        else if (p.classList.contains('d2')) filter = { type: 'blur', r: 0.45 };
        else filter = { type: 'blur', r: 1 };
      }
      aim(s, 'filter', filter, t, 810, 'filter');
      const curFilter = evalProp(s.props.filter, t);
      const fstr = filterStr(curFilter);
      if (fstr === 'none' && filter.type === 'none') p.style.removeProperty('filter');
      else p.style.filter = fstr;
      p.style.color = colorStr(curColor);
    }
    for (const p of lines) {
      const ps = pState.get(p);
      const pCurColor = ps.color;
      const active = p.classList.contains('active');
      const sing = p.classList.contains('sing');
      const leaving = p.classList.contains('leaving');
      const ws = p.querySelectorAll('.w');
      for (const w of ws) {
        const s = stateOf(w, 'w');
        const split = w.classList.contains('split');
        const key = `${p.className}`;
        if (sing && !leaving) {
          if (s.key !== key) {
            const oldW = w.style.color;
            const oldP = p.style.color;
            w.style.removeProperty('color');
            p.style.removeProperty('color');
            const target = parseColor(getComputedStyle(w).color);
            w.style.color = oldW;
            p.style.color = oldP;
            if (s.props.color) aim(s, 'color', target, t, 810, 'color');
            else s.props.color = { from: pCurColor, to: target, start: t, dur: 810, kind: 'color' };
            s.key = key;
          }
          w.style.color = colorStr(evalProp(s.props.color, t));
        } else {
          // Inherits the line's colour (or jumps to it while leaving, with transition: none).
          s.props.color = { from: pCurColor, to: pCurColor, start: t, dur: 0, kind: 'color' };
          s.key = null;
          w.style.color = colorStr(pCurColor);
        }
        if (split && !w.hasAttribute('data-wrap')) {
          const em = parseFloat(getComputedStyle(w).fontSize) || 0;
          const energy = reduced ? 0 : (parseFloat(w.style.getPropertyValue('--lyric-energy')) || 0);
          const target = -0.045 * em * energy;
          aim(s, 'translate', target, t, 400, 'num');
          const y = evalProp(s.props.translate, t);
          w.style.translate = `0px ${y.toFixed(4)}px`;
        } else {
          w.style.removeProperty('translate');
        }
      }
      const bg = p.querySelector('.lyric-bg');
      if (bg) {
        const s = stateOf(bg, 'bg');
        const target = active || sing ? 1 : 0.8;
        aim(s, 'opacity', target, t, 810, 'num');
        bg.style.opacity = evalProp(s.props.opacity, t).toFixed(5);
      }
    }
  };

  // Pause and seek every remaining CSS transition/animation and WAAPI animation to the virtual frame.
  window.__seekAnimations = (t, frameIndex) => {
    forceStyle();
    const anims = document.getAnimations();
    for (const anim of anims) {
      if (anim.__ws) {
        try {
          if (anim.playbackRate !== 0) anim.playbackRate = 0;
          if (anim.__vtDirect !== undefined) {
            nativeCurrent.set.call(anim, anim.__vtDirect);
          } else if (anim.__vtStart !== undefined) {
            nativeCurrent.set.call(anim, t - anim.__vtStart);
          }
        } catch {}
        continue;
      }
      let st = states.get(anim);
      if (!st) {
        st = { birth: t };
        states.set(anim, st);
      }
      try {
        if (anim.playbackRate !== 0) anim.playbackRate = 0;
        nativeCurrent.set.call(anim, t - st.birth);
      } catch {}
    }
    emulate(t);
    forceStyle();
  };
})();
