/**
 * What amp-api.music.apple.com answers, for listeners who don't exist. Resource types, nesting and
 * paging are those of real replies (December 2026); the words, ids and counts are made up. Each
 * account has a library of its own, so one that shows up in another's is easy to spot.
 */

const { join } = require("node:path");
const { pathToFileURL } = require("node:url");

const COVER = pathToFileURL(join(__dirname, "../../../../../test/fixtures/generated/cover.png")).href;
const WORDS = ["Harbour", "Glass", "Winter", "Signal", "Marble", "Orchard", "Neon", "Drift", "Satellite", "Ember", "Canyon", "Velvet"];
const ARTISTS = ["Paper Lanterns", "Ghosttide", "Northern Glass", "Vela Ortega", "The Slow Hours", "Ines Marlow"];
const artwork = { url: COVER, width: 3000, height: 3000, bgColor: "1b1b1f" };
const words = (i) => `${WORDS[i % 12]} ${WORDS[(i * 5 + 3) % 12]}`;

const LIBRARY = { songs: 3000, albums: 180, artists: 60 };
/** The listener's playlists: `[id, name, songs]`. The first ones are what flows look for. */
const PLAYLISTS = [
  ["p.everything", "Everything Ever", 1240],
  ["p.hundred", "Running", 100],
  ["p.drive", "Late Night Drive", 24],
  ["p.empty", "Nothing Here Yet", 0],
  ...Array.from({ length: 26 }, (_, i) => [`p.more${i}`, `Mix ${i + 1}`, 30 + i]),
];
/** Playlists of Apple's own: the number in the id is how many songs. */
const apples = (count, i) => ({
  id: `pl.fake${i}-${count}`,
  type: "playlists",
  attributes: { name: `${words(i)} Essentials`, curatorName: "Apple Music", artwork, playParams: { id: `pl.fake${i}-${count}`, kind: "playlist" }, description: { standard: "Picked by hand." } },
});

const seconds = (i) => 30 + (i % 5);
const songAttributes = (i) => ({
  name: `${WORDS[(i * 7) % 12]} No. ${i + 1}`,
  artistName: ARTISTS[i % 6],
  albumName: words(i % 180),
  durationInMillis: seconds(i) * 1000,
  trackNumber: (i % 12) + 1,
  discNumber: 1,
  releaseDate: `${1990 + (i % 35)}-05-01`,
  genreNames: ["Alternative", "Music"],
  artwork,
});
const song = (i) => ({
  id: String(1_000_000 + i),
  type: "songs",
  href: `/v1/catalog/us/songs/${1_000_000 + i}`,
  attributes: { ...songAttributes(i), playParams: { id: String(1_000_000 + i), kind: "song" }, url: "https://music.apple.com/us/album/fake", isrc: "USFAKE2600001", hasLyrics: true, audioTraits: ["lossless", "lossy-stereo"] },
});
const librarySong = (i) => ({
  id: `i.s${i}`,
  type: "library-songs",
  href: `/v1/me/library/songs/i.s${i}`,
  attributes: { ...songAttributes(i), playParams: { id: `i.s${i}`, kind: "song", isLibrary: true, reporting: true, catalogId: String(1_000_000 + i) } },
});
const album = (i) => ({
  id: String(2_000_000 + i),
  type: "albums",
  attributes: { name: words(i), artistName: ARTISTS[i % 6], artwork, trackCount: 12, releaseDate: `${1990 + (i % 35)}-05-01`, playParams: { id: String(2_000_000 + i), kind: "album" } },
});
const libraryAlbum = (i) => ({
  id: `l.a${i}`,
  type: "library-albums",
  attributes: { name: words(i), artistName: ARTISTS[i % 6], artwork, trackCount: 12, playParams: { id: `l.a${i}`, kind: "album", isLibrary: true } },
});
const artist = (i) => ({ id: String(3_000_000 + i), type: "artists", attributes: { name: ARTISTS[i % 6], genreNames: ["Alternative"], artwork } });
const range = (from, count, make) => Array.from({ length: Math.max(0, count) }, (_, i) => make(from + i));

