//! `cadence-settings.json`: one JSON object, one top-level key per service, shared with the
//! Electron app. Keys this build does not know are kept.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use serde_json::{Map, Value};

pub const SETTINGS_FILE: &str = "cadence-settings.json";

pub struct SettingsStore {
    path: PathBuf,
    /// The document as last read or written here.
    document: Mutex<Option<Map<String, Value>>>,
}

impl SettingsStore {
    /// The store for a data directory. Reads nothing yet.
    pub fn new(data_dir: &Path) -> Self {
        Self::at(data_dir.join(SETTINGS_FILE))
    }

    /// A store in another file with the same format.
    pub fn at(path: PathBuf) -> Self {
        Self { path, document: Mutex::new(None) }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// One service's section; `None` when missing. An unreadable file counts as empty.
    pub fn load_section(&self, key: &str) -> Option<Value> {
        let mut document = self.document.lock();
        document.get_or_insert_with(|| read(&self.path)).get(key).filter(|v| !v.is_null()).cloned()
    }

    /// Replace one section and write the file. Blocks on disk: never call it on the UI thread.
    pub fn save_section(&self, key: &str, value: Value) -> io::Result<()> {
        let mut document = self.document.lock();
        let map = document.get_or_insert_with(|| read(&self.path));
        if map.get(key) == Some(&value) {
            return Ok(());
        }
        let previous = map.insert(key.to_owned(), value);
        let result = serde_json::to_vec(map).map_err(io::Error::from).and_then(|bytes| write_atomic(&self.path, &bytes));
        if result.is_err() {
            match previous {
                Some(old) => {
                    map.insert(key.to_owned(), old);
                }
                None => {
                    map.remove(key);
                }
            }
        }
        result
    }
}

fn read(path: &Path) -> Map<String, Value> {
    match fs::read(path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()) {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

/// Write beside the target and rename over it, so a crash leaves the old file or the new one.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("json.tmp-{}", std::process::id()));
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keeps_sections_it_does_not_own() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(SETTINGS_FILE), r#"{"other":{"a":1}}"#).unwrap();
        let store = SettingsStore::new(dir.path());
        assert_eq!(store.load_section("playback"), None);
        store.save_section("playback", json!({"version": 1})).unwrap();
        let again = SettingsStore::new(dir.path());
        assert_eq!(again.load_section("other"), Some(json!({"a": 1})));
        assert_eq!(again.load_section("playback"), Some(json!({"version": 1})));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1, "no temporary file left behind");
    }

    #[test]
    fn a_corrupt_file_counts_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(SETTINGS_FILE), "{oops").unwrap();
        let store = SettingsStore::new(dir.path());
        assert_eq!(store.load_section("playback"), None);
        store.save_section("playback", json!(1)).unwrap();
        assert_eq!(SettingsStore::new(dir.path()).load_section("playback"), Some(json!(1)));
    }
}
