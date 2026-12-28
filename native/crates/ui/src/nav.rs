//! Where the browse stage is, and its back/forward history. Now Playing is not a location.

use std::borrow::Cow;
use std::sync::Arc;

use cadence_protocol::{CatalogArtist, CatalogContainer, LibraryAlbum, PlatformId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LibraryTab {
    Albums,
    Artists,
    Songs,
    /// Streaming services only: Cadence keeps no playlists of local files.
    Playlists,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    Accounts,
    Library,
    Audio,
    Player,
    Appearance,
    Phone,
    About,
}

/// A search typed in the top bar rides the location as `query`; `nonce` marks each submission,
/// so a repeated query still reaches the page.
#[derive(Clone, Debug, PartialEq)]
pub enum Location {
    Home,
    Browse,
    Radio,
    Search {
        query: Option<String>,
        nonce: u32,
    },
    Library {
        tab: LibraryTab,
        query: Option<String>,
        nonce: u32,
    },
    Favorites,
    Sources,
    Settings(SettingsSection),
    Album(Arc<LibraryAlbum>),
    /// An artist in the local library, by name.
    LocalArtist(String),
    Detail(Arc<CatalogContainer>),
    Artist(Arc<CatalogArtist>),
}

impl Location {
    pub fn library(tab: LibraryTab) -> Self {
        Self::Library { tab, query: None, nonce: 0 }
    }
    pub fn search(query: impl Into<String>) -> Self {
        Self::Search { query: Some(query.into()), nonce: 0 }
    }

    /// True when both show the same page, so going from one to the other adds no history.
    pub fn same_page(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Search { query: a, .. }, Self::Search { query: b, .. }) => a == b,
            (Self::Library { tab: a, .. }, Self::Library { tab: b, .. }) => a == b,
            (Self::Album(a), Self::Album(b)) => a.id == b.id,
            (Self::Detail(a), Self::Detail(b)) => a.id == b.id,
            (Self::Artist(a), Self::Artist(b)) => a.id == b.id,
            _ => self == other,
        }
    }

    /// The element key of a page: a new key replaces the page with its entrance. Library tabs
    /// share one and so do Settings sections, because switching those keeps the page.
    pub fn page_key(&self) -> Cow<'static, str> {
        Cow::Borrowed(match self {
            Self::Album(album) => return format!("album:{}", album.id).into(),
            Self::LocalArtist(name) => return format!("localartist:{name}").into(),
            Self::Detail(container) => return format!("detail:{}", container.id).into(),
            Self::Artist(artist) => return format!("artist:{}", artist.id).into(),
            Self::Home => "home",
            Self::Browse => "browse",
            Self::Radio => "radio",
            Self::Search { .. } => "search",
            Self::Library { .. } => "library",
            Self::Favorites => "favorites",
            Self::Sources => "sources",
            Self::Settings(_) => "settings",
        })
    }

    fn is_submission(&self) -> bool {
        matches!(self, Self::Search { .. } | Self::Library { query: Some(_), .. })
    }

    fn stamp(&mut self, submission: u32) {
        if let Self::Search { nonce, .. } | Self::Library { nonce, .. } = self {
            *nonce = submission;
        }
    }
}

/// A page and the service it was seen in: Home, Browse and Library are different pages in each.
#[derive(Clone, Debug)]
struct Visit {
    platform: PlatformId,
    location: Location,
    /// Back and Forward know the last colour even when the page data has gone.
    light: Option<crate::Light>,
}

#[derive(Clone, Debug)]
pub struct History {
    here: Visit,
    back: Vec<Visit>,
    forward: Vec<Visit>,
    submissions: u32,
}

impl Default for History {
    fn default() -> Self {
        Self {
            here: Visit { platform: PlatformId::Local, location: Location::Home, light: None },
            back: Vec::new(),
            forward: Vec::new(),
            submissions: 0,
        }
    }
}

impl History {
    pub(crate) fn remember_light(&mut self, light: Option<crate::Light>) {
        self.here.light = light;
    }

    pub(crate) fn remembered_light(&self) -> Option<crate::Light> {
        self.here.light
    }

