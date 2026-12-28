/**
 * What music.youtube.com answers, for a listener who doesn't exist. The nesting and the names are
 * those of real replies (WEB_REMIX, December 2026); the words, ids and counts are made up.
 */

const { join } = require("node:path");
const { pathToFileURL } = require("node:url");

const COVER = pathToFileURL(join(__dirname, "../../../../../test/fixtures/generated/cover.png")).href;

const ARTISTS = ["Paper Lanterns", "Ghosttide", "Northern Glass", "Vela Ortega", "The Slow Hours", "Ines Marlow"].map((name, i) => ({
  id: `UCfake${String(i).padStart(18, "0")}`,
  name,
}));
const WORDS = ["Harbour", "Glass", "Winter", "Signal", "Marble", "Orchard", "Neon", "Drift", "Satellite", "Ember", "Canyon", "Velvet"];
const ALBUMS = Array.from({ length: 30 }, (_, i) => ({
  id: `MPREb_fake${String(i).padStart(7, "0")}`,
  list: `OLAK5uy_fake${String(i).padStart(4, "0")}`,
  title: i === 3 ? "A Very Long Album Title That Goes On Past Where Any Card Could Hold It" : `${WORDS[i % 12]} ${WORDS[(i * 5 + 3) % 12]}`,
  artist: ARTISTS[i % ARTISTS.length],
  year: 1998 + i,
}));
/** Every tenth of a second counts in a flow, so songs are short; the first are long enough to pause. */
const song = (i) => {
  const album = ALBUMS[i % ALBUMS.length];
  return { id: `fake${String(i).padStart(7, "0")}`, title: `${WORDS[(i * 7) % 12]} No. ${i + 1}`, artist: album.artist, album, seconds: 30 + (i % 5) };
};
const songs = (from, count) => Array.from({ length: count }, (_, i) => song(from + i));

const PLAYLISTS = [
  { id: "LM", title: "Liked Music", by: "Auto playlist", start: 0, count: 230 },
  { id: "PLfake-late-night", title: "Late Night Drive", by: "You", start: 40, count: 24 },
  { id: "PLfake-focus", title: "Focus, but the kind with a name far too long for a sidebar to show", by: "You", start: 80, count: 12 },
  { id: "PLfake-empty", title: "Nothing Here Yet", by: "You", start: 0, count: 0 },
];
/** Anyone can open these. */
const ENDLESS = { id: "PLfake-endless", title: "Every Song There Is", by: "Someone Else", start: 0, count: 1240 };
const STRANGER = { id: "PLfake-community", title: "Harbour Songs", by: "Someone Else", start: 10, count: 15 };

// Renderers ---------------------------------------------------------------------

