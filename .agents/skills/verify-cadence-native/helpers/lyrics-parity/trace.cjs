// Deterministic playback traces shared by the Electron reference and the native harness.
const BASE = 1700000000000;
const DT = 1000 / 60;

const LINE = (time, words) => `[${ts(time)}]` + words.map(([t, w]) => `<${ts(t)}>${w}`).join('');
function ts(ms) {
  const m = Math.floor(ms / 60000);
  const s = (ms % 60000) / 1000;
  return `${String(m).padStart(2, '0')}:${s.toFixed(2).padStart(5, '0')}`;
}

// Standard multi-line word-timed fixture. Times are in ms.
const WORDS_LRC = [
  LINE(500, [[500, 'Hold '], [800, 'the '], [1100, 'light '], [1600, 'and '], [1900, 'let '], [2200, 'it '], [2500, 'shine ']]),
  LINE(4000, [[4000, 'Every '], [4400, 'word '], [4800, 'is '], [5100, 'a '], [5300, 'little '], [5900, 'sign ']]),
  LINE(6500, [[6500, 'Sing '], [6900, 'it '], [7200, 'slow '], [7600, 'and '], [8000, 'soft '], [8500, 'tonight ']]),
  LINE(9500, [[9500, 'Now '], [9800, 'the '], [10100, 'night '], [10600, 'is '], [10800, 'falling '], [11400, 'down ']]),
  LINE(12500, [[12500, 'Keep '], [12900, 'the '], [13100, 'music '], [13700, 'playing '], [14400, 'on ']]),
  LINE(15500, [[15500, 'Hold '], [15900, 'me '], [16200, 'close '], [16600, 'until '], [17200, 'morning ']]),
  LINE(18500, [[18500, 'We '], [18800, 'will '], [19100, 'find '], [19500, 'the '], [19800, 'light '], [20300, 'again ']]),
  LINE(21500, [[21500, 'Every '], [21900, 'word '], [22300, 'is '], [22600, 'a '], [22800, 'little '], [23400, 'sign ']]),
  LINE(24500, [[24500, 'Sing '], [24900, 'it '], [25200, 'slow '], [25600, 'and '], [26000, 'soft '], [26500, 'tonight ']]),
  LINE(27500, [[27500, 'The '], [27800, 'last '], [28100, 'line '], [28500, 'fades '], [28900, 'away ']]),
].join('\n');

const FAST_LRC = [
  LINE(500, [[500, 'Quick '], [620, 'bright '], [740, 'words '], [860, 'run '], [980, 'together '], [1160, 'fast '], [1300, 'now ']]),
  LINE(2200, [[2200, 'One '], [2300, 'two '], [2400, 'three '], [2500, 'four '], [2600, 'five '], [2700, 'six ']]),
  LINE(3800, [[3800, 'Rapid '], [3920, 'fire '], [4040, 'line '], [4160, 'of '], [4280, 'sound '], [4400, 'today ']]),
  LINE(5400, [[5400, 'Slow '], [5800, 'down '], [6200, 'at '], [6400, 'the '], [6600, 'end ']]),
  LINE(7400, [[7400, 'Fast '], [7520, 'again '], [7640, 'right '], [7760, 'here ']]),
].join('\n');

const SUSTAIN_LRC = [
  LINE(500, [[500, 'A '], [800, 'long '], [1200, 'sustained '], [4600, 'note '], [5200, 'holds ']]),
  LINE(6200, [[6200, 'Niiiiight '], [9400, 'falls '], [9800, 'slowly '], [10400, 'down ']]),
  LINE(11600, [[11600, 'Stay '], [12000, 'here '], [12400, 'forever '], [13400, 'more ']]),
  LINE(15000, [[15000, 'The '], [15400, 'ending '], [16000, 'drifts '], [16600, 'away ']]),
].join('\n');

const HOOK_LRC = [
  LINE(500, [[500, 'Hold '], [800, 'on '], [1100, 'to '], [1400, 'the '], [1700, 'light ']]),
  LINE(2400, [[2400, 'Hold '], [2700, 'on '], [3000, 'to '], [3300, 'the '], [3600, 'light ']]),
  LINE(4300, [[4300, 'Hold '], [4600, 'on '], [4900, 'to '], [5200, 'the '], [5500, 'light ']]),
  LINE(6200, [[6200, 'Hold '], [6500, 'on '], [6800, 'to '], [7100, 'the '], [7400, 'light ']]),
  LINE(8100, [[8100, 'Hold '], [8400, 'on '], [8700, 'to '], [9000, 'the '], [9300, 'light ']]),
  LINE(10000, [[10000, 'Then '], [10400, 'the '], [10700, 'verse '], [11100, 'returns ']]),
].join('\n');

