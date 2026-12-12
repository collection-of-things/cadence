/**
 * Mock Apple Music search: a small catalog answered the way Apple's
 * `/search?with=topResults` answers, Top Results first and then one section
 * per type. `?cadence_mock=worst` mixes in real-world names that break
 * layouts; `?cadence_mock=empty` finds nothing; `?cadence_mock=offline`
 * fails every search.
 */

import { SEARCH_TOP_SECTION_ID, type CatalogEntry, type CatalogPage, type CatalogSection, type TrackRef } from '@cadence/protocol';
import { itemOf, rank, KIND_TITLE, type SearchItem } from '../search/rank';
import { svgArtwork } from './data';

const ROUTE = 'apple-musickit' as const;
const PROVIDER = 'apple' as const;

type Art = Parameters<typeof svgArtwork>[1] | { solid: string } | null;
interface AlbumSpec { title: string; year: number; art: Art; pop: number; songs: [string, number, number][]; artists?: string }
interface ArtistSpec { name: string; pop: number; art?: Art; id?: string; genre?: string; albums: AlbumSpec[]; /** Albums only: the artist entry exists elsewhere. */ albumsOnly?: boolean }

// [title, seconds, popularity 0..1]
const DEMO_ARTISTS: ArtistSpec[] = [
  { name: 'Taylor Swift', pop: 1, albums: [
    { title: 'Midnights', year: 2022, art: 'figure', pop: 0.95, songs: [['Anti-Hero', 200, 0.98], ['Lavender Haze', 202, 0.86], ['Karma', 204, 0.8], ['Midnight Rain', 174, 0.72]] },
    { title: 'folklore', year: 2020, art: 'halftone', pop: 0.88, songs: [['cardigan', 239, 0.86], ['august', 261, 0.84], ['exile (feat. Bon Iver)', 285, 0.8]] },
  ] },
  { name: 'The Weeknd', pop: 0.96, albums: [
    { title: 'After Hours', year: 2020, art: 'stripes', pop: 0.93, songs: [['Blinding Lights', 200, 1], ['Save Your Tears', 215, 0.92], ['After Hours', 361, 0.74]] },
    { title: 'Starboy', year: 2016, art: 'grid', pop: 0.88, songs: [['Starboy (feat. Daft Punk)', 230, 0.93], ['Die For You', 260, 0.9]] },
  ] },
  { name: 'Frank Ocean', pop: 0.9, albums: [
    { title: 'Blonde', year: 2016, art: 'halftone', pop: 0.94, songs: [['Nights', 307, 0.9], ['Pink + White', 184, 0.9], ['Ivy', 249, 0.86], ['Self Control', 249, 0.84]] },
    { title: 'channel ORANGE', year: 2012, art: 'sun', pop: 0.86, songs: [['Thinkin Bout You', 200, 0.88], ['Pyramids', 592, 0.78]] },
  ] },
  { name: 'Billie Eilish', pop: 0.95, albums: [
    { title: 'HIT ME HARD AND SOFT', year: 2024, art: 'orbs', pop: 0.92, songs: [['BIRDS OF A FEATHER', 210, 0.99], ['LUNCH', 179, 0.84], ['WILDFLOWER', 261, 0.86]] },
  ] },
  { name: 'Kendrick Lamar', pop: 0.95, albums: [
    { title: 'GNX', year: 2024, art: 'type', pop: 0.9, songs: [['luther', 177, 0.92], ['squabble up', 157, 0.86], ['tv off', 220, 0.84]] },
    { title: 'DAMN.', year: 2017, art: 'stripes', pop: 0.9, songs: [['HUMBLE.', 177, 0.94], ['DNA.', 185, 0.88]] },
  ] },
  { name: 'Fleetwood Mac', pop: 0.86, albums: [
    { title: 'Rumours', year: 1977, art: 'orbs', pop: 0.94, songs: [['Dreams', 257, 0.95], ['The Chain', 270, 0.86], ['Go Your Own Way', 218, 0.88]] },
  ] },
  { name: 'Daft Punk', pop: 0.88, albums: [
    { title: 'Random Access Memories', year: 2013, art: 'sun', pop: 0.9, songs: [['Get Lucky (feat. Pharrell Williams & Nile Rodgers)', 369, 0.94], ['Instant Crush (feat. Julian Casablancas)', 337, 0.86]] },
    { title: 'Discovery', year: 2001, art: 'type', pop: 0.88, songs: [['One More Time', 320, 0.92], ['Digital Love', 301, 0.84]] },
  ] },
  { name: 'Lorde', pop: 0.82, albums: [
    { title: 'Melodrama', year: 2017, art: 'figure', pop: 0.9, songs: [['Green Light', 234, 0.88], ['Supercut', 277, 0.8]] },
  ] },
];

