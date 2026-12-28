// Deterministic Electron lyric capture. Usage:
//   Electron run-electron.cjs <case> <panel|now> <WxH> <outDir> [frameList|none|all]
// Frames are stepped on a virtual 60 Hz clock with virtual page timers; the page's rAF,
// performance.now and Date.now are pinned to the same frame times by preload.cjs. Captures come
// from the offscreen `paint` event so paused frames still repaint.
const { app, BrowserWindow } = require('electron');
const { writeFileSync, mkdirSync } = require('node:fs');
const { join, resolve } = require('node:path');
const { buildTrace, DT } = require('./trace.cjs');
const { computeFrame } = require('./metrics.cjs');

const caseName = process.argv[2] || 'word-normal';
const mode = process.argv[3] || 'panel';
const sizeArg = process.argv[4] || '1280x800';
const [width, height] = sizeArg.split('x').map(Number);
const outDir = resolve(process.argv[5] || join(__dirname, '..', 'out', 'electron', caseName));
const frameArg = process.argv[6] || 'none';
const framesWanted = frameArg === 'none' ? new Set() : frameArg === 'all' ? null : new Set(frameArg.split(',').map(Number));
const url = process.env.CADENCE_MOCK_URL || 'http://cadence-ui.localhost/?cadence_mock=demo';

app.commandLine.appendSwitch('disable-gpu');
app.commandLine.appendSwitch('disable-threaded-animation');
app.setPath('userData', join(require('node:os').tmpdir(), 'cadence-lyric-parity-' + process.pid));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const GEOMETRY = `(() => {
  const rect = (el) => { const r = el.getBoundingClientRect(); return [r.x, r.y, r.width, r.height]; };
  const scroller = document.querySelector('.lyrics-scroll');
  const sr = scroller ? scroller.getBoundingClientRect() : null;
  const lines = [...document.querySelectorAll('[data-lyric]')].map((p, i) => {
    const cs = getComputedStyle(p);
    const words = [], glyphs = [];
    p.querySelectorAll('[data-w]').forEach((w, wi) => {
      const split = w.classList.contains('split');
      const chars = split ? [...w.querySelectorAll('[data-c]')] : [];
      const targets = chars.length ? chars : [w];
      const wem = parseFloat(getComputedStyle(w).fontSize) || 0;
      targets.forEach((t, li) => {
        const em = parseFloat(getComputedStyle(t).fontSize) || wem;
        glyphs.push({ line: i, word: wi, letter: chars.length ? li : 0, split: !!chars.length, text: t.dataset.t ?? t.textContent, em, rect: rect(t) });
      });
      const wtext = w.dataset.t ?? (chars.length ? chars.map((c) => c.dataset.t ?? c.textContent).join('') : w.textContent);
      words.push({ line: i, word: wi, split: !!chars.length, text: wtext, em: wem, rect: rect(w) });
    });
    return { i, active: p.classList.contains('active'), sung: p.classList.contains('sing'), cls: p.className, em: parseFloat(cs.fontSize) || 0, rect: rect(p), words, glyphs };
  });
  const box = (el) => el ? { text: el.textContent, rect: rect(el) } : null;
  return { scroller: sr ? [sr.x, sr.y, sr.width, sr.height] : null, lines, msg: box(document.querySelector('.lyrics-empty')), credit: box(document.querySelector('.lyrics-credit')) };
})()`;

