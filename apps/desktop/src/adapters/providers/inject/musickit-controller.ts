/**
 * Injected controller for the Apple Music route.
 *
 * Preferred path — Sidra precedent: music.apple.com configures its own
 * MusicKit instance, so `MusicKit.getInstance()` returns a fully working SDK
 * (developer token included) with no paid key anywhere. Fallback: scrape the
 * developer token out of the page's own bootstrap JSON and configure our own
 * instance — still Apple's free web token, still no Apple Developer Program.
 *
 * Everything the main process does goes through `window.__cadenceCtl`.
 * Player state flows back via `emit(name, data)` -> the provider preload
 * bridge -> ProviderSession listeners.
 *
 * Audio settings arrive in `window.__cadenceAudioConfig`, set by the prelude
 * that `musickitInjectScript` puts in front of the controller.
 */

export interface MusicKitAudioConfig {
  /** Web Audio context rate; null keeps the browser default. */
  readonly contextRate: number | null;
  readonly lyricAudio?: boolean;
  /** How far apart spectrum frames are. Without it they come every 50 ms and are only good for lyrics. */
  readonly spectrumMs?: number | undefined;
  /** How long the sound waits after it was analysed, so a frame is known before its sound is heard. */
  readonly aheadMs?: number | undefined;
  readonly eqBands: readonly { freqHz: number; gainDb: number }[];
}

/** The controller with the current audio settings in front of it. */
export function musickitInjectScript(config: MusicKitAudioConfig): string {
  return `window.__cadenceAudioConfig = ${JSON.stringify(config)};\n${MUSICKIT_CONTROLLER_JS}`;
}

