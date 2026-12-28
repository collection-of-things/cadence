//! Cadence playback coordinator: the Rust port of `apps/desktop/src/coordinator`.

mod coordinator;
mod persisted_state;
mod placeholders;
pub mod queue_ops;
mod registry;
mod route_error;
#[cfg(feature = "tla-trace")]
pub mod trace;

pub use coordinator::{Coordinator, CoordinatorDeps};
pub use persisted_state::{
    PLAYBACK_SECTION, PersistedPlayback, is_track_json, parse_persisted_playback, parse_provider_queue_items, persisted_to_value,
};
pub use placeholders::{PlaceholderAdapter, make_placeholder_adapter, provider_routes};
pub use queue_ops::{
    append, current_item, empty_queue, insert_next, make_shuffle_order, move_item, next_index_after_end, next_index_manual,
    previous_index_manual, remove_by_queue_ids, replace_queue, set_shuffle,
};
pub use registry::AdapterRegistry;
pub use route_error::{RouteError, route_error, sign_in_required};
