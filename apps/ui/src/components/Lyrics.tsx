import { Fragment, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { LyricsSource, TrackRef } from '@cadence/protocol';
import { fromTimed, parseLyrics, type Line, type Word } from './lyricLines';
import { GLIDE_ID, sungGroups, SungLine, type SungUnit } from './wordSync';
import { nextLyricsPosition, type LyricsClock } from './lyricsClock';
import { positionNow, prefersReducedMotion } from '../hooks';
import { session } from '../session';
import { formatTime } from '../format';
import { useTrackLyrics, type TrackLyrics } from './useTrackLyrics';

const SOURCE_NAMES: Record<LyricsSource, string> = { 'apple-music': 'Apple Music', lrclib: 'LRCLIB' };

/** Where a line glide is right now, so the next one carries on from it. */
function glideOffset(el: HTMLElement): number {
  const t = getComputedStyle(el).translate;
  return t && t !== 'none' ? parseFloat(t.split(' ')[1] ?? '0') || 0 : 0;
}

/**
 * Scroll the viewport so `line` sits in its vertical centre. With `glide`,
 * the lines spring there together on --spring-lyric (critically damped, no
 * bounce), on the compositor: the scroll lands at once, and every line in
 * view starts from where it was on screen. The browser's smooth scroll ran
 * on its own short curve and covered half the distance in a frame or two.
 */
function centreOn(viewport: HTMLElement, line: HTMLElement, glide: boolean): void {
  const max = viewport.scrollHeight - viewport.clientHeight;
  const top = Math.max(0, Math.min(max, line.offsetTop - viewport.clientHeight / 2 + line.clientHeight / 2));
  const delta = top - viewport.scrollTop;
  if (!glide || Math.abs(delta) < 1) {
    // a jump lands everything where it belongs, mid-glide or not
    if (!glide) for (const a of viewport.getAnimations({ subtree: true })) if (a.id === GLIDE_ID) a.cancel();
    viewport.scrollTop = top;
    return;
  }
  const root = getComputedStyle(document.documentElement);
  const easing = root.getPropertyValue('--spring-lyric').trim() || 'ease-out';
  const duration = parseFloat(root.getPropertyValue('--t-lyric')) || 810;
  // lines on screen before or after the scroll; the rest just move
  const from = Math.min(viewport.scrollTop, top) - viewport.clientHeight / 2;
  const to = Math.max(viewport.scrollTop, top) + viewport.clientHeight * 1.5;
  const moving = [...viewport.querySelectorAll<HTMLElement>('[data-lyric]')].flatMap((el) => {
    if (el.offsetTop + el.offsetHeight < from || el.offsetTop > to) return [];
    // an interrupted glide carries on from where the line is, rather than restart
    const carried = glideOffset(el);
    for (const a of el.getAnimations()) if (a.id === GLIDE_ID) a.cancel();
    return [{ el, offset: delta + carried }];
  });
  viewport.scrollTop = top;
  for (const { el, offset } of moving) {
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

/** A word as the sung line animates it: a box that can float, with its letters split out when held. */
function SungWords({ words }: { words: Word[] }) {
  const groups = useMemo(() => sungGroups(words), [words]);
  const unit = (u: SungUnit) =>
    u.letters ? (
      <span data-w className="w held" key={u.index}>
        {u.letters.map((ch, j) => (
          <span data-c data-t={ch} className="ch" key={j}>{ch}</span>
        ))}
      </span>
    ) : (
      <span data-w data-t={u.body} className="w" key={u.index}>{u.body}</span>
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
  const raw = lyrics.text;
  const timed = lyrics.lines;
  const lines = useMemo(() => (timed?.length ? fromTimed(timed) : parseLyrics(raw ?? '')), [raw, timed]);
  const wordTimed = lines.length > 0 && lines.every((l) => l.words);
  // Read every frame, so a nudge lands without restarting the follow loop.
  const offsetRef = useRef(lyrics.offsetMs);
  useLayoutEffect(() => {
    offsetRef.current = lyrics.offsetMs;
  }, [lyrics.offsetMs]);
  const scrollRef = useRef<HTMLDivElement>(null);
  const manualUntil = useRef(0);
  const [following, setFollowing] = useState(true);
  const unpause = useCallback((ms = 4500) => {
    manualUntil.current = Date.now() + ms;
    const viewport = scrollRef.current;
    const target = activeLine(viewport);
    if (viewport && target) {
      const centre = viewport.clientHeight / 2;
      const lineCentre = target.offsetTop - viewport.scrollTop + target.clientHeight / 2;
      if (Math.abs(lineCentre - centre) < 60) return; // already centred — nothing to follow back to
    }
    setFollowing(false);
  }, []);
  const follow = useCallback(() => {
    manualUntil.current = 0;
    setFollowing(true);
    // Recenter on the active line right now, not on the next line change.
    const viewport = scrollRef.current;
    const target = activeLine(viewport);
    if (viewport && target) centreOn(viewport, target, !prefersReducedMotion());
  }, []);
  useEffect(() => {
    if (!lines.length) return;
    let frame = 0;
    let active = -2;
    let activeWasInitial = true;
    // The sung line's word motion, scheduled up front; the loop only keeps it on the playhead.
    let sung: SungLine | undefined;
    let sungEl: HTMLElement | undefined;
    let sungEnd = 0;
    // Lines whose words are still being sung after the next line began (overlapping vocals).
    let lingering: { line: SungLine; el: HTMLElement; end: number }[] = [];
    let clock: LyricsClock | undefined;
    const tick = (time: number) => {
      // Smoothed: the raw clock steps back and forth as reports arrive.
      const { playing, seekRevision } = session.runtime.clock;
      // An explicit seek cuts lines still finishing; only playing through lets them linger.
      const seeked = clock !== undefined && clock.revision !== seekRevision;
      if (seeked) {
        lingering.forEach((l) => l.line.release(false));
        lingering = [];
      }
      const smooth = nextLyricsPosition(positionNow(), time, clock, playing, seekRevision);
      clock = { position: smooth, time, revision: seekRevision };
      const position = smooth - offsetRef.current;
      const next = lineAt(lines, position, active);
      if (next !== active) {
        const line = lines[next];
        const wordTimes = line?.words ? [...line.words, ...(line.bg ?? [])] : [];
        const wasInitial = active === -2;
        activeWasInitial = wasInitial || seeked || Math.abs(next - active) > 1;
        // the line just sung eases home once its last word ends; a seek or skip cuts it at once
        if (sung && sungEl && !activeWasInitial && next > active && sungEnd > position) {
          lingering.push({ line: sung, el: sungEl, end: sungEnd });
        } else sung?.release(!activeWasInitial);
        if (activeWasInitial) {
          lingering.forEach((l) => l.line.release(false));
          lingering = [];
        }
        sung = undefined;
        sungEl = undefined;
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
            sung = new SungLine(target, wordTimes, prefersReducedMotion());
            sungEl = target;
            sungEnd = Math.max(...wordTimes.map((w) => w.end));
          }
          if (target && Date.now() > manualUntil.current) {
            // First position set snaps; subsequent line changes glide.
            const instant = prefersReducedMotion() || activeWasInitial;
            centreOn(viewport, target, !instant);
            setFollowing(true);
          }
        }
      }
      sung?.sync(position, playing);
      lingering = lingering.filter((l) => {
        if (position < l.end) {
          l.line.sync(position, playing);
          return true;
        }
        l.line.release(true);
        return false;
      });
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    const onResize = () => {
      const viewport = scrollRef.current;
      const target = activeLine(viewport);
      if (viewport && target && Date.now() > manualUntil.current) centreOn(viewport, target, false);
    };
    window.addEventListener('resize', onResize);
    return () => {
      cancelAnimationFrame(frame);
      sung?.release(false);
      lingering.forEach((l) => l.line.release(false));
      window.removeEventListener('resize', onResize);
    };
  }, [lines]);

  const credit = lyrics.source && <footer className="lyrics-credit">Lyrics from {SOURCE_NAMES[lyrics.source]}</footer>;

  if (!raw?.trim()) {
    // Still looking: an empty pane, not a "no lyrics" that flips a moment later.
    if (lyrics.loading) {
      return (
        <>
          <div className="lyrics-empty" aria-busy="true" />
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
        onPointerDown={() => unpause(6000)}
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
            className={line.words ? 'wt' : undefined}
            tabIndex={-1}
            title={`Jump to ${formatTime(Math.max(0, line.time + lyrics.offsetMs))}`}
            onClick={() => session.seek(line.time + lyrics.offsetMs)}
          >
            {line.words ? (
              <>
                <SungWords words={line.words} />
                {line.bg && (
                  <span className="lyric-bg">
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