const BG_LRC = [
  LINE(500, [[500, 'Lead '], [900, 'voice '], [1300, 'sings '], [1800, 'alone ']]) + ' <1900>(echo ',
  LINE(2600, [[2600, 'Here '], [3000, 'come '], [3400, 'the '], [3800, 'harmonies ']]) + ' <3000>(ooh ',
  LINE(5000, [[5000, 'Sing '], [5400, 'it '], [5800, 'with '], [6200, 'me ']]) + ' <5400>(together ',
  LINE(7600, [[7600, 'Voices '], [8100, 'rise '], [8600, 'and '], [9000, 'fall ']]) + ' <8200>(rise ',
].join('\n');
// Enhanced LRC with trailing background vocal parentheticals (same syntax as the app fixtures).
const BG_LRC_PROPER = [
  '[00:00.50]<00:00.50>Lead <00:00.90>voice <00:01.30>sings <00:01.80>alone <00:01.90>(echo)',
  '[00:02.60]<00:02.60>Here <00:03.00>come <00:03.40>the <00:03.80>harmonies <00:03.00>(ooh)',
  '[00:05.00]<00:05.00>Sing <00:05.40>it <00:05.80>with <00:06.20>me <00:05.40>(together)',
  '[00:07.60]<00:07.60>Voices <00:08.10>rise <00:08.60>and <00:09.00>fall <00:08.20>(rise)',
].join('\n');

const WRAP_LRC = [
  LINE(500, [[500, 'This '], [800, 'line '], [1100, 'is '], [1400, 'long '], [1700, 'enough '], [2100, 'to '], [2300, 'wrap '], [2600, 'across '], [3000, 'several '], [3500, 'rows '], [4000, 'in '], [4300, 'the '], [4600, 'narrow '], [5100, 'panel '], [5500, 'today ']]),
  LINE(6400, [[6400, 'Another '], [7000, 'very '], [7500, 'long '], [8000, 'sentence '], [8500, 'that '], [8800, 'keeps '], [9200, 'on '], [9600, 'wrapping '], [10200, 'to '], [10400, 'three '], [10700, 'rows '], [11100, 'here ']]),
  LINE(12200, [[12200, 'Short '], [12600, 'line ']]),
  LINE(13400, [[13400, 'Wrapped '], [13800, 'again '], [14300, 'for '], [14600, 'the '], [14900, 'glide ']]),
].join('\n');

const RTL_LRC = [
  LINE(500, [[500, 'مرحبا '], [900, 'بالعالم '], [1400, 'كيف '], [1800, 'حالك '], [2300, 'اليوم ']]),
  LINE(3200, [[3200, 'שלום '], [3700, 'עולם '], [4200, 'מה '], [4600, 'שלומך ']]),
  LINE(5400, [[5400, 'Hello '], [5800, 'مرحبا '], [6300, 'mixed '], [6800, 'world ']]),
  LINE(7800, [[7800, 'עוד '], [8300, 'שורה '], [8800, 'אחת ']]),
].join('\n');

const CJK_LRC = [
  LINE(500, [[500, '光 '], [800, 'の '], [1100, '中 '], [1400, 'で '], [1800, '歌う '], [2400, '声 ']]),
  LINE(3300, [[3300, '夜 '], [3600, 'に '], [3900, '響く '], [4500, 'メロディー ']]),
  LINE(5600, [[5600, '我们 '], [6000, '一起 '], [6500, '唱 '], [6900, '这首歌 ']]),
  LINE(8000, [[8000, '静かな '], [8600, '夜 '], [9000, 'が '], [9400, '明ける ']]),
].join('\n');

const LINEONLY_LRC = [
  '[00:00.50]First line of the song',
  '[00:04.00]Second line arrives',
  '[00:07.50]Third line keeps time',
  '[00:11.00]Fourth line moves on',
  '[00:14.50]Fifth line holds still',
  '[00:18.00]Sixth line closes',
].join('\n');

const GAP_LRC = [
  LINE(500, [[500, 'First '], [800, 'word '], [1100, 'then '], [1400, 'a '], [1600, 'gap ']]),
  LINE(5200, [[5200, 'Later '], [5600, 'words '], [6000, 'return '], [6500, 'again ']]),
  LINE(7600, [[7600, 'Another '], [8000, 'pause '], [8400, 'before '], [8800, 'the '], [9000, 'end ']]),
  LINE(11000, [[11000, 'Final '], [11400, 'line '], [11800, 'now ']]),
].join('\n');

