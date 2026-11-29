import type { CSSProperties, ReactNode } from 'react';

export type WindowView = 'home' | 'album' | 'now';

export const ALBUMS = [
  { title: 'Midnight Cartography', artist: 'Aurora Fields', meta: 'Indie · 2021', art: 'figure' },
  { title: 'Glass Meridian', artist: 'Novacane Hearts', meta: 'Electronic · 2023', art: 'grid' },
  { title: 'Verdant Static', artist: 'Moss Cathedral', meta: 'Indie · 2020', art: 'dots' },
  { title: 'Aurora Borealis Live', artist: 'Fjordline', meta: 'Electronic · 2024', art: 'sun' },
  { title: 'Slow Machines', artist: 'Tessellate', meta: 'Indie · 2022', art: 'bars' },
  { title: 'Heavy Sun', artist: 'Orchard Kid', meta: 'Hip-Hop · 2025', art: 'type' },
] as const;

const TRACKS = [
  ['Pale Machines II', '2:37'],
  ['Midnight Machines', '5:32'],
  ['Silent Static for Two', '3:46'],
  ['Golden Meridian', '4:01'],
  ['Slow Meridian', '3:54'],
  ['Slow Cartography Interlude', '5:42'],
  ['Silent Static', '3:31'],
] as const;

export const LYRICS = [
  'Everything is fine',
  'Hold the line, hold the line',
  'We are almost there',
  'Neon on the water',
  'Voices in the air',
  'I kept the porch light on for you',
  'Counting cars along the avenue',
  'Every window hums a different tune',
  'And none of them are you',
  'Tell me what you want from me',
  'Tell me what you need',
] as const;

const QUEUE = [
  { title: 'Midnight Machines', artist: 'Aurora Fields', art: 'figure', route: 'Local' },
  { title: 'Northern Wire', artist: 'Fjordline', art: 'sun', route: 'Apple Music' },
  { title: 'Paper Arcade', artist: 'Tessellate', art: 'bars', route: 'Local' },
  { title: 'Golden Hymn', artist: 'Orchard Kid', art: 'type', route: 'Spotify' },
  { title: 'Glass Harbor', artist: 'Novacane Hearts', art: 'grid', route: 'YouTube Music' },
  { title: 'Verdant Weather', artist: 'Moss Cathedral', art: 'dots', route: 'Local' },
] as const;

const PATHS: Record<string, ReactNode> = {
  home: <path d="M3 10.5 12 3l9 7.5V20a1 1 0 0 1-1 1h-5v-6H9v6H4a1 1 0 0 1-1-1z" />,
  sources: (
    <>
      <circle cx="12" cy="12" r="2.2" />
      <path d="M7.5 7.5a6.4 6.4 0 0 0 0 9M16.5 7.5a6.4 6.4 0 0 1 0 9M4.6 4.6a10.5 10.5 0 0 0 0 14.8M19.4 4.6a10.5 10.5 0 0 1 0 14.8" />
    </>
  ),
  songs: (
    <>
      <path d="M9 18V5l11-2v13" />
      <circle cx="6.5" cy="18" r="2.5" />
      <circle cx="17.5" cy="16" r="2.5" />
    </>
  ),
  albums: (
    <>
      <rect x="3.5" y="8" width="17" height="12.5" rx="2.5" />
      <path d="M7 4.5h10" />
    </>
  ),
  artists: (
    <>
      <circle cx="9" cy="8.5" r="3.2" />
      <path d="M3 20c.6-3.4 3-5.2 6-5.2s5.4 1.8 6 5.2M16 5.6a3.2 3.2 0 0 1 0 5.8M18.2 15.2c1.6.8 2.5 2.4 2.8 4.8" />
    </>
  ),
  star: <path d="m12 3.5 2.6 5.4 5.9.8-4.3 4.1 1 5.8-5.2-2.8-5.2 2.8 1-5.8-4.3-4.1 5.9-.8z" />,
  search: (
    <>
      <circle cx="11" cy="11" r="6.5" />
      <path d="m20 20-4.2-4.2" />
    </>
  ),
  queue: <path d="M4 6.5h11M4 12h11M4 17.5h7M19 5v9.5M19 14.5a2 2 0 1 1-2-2" />,
  lyrics: (
    <>
      <path d="M5 4.5h14a1.5 1.5 0 0 1 1.5 1.5v9a1.5 1.5 0 0 1-1.5 1.5h-6l-4.5 3.5v-3.5H5A1.5 1.5 0 0 1 3.5 15V6A1.5 1.5 0 0 1 5 4.5Z" />
      <path d="M8 9h8M8 12.500h5" />
    </>
  ),
  shuffle: <path d="M3 7h3.500c2.5 0 4 1.5 5.5 5s3 5 5.5 5H21M17.5 4 21 7l-3.5 3M3 17h3.500c1.2 0 2.2-.4 3-1M21 7h-3.500c-1.2 0-2.2.4-3 1M17.5 14l3.5 3-3.5 3" />,
};

