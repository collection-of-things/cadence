import { volumeLevelToGain } from '@cadence/protocol';
import { useRef, useState, type CSSProperties, type PointerEvent as ReactPointerEvent } from 'react';
import { AppWindow, Cover, LYRICS, type WindowView } from './AppWindow';
import { Shader } from './Shader';
import { useScrollProgress } from './scroll';

const REPO = 'https://github.com/collection-of-things/cadence';

function Mark() {
  return (
    <svg className="mark" viewBox="0 0 256 256" aria-hidden="true">
      <g fill="none" stroke="currentColor" strokeWidth="14" strokeLinecap="round">
        <path d="M182.327 53.387 A90 90 0 1 0 122.592 217.507" />
        <path d="M159.893 68.184 A66 66 0 1 0 154.573 190.020" />
        <path d="M142.161 87.248 A42 42 0 1 0 140.732 169.082" />
      </g>
    </svg>
  );
}

function Nav() {
  return (
    <header className="nav">
      <div className="wrap nav-row">
        <a className="brand" href="#top" aria-label="Cadence, back to top">
          <Mark />
          cadence
        </a>
        <nav className="nav-links" aria-label="Sections">
          <a href="#player">Player</a>
          <a href="#sources">Sources</a>
          <a href="#engine">Engine</a>
          <a href="#phone">Phone</a>
        </nav>
        <a className="btn btn-light btn-sm" href={REPO}>
          Get the source
        </a>
      </div>
    </header>
  );
}

function Hero() {
  const [ref] = useScrollProgress<HTMLElement>('exit', 1);
  return (
    <section className="hero" id="top" ref={ref}>
      <div className="hero-box">
        <Shader />
        <div className="hero-copy">
          <p className="pill">Open source · macOS, Windows and Linux</p>
          <h1>
            The open-source music player <em>for files and streams.</em>
          </h1>
          <p className="lede">
            Cadence plays FLAC, WAV, MP3 and ALAC from your disk through its own Rust audio engine, and queues Apple Music, YouTube Music and
            Spotify beside them.
          </p>
          <div className="actions">
            <a className="btn btn-light" href={REPO}>
              Get the source
            </a>
            <a className="btn btn-glass" href="#player">
              See the player
            </a>
          </div>
        </div>
        <div className="hero-window">
          <AppWindow view="home" label="The Cadence window on its Home page: a shelf of six albums above the player bar." />
        </div>
      </div>
    </section>
  );
}

const CHAPTERS: { title: string; body: string; view: WindowView; queue: boolean }[] = [
  {
    title: 'Your albums open the app',
    body: 'Point Cadence at a folder. Albums line up on shelves by the tags in your files, with what you played last underneath.',
    view: 'home',
    queue: false,
  },
  {
    title: 'An album tints the window',
    body: 'Open a record and its artwork colours the page. The playing track holds the accent, so you can find your place in a long album.',
    view: 'album',
    queue: false,
  },
  {
    title: 'Lyrics keep time',
    body: 'Synced lyrics come from embedded tags or an .lrc file beside the track. The sung line stays sharp, and a click on any line seeks to it.',
    view: 'now',
    queue: false,
  },
  {
    title: 'One queue holds every source',
    body: 'A local FLAC can follow an Apple Music song. Each row names the route it plays through, and the queue stays above whatever page is open.',
    view: 'now',
    queue: true,
  },
];

function Player() {
  const [ref, p] = useScrollProgress<HTMLElement>('pin', 200);
  const scaled = p * CHAPTERS.length;
  const step = Math.min(CHAPTERS.length - 1, Math.floor(scaled));
  const within = Math.min(1, scaled - 2);
  const lyric = step < 2 ? 3 : Math.min(LYRICS.length - 3, 3 + Math.floor(Math.max(0, within) * 5));
  const chapter = CHAPTERS[step]!;
  return (
    <section className="story" id="player" ref={ref} aria-labelledby="player-h">
      <div className="story-pin">
        <div className="wrap story-grid">
          <div className="story-copy">
            <h2 id="player-h">A player that changes with the music.</h2>
            <ol className="chapters">
              {CHAPTERS.map((c, i) => (
                <li key={c.title} className={i === step ? 'is-on' : ''} aria-current={i === step ? 'step' : undefined}>
                  <h3>{c.title}</h3>
                  <p>{c.body}</p>
                </li>
              ))}
            </ol>
          </div>
          <div className="story-stage">
            <AppWindow
              view={chapter.view}
              queue={chapter.queue}
              lyric={lyric}
              seek={0.12 + p * 0.6}
              label={`The Cadence window: ${chapter.title.toLowerCase()}.`}
            />
          </div>
        </div>
      </div>
    </section>
  );
}

