//! The feature state of the library crate: what each page has read, the derived lists the
//! views draw, and the scroll memory. Views never sort, filter or search; the poll hook in
//! `load` keeps these answers current.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use cadence_protocol::{LibraryAlbum, LibraryArtist, LibraryCounts, RouteId, TrackRef};
use cadence_widgets::stage::ScrollMem;
use rune::TextEdit;

/// One library read. `key` names what `value` answers; `loading` is the key in flight, so a
/// read is never asked twice and a stale answer can be dropped. The last value stays on screen
/// while the next one loads, as `useLibraryRead` keeps it.
#[derive(Default)]
pub struct Read<T> {
    pub value: Option<T>,
    pub key: Option<String>,
    pub loading: Option<String>,
    pub failed: bool,
}

pub type Tracks = Rc<Vec<Arc<TrackRef>>>;
pub type Albums = Rc<Vec<Arc<LibraryAlbum>>>;

/// The album/playlist track list orders of `TrackListToolbar`. `Track` is backend order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrackSort {
    #[default]
    Track,
    Title,
    Duration,
}

impl TrackSort {
    pub fn next(self) -> Self {
        match self {
            Self::Track => Self::Title,
            Self::Title => Self::Duration,
            Self::Duration => Self::Track,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Track => "Track order",
            Self::Title => "Title",
            Self::Duration => "Duration",
        }
    }
}

/// Streaming search on the Sources page.
#[derive(Default)]
pub struct SourceSearch {
    pub results: Option<Tracks>,
    pub error: Option<String>,
    pub loading: bool,
    /// Keyed `(route, query)`: what `results` answers or `loading` has in flight.
    pub key: String,
    pub seq: u64,
    /// The result just queued to play next, while its check shows.
    pub queued_next: Option<String>,
}

pub struct Library {
    // Home
    pub spin: usize,
    pub disc_offset: rune::Live<[f32; 2]>,
    pub sleeve: Option<String>,
    pub refresh: u32,
    pub home_albums: Read<Albums>,
    /// Recently played albums, resolved from the collection's album keys.
    pub home_played: Albums,
    /// The "More like" seed and its shelf, derived with `home_played`.
    pub home_seed: Option<Arc<LibraryAlbum>>,
    pub home_similar: Albums,
    pub home_derived_key: String,
    // Library page
    pub lib_search: TextEdit,
    pub lib_query: String,
    pub lib_text_seen: String,
    /// Whether the automatic jump to the Songs tab on first typing already happened.
    pub lib_jumped: bool,
    pub lib_nonce_seen: u32,
    pub counts: Read<LibraryCounts>,
    pub artists: Read<Rc<Vec<LibraryArtist>>>,
    /// Artists matching the library query, plus each artist's first cover, derived in the poll.
    pub artists_shown: Rc<Vec<LibraryArtist>>,
    pub artist_covers: Rc<HashMap<String, String>>,
    pub artists_derived_key: String,
    /// Every album, for the artist list's covers.
    pub cover_albums: Read<Albums>,
    pub lib_albums: Read<Albums>,
    pub songs: Read<Tracks>,
    pub roots_open: bool,
    pub roots: Rc<Vec<PathBuf>>,
    // Album page
    pub album_tracks: Read<Tracks>,
    /// The album the page was last showing; changing it resets the page's filter and sort.
    pub album_page: Option<String>,
    pub album_filter_open: bool,
    pub album_filter: TextEdit,
    pub album_sort: TrackSort,
    /// Sorted and filtered for the open album; rebuilt when its inputs change, never in a view.
    pub album_shown: Tracks,
    pub album_shown_key: String,
    /// Flashes of the add-to-queue check, per page key, while the timer runs.
    pub album_added: bool,
    // Local artist page
    pub artist_albums: Read<Albums>,
    pub artist_tracks: Read<Tracks>,
    // Sources page
    pub src_search: TextEdit,
    pub src_text_seen: String,
    pub src_route: Option<RouteId>,
    pub src: SourceSearch,
    /// Which route cards have their Details disclosure open.
    pub src_details_open: HashSet<RouteId>,
    // Scroll restoration
    pub scroll: Rc<RefCell<ScrollMem>>,
    /// Scroller key, target y, frames left to try. Fires once the content is tall enough.
    pub pending_restore: Vec<(String, f32, u8)>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            spin: 0,
            disc_offset: rune::Live::new([0.0, 0.0]),
            sleeve: None,
            refresh: 0,
            home_albums: Read::default(),
            home_played: Rc::new(Vec::new()),
            home_seed: None,
            home_similar: Rc::new(Vec::new()),
            home_derived_key: String::new(),
            lib_search: TextEdit::default(),
            lib_query: String::new(),
            lib_text_seen: String::new(),
            lib_jumped: false,
            lib_nonce_seen: 0,
            counts: Read::default(),
            artists: Read::default(),
            artists_shown: Rc::new(Vec::new()),
            artist_covers: Rc::new(HashMap::new()),
            artists_derived_key: String::new(),
            cover_albums: Read::default(),
            lib_albums: Read::default(),
            songs: Read::default(),
            roots_open: false,
            roots: Rc::new(Vec::new()),
            album_tracks: Read::default(),
            album_page: None,
            album_filter_open: false,
            album_filter: TextEdit::default(),
            album_sort: TrackSort::default(),
            album_shown: Rc::new(Vec::new()),
            album_shown_key: String::new(),
            album_added: false,
            artist_albums: Read::default(),
            artist_tracks: Read::default(),
            src_search: TextEdit::default(),
            src_text_seen: String::new(),
            src_route: None,
            src: SourceSearch::default(),
            src_details_open: HashSet::new(),
            scroll: Rc::new(RefCell::new(ScrollMem::default())),
            pending_restore: Vec::new(),
        }
    }
}