function Icon({ name }: { name: keyof typeof PATHS }) {
  return (
    <svg className="w-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
      {PATHS[name]}
    </svg>
  );
}

const Solid = ({ d }: { d: string }) => (
  <svg className="w-ico" viewBox="0 0 24 24" fill="currentColor">
    <path d={d} />
  </svg>
);
const PLAY = 'M7 4.500v15a.8.8 0 0 0 1.2.700l12.3-7.500a.8.8 0 0 0 0-1.400L8.2 3.800A.8.8 0 0 0 7 4.500Z';
const PAUSE = 'M6.5 4h3.500v16H6.500zM14 4h3.500v16H14z';
const PREV = 'M5 4.500h2.500v15H5zM20 5.200v13.600a.7.7 0 0 1-1.1.600L8.5 12.600a.7.7 0 0 1 0-1.200l10.4-6.800a.7.7 0 0 1 1.1.600Z';
const NEXT = 'M16.5 4.500H19v15h-2.500zM4 5.200v13.600a.7.7 0 0 0 1.1.600l10.4-6.800a.7.7 0 0 0 0-1.200L5.1 4.600A.7.7 0 0 0 4 5.200Z';

export function Cover({ art, className = '' }: { art: string; className?: string }) {
  return <span className={`cover cover-${art} ${className}`} />;
}

function Transport({ playing }: { playing: boolean }) {
  return (
    <span className="w-transport">
      <Icon name="shuffle" />
      <Solid d={PREV} />
      <span className="w-playbtn">
        <Solid d={playing ? PAUSE : PLAY} />
      </span>
      <Solid d={NEXT} />
    </span>
  );
}

interface Props {
  view: WindowView;
  queue?: boolean;
  /** Index of the lit lyric line. */
  lyric?: number;
  playing?: boolean;
  /** Seek position, 0..1. */
  seek?: number;
  label: string;
}