const ROUTES = [
  {
    id: 'local',
    name: 'Local files',
    line: 'FLAC, WAV, MP3 and ALAC, decoded by Cadence itself.',
    rows: [
      ['Engine', 'Cadence audio service', 'yes'],
      ['Decoded audio in the graph', 'Yes', 'yes'],
      ['Equaliser', 'Yes, parametric', 'yes'],
      ['Quality ceiling', 'Whatever the file holds', 'yes'],
    ],
  },
  {
    id: 'apple',
    name: 'Apple Music',
    line: 'Sign in, browse your library and play through MusicKit.',
    rows: [
      ['Engine', 'MusicKit', 'info'],
      ['Decoded audio in the graph', 'No', 'no'],
      ['Equaliser', 'Yes', 'yes'],
      ['Quality ceiling', 'AAC. No lossless or Atmos on web', 'info'],
    ],
  },
  {
    id: 'youtube',
    name: 'YouTube Music',
    line: 'Plays in YouTube Music’s own player inside the app.',
    rows: [
      ['Engine', 'YouTube Music player', 'info'],
      ['Decoded audio in the graph', 'Not established', 'unknown'],
      ['Equaliser', 'Not established', 'unknown'],
      ['Quality ceiling', 'Opus, about 256 kbps', 'info'],
    ],
  },
  {
    id: 'spotify',
    name: 'Spotify',
    line: 'Premium accounts play through librespot into the same graph.',
    rows: [
      ['Engine', 'librespot', 'info'],
      ['Decoded audio in the graph', 'Yes, on macOS and Linux', 'yes'],
      ['Equaliser', 'Yes, on macOS and Linux', 'yes'],
      ['Quality ceiling', 'Ogg Vorbis 320 kbps', 'info'],
    ],
  },
] as const;

function Sources() {
  const [active, setActive] = useState(0);
  const route = ROUTES[active]!;
  return (
    <section className="section" id="sources" aria-labelledby="sources-h">
      <div className="wrap split">
        <div className="split-copy">
          <h2 id="sources-h">Four sources, each with an honest report.</h2>
          <p className="sub">
            Streaming services do not all hand over the same audio. Cadence shows what each route can do on your machine and marks what it
            has not proven.
          </p>
          <div className="tabs" role="tablist" aria-label="Sources">
            {ROUTES.map((r, i) => (
              <button
                key={r.id}
                role="tab"
                id={`tab-${r.id}`}
                aria-selected={i === active}
                aria-controls="route-panel"
                tabIndex={i === active ? 0 : -1}
                className="tab"
                data-route={r.id}
                onClick={() => setActive(i)}
                onKeyDown={(e) => {
                  const d = e.key === 'ArrowDown' || e.key === 'ArrowRight' ? 1 : e.key === 'ArrowUp' || e.key === 'ArrowLeft' ? -1 : 0;
                  if (!d) return;
                  e.preventDefault();
                  const next = (i + d + ROUTES.length) % ROUTES.length;
                  setActive(next);
                  document.getElementById(`tab-${ROUTES[next]!.id}`)?.focus();
                }}
              >
                <i aria-hidden="true" />
                <span>
                  <b>{r.name}</b>
                  <small>{r.line}</small>
                </span>
              </button>
            ))}
          </div>
        </div>
        <div className="panel frame report" id="route-panel" role="tabpanel" aria-labelledby={`tab-${route.id}`} data-route={route.id}>
          <div className="report-head">
            <i aria-hidden="true" />
            <b>{route.name}</b>
            <span className="state">Ready</span>
          </div>
          <dl key={route.id}>
            {route.rows.map(([k, v, tone], i) => (
              <div key={k} style={{ '--i': i } as CSSProperties}>
                <dt>{k}</dt>
                <dd data-tone={tone}>{v}</dd>
              </div>
            ))}
          </dl>
        </div>
      </div>
    </section>
  );
}