const DEMO_PLAYLISTS: [string, string, number][] = [
  ['Today’s Hits', 'Apple Music Pop', 0.96],
  ['Chill Vibes', 'Apple Music Chill', 0.9],
  ['Pure Focus', 'Apple Music', 0.8],
  ['Rap Life', 'Apple Music Hip-Hop', 0.9],
  ['Taylor Swift Essentials', 'Apple Music Pop', 0.88],
  ['Frank Ocean Essentials', 'Apple Music R&B', 0.76],
  ['Indie Nights', 'Apple Music Alternative', 0.7],
];

const DEMO_STATIONS: [string, string, number][] = [
  ['Apple Music 1', 'The new music that matters', 0.9],
  ['Apple Music Hits', 'Songs you know and love', 0.84],
  ['Taylor Swift Radio', '', 0.8],
  ['Frank Ocean Radio', '', 0.66],
];

/**
 * Real catalog names that break layouts. Every one exists on Apple Music:
 * the longest album title on record, names that are only punctuation or
 * start with it, one-letter titles, non-Latin and right-to-left scripts,
 * accents a person won't type, two different artists with the same name,
 * missing artwork, and covers that are nearly white, nearly black or neon.
 */
const WORST_ARTISTS: ArtistSpec[] = [
  { name: 'Fiona Apple', pop: 0.7, albums: [
    { title: 'When the Pawn Hits the Conflicts He Thinks Like a King What He Knows Throws the Blows When He Goes to the Fight and He’ll Win the Whole Thing ’fore He Enters the Ring There’s No Body to Batter When Your Mind Is Your Might So When You Go Solo, You Hold Your Own Hand and Remember That Depth Is the Greatest of Heights and If You Know Where You Stand, Then You Know Where to Land and If You Fall It Won’t Matter, Cuz You’ll Know That You’re Right', year: 1999, art: 'halftone', pop: 0.72, songs: [['Paper Bag', 220, 0.8], ['Fast as You Can', 280, 0.74]] },
  ] },
  { name: 'DJ Khaled', pop: 0.8, albums: [
    { title: 'Grateful', year: 2017, art: 'type', pop: 0.7, artists: 'DJ Khaled, Justin Bieber, Quavo, Chance the Rapper & Lil Wayne', songs: [['I’m the One (feat. Justin Bieber, Quavo, Chance the Rapper & Lil Wayne)', 288, 0.86]] },
  ] },
  { name: '!!!', pop: 0.4, albums: [
    { title: 'Myth Takes', year: 2007, art: 'grid', pop: 0.4, songs: [['Must Be the Moon', 310, 0.4]] },
  ] },
  { name: '...And You Will Know Us by the Trail of Dead', pop: 0.45, albums: [
    { title: 'Source Tags & Codes', year: 2002, art: 'figure', pop: 0.5, songs: [['Another Morning Stoner', 343, 0.5]] },
  ] },
  { name: 'AC/DC', pop: 0.92, albums: [
    { title: 'Back in Black', year: 1980, art: { solid: '#0b0b0c' }, pop: 0.94, songs: [['Back In Black', 255, 0.95], ['You Shook Me All Night Long', 210, 0.92]] },
  ] },
  { name: 'Björk', pop: 0.7, albums: [
    { title: 'Homogenic', year: 1997, art: 'orbs', pop: 0.72, songs: [['Jóga', 305, 0.74], ['Bachelorette', 312, 0.68]] },
  ] },
  { name: 'Sigur Rós', pop: 0.66, albums: [
    { title: 'Ágætis byrjun', year: 1999, art: 'sun', pop: 0.7, songs: [['Svefn-g-englar', 604, 0.7], ['Starálfur', 407, 0.64]] },
  ] },
  { name: 'Kendrick Lamar', id: 'ar-Kendrick Lamar', albumsOnly: true, pop: 0.95, albums: [
    { title: 'i - Single', year: 2014, art: 'type', pop: 0.6, songs: [['i', 231, 0.7]] },
  ] },
  { name: 'X', pop: 0.4, albums: [
    { title: 'Los Angeles', year: 1980, art: 'stripes', pop: 0.42, songs: [['Johny Hit and Run Paulene', 168, 0.4]] },
  ] },
  { name: '米津玄師', pop: 0.85, albums: [
    { title: 'KICK BACK - Single', year: 2022, art: 'grid', pop: 0.84, songs: [['KICK BACK', 193, 0.9]] },
    { title: 'STRAY SHEEP', year: 2020, art: 'figure', pop: 0.82, songs: [['Lemon', 255, 0.92], ['感電', 274, 0.84]] },
  ] },
  { name: 'YOASOBI', pop: 0.86, albums: [
    { title: 'THE BOOK', year: 2021, art: 'type', pop: 0.84, songs: [['夜に駆ける', 261, 0.94], ['アイドル', 213, 0.95]] },
  ] },
  { name: 'عمرو دياب', pop: 0.8, albums: [
    { title: 'تملي معاك', year: 2000, art: 'sun', pop: 0.78, songs: [['تملي معاك', 315, 0.86], ['قمرين', 290, 0.74]] },
  ] },
  { name: 'Nirvana', id: 'ar-nirvana-us', genre: 'Grunge', pop: 0.92, albums: [
    { title: 'Nevermind (Remastered)', year: 1991, art: 'orbs', pop: 0.94, songs: [['Smells Like Teen Spirit', 301, 0.97], ['Come As You Are', 219, 0.92]] },
  ] },
  // A different band with the same name (UK, 1960s), with no artist image.
  { name: 'Nirvana', id: 'ar-nirvana-uk', genre: 'Psychedelic Pop', pop: 0.3, art: null, albums: [
    { title: 'The Story of Simon Simopath', year: 1968, art: null, pop: 0.3, songs: [['Wings of Love', 162, 0.3]] },
  ] },
  { name: 'The Beatles', pop: 0.95, albums: [
    { title: 'The Beatles (The White Album)', year: 1968, art: { solid: '#f4f3ef' }, pop: 0.9, songs: [['Blackbird', 138, 0.92], ['While My Guitar Gently Weeps', 285, 0.9]] },
  ] },
  { name: 'Metallica', pop: 0.9, albums: [
    { title: 'Metallica', year: 1991, art: { solid: '#101011' }, pop: 0.9, songs: [['Enter Sandman', 331, 0.95], ['Nothing Else Matters', 388, 0.94]] },
  ] },
  { name: 'Charli xcx', pop: 0.88, albums: [
    { title: 'BRAT', year: 2024, art: { solid: '#8ace00' }, pop: 0.92, songs: [['360', 133, 0.9], ['Von dutch', 140, 0.88], ['Apple', 151, 0.86]] },
  ] },
];

