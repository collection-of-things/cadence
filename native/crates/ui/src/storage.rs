//! What the UI itself remembers between launches, in `cadence-ui.json` beside the settings.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cadence_protocol::Backend;
use cadence_settings::SettingsStore;
use parking_lot::Mutex;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// Reads at startup; writes happen on the backend's runtime. Without a file (mock runs and
/// tests) nothing is kept.
#[derive(Clone, Default)]
pub struct Storage(Option<Arc<File>>);

struct File {
    dir: PathBuf,
    store: SettingsStore,
    /// Values not written yet. Writers take from here, so the newest value always lands last.
    pending: Mutex<BTreeMap<&'static str, Value>>,
    writing: Mutex<()>,
}

impl File {
    fn write_pending(&self) {
        let _writing = self.writing.lock();
        while let Some((key, value)) = { self.pending.lock().pop_first() } {
            if let Err(e) = self.store.save_section(key, value) {
                log::warn!("could not save {key}: {e}");
            }
        }
    }
}

impl Storage {
    pub fn in_memory() -> Self {
        Self(None)
    }

    pub fn in_dir(data_dir: &Path) -> Self {
        let store = SettingsStore::at(data_dir.join("cadence-ui.json"));
        Self(Some(Arc::new(File { dir: data_dir.to_path_buf(), store, pending: Mutex::default(), writing: Mutex::default() })))
    }

    pub fn data_dir(&self) -> Option<&Path> {
        self.0.as_ref().map(|f| f.dir.as_path())
    }

    /// The stored value, or the default when it is missing or malformed.
    pub fn load<T: Default + DeserializeOwned>(&self, key: &str) -> T {
        let stored = self.0.as_ref().and_then(|f| f.store.load_section(key));
        stored.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }

    pub fn save(&self, backend: &dyn Backend, key: &'static str, value: &impl Serialize) {
        let Some(file) = self.0.clone() else { return };
        match serde_json::to_value(value) {
            Ok(value) => {
                file.pending.lock().insert(key, value);
                backend.spawn(Box::pin(async move { file.write_pending() }));
            }
            Err(e) => log::warn!("could not save {key}: {e}"),
        }
    }

    /// Finish every write now. For quitting.
    pub fn flush(&self) {
        if let Some(file) = &self.0 {
            file.write_pending();
        }
    }
}
