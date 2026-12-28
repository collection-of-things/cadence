//! Feature state for the streaming catalog and its search.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use cadence_protocol::{CatalogCollection, CatalogEntry, CatalogPage, RouteId, TrackRef};
use cadence_ui::LibraryTab;
use cadence_widgets::stage::ScrollMem;
use rune::TextEdit;

use crate::rank::{Group, Item, Scored, items_of_page, rank_response};

pub const SEARCH_CACHE_MAX: usize = 64;
pub const SEARCH_POOL_MAX: usize = 2000;
pub const RECENTS_KEPT: usize = 24;
pub const RECENTS_SHOWN: usize = 8;
pub const LIBRARY_PAGE_SIZE: u32 = 50;

/// Search state for one provider route. The pool is every entity any earlier answer returned,
/// insertion-ordered like the TypeScript `Map`.
#[derive(Default)]
pub struct RouteSearch {
    pub cache: HashMap<String, Rc<Vec<Scored>>>,
    pub cache_order: VecDeque<String>,
    pub pool: HashMap<String, Rc<Item>>,
    pub pool_order: VecDeque<String>,
    pub inflight: HashSet<String>,
    pub errors: HashMap<String, String>,
    pub error_order: VecDeque<String>,
}

impl RouteSearch {
    pub fn remember(&mut self, query: &str, page: &CatalogPage) {
        let items = items_of_page(page);
        let ranked = Rc::new(rank_response(&crate::rank::normalize(query), &items));
        if self.cache.remove(query).is_some() {
            self.cache_order.retain(|q| q != query);
        }
        self.cache.insert(query.to_owned(), ranked);
        self.cache_order.push_back(query.to_owned());
        while self.cache.len() > SEARCH_CACHE_MAX {
            if let Some(old) = self.cache_order.pop_front() {
                self.cache.remove(&old);
            }
        }
        for item in items {
            let key = item.key.to_string();
            if self.pool.remove(&key).is_some() {
                self.pool_order.retain(|k| k != &key);
            }
            self.pool.insert(key.clone(), item);
            self.pool_order.push_back(key);
        }
        while self.pool.len() > SEARCH_POOL_MAX {
            if let Some(old) = self.pool_order.pop_front() {
                self.pool.remove(&old);
            }
        }
    }

    pub fn remember_error(&mut self, query: &str, message: String) {
        if !self.errors.contains_key(query) {
            self.error_order.push_back(query.to_owned());
        }
        self.errors.insert(query.to_owned(), message);
        while self.errors.len() > SEARCH_CACHE_MAX {
            if let Some(old) = self.error_order.pop_front() {
                self.errors.remove(&old);
            }
        }
    }
}

/// The ranked answer a view draws. `all` is shared with the cache; it is not rebuilt per frame.
#[derive(Clone)]
pub struct SearchResults {
    pub query: String,
    pub all: Rc<Vec<Scored>>,
    pub top: Option<Scored>,
    pub sections: Rc<Vec<Group>>,
    pub settled: bool,
    pub error: Option<String>,
}

/// One catalog request's latest answer. The old page remains while its replacement is in flight.
#[derive(Default)]
pub struct PageRead {
    pub value: Option<Arc<CatalogPage>>,
    pub key: Option<String>,
    pub loading: Option<String>,
    /// Key currently undergoing a quiet background refresh (no skeleton shown).
    pub refreshing: Option<String>,
    pub error: Option<String>,
    /// Monotonic counter bumped whenever `value` changes, immune to heap-pointer reuse.
    pub revision: u64,
}

impl PageRead {
    pub fn clear(&mut self) {
        self.value = None;
        self.key = None;
        self.loading = None;
        self.refreshing = None;
        self.error = None;
        self.revision = self.revision.wrapping_add(1);
    }
}

/// The tabs of a streaming library, in the order they show.
pub const LIBRARY_TABS: [(LibraryTab, &str); 4] =
    [(LibraryTab::Songs, "Songs"), (LibraryTab::Albums, "Albums"), (LibraryTab::Artists, "Artists"), (LibraryTab::Playlists, "Playlists")];

pub fn collection_of(tab: LibraryTab) -> CatalogCollection {
    match tab {
        LibraryTab::Songs => CatalogCollection::Songs,
        LibraryTab::Albums => CatalogCollection::Albums,
        LibraryTab::Artists => CatalogCollection::Artists,
        LibraryTab::Playlists => CatalogCollection::Playlists,
    }
}

#[derive(Default)]
pub struct ProviderLibrary {
    pub entries: Rc<Vec<CatalogEntry>>,
    pub next_offset: Option<u32>,
    pub key: Option<String>,
    pub loading: Option<String>,
    pub refreshing: Option<String>,
    pub error: Option<String>,
}