const WORST_PLAYLISTS: [string, string, number][] = [
  ['Apple Music’s 100 Best Albums: The Complete List, Ranked From 100 to 1', 'Apple Music', 0.7],
  ['Untitled Playlist', '', 0.2],
];

const WORST_STATIONS: [string, string, number][] = [
  ['Beats 1 Replay: The Zane Lowe Show with Very Special Guests — Live from Los Angeles', 'Hosted by Zane Lowe, Ebro Darden, Brooke Reese and friends every weekday', 0.5],
];

let seed = 701;
function artwork(art: Art, label: string) {
  if (art === null) return undefined;
  if (typeof art === 'object') {
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="600" height="600"><rect width="600" height="600" fill="${art.solid}"/></svg>`;
    return { url: `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`, width: 600, height: 600 };
  }
  return { url: svgArtwork(seed++, art, label), width: 600, height: 600 };
}

function build(artists: ArtistSpec[], playlists: [string, string, number][], stations: [string, string, number][]): SearchItem[] {
  const items: SearchItem[] = [];
  for (const a of artists) {
    const artistId = a.id ?? `ar-${a.name}`;
    const art = a.art === undefined ? artwork('figure', a.name) : artwork(a.art, a.name);
    if (!a.albumsOnly) items.push(itemOf({ kind: 'artist', artist: { kind: 'artist', id: artistId, route: ROUTE, provider: PROVIDER, name: a.name, ...(art ? { artwork: art } : {}), ...(a.genre ? { genre: a.genre } : {}) } }, a.pop));
    for (const al of a.albums) {
      const albumId = `al-${artistId}-${al.title}`;
      const cover = artwork(al.art, al.title);
      items.push(itemOf({ kind: 'album', album: { kind: 'album', id: albumId, route: ROUTE, provider: PROVIDER, title: al.title, subtitle: a.name, itemCount: al.songs.length, year: al.year, ...(cover ? { artwork: cover } : {}) } }, al.pop));
      al.songs.forEach(([title, secs, pop], i) => {
        const id = `${ROUTE}:${albumId}:${i}`;
        const names = (al.artists ?? a.name).split(/, | & /);
        const track: TrackRef = {
          id, route: ROUTE, provider: PROVIDER, title, artists: names.map((name) => ({ name })), album: al.title,
          durationMs: secs * 1000, trackNumber: i + 1, year: al.year,
          source: { kind: 'provider', providerItemId: id, uri: `am:song:${id}` }, availability: 'available',
          ...(cover ? { artwork: cover } : {}),
        };
        items.push(itemOf({ kind: 'song', track }, pop));
      });
    }
  }
  for (const [title, curator, pop] of playlists) {
    const art = artwork(title === 'Untitled Playlist' ? null : 'type', title);
    items.push(itemOf({ kind: 'playlist', playlist: { kind: 'playlist', id: `pl-${title}`, route: ROUTE, provider: PROVIDER, title, ...(curator ? { subtitle: curator } : {}), ...(art ? { artwork: art } : {}) } }, pop));
  }
  for (const [name, sub, pop] of stations) {
    const art = sub.startsWith('Hosted') ? undefined : artwork('orbs', name);
    items.push(itemOf({ kind: 'station', station: { kind: 'station', id: `st-${name}`, route: ROUTE, provider: PROVIDER, name, ...(sub ? { subtitle: sub } : {}), ...(art ? { artwork: art } : {}) } }, pop));
  }
  return items;
}

let catalogs: { demo: SearchItem[]; worst: SearchItem[] } | null = null;
function catalogFor(worst: boolean): SearchItem[] {
  catalogs ??= {
    demo: build(DEMO_ARTISTS, DEMO_PLAYLISTS, DEMO_STATIONS),
    worst: [...build(DEMO_ARTISTS, DEMO_PLAYLISTS, DEMO_STATIONS), ...build(WORST_ARTISTS, WORST_PLAYLISTS, WORST_STATIONS)],
  };
  return worst ? catalogs.worst : catalogs.demo;
}

/** What Apple would answer for `text`: Top Results, then up to `limit` per type in Apple's order. */
export function mockAppleSearch(text: string, mode: string | null, limit = 10): CatalogPage {
  if (mode === 'offline') throw new Error('Apple Music API: The network connection was lost.');
  if (mode === 'empty') return { title: `Search: ${text}`, sections: [] };
  const ranked = rank(text, catalogFor(mode === 'worst'));
  const sections: CatalogSection[] = [];
  const top = ranked.slice(0, 6).map((s) => s.item.entry);
  if (top.length) sections.push({ id: SEARCH_TOP_SECTION_ID, title: 'Top Results', entries: top });
  // Apple lists its typed blocks in a fixed order, unrelated to the query.
  for (const kind of ['album', 'artist', 'playlist', 'song', 'station'] as const) {
    const entries: CatalogEntry[] = ranked.filter((s) => s.item.kind === kind).slice(0, limit).map((s) => s.item.entry);
    if (entries.length) sections.push({ id: `search-${kind}s`, title: KIND_TITLE[kind], entries });
  }
  return { title: `Search: ${text}`, sections };
}