/** The Cadence desktop window, redrawn in HTML. Sized in em from its own width. */
export function AppWindow({ view, queue = false, lyric = 5, playing = true, seek = 0.3, label }: Props) {
  const seconds = Math.round(seek * 157);
  const time = `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
  return (
    <div className="win" role="img" aria-label={label} data-view={view} data-queue={queue ? '' : undefined} data-playing={playing ? '' : undefined}>
      <div className="win-body" aria-hidden="true" style={{ '--seek': seek, '--lyric': lyric } as CSSProperties}>
        <div className="w-side">
          <span className="w-search">
            Search <Icon name="search" />
          </span>
          <span className="w-group">Cadence</span>
          <span className={`w-nav ${view === 'home' ? 'is-on' : ''}`}>
            <Icon name="home" /> Home
          </span>
          <span className="w-nav">
            <Icon name="sources" /> Sources
          </span>
          <span className="w-group">Library</span>
          <span className="w-nav">
            <Icon name="songs" /> Songs
          </span>
          <span className={`w-nav ${view !== 'home' ? 'is-on' : ''}`}>
            <Icon name="albums" /> Albums
          </span>
          <span className="w-nav">
            <Icon name="artists" /> Artists
          </span>
          <span className="w-group">Playlists</span>
          <span className="w-nav">
            <Icon name="star" /> Favourite Songs
          </span>
        </div>

        <div className="w-main">
          <div className="w-page w-home">
            <span className="w-h1">Home</span>
            <span className="w-h2">Your albums</span>
            <div className="w-shelf">
              {ALBUMS.map((a) => (
                <span className="w-card" key={a.title}>
                  <Cover art={a.art} />
                  <span className="w-card-text">
                    <small>{a.meta}</small>
                    <b>{a.title}</b>
                    <i>{a.artist}</i>
                  </span>
                </span>
              ))}
            </div>
            <span className="w-h2">Recently played</span>
            <div className="w-recent">
              {ALBUMS.slice(0, 5).map((a) => (
                <span className="w-tile" key={a.title}>
                  <Cover art={a.art} />
                  <b>{a.title}</b>
                  <i>{a.artist}</i>
                </span>
              ))}
            </div>
          </div>

          <div className="w-page w-album">
            <div className="w-album-head">
              <Cover art="figure" />
              <div>
                <span className="w-h1">Midnight Cartography</span>
                <span className="w-artist">Aurora Fields</span>
                <span className="w-chips">
                  <em>Indie</em>
                  <em>2021</em>
                  <em>7 tracks</em>
                </span>
                <span className="w-actions">
                  <span className="w-round">
                    <Icon name="shuffle" />
                  </span>
                  <span className="w-play">
                    <Solid d={PLAY} /> Play
                  </span>
                </span>
              </div>
            </div>
            <div className="w-rows">
              {TRACKS.map(([title, length], i) => (
                <span className={`w-row ${i === 0 ? 'is-playing' : ''}`} key={title}>
                  <span className="w-num">
                    {i === 0 ? (
                      <span className="w-eq">
                        <i />
                        <i />
                        <i />
                      </span>
                    ) : (
                      i + 1
                    )}
                  </span>
                  <b>{title}</b>
                  <span>{length}</span>
                </span>
              ))}
            </div>
          </div>
        </div>

        <div className="w-bar">
          <Cover art="figure" />
          <span className="w-bar-text">
            <b>Pale Machines II</b>
            <i>Midnight Cartography · Aurora Fields</i>
          </span>
          <span className="w-bar-mid">
            <Transport playing={playing} />
            <span className="w-seek">
              <small>{time}</small>
              <span className="w-rail">
                <span />
              </span>
              <small>2:37</small>
            </span>
          </span>
          <span className="w-bar-end">
            <span className="w-badge">Local</span>
            <Icon name="lyrics" />
            <Icon name="queue" />
          </span>
        </div>

        <div className="w-now">
          <div className="w-now-art">
            <Cover art="figure" />
          </div>
          <div className="w-lyrics">
            <div className="w-lyrics-list">
              {LYRICS.map((line, i) => (
                <p key={line} data-d={Math.min(4, Math.abs(i - lyric))}>
                  {line}
                </p>
              ))}
            </div>
          </div>
          <div className="w-dock">
            <Transport playing={playing} />
            <small>{time} / 2:37</small>
            <span className="w-dock-track">
              <b>Pale Machines II</b>
              <i>Midnight Cartography · Aurora Fields</i>
              <span className="w-rail">
                <span />
              </span>
            </span>
            <span className="w-badge">Local</span>
            <Icon name="queue" />
          </div>
        </div>

        <div className="w-queue">
          <span className="w-h2">Queue</span>
          <span className="w-group">Playing next</span>
          {QUEUE.map((q) => (
            <span className="w-q" key={q.title}>
              <Cover art={q.art} />
              <span>
                <b>{q.title}</b>
                <i>{q.artist}</i>
              </span>
              <span className="w-badge" data-route={q.route}>
                {q.route}
              </span>
            </span>
          ))}
        </div>
      </div>
    </div>
  );
}