/// The album/playlist track list orders of `TrackListToolbar`.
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

/// What the listener opened on an artist page.
#[derive(Clone, Copy, Debug, Default)]
pub struct ArtistShown {
    pub all_songs: bool,
    /// The open filter of the discography, by its place in the row.
    pub release: usize,
    pub all_releases: bool,
    pub bio: bool,
}

/// The songs of a long album or playlist after its first page.
#[derive(Default)]
pub struct DetailRest {
    /// The read it continues.
    pub of: String,
    /// Asked for, from this place on.
    pub loading: Option<u32>,
    pub error: Option<String>,
    /// How many times the listener asked for more than loads by itself.
    pub asked: usize,
}

pub struct Catalog {
    // Top-bar search
    pub search_edit: TextEdit,
    pub local_edit: TextEdit,
    pub text_seen: String,
    pub focus_was: bool,
    pub focus_requests: u32,
    pub focus_requests_seen: u32,
    pub dismissed: bool,
    pub active_key: Option<String>,
    pub query_for_active: String,
    pub instant: HashMap<RouteId, RouteSearch>,
    pub recents: Vec<CatalogEntry>,
    pub search_nonce_seen: Option<u32>,
    pub auth_seen: HashMap<RouteId, bool>,
    // Catalog reads
    pub cache_gen_seen: u64,
    pub home: PageRead,
    pub browse: PageRead,
    pub radio: PageRead,
    pub shelves_rest_loading: Option<String>,
    pub detail: PageRead,
    pub detail_rest: DetailRest,
    pub artist: PageRead,
    /// By artist id, for as long as the app runs.
    pub artist_shown: HashMap<String, ArtistShown>,
    pub provider_library: ProviderLibrary,
    // Detail track controls
    pub detail_filter_open: bool,
    pub detail_filter: TextEdit,
    pub detail_sort: TrackSort,
    pub detail_tracks: Rc<Vec<Arc<TrackRef>>>,
    pub detail_total_ms: f64,
    pub detail_tracks_rev: u64,
    pub detail_shown: Rc<Vec<Arc<TrackRef>>>,
    pub detail_shown_key: String,
    pub detail_added: bool,
    // Add-to-library buttons remember saves and requests in flight in this session.
    pub saved_session: HashSet<String>,
    pub saving_session: HashSet<String>,
    /// The flight of the cover last pressed: "shelf/album:id". See `cards::CardActions::flight`.
    pub sleeve: Option<String>,
    // Scroll restoration
    pub scroll: Rc<RefCell<ScrollMem>>,
    pub pending_restore: Vec<(String, f32, u8)>,
}

impl Default for Catalog {
    fn default() -> Self {
        Self {
            search_edit: TextEdit::default(),
            local_edit: TextEdit::default(),
            text_seen: String::new(),
            focus_was: false,
            focus_requests: 0,
            focus_requests_seen: 0,
            dismissed: false,
            active_key: None,
            query_for_active: String::new(),
            instant: HashMap::new(),
            recents: Vec::new(),
            search_nonce_seen: None,
            auth_seen: HashMap::new(),
            cache_gen_seen: 0,
            home: PageRead::default(),
            browse: PageRead::default(),
            radio: PageRead::default(),
            shelves_rest_loading: None,
            detail: PageRead::default(),
            detail_rest: DetailRest::default(),
            artist: PageRead::default(),
            artist_shown: HashMap::new(),
            provider_library: ProviderLibrary::default(),
            detail_filter_open: false,
            detail_filter: TextEdit::default(),
            detail_sort: TrackSort::default(),
            detail_tracks: Rc::new(Vec::new()),
            detail_total_ms: 0.0,
            detail_tracks_rev: u64::MAX,
            detail_shown: Rc::new(Vec::new()),
            detail_shown_key: String::new(),
            detail_added: false,
            saved_session: HashSet::new(),
            saving_session: HashSet::new(),
            sleeve: None,
            scroll: Rc::new(RefCell::new(ScrollMem::default())),
            pending_restore: Vec::new(),
        }
    }
}

/// The stable key recents use, as `entryKey` in the React app.
pub fn entry_key(entry: &CatalogEntry) -> String {
    crate::rank::key_of(entry)
}

/// The route an entry belongs to.
pub fn entry_route(entry: &CatalogEntry) -> RouteId {
    match entry {
        CatalogEntry::Song { track } => track.route,
        CatalogEntry::Album { album } => album.route,
        CatalogEntry::Playlist { playlist } => playlist.route,
        CatalogEntry::Artist { artist } => artist.route,
        CatalogEntry::Station { station } => station.route,
    }
}
