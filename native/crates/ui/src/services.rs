//! The music services Cadence browses, and what makes each one itself: its name, its colour and
//! the words it uses for its pages. Views ask here instead of naming a service themselves, so a
//! new one is one more entry.

use cadence_protocol::{PlatformId, PlaybackStatus, ProviderId, RouteId, RouteState, TrackRef, TrackSource};
use rune::Color;

use crate::Ui;
use crate::tokens::tokens;

/// The pages a streaming service has, in its own words. `None` where it has no such page.
#[derive(Debug, PartialEq, Eq)]
pub struct Service {
    pub platform: PlatformId,
    /// Where it browses and plays; `None` for the files on this computer.
    pub route: Option<RouteId>,
    /// Stable in element keys.
    pub key: &'static str,
    pub name: &'static str,
    pub search: &'static str,
    pub home: &'static str,
    pub browse: Option<&'static str>,
    pub radio: Option<&'static str>,
    /// The playlist of everything the listener liked there: its id and name.
    pub liked: Option<(&'static str, &'static str)>,
    /// What saving a song there is called.
    pub save_song: &'static str,
    /// And what it is once saved.
    pub saved_song: &'static str,
}

/// In the order the switcher lists them.
pub static SERVICES: [Service; 3] = [
    Service {
        platform: ProviderId::Apple,
        route: Some(RouteId::AppleMusickit),
        key: "apple",
        name: "Apple Music",
        search: "Search Apple Music",
        home: "Listen Now",
        browse: Some("Browse"),
        radio: Some("Radio"),
        liked: None,
        save_song: "Add to Library",
        saved_song: "In your library",
    },
    Service {
        platform: ProviderId::Youtube,
        route: Some(RouteId::YoutubeMusic),
        key: "youtube",
        name: "YouTube Music",
        search: "Search YouTube Music",
        home: "Home",
        browse: Some("Explore"),
        radio: None,
        liked: Some(("LM", "Liked Songs")),
        save_song: "Add to Liked Songs",
        saved_song: "In Liked Songs",
    },
    Service {
        platform: ProviderId::Local,
        route: None,
        key: "local",
        name: "Local Files",
        search: "Search your music",
        home: "Home",
        browse: None,
        radio: None,
        liked: None,
        save_song: "Add to Library",
        saved_song: "In your library",
    },
];

/// The service a platform browses. A platform without one of its own shows the local files.
pub fn service(platform: PlatformId) -> &'static Service {
    SERVICES.iter().find(|service| service.platform == platform).unwrap_or(&SERVICES[2])
}

/// Where a service stands with the listener's account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Account {
    /// It has none: local files.
    NotNeeded,
    SignedIn,
    SignedOut,
    /// Its sign-in window is open.
    SigningIn,
    /// It cannot say, because it is unavailable or failing.
    Unknown,
}

impl Service {
    pub fn color(&self) -> Color {
        match self.platform {
            ProviderId::Apple => tokens().svc_apple,
            ProviderId::Youtube => tokens().svc_youtube,
            _ => tokens().svc_local,
        }
    }

    pub fn account(&self, ui: &Ui) -> Account {
        let Some(route) = self.route else { return Account::NotNeeded };
        let Some(capabilities) = ui.player.capabilities_of(route) else { return Account::Unknown };
        match capabilities.state {
            RouteState::Ready => Account::SignedIn,
            _ if capabilities.signing_in => Account::SigningIn,
            RouteState::Unauthenticated => Account::SignedOut,
            _ => Account::Unknown,
        }
    }

    /// The song that is playing comes from here.
    pub fn is_playing(&self, ui: &Ui) -> bool {
        ui.player.snapshot.status == PlaybackStatus::Playing
            && ui.player.track().is_some_and(|track| track.route.provider() == self.platform)
    }
}

impl Ui {
    /// The service the listener is in.
    pub fn service(&self) -> &'static Service {
        service(self.player.platform)
    }
}

/// Whether a song is, or can be, among the listener's own on its service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InLibrary {
    Saved,
    /// Not known to be there; saving it takes this id.
    Addable(String),
    /// It has no library to be in.
    Never,
}

pub fn in_library(track: &TrackRef) -> InLibrary {
    let TrackSource::Provider { provider_item_id, uri, .. } = &track.source else { return InLibrary::Never };
    match (track.route, uri.as_deref()) {
        (RouteId::AppleMusickit, Some(uri)) if uri.starts_with("am:library-song:") => InLibrary::Saved,
        (RouteId::AppleMusickit, Some(uri)) if uri.starts_with("am:song:") => InLibrary::Addable(provider_item_id.clone()),
        (RouteId::YoutubeMusic, _) => InLibrary::Addable(provider_item_id.clone()),
        _ => InLibrary::Never,
    }
}