/** A stretch of a list, as Apple pages them. */
function paged(url, total, most, make) {
  const limit = Math.min(Number(url.searchParams.get("limit") ?? 25), most);
  const offset = Number(url.searchParams.get("offset") ?? 0);
  const next = offset + limit < total ? { next: `${url.pathname}?offset=${offset + limit}` } : {};
  return { data: range(offset, Math.min(limit, total - offset), make), ...next, meta: { total } };
}

const NOT_FOUND = Symbol("404");
const NOT_ALLOWED = Symbol("403");

/** `account` is null for a listener who is signed out; `added` is what this account saved since. */
function reply(url, account, added) {
  const path = decodeURIComponent(url.pathname);
  if (path.startsWith("/v1/me/") && account === null) return NOT_ALLOWED;
  const mine = (name) => (account === "ada" ? name : `${account}: ${name}`);
  const playlist = ([id, name, count]) => ({
    id,
    type: "library-playlists",
    attributes: { name: mine(name), artwork, canEdit: true, playParams: { id, kind: "playlist", isLibrary: true }, trackCount: undefined },
    count,
  });

  if (path === "/v1/me/storefront") return { data: [{ id: "us", type: "storefronts" }] };
  if (path === "/v1/me/recommendations") {
    return {
      data: range(0, 8, (i) => ({
        id: `rec-${i}`,
        type: "personal-recommendation",
        attributes: { title: { stringForDisplay: i === 0 ? mine("Top Picks for You") : `Because of ${ARTISTS[i % 6]}` }, ...(i % 3 === 0 ? { reason: { stringForDisplay: "Made for you" } } : {}) },
        relationships: { contents: { data: range(0, 10, (n) => (n % 3 === 2 ? apples(n === 2 ? 100 : 60, i * 10 + n) : album(i * 10 + n))) } },
      })),
    };
  }
  if (path === "/v1/me/recent/played") return { data: range(40, 10, album) };
  let m = /^\/v1\/me\/library\/(songs|albums|artists|playlists)$/.exec(path);
  if (m) {
    if (m[1] === "playlists") return paged(url, PLAYLISTS.length, 100, (i) => playlist(PLAYLISTS[i]));
    if (m[1] === "artists") return paged(url, LIBRARY.artists, 100, (i) => ({ ...artist(i), type: "library-artists", id: `r.${i}`, attributes: { name: `${ARTISTS[i % 6]} ${i + 1}` } }));
    if (m[1] === "songs") return paged(url, LIBRARY.songs, 100, librarySong);
    const albums = added.albums ?? [];
    return paged(url, LIBRARY.albums + albums.length, 100, (i) => (i < albums.length ? { ...libraryAlbum(Number(albums[i]) - 2_000_000), id: `l.new${albums[i]}` } : libraryAlbum(i - albums.length)));
  }
  m = /^\/v1\/me\/library\/playlists\/([^/]+)(\/tracks)?$/.exec(path);
  if (m) {
    const known = PLAYLISTS.find(([id]) => id === m[1]);
    if (!known || (m[2] && known[2] === 0)) return NOT_FOUND;
    return m[2] ? paged(url, known[2], 100, librarySong) : { data: [playlist(known)] };
  }
  m = /^\/v1\/me\/library\/albums\/l\.a(\d+)$/.exec(path);
  if (m) return { data: [{ ...libraryAlbum(Number(m[1])), relationships: { tracks: { data: range(Number(m[1]) * 12, 12, librarySong) } } }] };

  if (/^\/v1\/editorial\//.test(path)) return { data: [{ id: "1", type: "groupings", attributes: {}, relationships: {} }] };
  if (/\/charts$/.test(path)) {
    return {
      results: {
        songs: [{ chart: "most-played", name: "Top Songs", data: range(0, 20, song) }],
        albums: [{ chart: "most-played", name: "Top Albums", data: range(0, 20, album) }],
        playlists: [{ chart: "most-played", name: "Top Playlists", data: range(0, 20, (i) => apples(i === 0 ? 1240 : 100, i)) }],
      },
    };
  }
  if (/\/search$/.test(path)) {
    const block = (make) => ({ data: range(0, Number(url.searchParams.get("limit") ?? 10), make) });
    const types = (url.searchParams.get("types") ?? "").split(",");
    const all = { songs: block(song), albums: block(album), artists: { data: range(0, 6, artist) }, playlists: block((i) => apples(100, i)), stations: { data: range(0, 6, (i) => ({ id: `ra.${i}`, type: "stations", attributes: { name: `${ARTISTS[i]} Station`, artwork } })) } };
    return { results: Object.fromEntries(Object.entries(all).filter(([type]) => types.includes(type))) };
  }
  m = /^\/v1\/catalog\/us\/playlists\/pl\.fake(\d+)-(\d+)(\/tracks)?$/.exec(path);
  if (m) {
    const count = Number(m[2]);
    const track = (i) => {
      const item = song(i + Number(m[1]) * 101);
      if (i === 1 && m[1] === "0") {
        item.attributes.artistName = ARTISTS[1] + " & " + ARTISTS[2];
        item.relationships = { artists: { data: [artist(1), artist(2)] } };
      }
      return item;
    };
    if (m[3]) return paged(url, count, 300, track);
    const own = apples(count, Number(m[1]));
    const first = Math.min(Number(url.searchParams.get("limit[tracks]") ?? 100), 100);
    const next = count > first ? { next: `${url.pathname}/tracks?offset=${first}` } : {};
    return { data: [{ ...own, relationships: { tracks: { data: range(0, Math.min(first, count), track), ...next } } }] };
  }
  m = /^\/v1\/catalog\/us\/albums\/(\d+)$/.exec(path);
  if (m) {
    const i = Number(m[1]) - 2_000_000;
    return { data: [{ ...album(i), relationships: { tracks: { data: range(i * 12, 12, song) } } }] };
  }
  m = /^\/v1\/catalog\/us\/artists\/(\d+)$/.exec(path);
  if (m) {
    const i = Number(m[1]) - 3_000_000;
    const view = (count, make) => ({ data: range(i, count, make) });
    return { data: [{ ...artist(i), views: { "top-songs": view(20, song), "full-albums": view(30, album), singles: view(30, (index) => album(index + 1000)), "featured-playlists": view(10, (n) => apples(60, n)), "similar-artists": { data: range(0, 6, artist) } } }] };
  }
  m = /^\/v1\/catalog\/us\/songs\/(\d+)$/.exec(path);
  if (m) {
    const i = Number(m[1]) - 1_000_000;
    return { data: [{ ...song(i), relationships: { albums: { data: [album(i % 180)] }, artists: { data: [artist(i % 6)] } } }] };
  }
  return NOT_FOUND;
}

/** How long a song lasts, from any id Cadence plays it by. */
const lengthOf = (id) => seconds(Number(/(\d+)$/.exec(id)?.[1] ?? 0) % 1_000_000);

/** Words for any song: a line every two seconds, four words in each. */
function lyrics() {
  const at = (ms) => (ms / 1000).toFixed(3);
  const lines = range(0, 15, (line) => {
    const from = 500 + line * 2000;
    const said = ["Paper", "moon", "over", `line${line + 1}`].map((word, i) => `<span begin="${at(from + i * 450)}" end="${at(from + (i + 1) * 450)}">${word}</span>`);
    return `<p begin="${at(from)}" end="${at(from + 1900)}">${said.join(" ")}</p>`;
  });
  return { data: [{ id: "1", type: "syllable-lyrics", attributes: { ttml: `<tt xmlns="http://www.w3.org/ns/ttml"><body><div>${lines.join("")}</div></body></tt>` } }] };
}

module.exports = { reply, lyrics, lengthOf, NOT_FOUND, NOT_ALLOWED };
