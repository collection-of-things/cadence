/**
 * Demo catalogue for the landing page's interactive hero (`?cadence_mock=demo`):
 * real albums and track lists, split into a local FLAC library and an Apple
 * Music catalogue. Covers are the real album art, downloaded once from the
 * iTunes Search API into `apps/web/public/demo-art/<key>.jpg`. Lyrics are
 * stand-in lines that describe the feature, because real lyrics are licensed.
 */
export interface DemoAlbum {
  key: string;
  title: string;
  artist: string;
  year: number;
  genre: string[];
  /** [title, duration as "m:ss"] in album order. */
  tracks: [string, string][];
}

export const DEMO_LOCAL: DemoAlbum[] = [
  {
    key: 'rumours',
    title: 'Rumours',
    artist: 'Fleetwood Mac',
    year: 1977,
    genre: ['Rock'],
    tracks: [
      ['Second Hand News', '2:43'],
      ['Dreams', '4:14'],
      ['Never Going Back Again', '2:02'],
      ["Don't Stop", '3:11'],
      ['Go Your Own Way', '3:38'],
      ['Songbird', '3:20'],
      ['The Chain', '4:28'],
      ['You Make Loving Fun', '3:31'],
      ["I Don't Want to Know", '3:11'],
      ['Oh Daddy', '3:56'],
      ['Gold Dust Woman', '4:51'],
    ],
  },
  {
    key: 'in-rainbows',
    title: 'In Rainbows',
    artist: 'Radiohead',
    year: 2007,
    genre: ['Alternative'],
    tracks: [
      ['15 Step', '3:57'],
      ['Bodysnatchers', '4:02'],
      ['Nude', '4:15'],
      ['Weird Fishes/Arpeggi', '5:18'],
      ['All I Need', '3:48'],
      ['Faust Arp', '2:09'],
      ['Reckoner', '4:50'],
      ['House of Cards', '5:28'],
      ['Jigsaw Falling into Place', '4:08'],
      ['Videotape', '4:39'],
    ],
  },
  {
    key: 'random-access-memories',
    title: 'Random Access Memories',
    artist: 'Daft Punk',
    year: 2013,
    genre: ['Electronic'],
    tracks: [
      ['Give Life Back to Music', '4:34'],
      ['The Game of Love', '5:21'],
      ['Giorgio by Moroder', '9:04'],
      ['Within', '3:48'],
      ['Instant Crush', '5:37'],
      ['Lose Yourself to Dance', '5:53'],
      ['Touch', '8:18'],
      ['Get Lucky', '6:09'],
      ['Beyond', '4:50'],
      ['Motherboard', '5:41'],
      ['Fragments of Time', '4:39'],
      ["Doin' It Right", '4:11'],
      ['Contact', '6:21'],
    ],
  },
  {
    key: 'currents',
    title: 'Currents',
    artist: 'Tame Impala',
    year: 2015,
    genre: ['Psychedelic', 'Pop'],
    tracks: [
      ['Let It Happen', '7:47'],
      ['Nangs', '1:47'],
      ['The Moment', '4:15'],
      ["Yes I'm Changing", '4:30'],
      ['Eventually', '5:19'],
      ['Gossip', '0:55'],
      ['The Less I Know the Better', '3:36'],
      ['Past Life', '3:48'],
      ['Disciples', '1:48'],
      ["'Cause I'm a Man", '4:01'],
      ['Reality in Motion', '4:12'],
      ['Love/Paranoia', '3:05'],
      ['New Person, Same Old Mistakes', '6:03'],
    ],
  },
  {
    key: 'blonde',
    title: 'Blonde',
    artist: 'Frank Ocean',
    year: 2016,
    genre: ['R&B'],
    tracks: [
      ['Nikes', '5:14'],
      ['Ivy', '4:09'],
      ['Pink + White', '3:04'],
      ['Be Yourself', '1:26'],
      ['Solo', '4:17'],
      ['Skyline To', '3:04'],
      ['Self Control', '4:09'],
      ['Good Guy', '1:06'],
      ['Nights', '5:07'],
      ['Solo (Reprise)', '1:18'],
      ['Pretty Sweet', '2:38'],
      ['Facebook Story', '1:08'],
      ['Close to You', '1:25'],
      ['White Ferrari', '4:08'],
      ['Seigfried', '5:34'],
      ['Godspeed', '2:57'],
      ['Futura Free', '9:24'],
    ],
  },
];

