use std::collections::HashMap;
use std::sync::{Arc, Weak};

use cadence_protocol::{AdapterEvent, AdapterSink, PlaybackEngine, RouteAdapter, RouteCapabilities, RouteId, RouteState, Tri, VisualsKind};
use parking_lot::Mutex;

type RegistryEventSink = Arc<dyn Fn(RouteId, AdapterEvent) + Send + Sync>;

struct RegistryState {
    adapters: HashMap<RouteId, Arc<dyn RouteAdapter>>,
    order: Vec<RouteId>,
    subscribers: Vec<RegistryEventSink>,
}

struct RegistryInner {
    state: Mutex<RegistryState>,
}

/// Registry of route adapters, keyed by route. Registration order is preserved for fan-in.
pub struct AdapterRegistry {
    inner: Arc<RegistryInner>,
}

impl Default for AdapterRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl AdapterRegistry {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(RegistryInner {
                state: Mutex::new(RegistryState { adapters: HashMap::new(), order: Vec::new(), subscribers: Vec::new() }),
            }),
        }
    }

    /// Register an adapter for its route. Panics on duplicate registration, as the TypeScript does.
    pub fn register(&self, adapter: Arc<dyn RouteAdapter>) {
        let route = adapter.route();
        {
            let mut state = self.inner.state.lock();
            if state.adapters.contains_key(&route) {
                panic!("AdapterRegistry: duplicate adapter for route \"{route}\"");
            }
            state.order.push(route);
            state.adapters.insert(route, adapter.clone());
        }
        let weak: Weak<RegistryInner> = Arc::downgrade(&self.inner);
        let sink: AdapterSink = Arc::new(move |event| {
            let Some(inner) = weak.upgrade() else { return };
            let subscribers = inner.state.lock().subscribers.clone();
            for subscriber in subscribers {
                subscriber(route, event.clone());
            }
        });
        adapter.set_event_sink(sink);
    }

    pub fn get(&self, route: RouteId) -> Option<Arc<dyn RouteAdapter>> {
        self.inner.state.lock().adapters.get(&route).cloned()
    }

    /// All registered adapters, in registration order.
    pub fn all(&self) -> Vec<Arc<dyn RouteAdapter>> {
        let state = self.inner.state.lock();
        state.order.iter().filter_map(|route| state.adapters.get(route).cloned()).collect()
    }

    pub(crate) fn subscribe_events(&self, subscriber: RegistryEventSink) {
        self.inner.state.lock().subscribers.push(subscriber);
    }
}

/// Synthetic capability record for an adapter that failed to report.
pub(crate) fn error_capabilities(route: RouteId, detail: &str) -> RouteCapabilities {
    RouteCapabilities {
        route,
        state: RouteState::Error,
        state_detail: Some(format!("capabilities() failed: {detail}")),
        playback: cadence_protocol::PlaybackCapabilities {
            engine: PlaybackEngine::None,
            can_play: false,
            can_pause: false,
            can_seek: false,
            can_next_previous: false,
            gapless: Tri::Unknown,
            exclusive_output: Tri::Unknown,
        },
        audio: cadence_protocol::AudioCapabilities {
            pcm_access: Tri::Unknown,
            eq: Tri::Unknown,
            replay_gain: Tri::Unknown,
            quality_ceiling: None,
        },
        visuals: cadence_protocol::VisualsCapabilities { kind: VisualsKind::Ambient },
        can_sign_out: false,
        account_id: None,
        signing_in: false,
        ad_playing: false,
        notes: vec!["This route could not report capabilities.".into()],
    }
}
