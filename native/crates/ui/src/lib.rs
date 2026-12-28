//! The state behind every Cadence view, and the actions they take.
//!
//! Feature crates (`cadence-ui-*`) depend on this crate and `cadence-widgets`, never on each
//! other. Each has an `install(&mut Ui)` for its own state ([`Ui::install`]) and [`Hooks`], and
//! view functions `fn(&Ui, &mut Cx<Ui>) -> El` that the app crate places.

pub mod cache;
pub mod collection;
pub mod color;
mod ear;
pub mod format;
pub mod light;
pub mod nav;
pub mod player;
pub mod prefs;
pub mod routes;
pub mod services;
mod storage;
mod theme;
pub mod tokens;
mod tones;
mod ui;
pub mod zoom;

pub use cache::{CacheHit, CacheKey, CacheKind, CatalogCache, FetchPriority};
pub use ear::{Ear, Listener};
pub use light::Light;
pub use nav::{LibraryTab, Location, SettingsSection};
pub use storage::Storage;
pub use theme::Theme;
pub use tokens::{font, metrics, radius, tokens};
pub use ui::{Hooks, PageTint, PanelTab, SHELL_MOVE, Shell, TimerKey, Ui, UiHandle, View, shuffle};

#[cfg(test)]
mod player_tests;
pub const NAME: &str = "Sideglow";
pub mod room;
pub use room::Room;