async function main() {
  await app.whenReady();
  mkdirSync(outDir, { recursive: true });
  const trace = buildTrace(caseName);
  const allText = trace.tracks.map((t) => t.lrc || '').join('\n') + '\nHold the light and let it shine';
  const win = new BrowserWindow({
    width, height, show: false, useContentSize: true,
    webPreferences: {
      offscreen: true, contextIsolation: false, sandbox: false, nodeIntegration: false,
      backgroundThrottling: false, preload: join(__dirname, 'preload.cjs'),
    },
    paintWhenInitiallyHidden: true,
  });
  win.webContents.on('console-message', (_e, level, message, line, source) => {
    if (level >= 2 && !String(message).includes('Security Warning')) console.log('CONSOLE', level, message, line, source);
  });
  const dbg = win.webContents.debugger;
  dbg.attach('1.3');
  const step = () => run('window.__advanceTimers()');
  await win.loadURL(trace.reduced ? url + (url.includes('?') ? '&' : '?') + 'parity_reduced=1' : url);
  if (trace.reduced) await dbg.sendCommand('Emulation.setEmulatedMedia', {
    features: [{ name: 'prefers-reduced-motion', value: 'reduce' }],
  });
  await sleep(1500);
  const run = (js) => win.webContents.executeJavaScript(js, true);
  await run(`(() => { const st = document.createElement('style'); st.id = 'parity-no-transitions'; st.textContent = '.lyrics-scroll p, .lyrics-scroll p .w, .lyrics-scroll p .w.split, .lyrics-scroll p .lyric-bg { transition: none !important; }'; document.head.appendChild(st); })()`);
  // A fresh frame from the offscreen compositor, even when all animations are paused.
  const nextPaint = () => new Promise((resolve) => {
    const onPaint = (_e, _dirty, image) => { clearTimeout(timer); resolve(image); };
    const timer = setTimeout(() => { win.webContents.removeListener('paint', onPaint); resolve(null); }, 1500);
    win.webContents.once('paint', onPaint);
    win.webContents.invalidate();
  });
  const captureFrame = async (frame) => {
    // A paused CDP compositor can return a valid but stale bitmap indefinitely.
    // Check the marker before attributing any pixels to this virtual frame.
    for (let attempt = 0; attempt < 8; attempt++) {
      await nextPaint();
      const image = await win.webContents.capturePage();
      if (frame === undefined || image.toBitmap()[2] === frame % 256) return image;
    }
    throw new Error(`No fresh compositor frame for ${frame}`);
  };

  await run(`(async () => {
    const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
    const s = window.__cadenceSession;
    for (let i = 0; i < 80 && !s.store.getState().ready; i++) await sleep(50);
    const text = ${JSON.stringify(allText)};
    for (const f of ['700 20px "Figtree Variable"', '650 20px "Figtree Variable"', '700 40px "Figtree Variable"', '650 40px "Figtree Variable"', '700 20px "Inter Variable"', '650 20px "Inter Variable"']) {
      try { await document.fonts.load(f, text); } catch {}
    }
    await document.fonts.ready;
    return true;
  })()`);

  // Install the case track(s) and view while real time is still running.
  const setupResult = await run(`(async () => {
    const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
    const s = window.__cadenceSession;
    const trace = ${JSON.stringify(trace)};
    const st = s.store.getState();
    const source = st.queue.items.find((it) => it.track.route === 'apple-musickit')?.track ?? st.queue.items[0].track;
    window.__parityTracks = trace.tracks.map((t) => ({
      ...source,
      id: t.id,
      title: t.title,
      artists: [{ name: t.artist }],
      album: t.album,
      durationMs: t.durationMs,
      lyrics: t.lrc === null || t.lrc === undefined ? undefined : t.lrc,
      lyricsOffsetMs: undefined,
      artwork: undefined,
    }));
    if (trace.palette) s.setPalette(trace.palette);
    const first = window.__parityTracks[0];
    const item = { queueId: 'parity-' + first.id, track: first };
    const lease = { generationId: 7, route: first.route, queueId: item.queueId, issuedAtMs: trace.baseWallMs };
    const snapshot = { ...st.snapshot, status: 'paused', lease, current: item, durationMs: first.durationMs, positionMs: trace.frames[0].clock.positionMs, positionAtMs: trace.baseWallMs };
    s.store.setState({ snapshot, localSnapshot: snapshot, queue: { ...st.queue, items: [item], currentIndex: 0, owner: 'coordinator' } });
    s.runtime.clock.positionMs = trace.frames[0].clock.positionMs;
    s.runtime.clock.atMs = trace.baseWallMs;
    s.runtime.clock.playing = false;
    s.runtime.clock.durationMs = first.durationMs;
    s.runtime.clock.seekRevision = 0;
    window.__parityLease = lease;
    if (${JSON.stringify(mode)} === 'panel') {
      s.setNowPlayingExpanded(false);
      const btn = [...document.querySelectorAll('button')].find((b) => b.getAttribute('aria-label') === 'Lyrics');
      if (btn && btn.getAttribute('aria-pressed') !== 'true') btn.click();
    } else {
      s.setNowPlayingExpanded(true);
    }
    await sleep(1000);
    const text = ${JSON.stringify(allText)};
    for (const f of ['700 20px "Figtree Variable"', '650 20px "Figtree Variable"', '700 40px "Figtree Variable"', '650 40px "Figtree Variable"']) {
      try { await document.fonts.load(f, text); } catch {}
    }
    await document.fonts.ready;
    await sleep(100);
    const lines = document.querySelectorAll('[data-lyric]').length;
    const scroller = document.querySelector('.lyrics-scroll');
    const r = scroller ? scroller.getBoundingClientRect() : null;
    return JSON.stringify({ lines, rect: r ? [r.x, r.y, r.width, r.height] : null, status: s.store.getState().snapshot.status });
  })()`);
  console.log('setup', setupResult);

  if (process.env.PARITY_MATTE === '1') {
    await run(`(() => {
      const scroll = document.querySelector('.lyrics-scroll');
      const matte = document.createElement('div');
      matte.style.cssText = 'position:absolute;inset:0 -40px;background:#202020;pointer-events:none';
      scroll.before(matte);
    })()`);
  }
  // A lyric-free frame of the same view: the static background used to normalise the ink.
  await run(`(() => { const st = document.createElement('style'); st.id = 'parity-bg-hide'; st.textContent = '.lyrics-scroll,.lyrics-empty,.lyrics-plain,.lyrics-tools,.lyrics-follow,.lyrics-credit{visibility:hidden!important}'; document.head.appendChild(st); })()`);
  await sleep(30);
  const bgImg = await captureFrame();
  const bgSize = bgImg.getSize();
  const bgBmp = bgImg.toBitmap();
  const bgRgba = Buffer.allocUnsafe(bgBmp.length);
  for (let i = 0; i < bgBmp.length; i += 4) { bgRgba[i] = bgBmp[i + 2]; bgRgba[i + 1] = bgBmp[i + 1]; bgRgba[i + 2] = bgBmp[i]; bgRgba[i + 3] = bgBmp[i + 3]; }
  writeFileSync(join(outDir, 'bg.png'), bgImg.toPNG());
  await run(`document.getElementById('parity-bg-hide')?.remove()`);

  await run(`(() => {
    const timers = new Map();
    const cancel = window.clearTimeout.bind(window);
    let id = 0;
    window.setTimeout = (fn, delay = 0, ...args) => {
      timers.set(--id, { at: window.__vt.get() + Number(delay), fn, args });
      return id;
    };
    window.clearTimeout = key => key < 0 ? timers.delete(key) : cancel(key);
    window.__advanceTimers = () => {
      for (const [key, timer] of [...timers]) {
        if (timer.at <= window.__vt.get() && timers.delete(key)) timer.fn(...timer.args);
      }
    };
  })()`);
  await run(`(() => {
    const s = window.__cadenceSession;
    const trace = ${JSON.stringify(trace)};
    const f0 = trace.frames[0];
    const item = { queueId: 'parity-' + trace.tracks[f0.trackIndex].id, track: window.__parityTracks[f0.trackIndex] };
    const lease = { ...window.__parityLease, route: item.track.route, queueId: item.queueId };
    window.__parityLease = lease;
    const st = s.store.getState();
    const snapshot = { ...st.snapshot, status: f0.status, lease, current: item, durationMs: f0.clock.durationMs, positionMs: f0.clock.positionMs, positionAtMs: f0.clock.atMs };
    s.store.setState({ snapshot, localSnapshot: snapshot });
    s.runtime.clock.positionMs = f0.clock.positionMs;
    s.runtime.clock.atMs = trace.baseWallMs;
    s.runtime.clock.playing = false;
    s.runtime.clock.durationMs = f0.clock.durationMs;
    s.runtime.clock.seekRevision = 0;
  })()`);
  await sleep(20);

  const WARM = 100;
  for (let w = 0; w < WARM; w++) {
    const t = -(WARM - w) * DT;
    const f = -(WARM - w);
    await run(`window.__setAnimFrame(${f}); window.__vt.set(${t}); window.__flushRaf(${t}); window.__seekAnimations(${t}, ${f});`);
  }
  await run(`window.__setAnimFrame(0); window.__vt.set(0);`);

  const meta = { case: caseName, mode, size: [width, height], frames: trace.frames.length, dt: DT, scroller: JSON.parse(setupResult).rect };
  writeFileSync(join(outDir, 'meta.json'), JSON.stringify(meta, null, 2));
  const allMetrics = [];
  let prevTrack = -1;

  const mouse = (type, x, y, extra = {}) => dbg.sendCommand('Input.dispatchMouseEvent', { type, x, y, button: 'none', buttons: 0, clickCount: 0, ...extra });

  for (let frame = 0; frame < trace.frames.length; frame++) {
    const f = trace.frames[frame];
    const apply = `(() => {
      const s = window.__cadenceSession;
      const f = ${JSON.stringify(f)};
      const trace = ${JSON.stringify(trace)};
      window.__setAnimFrame(${frame});
      window.__vt.set(f.relMs);
      s.runtime.clock.positionMs = f.clock.positionMs;
      s.runtime.clock.atMs = f.clock.atMs;
      s.runtime.clock.playing = f.clock.playing;
      s.runtime.clock.durationMs = f.clock.durationMs;
      s.runtime.clock.seekRevision = f.clock.seekRevision;
      const st = s.store.getState();
      let snap = st.snapshot;
      const trackChanged = ${prevTrack} !== f.trackIndex;
      if (trackChanged || snap.status !== f.status) {
        const item = { queueId: 'parity-' + trace.tracks[f.trackIndex].id, track: window.__parityTracks[f.trackIndex] };
        const lease = { ...window.__parityLease, route: item.track.route, queueId: item.queueId };
        window.__parityLease = lease;
        snap = { ...snap, status: f.status, lease, current: item, durationMs: f.clock.durationMs };
        s.store.setState({ snapshot: snap, localSnapshot: snap });
      }
      if (f.spectrum) window.__cadenceMockApi.lyrics.emitSpectrum(f.spectrum);
    })()`;
    await run(apply);
    prevTrack = f.trackIndex;
    // Drive the trace's user events before this frame's UI step.
    for (const e of f.events) {
      if (e.kind === 'wheel') {
        const r = JSON.parse(await run(`(() => { const r = document.querySelector('.lyrics-scroll').getBoundingClientRect(); return JSON.stringify([r.x + r.width / 2, r.y + r.height / 2]); })()`));
        await mouse('mouseMoved', r[0], r[1]);
        // CDP dispatch acknowledges before the compositor consumes the final
        // delta. Deliver the wheel listener and default scroll in one task.
        await run(`(() => {
          const sc = document.querySelector('.lyrics-scroll');
          for (let i = 0; i < ${e.count || 1}; i++) {
            const event = new WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: ${e.dy} });
            if (sc.dispatchEvent(event)) sc.scrollBy({ top: event.deltaY, behavior: 'instant' });
          }
        })()`);
      } else if (e.kind === 'hover') {
        if (e.on) {
          const r = JSON.parse(await run(`(() => {
            const sc = document.querySelector('.lyrics-scroll').getBoundingClientRect();
            const els = [...document.querySelectorAll('[data-lyric]')];
            for (const idx of [3, 2, 1, 0]) {
              const el = els[idx];
              if (!el) continue;
              const r = el.getBoundingClientRect();
              const cy = r.y + r.height / 2;
              if (cy > sc.y + 4 && cy < sc.y + sc.height - 4) return JSON.stringify([r.x + r.width / 2, cy]);
            }
            return JSON.stringify([sc.x + sc.width / 2, sc.y + sc.height / 2]);
          })()`));
          await mouse('mouseMoved', r[0], r[1]);
        } else {
          await mouse('mouseMoved', 5, 5);
        }
      } else if (e.kind === 'follow') {
        const r = JSON.parse(await run(`(() => { const b = document.querySelector('.lyrics-follow'); if (!b) return 'null'; const r = b.getBoundingClientRect(); return JSON.stringify([r.x + r.width / 2, r.y + r.height / 2]); })()`));
        if (r) {
          await mouse('mouseMoved', r[0], r[1]);
          await mouse('mousePressed', r[0], r[1], { button: 'left', buttons: 1, clickCount: 1 });
          await mouse('mouseReleased', r[0], r[1], { button: 'left', buttons: 0, clickCount: 1 });
        }
      }
    }
    await step(DT);
    await run(`window.__flushRaf(${f.relMs})`);
    await run(`window.__seekAnimations(${f.relMs}, ${frame})`);
    // Ensure Chromium submits a frame after a long pause even if the only
    // other changes are on compositor layers. Keep the marker outside lyrics.
    await run(`(() => {
      let mark = document.getElementById('parity-frame');
      if (!mark) {
        mark = document.createElement('div');
        mark.id = 'parity-frame';
        mark.style.cssText = 'position:fixed;top:0;left:0;width:1px;height:1px;pointer-events:none;z-index:2147483647';
        document.body.append(mark);
      }
      mark.style.background = 'rgb(${frame % 256},0,0)';
    })()`);
    const geometry = await run(GEOMETRY);
    const img = await captureFrame(frame);
    const size = img.getSize();
    const bmp = img.toBitmap();
    const rgba = Buffer.allocUnsafe(bmp.length);
    for (let i = 0; i < bmp.length; i += 4) { rgba[i] = bmp[i + 2]; rgba[i + 1] = bmp[i + 1]; rgba[i + 2] = bmp[i]; rgba[i + 3] = bmp[i + 3]; }
    allMetrics.push(computeFrame(rgba, bgRgba, size.width, size.height, geometry));
    if (framesWanted === null || framesWanted.has(frame)) {
      writeFileSync(join(outDir, `f${String(frame).padStart(4, '0')}.png`), img.toPNG());
    }
  }
  writeFileSync(join(outDir, 'metrics.json'), JSON.stringify({ case: caseName, mode, size: [width, height], dt: DT, scroller: meta.scroller, frames: allMetrics }));
  console.log('done', caseName, mode, sizeArg, trace.frames.length);
  app.quit();
}
app.whenReady().then(main).catch((e) => { console.error(e); app.exit(1); });