const text = (...runs) => ({ runs: runs.map((run) => (typeof run === "string" ? { text: run } : run)) });
const DOT = { text: " • " };
const page = (browseId, kind) => ({
  browseEndpoint: {
    browseId,
    browseEndpointContextSupportedConfigs: { browseEndpointContextMusicConfig: { pageType: `MUSIC_PAGE_TYPE_${kind}` } },
  },
});
const link = (words, browseId, kind) => ({ text: words, navigationEndpoint: page(browseId, kind) });
const artistLink = (artist) => link(artist.name, artist.id, "ARTIST");
const picture = (url = COVER) => ({ musicThumbnailRenderer: { thumbnail: { thumbnails: [{ url, width: 60, height: 60 }, { url, width: 544, height: 544 }] } } });
const clock = (seconds) => `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
const flex = (...columns) => columns.map((column) => ({ musicResponsiveListItemFlexColumnRenderer: { text: text(...column) } }));
const watch = (videoId) => ({ watchEndpoint: { videoId } });

const songRow = (s, { inAlbum = false, search = false, onShelf = false, index } = {}) => ({
  musicResponsiveListItemRenderer: {
    ...(inAlbum ? { index: text(String(index)) } : { thumbnail: picture() }),
    flexColumns: search
      ? flex(
          [{ text: s.title, navigationEndpoint: watch(s.id) }],
          [artistLink(s.artist), DOT, link(s.album.title, s.album.id, "ALBUM"), DOT, clock(s.seconds)],
          ["1.2M plays"],
        )
      : flex(
          [{ text: s.title, navigationEndpoint: watch(s.id) }],
          inAlbum ? [] : [artistLink(s.artist)],
          inAlbum ? ["1.2M plays"] : [link(s.album.title, s.album.id, "ALBUM")],
        ),
    // A shelf on Home doesn't say how long a song is.
    ...(search || onShelf ? {} : { fixedColumns: [{ musicResponsiveListItemFixedColumnRenderer: { text: text(clock(s.seconds)) } }] }),
    playlistItemData: { videoId: s.id },
  },
});
const pageRow = (title, line, browseId, kind) => ({
  musicResponsiveListItemRenderer: { thumbnail: picture(), flexColumns: flex([title], line), navigationEndpoint: page(browseId, kind) },
});
const card = (title, line, browseId, kind) => ({
  musicTwoRowItemRenderer: {
    thumbnailRenderer: picture(),
    title: text(link(title, browseId, kind)),
    subtitle: text(...line),
    navigationEndpoint: page(browseId, kind),
  },
});
const albumCard = (a) => card(a.title, ["Album", DOT, artistLink(a.artist), DOT, String(a.year)], a.id, "ALBUM");
const playlistCard = (p) => card(p.title, [p.by, DOT, `${p.count} songs`], `VL${p.id}`, "PLAYLIST");
const artistCard = (a) => card(a.name, ["12.4K subscribers"], a.id, "ARTIST");
const newPlaylistCard = {
  musicTwoRowItemRenderer: { title: text("New playlist"), thumbnailRenderer: picture(), navigationEndpoint: { createPlaylistEndpoint: {} } },
};

const shelf = (title, items, { strapline, more } = {}) => ({
  musicCarouselShelfRenderer: {
    header: {
      musicCarouselShelfBasicHeaderRenderer: {
        title: more ? { runs: [{ text: title, navigationEndpoint: more }] } : text(title),
        ...(strapline ? { strapline: text(strapline) } : {}),
      },
    },
    contents: items,
  },
});
const ticket = (value) => (value ? { continuations: [{ nextContinuationData: { continuation: value } }] } : {});
const column = (contents, extra = {}) => ({
  contents: { singleColumnBrowseResultsRenderer: { tabs: [{ tabRenderer: { content: { sectionListRenderer: { contents, ...extra } } } }] } },
});
const message = (words) => column([{ itemSectionRenderer: { contents: [{ messageRenderer: { text: text(words) } }] } }]);

/** An album or playlist: what it is on the left, its songs on the right. */
const listPage = (header, songsShelf) => ({
  contents: {
    twoColumnBrowseResultsRenderer: {
      tabs: [{ tabRenderer: { content: { sectionListRenderer: { contents: [{ musicResponsiveHeaderRenderer: header }] } } } }],
      secondaryContents: { sectionListRenderer: { contents: songsShelf ? [songsShelf] : [] } },
    },
  },
});

// Lists in stretches --------------------------------------------------------------

const LIBRARY_SONGS = 60;
const lists = {
  playlist: { size: 100, row: (s) => songRow(s) },
  librarySongs: { size: 25, row: (s) => songRow(s) },
  searchSongs: { size: 20, row: (s) => songRow(s, { search: true }) },
};
/** The rows of a stretch, and the ticket for the one after it. */
function stretch(list, start, count, at) {
  const { size, row } = lists[list];
  const rows = songs(start + at, Math.max(0, Math.min(size, count - at))).map(row);
  const next = at + size < count ? `${list}|${start}|${count}|${at + size}` : undefined;
  return { rows, next };
}
const nextItem = (token) =>
  token ? [{ continuationItemRenderer: { continuationEndpoint: { continuationCommand: { token } } } }] : [];

function continued(token) {
  const [list, start, count, at] = token.split("|");
  if (!lists[list]) return {};
  const { rows, next } = stretch(list, Number(start), Number(count), Number(at));
  if (list === "playlist") {
    return { onResponseReceivedActions: [{ appendContinuationItemsAction: { continuationItems: [...rows, ...nextItem(next)] } }] };
  }
  return { continuationContents: { musicShelfContinuation: { contents: rows, ...ticket(next) } } };
}

// Pages ---------------------------------------------------------------------------

function home(signedIn) {
  const quick = shelf(signedIn ? "Quick picks" : "Song mixes", songs(0, 12).map((s) => songRow(s, { onShelf: true })), {
    strapline: signedIn ? "START RADIO FROM A SONG" : undefined,
  });
  return column([
    quick,
    ...(signedIn ? [shelf("Listen again", [...ALBUMS.slice(0, 5).map(albumCard), ...ARTISTS.slice(0, 2).map(artistCard)])] : []),
    shelf("New releases", ALBUMS.slice(6, 16).map(albumCard)),
    { musicTastebuilderShelfRenderer: { primaryText: text("Tell us which artists you like") } },
    shelf("Playlists for a slow evening", [STRANGER, ENDLESS, ...PLAYLISTS.slice(1, 3)].map(playlistCard)),
  ]);
}

function album(id) {
  const a = ALBUMS.find((album) => album.id === id);
  if (!a) return { microformat: { microformatDataRenderer: { noindex: true } } };
  const tracks = Array.from({ length: 9 }, (_, i) => ({ ...song(ALBUMS.indexOf(a) + i * ALBUMS.length) }));
  return {
    ...listPage(
      {
        title: text(a.title),
        subtitle: text("Album", DOT, String(a.year)),
        straplineTextOne: text(artistLink(a.artist)),
        thumbnail: picture(),
      },
      { musicShelfRenderer: { contents: tracks.map((s, i) => songRow(s, { inAlbum: true, index: i + 1 })) } },
    ),
    microformat: { microformatDataRenderer: { urlCanonical: `https://music.youtube.com/playlist?list=${a.list}` } },
  };
}