    pub fn location(&self) -> &Location {
        &self.here.location
    }
    /// The service the open page belongs to.
    pub fn platform(&self) -> PlatformId {
        self.here.platform
    }
    /// The open page is shown in another service from now on.
    pub(crate) fn set_platform(&mut self, platform: PlatformId) {
        self.here.platform = platform;
    }
    /// How many pages the open one lies on.
    pub fn depth(&self) -> usize {
        self.back.len()
    }
    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }
    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Returns whether the location changed. Going to the page already shown does nothing,
    /// except that a repeated search still lands, so the page resets its field.
    pub fn navigate(&mut self, to: Location) -> bool {
        self.navigate_in(self.here.platform, to)
    }

    /// [`Self::navigate`] to a page of `platform`.
    pub fn navigate_in(&mut self, platform: PlatformId, mut to: Location) -> bool {
        let moved = platform != self.here.platform || !to.same_page(&self.here.location);
        if to.is_submission() {
            self.submissions += 1;
            to.stamp(self.submissions);
        } else if !moved {
            return false;
        }
        // Settings sections replace each other, so Back leaves Settings in one step.
        let in_place = !moved || matches!((&to, &self.here.location), (Location::Settings(_), Location::Settings(_)));
        let from = std::mem::replace(&mut self.here, Visit { platform, location: to, light: None });
        if !in_place {
            self.back.push(from);
            self.forward.clear();
        }
        true
    }

    /// A live edit replaces the visible results without adding a visit per key.
    pub fn edit_search(&mut self, text: &str) -> bool {
        match &mut self.here.location {
            Location::Search { query, .. } if query.as_deref() != Some(text) => {
                *query = Some(text.to_owned());
                true
            }
            _ => false,
        }
    }

    pub fn go_back(&mut self) -> bool {
        Self::step(&mut self.back, &mut self.forward, &mut self.here)
    }
    pub fn go_forward(&mut self) -> bool {
        Self::step(&mut self.forward, &mut self.back, &mut self.here)
    }

    fn step(from: &mut Vec<Visit>, to: &mut Vec<Visit>, here: &mut Visit) -> bool {
        let Some(target) = from.pop() else { return false };
        to.push(std::mem::replace(here, target));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_and_forward() {
        let mut h = History::default();
        assert!(h.navigate(Location::Favorites));
        assert!(!h.navigate(Location::Favorites));
        assert!(h.navigate(Location::Browse));
        assert!(h.go_back());
        assert_eq!(*h.location(), Location::Favorites);
        assert!(h.can_go_forward());
        assert!(h.navigate(Location::Radio));
        assert!(!h.can_go_forward());
        assert!(h.go_back() && h.go_back());
        assert!(!h.go_back());
        assert_eq!(*h.location(), Location::Home);
    }

    #[test]
    fn a_repeated_search_lands_without_a_new_visit() {
        let mut h = History::default();
        h.navigate(Location::search("a"));
        assert!(h.navigate(Location::search("a")));
        assert_eq!(*h.location(), Location::Search { query: Some("a".into()), nonce: 2 });
        assert!(h.edit_search("ab") && !h.edit_search("ab"));
        assert!(h.go_back());
        assert_eq!(*h.location(), Location::Home);
        assert!(!h.edit_search("x"));
    }

    #[test]
    fn settings_sections_share_one_visit() {
        let mut h = History::default();
        h.navigate(Location::Settings(SettingsSection::Accounts));
        h.navigate(Location::Settings(SettingsSection::Audio));
        assert_eq!(*h.location(), Location::Settings(SettingsSection::Audio));
        h.go_back();
        assert_eq!(*h.location(), Location::Home);
    }

    #[test]
    fn library_tabs_are_separate_visits_but_one_page() {
        let mut h = History::default();
        h.navigate(Location::library(LibraryTab::Songs));
        h.navigate(Location::library(LibraryTab::Albums));
        assert_eq!(h.location().page_key(), "library");
        h.go_back();
        assert_eq!(*h.location(), Location::library(LibraryTab::Songs));
    }
}
