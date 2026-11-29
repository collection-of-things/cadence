export const SHOTS = {
  home: 'The Cadence app on its Home page: a shelf of albums above the player bar.',
  album: 'The Cadence app on an album page, tinted by the artwork, with the playing track highlighted.',
  'lyrics-1': 'The Cadence full-screen player with synced lyrics beside the artwork.',
  'lyrics-2': 'The Cadence full-screen player a few lines further into the lyrics.',
  queue: 'The Cadence full-screen player showing the Up Next queue with a source badge on each song.',
} as const;

export type ShotId = keyof typeof SHOTS;

const ORDER = Object.keys(SHOTS) as ShotId[];

/** Real screenshots of the app, stacked in one window frame; the active one is on top. */
export function Shots({ active, only }: { active: ShotId; only?: ShotId[] }) {
  const ids = only ?? ORDER;
  return (
    <div className="win" role="img" aria-label={SHOTS[active]}>
      {ids.map((id) => (
        <img
          key={id}
          src={`./shots/${id}.jpg`}
          alt=""
          width={1800}
          height={1125}
          decoding="async"
          loading={id === ids[0] ? 'eager' : 'lazy'}
          className={id === active ? 'is-on' : ''}
        />
      ))}
    </div>
  );
}