function playlist(id, signedIn) {
  const p = [STRANGER, ENDLESS].find((open) => open.id === id) ?? (signedIn ? PLAYLISTS.find((playlist) => playlist.id === id) : undefined);
  if (!p) return { microformat: { microformatDataRenderer: { noindex: true } } };
  const { rows, next } = stretch("playlist", p.start, p.count, 0);
  return listPage(
    {
      title: text(p.title),
      subtitle: text("Playlist", DOT, "2026"),
      facepile: { avatarStackViewModel: { text: { content: p.by } } },
      thumbnail: picture(),
    },
    p.count > 0 ? { musicPlaylistShelfRenderer: { contents: [...rows, ...nextItem(next)] } } : undefined,
  );
}

function artist(id) {
  const a = ARTISTS.find((artist) => artist.id === id);
  if (!a) return { microformat: { microformatDataRenderer: { noindex: true } } };
  const own = ALBUMS.filter((album) => album.artist === a);
  const top = songs(ARTISTS.indexOf(a), 5).map((s) => songRow({ ...s, artist: a }));
  return {
    header: {
      musicImmersiveHeaderRenderer: {
        title: text(a.name),
        description: text(`${a.name} have been making records in a converted boathouse since 1998.`),
        monthlyListenerCount: text("1.4M monthly audience"),
        thumbnail: picture(),
      },
    },
    ...column([
      { musicShelfRenderer: { title: text("Top songs"), contents: top } },
      shelf("Albums", own.map(albumCard)),
      shelf("Fans might also like", ARTISTS.filter((other) => other !== a).map(artistCard)),
    ]),
  };
}