export const DEMO_APPLE: DemoAlbum[] = [
  {
    key: 'hit-me-hard-and-soft',
    title: 'Hit Me Hard and Soft',
    artist: 'Billie Eilish',
    year: 2024,
    genre: ['Pop'],
    tracks: [
      ['Skinny', '3:39'],
      ['Lunch', '3:00'],
      ['Chihiro', '5:03'],
      ['Birds of a Feather', '3:30'],
      ['Wildflower', '4:21'],
      ['The Greatest', '4:54'],
      ["L'Amour de Ma Vie", '5:33'],
      ['The Diner', '3:06'],
      ['Bittersuite', '4:58'],
      ['Blue', '5:43'],
    ],
  },
  {
    key: 'after-hours',
    title: 'After Hours',
    artist: 'The Weeknd',
    year: 2020,
    genre: ['R&B', 'Pop'],
    tracks: [
      ['Alone Again', '4:10'],
      ['Too Late', '3:59'],
      ['Hardest to Love', '3:31'],
      ['Scared to Live', '3:11'],
      ['Snowchild', '4:07'],
      ['Escape from LA', '5:55'],
      ['Heartless', '3:18'],
      ['Faith', '4:43'],
      ['Blinding Lights', '3:20'],
      ['In Your Eyes', '3:57'],
      ['Save Your Tears', '3:35'],
      ['Repeat After Me (Interlude)', '3:15'],
      ['After Hours', '6:01'],
      ['Until I Bleed Out', '3:10'],
    ],
  },
  {
    key: 'good-kid-maad-city',
    title: 'good kid, m.A.A.d city',
    artist: 'Kendrick Lamar',
    year: 2012,
    genre: ['Hip-Hop'],
    tracks: [
      ["Sherane a.k.a Master Splinter's Daughter", '4:33'],
      ["Bitch, Don't Kill My Vibe", '5:10'],
      ['Backseat Freestyle', '3:32'],
      ['The Art of Peer Pressure', '5:24'],
      ['Money Trees', '6:26'],
      ['Poetic Justice', '5:00'],
      ['good kid', '3:34'],
      ['m.A.A.d city', '5:50'],
      ['Swimming Pools (Drank)', '5:13'],
      ["Sing About Me, I'm Dying of Thirst", '12:03'],
      ['Real', '7:23'],
      ['Compton', '4:08'],
    ],
  },
  {
    key: 'melodrama',
    title: 'Melodrama',
    artist: 'Lorde',
    year: 2017,
    genre: ['Pop'],
    tracks: [
      ['Green Light', '3:54'],
      ['Sober', '3:17'],
      ['Homemade Dynamite', '3:09'],
      ['The Louvre', '4:31'],
      ['Liability', '2:52'],
      ['Hard Feelings/Loveless', '6:07'],
      ['Sober II (Melodrama)', '2:58'],
      ['Writer in the Dark', '3:36'],
      ['Supercut', '4:37'],
      ['Liability (Reprise)', '2:16'],
      ['Perfect Places', '3:41'],
    ],
  },
];

/** Stand-in lyric lines, looped over each track's length. */
export const DEMO_LYRICS = [
  'Lyrics scroll with the song, line by line',
  'Cadence reads them from the file’s tags',
  'or from an .lrc file beside the track',
  'The line being sung stays in focus',
  'Click any line to jump straight to it',
  'Apple Music songs bring their own lyrics',
  'These lines stand in for the real ones',
  'Press L to hide or show this panel',
];

/** "m:ss" to milliseconds. */
export function demoDuration(text: string): number {
  const [m, s] = text.split(':').map(Number);
  return ((m ?? 0) * 60 + (s ?? 0)) * 1000;
}
