import { Fragment, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { LyricsSource, TrackRef } from '@cadence/protocol';
import { fromTimed, parseLyrics, stepLine, type Line, type Word } from './lyricLines';
import { GLIDE_ID, looksEnglish, lyricDurationMs, sungGroups, SungLine, type SungUnit } from './wordSync';
import { lyricDelivery } from './lyricDelivery';
import { kernLetters } from './kern';
import { advanceLyricsClock, type LyricsClock } from './lyricsClock';
import { useReducedMotion } from '../hooks';
import { api, session } from '../session';
import { LyricEnergy } from './lyricAudio';
import { formatTime } from '../format';
import { useTrackLyrics, type TrackLyrics } from './useTrackLyrics';

const SOURCE_NAMES: Record<LyricsSource, string> = { 'apple-music': 'Apple Music', lrclib: 'LRCLIB', netease: 'NetEase Cloud Music' };

/** Where a line glide is right now, so the next one carries on from it. */
function glideOffset(el: HTMLElement): number {
  const t = getComputedStyle(el).translate;
  return t && t !== 'none' ? parseFloat(t.split(' ')[1] ?? '0') || 0 : 0;
}

// Keep more of the next verse in view. Very tall lines need room above as well.
function readingTop(viewport: HTMLElement, line: HTMLElement) {
  const height = viewport.clientHeight;
  const anchor = Math.min(height / 2, Math.max(height * 0.36, line.clientHeight / 2 + height * 0.1));
  const top = line.offsetTop + line.clientHeight / 2 - anchor;
  return Math.max(0, Math.min(viewport.scrollHeight - height, top));
}

/** Stop a glide under the pointer without moving the words on screen. */
function stopGlide(viewport: HTMLElement) {
  const glides = viewport.getAnimations({ subtree: true }).filter((a) => a.id === GLIDE_ID);
  const target = (glides[0]?.effect as KeyframeEffect | undefined)?.target;
  if (target instanceof HTMLElement) viewport.scrollTop -= glideOffset(target);
  for (const a of glides) a.cancel();
}

/**
 * Scroll the viewport so `line` sits at the reading position. With `glide`,
 * the lines spring there together on --spring-lyric (critically damped, no
 * bounce), on the compositor: the scroll lands at once, and every line in
 * view starts from where it was on screen. The browser's smooth scroll ran
 * on its own short curve and covered half the distance in a frame or two.
 */
function centreOn(viewport: HTMLElement, line: HTMLElement, glide: boolean): void {
  const top = readingTop(viewport, line);
  const delta = top - viewport.scrollTop;
  if (!glide || Math.abs(delta) < 1) {
    // a jump lands everything where it belongs, mid-glide or not
    if (!glide) for (const a of viewport.getAnimations({ subtree: true })) if (a.id === GLIDE_ID) a.cancel();
    viewport.scrollTop = top;
    return;
  }
  const root = getComputedStyle(document.documentElement);
  const easing = root.getPropertyValue('--spring-lyric').trim() || 'ease-out';
  const duration = lyricDurationMs(root.getPropertyValue('--t-lyric'));
  // lines on screen before or after the scroll; the rest just move
  const from = Math.min(viewport.scrollTop, top) - viewport.clientHeight / 2;
  const to = Math.max(viewport.scrollTop, top) + viewport.clientHeight * 1.5;
  const moving = [...viewport.querySelectorAll<HTMLElement>('[data-lyric]')].flatMap((el) => {
    if (el.offsetTop + el.offsetHeight < from || el.offsetTop > to) return [];
    // an interrupted glide carries on from where the line is, rather than restart
    const carried = glideOffset(el);
    const previous = el.getAnimations().find((a) => a.id === GLIDE_ID);
    return [{ el, offset: delta + carried, previous }];
  });
  viewport.scrollTop = top;
  for (const { el, offset, previous } of moving) {
    previous?.cancel();
    const anim = el.animate([{ translate: `0 ${offset}px` }, { translate: '0 0' }], { duration, easing });
    anim.id = GLIDE_ID;
  }
}

const activeLine = (viewport: HTMLElement | null) => viewport?.querySelector<HTMLElement>('[data-lyric].active') ?? null;

/** One sync nudge, in milliseconds. */
const NUDGE_MS = 250;
/** The desktop app clamps nudges to this range either way. */
const MAX_OFFSET_MS = 30_000;

const formatOffset = (ms: number) => `${ms > 0 ? '+' : '\u2212'}${(Math.abs(ms) / 1000).toFixed(2)}s`;

/**
 * Controls a local track gets under its lyrics: attach a downloaded lyrics
 * file, and for synced lyrics shift every line earlier or later.
 */
function LyricsTools({ lyrics, synced }: { lyrics: TrackLyrics; synced: boolean }) {
  const { tools, offsetMs } = lyrics;
  if (!tools) return null;
  return (
    <div className="lyrics-tools" role="group" aria-label="Lyrics file and timing">
      {synced && (
        <>
          <button aria-label="Show lyrics earlier" title="Lyrics earlier" disabled={offsetMs <= -MAX_OFFSET_MS} onClick={() => tools.setOffset(offsetMs - NUDGE_MS)}>
            {'\u2212'}
          </button>
          <button className="lyrics-offset" aria-label="Reset lyrics timing" title="Reset timing" disabled={offsetMs === 0} onClick={() => tools.setOffset(0)}>
            {offsetMs === 0 ? 'Sync' : formatOffset(offsetMs)}
          </button>
          <button aria-label="Show lyrics later" title="Lyrics later" disabled={offsetMs >= MAX_OFFSET_MS} onClick={() => tools.setOffset(offsetMs + NUDGE_MS)}>
            +
          </button>
        </>
      )}
      <button onClick={tools.importFile}>{lyrics.text?.trim() ? 'Replace file' : 'Add lyrics file'}</button>
    </div>
  );
}

/**
 * A word as the sung line animates it: its letters, each a box that can
 * float, or one box when its script can't be split. Screen readers get the
 * word whole rather than letter by letter.
 */
function SungWords({ words }: { words: Word[] }) {
  const groups = useMemo(() => sungGroups(words), [words]);
  const unit = (u: SungUnit) =>
    u.letters ? (
      <span data-w data-wrap={u.wrap} className="w split" key={u.index}>
        <span className="sr-only">{u.body}</span>
        {u.letters.map((ch, j) => (
          <span data-c data-t={ch} className="ch" aria-hidden="true" key={j}>{ch}</span>
        ))}
      </span>
    ) : (
      <span data-w data-t={u.body} data-rtl={u.rtl} data-joined={u.joined} className="w" key={u.index}>{u.body}</span>
    );
  return groups.map((g, i) => {
    const space = g[g.length - 1]!.space;
    // syllables of one word never break across lines
    const body = g.length > 1 ? <span className="wg">{g.map(unit)}</span> : unit(g[0]!);
    return <Fragment key={i}>{body}{space}</Fragment>;
  });
}

/** Index of the last line at or before `position` (-1 before the first); `hint` is the previous answer. */
function lineAt(lines: Line[], position: number, hint: number): number {
  if (hint >= -1 && (hint < 0 || lines[hint]!.time <= position) && (hint + 1 >= lines.length || lines[hint + 1]!.time > position)) return hint;
  let lo = 0;
  let hi = lines.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (lines[mid]!.time <= position) lo = mid + 1;
    else hi = mid;
  }
  return lo - 1;
}