const OPENING_LRC = [
  LINE(500, [[500, 'The '], [800, 'very '], [1100, 'first '], [1400, 'line '], [1700, 'opens '], [2200, 'here ']]),
  LINE(3200, [[3200, 'Second '], [3600, 'line '], [4000, 'follows '], [4500, 'on ']]),
  LINE(5500, [[5500, 'Third '], [5900, 'line '], [6300, 'sings '], [6800, 'along ']]),
  LINE(7800, [[7800, 'Fourth '], [8200, 'line '], [8600, 'ends ']]),
].join('\n');

const LINE_CHANGE_LRC = [
  LINE(500, [[500, 'One '], [800, 'line '], [1100, 'is '], [1400, 'ending '], [1900, 'soon ']]),
  LINE(2300, [[2300, 'Two '], [2600, 'lines '], [2900, 'glide '], [3300, 'apart ']]),
  LINE(3900, [[3900, 'Three '], [4200, 'lines '], [4500, 'keep '], [4800, 'moving '], [5300, 'on ']]),
  LINE(5600, [[5600, 'Four '], [5900, 'lines '], [6200, 'settle '], [6600, 'down ']]),
  LINE(7300, [[7300, 'Five '], [7600, 'lines '], [7900, 'finish '], [8300, 'here ']]),
].join('\n');

const FAST_CHANGES_LRC = [
  LINE(500, [[500, 'First '], [650, 'short '], [800, 'line ']]),
  LINE(1000, [[1000, 'Second '], [1150, 'short '], [1300, 'line ']]),
  LINE(1500, [[1500, 'Third '], [1650, 'short '], [1800, 'line ']]),
  LINE(2000, [[2000, 'Fourth '], [2150, 'short '], [2300, 'line ']]),
  LINE(2500, [[2500, 'Fifth '], [2650, 'short '], [2800, 'line ']]),
  LINE(3000, [[3000, 'Sixth '], [3150, 'short '], [3300, 'line ']]),
  LINE(3500, [[3500, 'Seventh '], [3650, 'short '], [3800, 'line ']]),
  LINE(4000, [[4000, 'Eighth '], [4150, 'short '], [4300, 'line ']]),
].join('\n');

const SECOND_LRC = [
  LINE(500, [[500, 'A '], [800, 'brand '], [1100, 'new '], [1400, 'track '], [1700, 'begins '], [2300, 'here ']]),
  LINE(3200, [[3200, 'Different '], [3700, 'words '], [4100, 'and '], [4400, 'timing '], [4900, 'now ']]),
  LINE(5600, [[5600, 'Second '], [6000, 'song '], [6400, 'sings '], [6900, 'along ']]),
  LINE(7800, [[7800, 'Final '], [8200, 'line '], [8600, 'ends ']]),
].join('\n');

const TRACKS = {
  main: { id: 'parity-main', title: 'Parity Song', artist: 'Test Artist', album: 'Test Album', durationMs: 60000 },
  second: { id: 'parity-second', title: 'Second Song', artist: 'Test Artist', album: 'Test Album', durationMs: 60000 },
  loading: { id: 'parity-loading', title: 'Loading Song', artist: 'Test Artist', album: 'Test Album', durationMs: 60000 },
};

function prng(seed) {
  let s = seed >>> 0;
  return () => {
    s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
    return s / 4294967296;
  };
}

function makeSpectrum(caseName, frame, relMs) {
  const t = relMs / 1000;
  const bands = new Array(48).fill(-95);
  const level = -42 + 10 * Math.sin(t * 5.3) + 6 * Math.sin(t * 11.7 + 1.3) + 4 * Math.sin(t * 2.1);
  const pulse = Math.max(0, Math.sin(t * 7.5 + 0.4)) ** 3;
  for (let i = 0; i < 48; i++) {
    const shape = i >= 16 && i < 36 ? 1 : 0.15;
    bands[i] = level + 14 * pulse * shape + 1.5 * Math.sin(i * 0.7 + t * 3);
  }
  return { bands, peak: Math.max(0, 0.2 + 0.7 * pulse), atMs: BASE + relMs, generationId: 7 };
}