const STAGES = [
  ['File', 'FLAC · WAV · MP3 · ALAC'],
  ['FFmpeg', 'Decodes every format to PCM'],
  ['PCM graph', 'EQ, ReplayGain and volume'],
  ['FFT', 'Measures the spectrum'],
  ['CPAL', 'Writes to your output device'],
] as const;

const BARS = Array.from({ length: 28 }, (_, i) => i);

function Engine() {
  const [ref, p] = useScrollProgress<HTMLElement>('pass', 100);
  const lit = Math.min(STAGES.length, Math.floor(p * 1.25 * (STAGES.length + 1)));
  return (
    <section className="section" id="engine" ref={ref} aria-labelledby="engine-h">
      <div className="wrap">
        <div className="head">
          <h2 id="engine-h">A Rust audio engine under the window.</h2>
          <p className="sub">
            Local playback does not run in the browser layer. A separate Rust service decodes with FFmpeg into one PCM graph and writes to
            the device through CPAL.
          </p>
        </div>
        <div className="panel frame pipe" data-lit={lit}>
          <ol className="pipe-row">
            {STAGES.map(([name, note], i) => (
              <li key={name} className={i < lit ? 'is-lit' : ''}>
                <b>{name}</b>
                <span>{note}</span>
              </li>
            ))}
          </ol>
          <div className="spectrum" aria-hidden="true">
            {BARS.map((i) => {
              const live = lit >= 4 ? 1 : 0.08;
              const h = 0.12 + live * (0.5 + 0.5 * Math.sin(i * 0.9 + p * 26)) * (0.35 + 0.65 * Math.exp(-i / 14));
              return <i key={i} style={{ transform: `scaleY(${h.toFixed(3)})` }} />;
            })}
          </div>
        </div>
      </div>
    </section>
  );
}

const STRETCH = 10;
const rubberband = (over: number) => (Math.sign(over) * Math.abs(over) * STRETCH * 0.55) / (STRETCH + 0.55 * Math.abs(over));

function Volume() {
  const [level, setLevel] = useState(0.7);
  const [held, setHeld] = useState(false);
  const rail = useRef<HTMLDivElement>(null);
  const bar = useRef<HTMLDivElement>(null);
  const gain = volumeLevelToGain(level);
  const db = gain > 0 ? `${(20 * Math.log10(gain)).toFixed(1)} dB` : 'silent';

  const move = (e: ReactPointerEvent) => {
    const r = rail.current!.getBoundingClientRect();
    const x = e.clientX - r.left;
    setLevel(Math.min(1, Math.max(0, x / r.width)));
    const over = x < 0 ? x : x > r.width ? x - r.width : 0;
    const s = rubberband(over);
    const b = bar.current!;
    b.style.transition = s ? 'none' : '';
    b.style.transformOrigin = s < 0 ? 'right center' : 'left center';
    b.style.transform = s ? `scale(${(r.width + Math.abs(s)) / r.width}, ${1 - (0.2 * Math.abs(s)) / STRETCH})` : '';
  };
  const release = () => {
    setHeld(false);
    const b = bar.current!;
    b.style.transition = '';
    b.style.transform = '';
  };

  return (
    <section className="section" id="volume" aria-labelledby="volume-h">
      <div className="wrap split split-flip">
        <div className="panel frame vol-demo">
          <div className="vol-read">
            <span>
              <small>Level</small>
              <b>{Math.round(level * 100)}</b>
            </span>
            <span>
              <small>Gain sent to the engine</small>
              <b>{gain.toFixed(3)}</b>
            </span>
            <span>
              <small>Loudness</small>
              <b>{db}</b>
            </span>
          </div>
          <div
            className="vol"
            ref={rail}
            role="slider"
            tabIndex={0}
            aria-label="Volume"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.round(level * 100)}
            data-held={held ? '' : undefined}
            style={{ '--level': level } as CSSProperties}
            onPointerDown={(e) => {
              if (e.button !== 0) return;
              e.currentTarget.setPointerCapture(e.pointerId);
              setHeld(true);
              move(e);
            }}
            onPointerMove={(e) => held && move(e)}
            onPointerUp={release}
            onPointerCancel={release}
            onKeyDown={(e) => {
                            const end = e.key === 'Home' ? 0 : e.key === 'End' ? 1 : null;
const d = e.key === 'ArrowRight' || e.key === 'ArrowUp' ? 0.05 : e.key === 'ArrowLeft' || e.key === 'ArrowDown' ? -0.05 : 0;
              if (!d && end === null) return;
              e.preventDefault();
              setLevel((v) => end ?? Math.min(1, Math.max(0, Math.round((v + d) * 100) / 100)));
            }}
          >
            <div className="vol-bar" ref={bar}>
              <div className="vol-fill" />
            </div>
            <span className="vol-tip" aria-hidden="true">
              {Math.round(level * 100)}
            </span>
          </div>
          <div className="curve-box" style={{ '--level': level } as CSSProperties}>
          <svg className="curve" viewBox="0 0 200 80" preserveAspectRatio="none" aria-hidden="true">
            <path d={`M0 80 ${Array.from({ length: 41 }, (_, i) => `L${i * 5} ${(80 - 76 * (i / 40) ** 3).toFixed(1)}`).join(' ')}`} />          </svg>
          <i className="curve-dot" />
          </div>
        </div>
        <div className="split-copy">
          <h2 id="volume-h">A volume bar tuned to your ear.</h2>
          <p className="sub">
            Drag the bar. The level you see is cubed before it reaches the engine, so a step near the top sounds as large as a step near the
            bottom.
          </p>
          <p className="sub">
            The bar has no knob. It swells when you hold it, shows the exact number, and stretches past either end before settling back.
          </p>
        </div>
      </div>
    </section>
  );
}