/**
 * Lyrics for the playing track. Synced (LRC) lyrics follow the playhead and
 * seek when a line is clicked; scrolling by hand pauses the follow until the
 * "Follow lyrics" button is pressed. Plain text shows as is. Local files also
 * get the file and timing tools.
 */
export function Lyrics({ track }: { track: TrackRef }) {
  const lyrics = useTrackLyrics(track);
  const reduced = useReducedMotion();
  const raw = lyrics.text;
  const timed = lyrics.lines;
  const lines = useMemo(() => (timed?.length ? fromTimed(timed, lyrics.source, raw) : parseLyrics(raw ?? '')), [raw, timed, lyrics.source]);
  const wordTimed = lines.length > 0 && lines.every((l) => l.words);
  // Read every frame, so a nudge lands without restarting the follow loop.
  const offsetRef = useRef(lyrics.offsetMs);
  useLayoutEffect(() => {
    offsetRef.current = lyrics.offsetMs;
  }, [lyrics.offsetMs]);
  const scrollRef = useRef<HTMLDivElement>(null);
  // Before the first line is sung, so its letters are timed where they're
  // drawn. The follow loop below kerns again once the lyric font has loaded.
  useLayoutEffect(() => {
    if (scrollRef.current) kernLetters(scrollRef.current);
  }, [lines]);
  const manualUntil = useRef(0);
  const [following, setFollowing] = useState(true);
  const unpause = useCallback((ms = 4500) => {
    if (manualUntil.current < Date.now() && scrollRef.current) stopGlide(scrollRef.current);
    manualUntil.current = Date.now() + ms;
    setFollowing(false);
  }, []);
  const follow = useCallback(() => {
    manualUntil.current = 0;
    setFollowing(true);
    // Recenter on the active line right now, not on the next line change.
    const viewport = scrollRef.current;
    const target = activeLine(viewport);
    if (viewport && target) centreOn(viewport, target, !reduced);
  }, [reduced]);
  useEffect(() => {
    if (!lines.length) return;
    let frame = 0;
    let active = -2;
    let activeWasInitial = true;
    // The sung line's word motion, scheduled up front; the loop only keeps it on the playhead.
    let sung: SungLine | undefined;
    let sungEl: HTMLElement | undefined;
    let sungEnd = 0;
    const delivery = reduced ? undefined : lyricDelivery(lines);
    let energy = new LyricEnergy();
    const unsubscribe = !reduced && wordTimed ? api.lyrics?.onSpectrum?.((frame) => {
      const { snapshot, remote } = session.store.getState();
      if (remote?.activeOutput || !session.runtime.clock.playing ||
          snapshot.lease?.generationId !== frame.generationId || snapshot.current?.track.id !== track.id) return;
      energy.sample(frame, performance.now());
    }) : undefined;
    let units: NodeListOf<HTMLElement> | undefined;
    let lit: HTMLElement | undefined;
    let strength = 0;
    const light = (word: HTMLElement | undefined, value: number) => {
      // Quantise tiny changes and repaint only the word being sung.
      const amount = Math.round(value * 32);
      if (lit === word && amount === strength) return;
      if (lit && (lit !== word || !amount)) lit.style.removeProperty('--lyric-energy');
      if (word && amount) word.style.setProperty('--lyric-energy', String(amount / 32));
      lit = word;
      strength = amount;
    };
    // Vote over the whole song before guessing English silent endings.
    const english = looksEnglish(lines.flatMap((l) => [...(l.words ?? []), ...(l.bg ?? [])]));
    let sungWords: Word[] = [];
    let sungAfter: number | undefined;
    // Lines whose words are still being sung after the next line began.
    let lingering: { line: SungLine; el: HTMLElement; end: number; words: Word[]; after: number | undefined }[] = [];
    // Lines easing home after they ended: a seek cuts them, so one the seek
    // makes upcoming again never stays lifted.
    let releasing: SungLine[] = [];
    const ease = (line: SungLine) => {
      line.release(true);
      releasing = [...releasing.filter((l) => l.releasing), line];
    };
    const cutReleasing = () => {
      releasing.forEach((l) => l.release(false));
      releasing = [];
    };
    let clock: LyricsClock | undefined;
    let lastOffset: number | undefined;
    // A line sung before the lyric font loaded was timed against the fallback
    // font's letters: once it loads, kern again and time that line afresh.
    // Fonts can load more than once: a script's subset arrives the first time
    // a line needs it.
    let refit = false;
    let live = true;
    const fontsLoaded = () => {
      if (!live) return;
      if (scrollRef.current) kernLetters(scrollRef.current);
      refit = true;
    };
    void document.fonts?.ready.then(fontsLoaded);
    document.fonts?.addEventListener('loadingdone', fontsLoaded);
    const tick = (time: number) => {
      const sample = session.runtime.clock;
      const { playing, seekRevision } = sample;
      const nudged = lastOffset !== undefined && lastOffset !== offsetRef.current;
      lastOffset = offsetRef.current;
      const explicit = clock !== undefined && clock.revision !== seekRevision;
      if (clock && !playing && !clock.playing && !explicit && !nudged && !refit && clock.reported === sample.positionMs) {
        frame = requestAnimationFrame(tick);
        return;
      }
      // Use the frame timestamp even when the callback itself ran late.
      const wallTime = Date.now() - (performance.now() - time);
      clock = advanceLyricsClock(clock, sample, time, wallTime);
      const { jumped } = clock;
      const position = clock.position - offsetRef.current;
      const next = stepLine(lineAt(lines, position, active), active, playing, jumped || nudged);
      // An explicit seek cuts lines still finishing; only playing through lets
      // them linger. A timing nudge that moves to another line does too, and
      // snaps rather than glides; within the line, overlapping lines carry on
      // and just jump with it.
      const seeked = jumped || (nudged && next !== active);
      if (seeked) {
        lingering.forEach((l) => l.line.release(false));
        lingering = [];
        cutReleasing();
      }
      if (next !== active) {
        const line = lines[next];
        const wordTimes = line?.words ? [...line.words, ...(line.bg ?? [])] : [];
        const wasInitial = active === -2;
        activeWasInitial = wasInitial || seeked || Math.abs(next - active) > 1;
        // the line just sung eases home once its last word ends; a seek or skip cuts it at once
        if (sung && sungEl && !activeWasInitial && next > active && sungEnd > position) {
          lingering.push({ line: sung, el: sungEl, end: sungEnd, words: sungWords, after: sungAfter });
        } else if (sung && !activeWasInitial && next > active) ease(sung);
        // stepping back (a timing nudge) leaves an upcoming line: it drops straight back, never floats up
        else sung?.release(false);
        if (activeWasInitial) {
          lingering.forEach((l) => l.line.release(false));
          lingering = [];
          cutReleasing();
        }
        // Playing on into the next line: when the last one's singing ended,
        // so a line that runs straight on doesn't open as if after a breath.
        const before = lines[active]?.words;
        const after = !activeWasInitial && next === active + 1 && before?.length ? Math.max(...before.map((w) => w.sourceEnd ?? w.end)) : undefined;
        sung = undefined;
        sungEl = undefined;
        units = undefined;
        active = next;
        const viewport = scrollRef.current;
        if (viewport) {
          const elements = viewport.querySelectorAll<HTMLElement>('[data-lyric]');
          elements.forEach((el, i) => {
            el.classList.toggle('active', i === next);
            el.classList.toggle('past', i < next);
            const dist = i - next;
            el.classList.toggle('d1', dist === 1);
            el.classList.toggle('p1', dist === -1);
            el.classList.toggle('d2', dist === 2);
            el.classList.toggle('d3', dist >= 3);
          });
          const target = elements[Math.max(0, next)];
          if (wordTimes.length && next >= 0 && target) {
            lingering = lingering.filter((l) => l.el !== target);
            sung = new SungLine(target, wordTimes, reduced, after, english, delivery);
            sungEl = target;
            if (unsubscribe) units = target.querySelectorAll<HTMLElement>('[data-w]');
            sungWords = wordTimes;
            sungAfter = after;
            sungEnd = Math.max(...wordTimes.map((w) => w.end));
          }
          if (target && Date.now() > manualUntil.current) {
            // First position set snaps; subsequent line changes glide.
            const instant = reduced || activeWasInitial;
            centreOn(viewport, target, !instant);
            setFollowing(true);
          }
        }
      }
      if (refit) {
        refit = false;
        // only lines whose letters a font actually moved: an icon font loading changes nothing here
        if (sung && sungEl && sung.moved()) sung = new SungLine(sungEl, sungWords, reduced, sungAfter, english, delivery);
        for (const l of lingering) if (l.line.moved()) l.line = new SungLine(l.el, l.words, reduced, l.after, english, delivery);
      }
      if (unsubscribe) {
        if (seeked || !playing) energy = new LyricEnergy();
        const value = energy.read(time);
        const index = units && value > 0 ? sungWords.findIndex(w => w.start <= position && position < w.end) : -1;
        light(index < 0 ? undefined : units?.[index], value);
      }
      sung?.sync(position, playing, seeked || nudged);
      lingering = lingering.filter((l) => {
        if (position < l.end) {
          l.line.sync(position, playing, seeked || nudged);
          return true;
        }
        // placed at the playhead first, so a nudge past its end fades it from where the voice is
        l.line.sync(position, playing, seeked || nudged);
        ease(l.line);
        return false;
      });
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    const onResize = () => {
      // the lyric size can follow the window: time the sung line afresh if its letters moved
      refit = true;
      const viewport = scrollRef.current;
      const target = activeLine(viewport);
      if (viewport && target && Date.now() > manualUntil.current) centreOn(viewport, target, false);
    };
    window.addEventListener('resize', onResize);
    return () => {
      live = false;
      unsubscribe?.();
      light(undefined, 0);
      document.fonts?.removeEventListener('loadingdone', fontsLoaded);
      cancelAnimationFrame(frame);
      sung?.release(false);
      lingering.forEach((l) => l.line.release(false));
      cutReleasing();
      window.removeEventListener('resize', onResize);
    };
  }, [lines, reduced, track.id, wordTimed]);

  const credit = lyrics.source && <footer className="lyrics-credit">Lyrics from {SOURCE_NAMES[lyrics.source]}</footer>;

  if (!raw?.trim()) {
    // Delay the label so a cache hit never flashes a loading message.
    if (lyrics.loading) {
      return (
        <>
          <div className="lyrics-empty lyrics-loading" role="status" aria-busy="true">Finding lyrics…</div>
          <LyricsTools lyrics={lyrics} synced={false} />
        </>
      );
    }
    return (
      <>
        <div className="lyrics-empty">{lyrics.instrumental ? 'This track is instrumental.' : 'No lyrics available for this track.'}</div>
        <LyricsTools lyrics={lyrics} synced={false} />
      </>
    );
  }
  if (!lines.length) {
    return (
      <>
        <div className="lyrics-plain">
          {raw}
          {credit}
        </div>
        <LyricsTools lyrics={lyrics} synced={false} />
      </>
    );
  }
  return (
    <>
      <div
        className="lyrics-scroll"
        ref={scrollRef}
        aria-label={wordTimed ? 'Synced lyrics, word by word' : 'Synced lyrics'}
        tabIndex={0}
        onWheel={() => unpause()}
        onTouchMove={() => unpause(6000)}
        onKeyDown={(e) => {
          const el = scrollRef.current;
          if (!el) return;
          const step = e.key === 'PageDown' ? el.clientHeight : e.key === 'PageUp' ? -el.clientHeight
            : e.key === 'ArrowDown' ? 64 : e.key === 'ArrowUp' ? -64 : 0;
          if (step) {
            e.preventDefault();
            unpause(6000);
            el.scrollBy({ top: step });
          }
        }}
      >
        {lines.map((line, i) => (
          <p
            data-lyric
            key={`${line.time}-${i}`}
            // an Arabic or Hebrew line reads, and is sung, right to left
            dir="auto"
            className={line.words ? 'wt' : undefined}
            tabIndex={-1}
            title={`Jump to ${formatTime(Math.max(0, line.time + lyrics.offsetMs))}`}
            onClick={(event) => {
              manualUntil.current = 0;
              setFollowing(true);
              session.seek(line.time + lyrics.offsetMs);
              // A click on the current line also returns from manual reading.
              const viewport = scrollRef.current;
              if (viewport) centreOn(viewport, event.currentTarget, false);
            }}
          >
            {line.words ? (
              <>
                <SungWords words={line.words} />
                {line.bg && (
                  <span className="lyric-bg" dir="auto">
                    <SungWords words={line.bg} />
                  </span>
                )}
              </>
            ) : (
              line.text
            )}
          </p>
        ))}
        {credit}
      </div>
      <LyricsTools lyrics={lyrics} synced />
      {!following && (
        <button className="lyrics-follow" onClick={follow}>Follow lyrics</button>
      )}
    </>
  );
}
