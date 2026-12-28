//! What each playback route is called and whether it can play right now.

use cadence_protocol::{PlatformId, ProviderId, RouteCapabilities, RouteId, RouteState};

pub fn route_label(route: RouteId) -> &'static str {
    match route {
        RouteId::Local => "Local Files",
        RouteId::SpotifyLibrespot => "Spotify Connect",
        RouteId::SpotifyWeb => "Spotify Web Player",
        RouteId::AppleMusickit => "Apple Music",
        RouteId::YoutubeMusic => "YouTube Music",
    }
}

/// How loudly a route's state shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateTone {
    Ok,
    Warn,
    Dim,
}

pub fn route_state_label(state: RouteState) -> (&'static str, StateTone) {
    match state {
        RouteState::Ready => ("Ready", StateTone::Ok),
        RouteState::Unauthenticated => ("Sign-in required", StateTone::Warn),
        RouteState::Unavailable => ("Unavailable", StateTone::Dim),
        RouteState::Degraded => ("Degraded", StateTone::Warn),
        RouteState::Error => ("Error", StateTone::Warn),
    }
}

/// The route a platform browses and plays through; `None` for local files.
pub fn route_for_platform(platform: PlatformId) -> Option<RouteId> {
    match platform {
        ProviderId::Apple => Some(RouteId::AppleMusickit),
        ProviderId::Youtube => Some(RouteId::YoutubeMusic),
        ProviderId::Spotify => Some(RouteId::SpotifyWeb),
        ProviderId::Local => None,
    }
}

/// True when a route says it needs an account before it can play. An unknown route, or one that
/// plays signed out, is never gated.
pub fn needs_sign_in(capabilities: &[RouteCapabilities], route: RouteId) -> bool {
    capabilities.iter().any(|c| c.route == route && c.state == RouteState::Unauthenticated && !c.playback.can_play)
}