function library(id, signedIn) {
  if (!signedIn) return message("Looking for what you’ve liked?");
  const grid = (items) => column([{ gridRenderer: { items } }]);
  if (id === "FEmusic_liked_playlists") return grid([newPlaylistCard, ...PLAYLISTS.map(playlistCard)]);
  if (id === "FEmusic_liked_albums") return grid(ALBUMS.map(albumCard));
  const rows =
    id === "FEmusic_library_corpus_track_artists"
      ? { rows: ARTISTS.map((a) => pageRow(a.name, ["14 songs"], `MPLA${a.id}`, "LIBRARY_ARTIST")) }
      : stretch("librarySongs", 0, LIBRARY_SONGS, 0);
  return column([{ musicShelfRenderer: { contents: rows.rows, ...ticket(rows.next) } }]);
}

function browse(id, signedIn) {
  if (id === "FEmusic_home") return home(signedIn);
  if (id === "FEmusic_explore") return column([shelf("New albums & singles", ALBUMS.slice(16, 28).map(albumCard))]);
  if (id.startsWith("FEmusic_")) return library(id, signedIn);
  if (id.startsWith("VL")) return playlist(id.slice(2), signedIn);
  return id.startsWith("UC") ? artist(id) : album(id);
}

function search(query, params) {
  const results = (contents) => ({
    contents: { tabbedSearchResultsRenderer: { tabs: [{ tabRenderer: { content: { sectionListRenderer: { contents } } } }] } },
  });
  if (/nothing/i.test(query)) return results([{ itemSectionRenderer: { contents: [{ messageRenderer: { text: text("No results found") } }] } }]);
  if (params) {
    const { rows, next } = stretch("searchSongs", 0, 45, 0);
    return results([{ musicShelfRenderer: { title: text("Songs"), contents: rows, ...ticket(next) } }]);
  }
  const top = ARTISTS[0];
  return results([
    {
      musicCardShelfRenderer: {
        title: text(artistLink(top)),
        subtitle: text("Artist", DOT, "1.4M monthly audience"),
        thumbnail: picture(),
        contents: songs(0, 3).map((s) => ({
          musicResponsiveListItemRenderer: {
            thumbnail: picture(),
            flexColumns: flex([{ text: s.title, navigationEndpoint: watch(s.id) }], ["Song", DOT, clock(s.seconds)], ["1.2M plays"]),
            playlistItemData: { videoId: s.id },
          },
        })),
      },
    },
    ...[
      pageRow(ALBUMS[0].title, ["Album", DOT, artistLink(ALBUMS[0].artist), DOT, "1998"], ALBUMS[0].id, "ALBUM"),
      pageRow(STRANGER.title, ["Playlist", DOT, STRANGER.by, DOT, "15 songs"], `VL${STRANGER.id}`, "PLAYLIST"),
      pageRow(ARTISTS[1].name, ["Artist", DOT, "80K monthly audience"], ARTISTS[1].id, "ARTIST"),
    ].map((row) => ({ itemSectionRenderer: { contents: [row] } })),
  ]);
}

function next(videoId) {
  const s = song(Number(videoId.replace("fake", "")) || 0);
  const row = { videoId, title: text(s.title), longBylineText: text(artistLink(s.artist), DOT, link(s.album.title, s.album.id, "ALBUM")) };
  return { contents: { playlistPanelRenderer: { contents: [{ playlistPanelVideoRenderer: row }] } } };
}

/** The reply to one InnerTube call. */
function reply(endpoint, body, signedIn) {
  const said =
    typeof body.continuation === "string"
      ? continued(body.continuation)
      : endpoint === "browse"
        ? browse(body.browseId, signedIn)
        : endpoint === "search"
          ? search(body.query, body.params)
          : endpoint === "next"
            ? next(body.videoId)
            : {};
  const params = [{ key: "logged_in", value: signedIn ? "1" : "0" }];
  return { responseContext: { serviceTrackingParams: [{ service: "GFEEDBACK", params }] }, ...said };
}

/** Renames every renderer, as a redesign would. */
const redesigned = (value) => JSON.parse(JSON.stringify(value).replaceAll("Renderer\":", "ViewModel\":"));

module.exports = { reply, redesigned, song };