export const MUSICKIT_CONTROLLER_JS = String.raw`
(() => {
  if (window.__cadenceCtl) return true;
  // Single-flight: concurrent injects (adapter prepare + did-finish-load)
  // share one install instead of racing the async MusicKit wait below.
  if (window.__cadenceCtlPromise) return window.__cadenceCtlPromise;
  const emit = (name, data) => {
    try { window.__cadenceBridge && window.__cadenceBridge.emit(name, data); } catch (e) {}
  };
  window.__cadenceCtlPromise = (async () => {
  try {

  async function waitForMK(tries = 480) {
    for (let i = 0; i < tries; i++) {
      if (window.MusicKit) return window.MusicKit;
      await new Promise(r => setTimeout(r, 25));
    }
    return null;
  }
  const MK = await waitForMK();
  if (!MK) { emit('error', { message: 'MusicKit JS not present on this page' }); return false; }
  const requestedBitrate = Number(MK.PlaybackBitrate && MK.PlaybackBitrate.HIGH) || 256;

  // Wait for the site itself to configure an instance (it may do so lazily).
  let mk = null;
  for (let i = 0; i < 480 && !mk; i++) {
    try { mk = MK.getInstance(); } catch (e) { /* not configured yet */ }
    if (!mk) await new Promise(r => setTimeout(r, 25));
  }
  if (!mk) {
    // Fallback: reuse the developer token the page itself ships with.
    let devToken = null;
    try {
      for (const s of document.scripts) {
        if (s.id === 'serialized-server-data' || /application\/json/.test(s.type)) {
          const m = String(s.textContent || '').match(/"token"\s*:\s*"(eyJ[^"]+)"/);
          if (m) { devToken = m[1]; break; }
        }
      }
      if (!devToken) {
        const m = document.documentElement.innerHTML.match(/"token"\s*:\s*"(eyJ[^"]+)"/);
        if (m) devToken = m[1];
      }
    } catch (e) {}
    if (!devToken) { emit('needDeveloperToken', {}); return false; }
    try {
      mk = await MK.configure({ developerToken: devToken, bitrate: requestedBitrate, app: { name: 'Cadence', build: '0.1.0' } });
    } catch (e) {
      emit('error', { message: 'MusicKit configure failed: ' + (e && e.message || e) });
      return false;
    }
  }
  if (!mk) { emit('error', { message: 'MusicKit instance unavailable' }); return false; }

  function requestHighQuality() {
    try { mk.bitrate = requestedBitrate; }
    catch (e) { emit('error', { message: 'Apple Music high-quality playback could not be requested.' }); }
  }
  requestHighQuality();

  // A hot Apple Music track measured +1.1 dBTP after decoding. Two dB of
  // fixed headroom preserves its waveform and leaves room for inter-sample peaks.
  const outputHeadroom = Math.pow(10, -2 / 20);
  const initialVolume = Number(mk.volume);
  let outputVolume = Math.max(0, Math.min(1, Number.isFinite(initialVolume) ? initialVolume : 1)) * outputHeadroom;
  let seekGain = 1;
  // Counts seeks: one that is no longer the latest ends at once.
  let seekSequence = 0;
  function applyOutputVolume() {
    const volume = outputVolume * seekGain;
    if (mk.volume !== volume) mk.volume = volume;
  }
  async function fadeSeek(from, to, sequence) {
    for (let i = 1; i <= 5; i++) {
      await new Promise(resolve => setTimeout(resolve, 5));
      if (sequence !== seekSequence) return;
      seekGain = from + (to - from) * i / 5;
      applyOutputVolume();
    }
  }
  applyOutputVolume();

  const STATES = (MK && MK.PlaybackStates) || {
    none: 0, loading: 1, playing: 2, paused: 3, stopped: 4,
    ended: 5, seeking: 6, waiting: 7, stalled: 8, completed: 9,
  };

  // --- Web Audio graph ----------------------------------------------------
  // Routing an element into Web Audio cannot be undone, so the graph is
  // used only for EQ, a requested context rate or live lyrics. Volume and the output
  // margin stay on mk.volume: Chromium applies the element's volume before
  // its audio enters the graph, so level is the same on either path.
  //   element -> source -> input -> dry ------------------> trim -> (ahead) -> destination
  //                              \-> peaking x N -> wet -/
  // With aheadMs the sound then waits in a delay line. The spectrum is taken before it, so whoever
  // draws on the beat knows of a drum before it is heard.
  const audioConfig = window.__cadenceAudioConfig || {};
  const configRate = Number(audioConfig.contextRate);
  const requestedRate = Number.isInteger(configRate) && configRate >= 8000 && configRate <= 384000
    ? configRate : null;
  const AudioCtor = window.AudioContext || window.webkitAudioContext || null;
  const EQ_RAMP_S = 0.03;
  const spectrumMs = Number(audioConfig.spectrumMs) || 0;
  const aheadMs = Math.max(0, Math.min(500, Number(audioConfig.aheadMs) || 0));
  const graph = {
    state: AudioCtor ? 'direct' : 'unsupported',
    error: null,
    ctx: null, input: null, dry: null, trim: null, aheadMs: 0,
    wet: null, filters: [], filterKey: '',
    element: null,
    sources: new WeakMap(),
    rejected: new WeakSet(),
    resuming: false,
    suspendedTicks: 0,
    reported: false,
  };

  function normalizeBands(list) {
    if (!Array.isArray(list)) return [];
    return list.slice(0, 32)
      .filter(b => b && Number.isFinite(b.freqHz) && Number.isFinite(b.gainDb))
      .map(b => ({ freqHz: b.freqHz, gainDb: b.gainDb }));
  }
  let eqBands = normalizeBands(audioConfig.eqBands);
  // The engine skips bands this close to 0 dB; so does the page.
  const audibleGain = g => Math.abs(g) > 0.01 ? g : 0;
  const eqActive = () => eqBands.some(b => audibleGain(b.gainDb) !== 0);
  const wantGraph = () => requestedRate !== null || eqActive() ||
    (audioConfig.lyricAudio === true && !!AudioCtor);

  function reportGraphError(message) {
    graph.error = message;
    if (graph.reported) return;
    graph.reported = true;
    emit('error', { message });
  }

  // RBJ peaking magnitude in dB, Q = 1: the engine's and Web Audio's formula.
  function peakingDb(freq, gainDb, at, rate) {
    const A = Math.pow(10, gainDb / 40);
    const w0 = 2 * Math.PI * freq / rate;
    const alpha = Math.sin(w0) / 2;
    const c0 = Math.cos(w0);
    const b0 = 1 + alpha * A, b1 = -2 * c0, b2 = 1 - alpha * A;
    const a0 = 1 + alpha / A, a1 = -2 * c0, a2 = 1 - alpha / A;
    const w = 2 * Math.PI * at / rate;
    const c1 = Math.cos(w), s1 = Math.sin(w), c2 = Math.cos(2 * w), s2 = Math.sin(2 * w);
    const nr = b0 + b1 * c1 + b2 * c2, ni = b1 * s1 + b2 * s2;
    const dr = a0 + a1 * c1 + a2 * c2, di = a1 * s1 + a2 * s2;
    return 10 * Math.log10((nr * nr + ni * ni) / (dr * dr + di * di));
  }

  // Highest gain of the whole band stack, so boosts can be paid for with an
  // equal cut and never push already-hot peaks into Chromium's clamp.
  function eqPeakDb(bands, rate) {
    const live = bands.filter(b => b.gainDb !== 0);
    if (!live.length) return 0;
    const top = Math.min(20000, rate / 2 - 1);
    const probes = live.map(b => b.freqHz);
    for (let i = 0; i <= 240; i++) probes.push(20 * Math.pow(top / 20, i / 240));
    let peak = 0;
    for (const at of probes) {
      let db = 0;
      for (const b of live) db += peakingDb(b.freqHz, b.gainDb, at, rate);
      if (db > peak) peak = db;
    }
    return peak;
  }

  function setParam(param, value, now, ramp) {
    try {
      if (!ramp) { param.cancelScheduledValues(0); param.value = value; return; }
      // Hold wherever a running ramp has got to, then glide; a jump clicks.
      if (typeof param.cancelAndHoldAtTime === 'function') param.cancelAndHoldAtTime(now);
      else { param.cancelScheduledValues(now); param.setValueAtTime(param.value, now); }
      param.linearRampToValueAtTime(value, now + EQ_RAMP_S);
    } catch (e) { param.value = value; }
  }

  function applyEq(ramp) {
    const ctx = graph.ctx;
    if (!ctx) return;
    const now = ctx.currentTime;
    const rate = ctx.sampleRate;
    const active = eqActive();
    const bands = eqBands.map(b => ({
      freqHz: Math.min(rate / 2 - 1, Math.max(10, b.freqHz)),
      gainDb: audibleGain(b.gainDb),
    }));
    const key = active ? bands.map(b => b.freqHz).join(',') : '';
    const trim = Math.pow(10, -eqPeakDb(active ? bands : [], rate) / 20);
    if (key === graph.filterKey) {
      // Same bands: glide the gains, no rewiring.
      graph.filters.forEach((f, i) => setParam(f.gain, bands[i].gainDb, now, ramp));
      setParam(graph.trim.gain, trim, now, ramp);
      return;
    }
    let next = null;
    if (active) {
      // Build the new chain off to the side; the live path is untouched
      // until it is complete.
      const filters = [];
      let wet = null;
      try {
        for (const b of bands) {
          const f = ctx.createBiquadFilter();
          f.type = 'peaking';
          f.frequency.value = b.freqHz;
          f.Q.value = 1;
          f.gain.value = b.gainDb;
          if (filters.length) filters[filters.length - 1].connect(f);
          filters.push(f);
        }
        wet = ctx.createGain();
        wet.gain.value = 0;
        filters[filters.length - 1].connect(wet);
        wet.connect(graph.trim);
        graph.input.connect(filters[0]);
      } catch (e) {
        // input -> filters is the last connection made, so the live path
        // never saw this chain.
        for (const f of filters) { try { f.disconnect(); } catch (e2) {} }
        if (wet) { try { wet.disconnect(); } catch (e2) {} }
        reportGraphError('Apple Music EQ could not be applied: ' + (e && e.message || e));
        return;
      }
      next = { filters, wet };
    }
    const old = graph.wet ? { filters: graph.filters, wet: graph.wet } : null;
    // Crossfade from the current path to the new one.
    setParam(graph.dry.gain, active ? 0 : 1, now, ramp);
    if (next) setParam(next.wet.gain, 1, now, ramp);
    if (old) setParam(old.wet.gain, 0, now, ramp);
    setParam(graph.trim.gain, trim, now, ramp);
    graph.filters = next ? next.filters : [];
    graph.wet = next ? next.wet : null;
    graph.filterKey = key;
    if (old) {
      const drop = () => {
        try { graph.input.disconnect(old.filters[0]); } catch (e) {}
        try { old.wet.disconnect(); } catch (e) {}
      };
      if (ramp) setTimeout(drop, EQ_RAMP_S * 1000 + 50); else drop();
    }
  }

  // How long after leaving the element a sample is heard, in ms, while attached: the wait in the
  // delay line, Web Audio's own buffer and the hardware's.
  let lastOutputMs = 0;
  function outputMs() {
    const ctx = graph.ctx;
    if (!ctx || graph.state !== 'attached') return 0;
    if (ctx.state === 'running') {
      const base = Number.isFinite(ctx.baseLatency) ? ctx.baseLatency : 0;
      let out = Number.isFinite(ctx.outputLatency) ? ctx.outputLatency : 0;
      if (out <= 0 && typeof ctx.getOutputTimestamp === 'function') {
        try {
          const ts = ctx.getOutputTimestamp();
          if (ts && Number.isFinite(ts.contextTime) && ts.contextTime > 0 &&
              Number.isFinite(ts.performanceTime) && ts.performanceTime > 0) {
            const ageS = Math.max(0, (performance.now() - ts.performanceTime) / 1000);
            const measured = ctx.currentTime - ts.contextTime - ageS;
            if (Number.isFinite(measured) && measured > base && measured < 1.0) {
              out = measured - base;
            }
          }
        } catch (e) {}
      }
      lastOutputMs = Math.max(0, Math.min(1000, (base + out) * 1000)) + graph.aheadMs;
    }
    return lastOutputMs;
  }
  // For what is read off the playhead, less the ~20 ms a frame takes to reach the screen, so
  // wired speakers stay crisp while USB DACs and Bluetooth are still compensated.
  function webAudioLatencyMs() {
    const ms = outputMs();
    return graph.aheadMs + Math.max(0, Math.round(ms - graph.aheadMs) - 20);
  }

  // When the newest analysed sample is heard, on the wall clock. Sound is rendered in blocks of up
  // to 23 ms and timers fire late, so "now" says little; the context counts its samples exactly.
  // What the two clocks differ by hardly moves, and its average is steady to under a millisecond.
  let clocksApartMs = null;
  function newestHeardAt(ctx) {
    const audioMs = ctx.currentTime * 1000;
    const apart = Date.now() - audioMs;
    clocksApartMs = clocksApartMs === null || Math.abs(apart - clocksApartMs) > 60
      ? apart : clocksApartMs + (apart - clocksApartMs) * 0.05;
    return audioMs + clocksApartMs + outputMs();
  }

  // A read-only branch before EQ. Match the native graph's 48 logarithmic
  // bands. Only levels ever leave the player, never the audio samples.
  function observeMusic(ctx, input) {
    if (!audioConfig.lyricAudio || !ctx.createAnalyser) return;
    const analyser = ctx.createAnalyser();
    // 43 ms of music at any rate. A Mac that plays at 96 kHz would give half as much, and its kicks blur.
    analyser.fftSize = 2048 * 2 ** Math.min(3, Math.max(0, Math.round(Math.log2(ctx.sampleRate / 48000))));
    // Smoothing smears a drum's start over the frames after it.
    analyser.smoothingTimeConstant = spectrumMs ? 0 : 0.3;
    const bins = new Float32Array(analyser.frequencyBinCount);
    const waveform = new Float32Array(analyser.fftSize);
    const edge = i => 20 * Math.pow(1000, i / 48) * analyser.fftSize / ctx.sampleRate;
    const ranges = Array.from({length: 48}, (_, i) => [Math.floor(edge(i)), Math.min(bins.length, Math.ceil(edge(i + 1)))]);
    input.connect(analyser);
    // A drum's start shows some 4 ms later through the analyser's Blackman window than through the
    // engine's Hann window, and what follows the beat is tuned to the engine.
    const WINDOW_MS = 4;
    let seenS = -1;
    const timer = setInterval(() => {
      if (changingQueue || mk.playbackState !== STATES.playing || !mk.nowPlayingItem ||
          graph.state !== 'attached' || ctx.state !== 'running') return;
      // Each block of sound once: looking again before the next one shows nothing new.
      if (spectrumMs && ctx.currentTime >= seenS && (ctx.currentTime - seenS) * 1000 < spectrumMs * 0.7) return;
      seenS = ctx.currentTime;
      try {
        analyser.getFloatFrequencyData(bins);
        analyser.getFloatTimeDomainData(waveform);
        let peak = 0;
        for (const sample of waveform) peak = Math.max(peak, Math.abs(sample));
        const bands = ranges.map(([lo, hi]) => {
          let db = -100;
          for (let i = lo; i < hi; i++) if (bins[i] > db) db = bins[i];
          return Math.min(0, db);
        });
        emit('spectrum', {
          playbackAttempt,
          nowPlayingId: String(mk.nowPlayingItem.id),
          bands,
          peak,
          atMs: spectrumMs ? newestHeardAt(ctx) - WINDOW_MS : Date.now() + webAudioLatencyMs(),
        });
      } catch (e) {
        clearInterval(timer);
        input.disconnect(analyser);
      }
    }, spectrumMs ? 8 : 50);
  }

  /** Holds the sound back by about aheadMs. */
  function delayLine(ctx) {
    // A whole number of samples as the delay reads it, or it would blend neighbours and dull the top.
    const want = Math.round(aheadMs * ctx.sampleRate / 1000);
    let frames = want, off = Infinity;
    for (let n = want; n < want + 128; n++) {
      const miss = Math.abs(Math.fround(n / ctx.sampleRate) * ctx.sampleRate - n);
      if (miss < off) { off = miss; frames = n; }
    }
    const ahead = ctx.createDelay(1);
    ahead.delayTime.value = frames / ctx.sampleRate;
    graph.aheadMs = frames / ctx.sampleRate * 1000;
    return ahead;
  }

  function ensureContext() {
    if (graph.ctx) return graph.ctx;
    // Default rate unless asked: a sampleRate argument makes Chromium
    // resample everything the page plays to that rate.
    const ctx = requestedRate !== null ? new AudioCtor({ sampleRate: requestedRate }) : new AudioCtor();
    try {
      const input = ctx.createGain();
      const dry = ctx.createGain();
      const trim = ctx.createGain();
      // The whole path reaches the destination before any element is routed in.
      input.connect(dry);
      dry.connect(trim);
      if (aheadMs) trim.connect(delayLine(ctx)).connect(ctx.destination);
      else trim.connect(ctx.destination);
      Object.assign(graph, { ctx, input, dry, trim });
    } catch (e) {
      try { ctx.close(); } catch (e2) {}
      throw e;
    }
    try {
      ctx.addEventListener('statechange', () => {
        if (ctx.state !== 'running' && mk.playbackState === STATES.playing) resumeContext();
        post(false);
      });
    } catch (e) {}
    applyEq(false);
    // A missing or restricted analyser must never affect the output path.
    try { observeMusic(ctx, graph.input); } catch (e) {}
    return ctx;
  }

  function resumeContext() {
    const ctx = graph.ctx;
    if (!ctx || ctx.state === 'running' || ctx.state === 'closed' || graph.resuming) return;
    graph.resuming = true;
    Promise.resolve()
      .then(() => ctx.resume())
      .catch(() => {})
      .then(() => {
        graph.resuming = false;
        if (ctx.state === 'running') { ensureGraph(); post(false); }
      });
  }

  function findElement() {
    try {
      const byId = document.getElementById('apple-music-player');
      if (byId) return byId;
      for (const el of document.querySelectorAll('audio')) {
        if (/^blob:/.test(el.currentSrc || el.src || '')) return el;
      }
    } catch (e) {}
    return null;
  }

  function attach(el) {
    let source = graph.sources.get(el);
    if (!source) {
      try {
        source = graph.ctx.createMediaElementSource(el);
      } catch (e) {
        // Already routed elsewhere: the element keeps the path it has.
        graph.rejected.add(el);
        reportGraphError('Apple Music EQ could not reach the player: ' + (e && e.message || e));
        return;
      }
      graph.sources.set(el, source);
      try { source.connect(graph.input); }
      catch (e) {
        // The element now only sounds through Web Audio; never leave it unconnected.
        try { source.connect(graph.ctx.destination); graph.aheadMs = 0; } catch (e2) {}
        reportGraphError('Apple Music EQ could not be connected: ' + (e && e.message || e));
        return;
      }
    }
    graph.element = el;
    graph.state = 'attached';
  }

  function ensureGraph() {
    // Once built, the graph keeps following MusicKit's element even with EQ flat.
    if (graph.state === 'failed' || (!graph.ctx && !wantGraph())) return;
    if (graph.state === 'unsupported') {
      reportGraphError('Apple Music EQ is unavailable: this page has no Web Audio.');
      return;
    }
    let ctx;
    try { ctx = ensureContext(); }
    catch (e) {
      graph.state = 'failed';
      reportGraphError('Apple Music EQ is unavailable; playing without it. ' + (e && e.message || e));
      return;
    }
    if (ctx.state !== 'running') resumeContext();
    const el = findElement();
    // Only MediaSource streams (blob: URLs) are same-origin; a cross-origin
    // file routed into Web Audio plays as silence. A stopped context would
    // silence the element too, so it stays direct until the context runs.
    if (el && el !== graph.element && !graph.rejected.has(el) &&
        ctx.state === 'running' && /^blob:/.test(el.currentSrc || el.src || '')) {
      attach(el);
    }
    if (!graph.element) graph.state = 'waiting';
  }

  // Play must not start into a stopped context.
  async function readyGraph() {
    ensureGraph();
    const ctx = graph.ctx;
    if (!ctx || ctx.state === 'running' || ctx.state === 'closed') return;
    try { await Promise.race([ctx.resume(), new Promise(r => setTimeout(r, 1500))]); } catch (e) {}
    ensureGraph();
  }

  function watchGraph() {
    ensureGraph();
    const ctx = graph.ctx;
    if (!ctx || graph.state !== 'attached' || ctx.state === 'running' ||
        mk.playbackState !== STATES.playing) { graph.suspendedTicks = 0; return; }
    resumeContext();
    if (++graph.suspendedTicks === 4) {
      emit('error', { message: 'Apple Music output is stalled: its Web Audio context is ' + ctx.state + '.' });
    }
  }

  function apiImpl() {
    const a = mk.api;
    if (!a) return null;
    if (typeof a.music === 'function') return { music: a.music.bind(a), raw: a };
    if (a.v3 && typeof a.v3.music === 'function') return { music: a.v3.music.bind(a.v3), raw: a };
    return { music: null, raw: a };
  }

  async function amp(path, params, method) {
    const a = apiImpl();
    if (!a) throw new Error('mk.api unavailable');
    const m = String(method || 'GET').toLowerCase();
    if (m === 'get' && a.music) {
      const r = await a.music(path, params || {});
      // mk.api.music resolves {url,status,text}; parse for callers.
      if (r && typeof r.text === 'string') { try { return JSON.parse(r.text); } catch (e) { return r; } }
      if (r && r.data !== undefined) return r;
      return r;
    }
    const verb = a.raw && typeof a.raw[m] === 'function' ? a.raw[m].bind(a.raw) : null;
    if (!verb) throw new Error('mk.api has no ' + m + ' method');
    return verb(path, params || {});
  }

  let accountStorefront = null;
  let accountToken = null;
  async function storefront() {
    if (!mk.isAuthorized) return mk.storefrontId || 'us';
    // The site's /us/browse bootstrap can be signed into an Indian account.
    // Preview requests tolerate this; full playback rejects CONTENT_EQUIVALENT.
    if (!accountStorefront || accountToken !== mk.musicUserToken) {
      const response = await amp('/v1/me/storefront');
      const id = response && response.data && response.data[0] && response.data[0].id;
      if (typeof id !== 'string' || !/^[a-z]{2}$/.test(id)) {
        throw new Error('Could not determine your Apple Music account region. Try again.');
      }
      accountStorefront = id;
      accountToken = mk.musicUserToken;
    }
    mk.storefrontId = accountStorefront;
    return accountStorefront;
  }

  // Select previews for anonymous catalog items and full audio for subscribers.
  let anonymousPreview = false;
  async function configurePlayback(allowPreview) {
    if (!mk.isAuthorized) {
      if (!allowPreview) throw new Error('Sign in to Apple Music to play full songs.');
      mk.previewOnly = true;
      anonymousPreview = true;
      return;
    }
    const subscribed = typeof mk.hasMusicSubscription === 'function'
      ? await mk.hasMusicSubscription() : await mk.hasMusicSubscription;
    if (subscribed === false) throw new Error('An active Apple Music subscription is required to play full songs.');
    await storefront();
    // music.apple.com can leave its shared SDK in PREVIEW_ONLY even for a
    // signed-in subscriber. This public setter selects protected full audio.
    mk.previewOnly = false;
    anonymousPreview = false;
    requestHighQuality();
  }

  // --- queue bookkeeping -------------------------------------------------
  // We mirror the coordinator's intent minimally: the mk queue always holds
  // [current, successor]. Keep the inserted queue slot so edits remove only
  // that entry, even when the provider has resolved it to a different ID.
  let appended = null;
  let changingQueue = false;
  let playbackAttempt = 0;
  // Counts starts and stops: a start that is no longer the latest gives up at its next step.
  let startSequence = 0;
  // The sequence of the last stop. While it is the newest, nothing has been chosen since.
  let stopSequence = 0;
  let lastPlaying = null;
  let fullTailSince = null;

  function beginQueueChange(attempt) {
    playbackAttempt = attempt;
    lastPlaying = null;
    fullTailSince = null;
    changingQueue = true;
  }

  /** Claims the player for one start. The returned check throws once it was stopped or overtaken. */
  function claimStart() {
    const mine = ++startSequence;
    return () => { if (mine !== startSequence) throw new Error('This start was stopped.'); };
  }

  function queueInfo() {
    const q = mk.queue;
    const items = (q && q.items) || [];
    const pos = q && typeof q.position === 'number' ? q.position : -1;
    const next = pos >= 0 && items[pos + 1] ? items[pos + 1] : null;
    return {
      position: pos,
      length: items.length,
      nextItemId: next ? String(next.id) : null,
    };
  }

  function itemSpecToQueueArg(spec) {
    // spec: {type:'song'|'library-song'|'station'|'album'|'playlist', id}
    if (spec.type === 'station') return { station: spec.id };
    if (spec.type === 'album') return { album: spec.id };
    if (spec.type === 'playlist') return { playlist: spec.id };
    // Library ids resolve through the plain {song:id} form — the {items:[…]}
    // form returns mk-007 NOT_FOUND for library-songs on current MusicKit.
    return { song: spec.id };
  }

  // --- start confirmation ------------------------------------------------
  // mk.play() resolves when MusicKit accepts the request, BEFORE the DRM
  // license and media load. A refused license (MEDIA_LICENSE) then only
  // fires mediaPlaybackError and MusicKit stops — so a start that returned
  // at mk.play() reported success over silence. Starts wait for real
  // playback (playing with a loaded stream) or the media error, bounded.
  const START_CONFIRM_MS = 6000;
  // A start that never settles must not hold the watcher (and swallow later
  // unsolicited media errors) past every caller's deadline.
  // Under the shortest caller deadline (resume's 9s eval).
  const START_WATCH_MAX_MS = 8000;
  const startWatchers = new Set();
  function mediaErrorInfo(e) {
    const text = String((e && (e.description || e.message || e.reason)) || e || '');
    const raw = text + ' ' + String(e && e.message || '') + ' ' + String(e && e.errorCode || '');
    const license = /MEDIA_LICENSE|-42585/i.test(raw);
    return { license, text: text.slice(0, 200) };
  }
  function mediaErrorMessage(info) {
    return info.license ? 'MEDIA_LICENSE: Apple Music refused the playback license.' : 'Apple Music playback failed: ' + (info.text || 'media error');
  }
  // One owner per failure: a start in flight rejects with it; otherwise it
  // is unsolicited and reported as an event.
  let lastMediaError = null;
  function onMediaError(e) {
    const info = mediaErrorInfo(e);
    lastMediaError = { info, at: Date.now() };
    if (startWatchers.size) { for (const w of [...startWatchers]) w(info); return; }
    emit('error', { message: mediaErrorMessage(info), ...(info.license ? { code: 'drm-license' } : {}) });
  }
  // The watcher is registered before the start call, so a refusal fired
  // while it is awaited is captured; polling begins only after it returns,
  // so the previous item's playing state cannot confirm the new start.
  function watchStart() {
    let fail = null;
    // A license refusal is the cause; a generic error after it must not hide it.
    const watcher = (info) => { if (!fail || (info.license && !fail.license)) fail = info; };
    const stop = () => { startWatchers.delete(watcher); clearTimeout(expiry); };
    const expiry = setTimeout(stop, START_WATCH_MAX_MS);
    startWatchers.add(watcher);
    const confirm = async (isTarget, checkClaim) => {
      try {
        const deadline = Date.now() + START_CONFIRM_MS;
        while (Date.now() < deadline) {
          checkClaim();
          if (fail) throw new Error(mediaErrorMessage(fail));
          if (mk.playbackState === STATES.playing && mk.currentPlaybackDuration > 0 && isTarget()) return;
          await new Promise(r => setTimeout(r, 100));
        }
        // A refusal that landed during the last wait still belongs to this start.
        if (fail) throw new Error(mediaErrorMessage(fail));
        throw new Error('MusicKit did not confirm that playback started.');
      } finally {
        stop();
      }
    };
    return { confirm, failure: () => fail, cancel: stop };
  }
  /** Run a start (play or skip) and confirm it plays. A refusal seen while
   * the start was awaited wins over the start's own generic rejection.
   * isTarget: the requested item is the one playing (a skip must not be
   * confirmed by the previous item still sounding). */
  async function confirmStart(begin, checkClaim, isTarget = () => true) {
    const began = Date.now();
    const start = watchStart();
    try { await begin(); }
    catch (e) {
      start.cancel();
      // After the watcher expired a refusal was reported as an event; the
      // rejection names it too, so the listener's toasts merge into one.
      const late = lastMediaError && lastMediaError.at >= began ? lastMediaError.info : null;
      const f = start.failure() || late;
      throw f ? new Error(mediaErrorMessage(f)) : e;
    }
    applyOutputVolume();
    ensureGraph();
    try {
      await start.confirm(isTarget, checkClaim);
    } catch (e) {
      // The stop paused a player that had not begun yet. A newer start owns the player instead.
      if (e && e.message === 'This start was stopped.' && stopSequence === startSequence) {
        try { await mk.pause(); } catch (_) {}
      }
      throw e;
    }
  }

  // --- seeking -----------------------------------------------------------
  // MusicKit answers a seek once the new place is buffered, and now and then never: a seek that
  // meets a buffer at work can get lost, and a place past the last buffered sample is waited for
  // without end. So a seek is over when the player stands at the new place, answer or not.
  const SEEK_ANSWER_MS = 400;
  // Long enough for a slow line, as asking again starts the download over.
  const SEEK_AGAIN_MS = 2500;
  // Under every caller's deadline.
  const SEEK_GIVE_UP_MS = 7500;
  // A song's sound ends a little before its stated length.
  const SEEK_TAIL_S = 0.4;
  const SEEK_FAILED = 'Couldn’t get to that part of the song.';

  /** The player has sound at that place, or has played on from it. */
  function standsAt(seconds, sinceMs) {
    const element = findElement();
    if (element ? element.seeking || element.readyState < 2
      : mk.playbackState !== STATES.playing && mk.playbackState !== STATES.paused) return false;
    const past = mk.currentPlaybackTime - seconds;
    return past > -0.3 && past < 0.3 + sinceMs / 1000;
  }

  /** Moves the playhead. True once it is there, false as soon as wanted() no longer holds. */
  async function moveTo(seconds, wanted) {
    const length = mk.currentPlaybackDuration;
    const to = length > 0 ? Math.max(0, Math.min(seconds, length - SEEK_TAIL_S)) : seconds;
    const began = Date.now();
    let reply = null;
    const ask = () => {
      const mine = reply = { said: false, error: null, settled: null };
      mine.settled = Promise.resolve().then(() => mk.seekToTime(to))
        .catch((e) => { mine.error = e || new Error(SEEK_FAILED); }).then(() => { mine.said = true; });
    };
    ask();
    let asked = 1;
    for (;;) {
      await Promise.race([reply.settled, new Promise(r => setTimeout(r, 50))]);
      if (!wanted()) return false;
      if (reply.error) throw reply.error;
      const waited = Date.now() - began;
      if (reply.said || (waited > SEEK_ANSWER_MS && standsAt(to, waited))) { heardFromMs = to * 1000; return true; }
      if (waited > SEEK_GIVE_UP_MS) throw new Error(SEEK_FAILED);
      if (asked === 1 && waited > SEEK_AGAIN_MS) { asked++; ask(); }
    }
  }

  /** Reports where the song is, and once more when that place is heard: until then it stands still. */
  function postFromHere() {
    const state = post(true);
    if (graph.aheadMs) setTimeout(() => post(true), webAudioLatencyMs());
    return state;
  }

  async function setQueueAndPlay(spec, positionMs, attempt) {
    beginQueueChange(attempt);
    const checkClaim = claimStart();
    try {
      // Stop the old stream immediately, before any asynchronous account or
      // queue work. Loading the replacement must never replay its old tail.
      await mk.pause();
      await configurePlayback(spec.type !== 'station');
      checkClaim();
      const arg = itemSpecToQueueArg(spec);
      appended = null;
      if (spec.type === 'station') {
        try { await mk.setQueue(arg); }
        catch (e) {
          if (typeof mk.setStationQueue === 'function') await mk.setStationQueue(spec.id);
          else throw e;
        }
      } else {
        try {
          await mk.setQueue(arg);
        } catch (e) {
          if (spec.type !== 'song') throw e;
          // Library-minted ids occasionally need the items form.
          await mk.setQueue({ items: [{ id: spec.id, type: 'song' }] });
        }
      }
      if (typeof mk.autoplayEnabled !== 'undefined') mk.autoplayEnabled = false;
      applyOutputVolume();
      await readyGraph();
      checkClaim();
      await confirmStart(() => mk.play(), checkClaim, () => spec.type !== 'song' ||
        String(mk.nowPlayingItem && mk.nowPlayingItem.id) === String(spec.id));
      // Seek after loading the stream, including zero. Seeking before play
      // can target the previous item; skipping zero retains its old position.
      checkClaim();
      const targetSeconds = Math.max(0, positionMs || 0) / 1000;
      if (spec.type !== 'station' && (targetSeconds > 0 || mk.currentPlaybackTime > 0)) {
        const mine = startSequence;
        try { await moveTo(targetSeconds, () => mine === startSequence); }
        catch (e) {
          // It plays, only not from there. That is worth a word, not the song.
          emit('error', { message: String(e && e.message || e) });
        }
        checkClaim();
      }
    } finally {
      changingQueue = false;
    }
    return postFromHere();
  }

  async function appendSpec(spec) {
    const position = queueInfo().position + 1;
    const arg = itemSpecToQueueArg(spec);
    if (typeof mk.playLater === 'function') {
      await mk.playLater(arg);
    } else if (mk.queue && typeof mk.queue.append === 'function') {
      mk.queue.append(arg);
    } else {
      throw new Error('no queue-append primitive on this MusicKit build');
    }
    const resolved = mk.queue?.items?.[position];
    appended = { requestedId: spec.id, id: resolved ? String(resolved.id) : String(spec.id), position };
    return appended.id;
  }

  function playParamsKind(item) {
    const pp = item && item.playParams;
    return pp ? String(pp.kind || '') : '';
  }

  let last = '';
  let previewError = '';
  let heardFromMs = 0;
  function post(force) {
    const item = mk.nowPlayingItem;
    const st = mk.playbackState;
    const qi = queueInfo();
    const streamDuration = Math.round((mk.currentPlaybackDuration || 0) * 1000);
    const catalogDuration = item && item.attributes && Number(item.attributes.durationInMillis) || 0;
    const dur = streamDuration || catalogDuration;
    const posMs = Math.round((mk.currentPlaybackTime || 0) * 1000);
    const element = findElement();
    // MusicKit's clock is coarse. The media element's is exact; trust it
    // while it agrees with MusicKit, so a reused element can't mislead.
    const elementMs = element && Number.isFinite(element.currentTime) ? Math.round(element.currentTime * 1000) : NaN;
    const rawClockMs = elementMs > 0 && Math.abs(elementMs - posMs) < 1500 ? elementMs : posMs;
    // What is heard trails the element. It catches up once the element stands still, and after a
    // seek or a pause it starts from there, not from sound that never was.
    if (st !== STATES.playing || rawClockMs < heardFromMs) heardFromMs = rawClockMs;
    const latencyMs = rawClockMs > 0 ? webAudioLatencyMs() : 0;
    const clockMs = Math.max(0, heardFromMs, rawClockMs - latencyMs);
    const preview = mk.previewOnly === true || /\/preview(?:[./]|$)/i.test(element?.currentSrc || '');
    const clipped = !changingQueue && !anonymousPreview && preview && catalogDuration > 0 && streamDuration > 0 &&
      streamDuration + 2000 < catalogDuration &&
      (st === STATES.playing || st === STATES.ended || st === STATES.completed);
    if (clipped) {
      const key = String(item.id) + ':' + streamDuration;
      if (previewError !== key) {
        previewError = key;
        mk.pause();
        emit('error', { message: 'Apple Music returned a preview instead of the full song. Playback stopped; try signing in again.' });
      }
    } else if (!changingQueue && st === STATES.playing) previewError = '';
    const slot = item ? String(item.id) + ':' + qi.position : null;
    const playing = !changingQueue && !clipped && st === STATES.playing;
    if (playing && slot !== null) lastPlaying = { slot, posMs, streamDuration };
    // MusicKit can linger in a terminal state while the next item loads.
    // Bind completion to the slot that played and its actual stream clock.
    const atEnd = streamDuration > 0 && posMs >= streamDuration;
    const terminal = st === STATES.ended || st === STATES.completed || element?.ended === true;
    const stillPlaying = playing || st === STATES.waiting || st === STATES.stalled;
    if (!changingQueue && !clipped && stillPlaying && atEnd && slot !== null) {
      if (fullTailSince?.slot !== slot) fullTailSince = { slot, at: Date.now() };
    } else {
      fullTailSince = null;
    }
    // Some streams stay in Playing at their final sample. Give MusicKit
    // time to advance itself once its clock has reached the full duration.
    const exhausted = fullTailSince !== null && Date.now() - fullTailSince.at >= 2500;
    const clockAtTail = (duration, position) => duration > 0 && position > 0 && position >= duration - 1000;
    const atTerminalTail = terminal && (clockAtTail(streamDuration, posMs) ||
      (posMs === 0 && clockAtTail(lastPlaying?.streamDuration, lastPlaying?.posMs)));
    const naturalEnd = !changingQueue && !clipped && lastPlaying !== null && (
      (slot === lastPlaying.slot && (exhausted || atTerminalTail)) ||
      (slot === null && st === STATES.completed)
    );
    const s = {
      state: clipped ? 'paused' : changingQueue ? 'buffering' : st === STATES.playing ? 'playing'
        : st === STATES.paused ? 'paused'
        : st === STATES.loading || st === STATES.waiting
          || st === STATES.stalled || st === STATES.seeking ? 'buffering'
        : st === STATES.stopped ? 'stopped'
        : st === STATES.ended || st === STATES.completed ? 'ended' : 'idle',
      positionMs: clockMs,
      durationMs: dur,
      playbackAttempt,
      isAuthorized: !!mk.isAuthorized,
      // Selection diagnostics only; these do not measure delivered media.
      requestedBitrateKbps: requestedBitrate,
      sdkBitrateKbps: Number(mk.bitrate) || null,
      audioGraph: graph.state,
      audioGraphError: graph.error,
      contextSampleRateHz: graph.ctx ? graph.ctx.sampleRate : null,
      contextState: graph.ctx ? graph.ctx.state : null,
      eqFilters: graph.filters.length,
      nowPlayingId: item ? String(item.id) : null,
      nowPlayingKind: playParamsKind(item),
      queuePos: qi.position,
      queueLen: qi.length,
      nextItemId: qi.nextItemId,
      ended: naturalEnd,
      title: item ? item.attributes && item.attributes.name : null,
      artist: item ? item.attributes && item.attributes.artistName : null,
      album: item ? item.attributes && item.attributes.albumName : null,
    };
    const j = JSON.stringify(s);
    // When the position was read, so the app can place it in time exactly.
    s.sampledAtMs = Date.now();
    if (force || j !== last) { last = j; emit('playerState', s); }
    if (playing && appended && qi.position >= appended.position) appended = null;
    return s;
  }

  mk.addEventListener('playbackStateDidChange', () => { applyOutputVolume(); watchGraph(); post(true); });
  mk.addEventListener('playbackTimeDidChange', () => post(false));
  mk.addEventListener('nowPlayingItemDidChange', () => post(true));
  try { mk.addEventListener('mediaPlaybackError', onMediaError); } catch (e) {}
  if (MK.Events && MK.Events.authorizationStatusDidChange) {
    try { mk.addEventListener('authorizationStatusDidChange', () => post(true)); } catch (e) {}
  }

  window.__cadenceCtl = {
    mk,
    // --- introspection ---
    storefront,
    isAuthorized() { try { return !!mk.isAuthorized; } catch (e) { return false; } },
    authCredentials() {
      try {
        return {
          developerToken: typeof mk.developerToken === 'string' && mk.developerToken ? mk.developerToken : null,
          userToken: typeof mk.musicUserToken === 'string' && mk.musicUserToken ? mk.musicUserToken : null,
          storefrontId: typeof mk.storefrontId === 'string' && mk.storefrontId ? mk.storefrontId : null,
          isAuthorized: !!mk.isAuthorized,
        };
      } catch (e) {
        return { developerToken: null, userToken: null, storefrontId: null, isAuthorized: false };
      }
    },
    state() { post(true); return true; },
    // --- data ---
    amp,
    // --- playback ---
    play: setQueueAndPlay,
    // Skip inside the mirrored queue (manual next landing on a prefetch).
    async skipTo(spec, attempt, expectedId = String(spec.id)) {
      const qi = queueInfo();
      if (qi.nextItemId !== expectedId || anonymousPreview === !!mk.isAuthorized) {
        return setQueueAndPlay(spec, 0, attempt);
      }
      beginQueueChange(attempt);
      const checkClaim = claimStart();
      try {
        await configurePlayback(spec.type !== 'station');
        checkClaim();
        const from = qi.position;
        // The queue slot moves before the stream does: confirm the requested
        // item itself is the one now playing.
        await confirmStart(() => mk.skipToNextItem(), checkClaim, () =>
          queueInfo().position > from && String(mk.nowPlayingItem && mk.nowPlayingItem.id) === expectedId);
      } finally {
        changingQueue = false;
      }
      applyOutputVolume();
      ensureGraph();
      return post(true);
    },
    async pause() { await mk.pause(); post(true); return true; },
    /** Silence, and make a start that is still loading give up instead of finishing. */
    async stop() { stopSequence = ++startSequence; await mk.pause(); post(true); return true; },
    async resume() {
      if (!anonymousPreview) await configurePlayback(false);
      applyOutputVolume();
      await readyGraph();
      await confirmStart(() => mk.play(), claimStart());
      postFromHere();
      return true;
    },
    async seek(ms) {
      fullTailSince = null;
      lastPlaying = null;
      const sequence = ++seekSequence;
      const start = startSequence;
      const fading = mk.playbackState === STATES.playing || seekGain < 1;
      if (fading && seekGain > 0) await fadeSeek(seekGain, 0, sequence);
      try {
        // Once another song is chosen, the place was one in the song before.
        const wanted = () => sequence === seekSequence && start === startSequence;
        if (!wanted() || !await moveTo(ms / 1000, wanted)) return false;
        postFromHere();
        return true;
      } finally {
        if (fading && sequence === seekSequence) {
          // Keep silence through a burst of seeks; an older timer cannot
          // unmute over a newer seek or interrupt its fade.
          setTimeout(() => {
            if (sequence === seekSequence) void fadeSeek(seekGain, 1, sequence);
          }, 100);
        }
      }
    },
    next() { return mk.skipToNextItem().then(() => (post(true), true)); },
    previous() { return mk.skipToPreviousItem().then(() => (post(true), true)); },
    setVolume(x) { outputVolume = Math.max(0, Math.min(1, x)) * outputHeadroom; applyOutputVolume(); return true; },
    // Live EQ: gains glide, so playback never restarts.
    setEq(bands) {
      eqBands = normalizeBands(bands);
      ensureGraph();
      if (graph.state !== 'failed') applyEq(true);
      post(true);
      return !graph.error && graph.state !== 'failed' && graph.state !== 'unsupported';
    },
    // --- queue mirror ---
    async playLater(spec) {
      const id = appended?.requestedId === spec.id ? appended.id : await appendSpec(spec);
      post(true);
      return id;
    },
    async clearPlayLater() {
      // A boundary can win the race with removal. Keep the entry known
      // until it is gone or has reached the playhead.
      const entry = appended;
      const q = mk.queue;
      if (entry && q && entry.position > q.position && String(q.items?.[entry.position]?.id) === entry.id) {
        if (typeof mk.removeItem === 'function') await mk.removeItem(entry.position);
        else q.items.splice(entry.position, 1);
        if (typeof mk.updateQueue === 'function') mk.updateQueue();
      }
      const after = mk.queue;
      const removed = !entry || (!!after && entry.position > after.position &&
        String(after.items?.[entry.position]?.id) !== entry.id);
      if (removed && appended === entry) appended = null;
      return { removed, state: post(true) };
    },
    // --- auth ---
    async authorize() {
      if (typeof mk.authorize === 'function') return mk.authorize();
      return false;
    },
    async unauthorize() {
      if (typeof mk.unauthorize === 'function') return mk.unauthorize();
      return false;
    },
    // Best-effort click on the site's own sign-in affordance.
    clickSignIn() {
      const el = document.querySelector(
        '[data-testid="sign-in-button"], [aria-label*="Sign In" i], button.sign-in, #sign-in'
      );
      if (el) { el.click(); return true; }
      return false;
    },
  };
  ensureGraph();
  post(true);
  // Keep reporting playback at 4 Hz while playing so the lyric playhead locks
  // quickly onto the hardware audio clock instead of waiting on 1 Hz MusicKit ticks.
  // While idle or paused report every fourth tick (~1 s), while still enforcing volume.
  let idleTicks = 0;
  setInterval(() => {
    applyOutputVolume();
    const st = mk.playbackState;
    const idle = !changingQueue &&
      (st === STATES.none || st === STATES.paused || st === STATES.stopped);
    if (idle && ++idleTicks % 4 !== 0) return;
    watchGraph();
    post(true);
  }, 250);
  return true;
  } finally {
    // A failed install must not poison later retries (navigations re-inject).
    if (!window.__cadenceCtl) window.__cadenceCtlPromise = null;
  }
  })();
  return window.__cadenceCtlPromise;
})()`;