function buildTrace(name) {
  let spec;
  if (name === 'word-normal') spec = { lrc: WORDS_LRC, frames: 300, start: 300, sampleEvery: 5, spectrum: true, noisy: true };
  else if (name === 'clean-clock') spec = { lrc: WORDS_LRC, frames: 300, start: 300, sampleEvery: 5, spectrum: true, noisy: false };
  else if (name === 'fast-words') spec = { lrc: FAST_LRC, frames: 300, start: 400, sampleEvery: 5, spectrum: true, noisy: true };
  else if (name === 'sustained') spec = { lrc: SUSTAIN_LRC, frames: 300, start: 300, sampleEvery: 5, spectrum: true, noisy: true };
  else if (name === 'phrase-end') spec = { lrc: SUSTAIN_LRC, frames: 300, start: 2600, sampleEvery: 5, spectrum: true, noisy: true };
  else if (name === 'repeated-hook') spec = { lrc: HOOK_LRC, frames: 300, start: 400, sampleEvery: 5, spectrum: true, noisy: true };
  else if (name === 'opening-line') spec = { lrc: OPENING_LRC, frames: 260, start: 100, sampleEvery: 5, spectrum: true, noisy: true, opening: true };
  else if (name === 'background-vocals') spec = { lrc: null, frames: 360, start: 400, sampleEvery: 5, spectrum: true, noisy: true };
  else if (name === 'wrapped-lines') spec = { lrc: WRAP_LRC, frames: 300, start: 400, sampleEvery: 5, spectrum: true, noisy: true };
  else if (name === 'rtl-cjk') spec = { lrc: RTL_LRC, frames: 240, start: 400, sampleEvery: 5, spectrum: true, noisy: true };
  else if (name === 'cjk') spec = { lrc: CJK_LRC, frames: 240, start: 400, sampleEvery: 5, spectrum: true, noisy: true };
  else if (name === 'timing-gap') spec = { lrc: GAP_LRC, frames: 360, start: 300, sampleEvery: 5, spectrum: true, noisy: true };
  else if (name === 'line-change') spec = { lrc: LINE_CHANGE_LRC, frames: 300, start: 1500, sampleEvery: 5, spectrum: true, noisy: true };
  else if (name === 'fast-line-changes') spec = { lrc: FAST_CHANGES_LRC, frames: 300, start: 300, sampleEvery: 5, spectrum: true, noisy: true };
  else if (name === 'seek-fwd-back') spec = { lrc: WORDS_LRC, frames: 300, start: 1200, sampleEvery: 5, spectrum: true, noisy: true, events: [{ frame: 90, kind: 'seek', to: 4300 }, { frame: 170, kind: 'seek', to: 2000 }] };
  else if (name === 'pause-resume') spec = { lrc: WORDS_LRC, frames: 300, start: 1200, sampleEvery: 5, spectrum: true, noisy: true, events: [{ frame: 90, kind: 'pause' }, { frame: 150, kind: 'resume' }] };
  else if (name === 'track-change') spec = { lrc: WORDS_LRC, frames: 300, start: 1200, sampleEvery: 5, spectrum: true, noisy: true, tracks: [TRACKS.main, TRACKS.second], events: [{ frame: 120, kind: 'track', to: 1, position: 300 }] };
  else if (name === 'lyrics-loading') spec = { lrc: '', frames: 300, start: 200, sampleEvery: 5, spectrum: true, noisy: true, tracks: [TRACKS.main, TRACKS.loading], events: [{ frame: 30, kind: 'track', to: 1, position: 200 }] };
  else if (name === 'wheel-follow') spec = { lrc: WORDS_LRC, frames: 420, start: 500, sampleEvery: 5, spectrum: true, noisy: true, events: [{ frame: 40, kind: 'wheel', dy: 180, count: 4 }, { frame: 260, kind: 'follow' }] };
  else if (name === 'hover') spec = { lrc: WORDS_LRC, frames: 300, start: 500, sampleEvery: 5, spectrum: true, noisy: true, events: [{ frame: 40, kind: 'hover', on: true }, { frame: 140, kind: 'hover', on: false }] };
  else if (name === 'line-only') spec = { lrc: LINEONLY_LRC, frames: 360, start: 400, sampleEvery: 5, spectrum: true, noisy: true };
  else if (name === 'reduced-motion') spec = { lrc: WORDS_LRC, frames: 240, start: 400, sampleEvery: 5, spectrum: true, noisy: true, reduced: true };
  else if (name === 'energy-off') spec = { lrc: WORDS_LRC, frames: 240, start: 400, sampleEvery: 5, spectrum: false, noisy: true };
  else if (name === 'noisy-jitter') spec = { lrc: WORDS_LRC, frames: 300, start: 400, sampleEvery: 2, spectrum: true, noisy: true, jitter: true };
  else if (name === 'accent-artwork') spec = { lrc: WORDS_LRC, frames: 240, start: 400, sampleEvery: 5, spectrum: true, noisy: true, palette: [[242, 89, 51], [217, 51, 128], [102, 38, 89], [38, 26, 51]] };
  else throw new Error('unknown case ' + name);

  const tracks = spec.tracks ?? [TRACKS.main];
  const lrcs = [spec.lrc, SECOND_LRC];
  const rand = prng(name.split('').reduce((a, c) => a * 31 + c.charCodeAt(0), 7));
  const frames = [];
  let position = spec.start;
  let playing = true;
  let seekRevision = 1;
  let trackIndex = 0;
  let sample = null;
  let sampleDue = 0;
  let lastSamplePosition = position;
  let currentTrue = spec.start;
  const eventsByFrame = new Map();
  for (const e of spec.events ?? []) {
    if (!eventsByFrame.has(e.frame)) eventsByFrame.set(e.frame, []);
    eventsByFrame.get(e.frame).push(e);
  }
  let pausedAt = null;
  const dt = DT;
  let elapsedPlaying = 0;
  for (let frame = 0; frame < spec.frames; frame++) {
    const relMs = frame * dt;
    const evs = eventsByFrame.get(frame) ?? [];
    const frameEvents = [];
    for (const e of evs) {
      if (e.kind === 'seek') {
        position = e.to; seekRevision += 1; currentTrue = e.to; sample = null; sampleDue = 0;
        frameEvents.push(e);
      } else if (e.kind === 'pause') {
        playing = false; frameEvents.push(e);
      } else if (e.kind === 'resume') {
        playing = true; sample = null; sampleDue = 0; frameEvents.push(e);
      } else if (e.kind === 'track') {
        trackIndex = e.to; position = e.position; seekRevision += 1; sample = null; sampleDue = 0; currentTrue = e.position;
        frameEvents.push(e);
      } else if (e.kind === 'wheel' || e.kind === 'follow' || e.kind === 'hover') {
        frameEvents.push(e);
      }
    }
    // Advance true position between frames while playing.
    if (frame > 0 && playing) position += dt;
    if (sample === null || (spec.sampleEvery && frame >= sampleDue)) {
      const jitterMax = spec.jitter ? 22 : spec.noisy ? 8 : 0;
      const posNoiseMax = spec.jitter ? 18 : spec.noisy ? 5 : 0;
      const timeJitter = (rand() * 2 - 1) * jitterMax;
      const posNoise = (rand() * 2 - 1) * posNoiseMax;
      const sampleTimeRel = relMs + timeJitter;
      const samplePos = Math.max(0, position + posNoise + (playing ? timeJitter : 0));
      sample = { positionMs: samplePos, atMs: BASE + sampleTimeRel };
      lastSamplePosition = sample.positionMs;
      sampleDue = frame + (spec.sampleEvery ?? 5);
    }
    const spectrum = spec.spectrum ? makeSpectrum(name, frame, relMs) : null;
    frames.push({
      relMs,
      clock: {
        positionMs: sample.positionMs,
        atMs: sample.atMs,
        playing,
        durationMs: tracks[trackIndex].durationMs,
        seekRevision,
      },
      status: playing ? 'playing' : 'paused',
      trackIndex,
      spectrum,
      events: frameEvents,
    });
  }
  return {
    name,
    baseWallMs: BASE,
    dt,
    frames,
    reduced: Boolean(spec.reduced),
    palette: spec.palette ?? null,
    tracks: tracks.map((t, i) => ({
      ...t,
      lrc: i === 0 ? spec.lrc : (t.id === TRACKS.second.id ? SECOND_LRC : null),
    })),
  };
}

const CASES = [
  'word-normal', 'fast-words', 'sustained', 'phrase-end', 'repeated-hook', 'opening-line',
  'background-vocals', 'wrapped-lines', 'rtl-cjk', 'cjk', 'timing-gap', 'line-change',
  'fast-line-changes', 'seek-fwd-back', 'pause-resume', 'track-change', 'lyrics-loading',
  'wheel-follow', 'hover', 'line-only', 'reduced-motion', 'energy-off', 'noisy-jitter', 'accent-artwork', 'clean-clock',
];

module.exports = { BASE, DT, CASES, buildTrace, WORDS_LRC, LINE };