function Phone() {
  const [ref, p] = useScrollProgress<HTMLElement>('pass', 100);
  const onPhone = p > 0.72;
  return (
    <section className="section" id="phone" ref={ref} aria-labelledby="phone-h">
      <div className="wrap split">
        <div className="split-copy">
          <h2 id="phone-h">A phone app that takes over playback.</h2>
          <p className="sub">
            Pair a phone over Wi-Fi with a QR code or a six-digit code. It shows what the computer is playing, controls it, and can carry
            your local files on from the same queue.
          </p>
          <p className="sub">Only one device plays at a time. When the phone starts, the computer pauses.</p>
        </div>
        <div className="handoff" data-on={onPhone ? 'phone' : 'computer'}>
          <div className="panel frame device-mac">
            <small>Computer</small>
            <div className="device-row">
              <Cover art="figure" />
              <span>
                <b>Pale Machines II</b>
                <i>Aurora Fields</i>
              </span>
              <span className="live">
                <span className="eq" aria-hidden="true">
                  <i />
                  <i />
                  <i />
                </span>
                {onPhone ? 'Paused' : 'Playing'}
              </span>
            </div>
          </div>
          <div className="link" aria-hidden="true">
            <i />
          </div>
          <div className="device-phone">
            <div className="phone-screen">
              <small>{onPhone ? 'Playing on this phone' : 'Playing on the computer'}</small>
              <Cover art="figure" />
              <b>Pale Machines II</b>
              <i>Midnight Cartography · Aurora Fields</i>
              <span className="phone-rail">
                <span />
              </span>
              <span className="phone-btn">{onPhone ? 'Send back to computer' : 'Play on this phone'}</span>
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}

function Close() {
  return (
    <section className="section close" aria-labelledby="close-h">
      <div className="wrap close-grid">
        <div>
          <h2 id="close-h">Build Cadence from source.</h2>
          <p className="sub">The whole player is in one repository: the Electron shell, the React interface, the Rust audio service and the phone app.</p>
          <a className="btn btn-light" href={REPO}>
            Get the source
          </a>
        </div>
        <pre className="panel frame term" aria-label="Commands to build and run Cadence">
          <code>
            <span>git clone {REPO}</span>
            <span>cd cadence</span>
            <span>pnpm install</span>
            <span>pnpm build</span>
            <span>cargo build</span>
            <span>pnpm dev</span>
          </code>
        </pre>
      </div>
    </section>
  );
}

export function App() {
  return (
    <>
      <a className="skip" href="#main">
        Skip to content
      </a>
      <Nav />
      <main id="main">
        <Hero />
        <Player />
        <Sources />
        <Engine />
        <Volume />
        <Phone />
        <Close />
      </main>
      <footer className="footer">
        <div className="wrap footer-row">
          <span className="brand">
            <Mark />
            cadence
          </span>
          <a href={REPO}>GitHub</a>
          <small>Product names are trademarks of their owners.</small>
        </div>
      </footer>
    </>
  );
}
