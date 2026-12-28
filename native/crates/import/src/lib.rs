//! Brings over what the Electron app's window remembered: favourites, pins, recent albums,
//! preferences and search history. Everything else in the profile is shared as it is.
//!
//! Chromium keeps `localStorage` in a LevelDB directory. The original is only ever read, through
//! a copy, so this works while the Electron app is open and can never damage its profile.

use std::collections::HashMap;
use std::error::Error;
use std::fs;
use std::path::Path;

use cadence_settings::SettingsStore;
use rusty_leveldb::{DB, LdbIterator, Options};
use serde_json::Value;

/// Where the packaged and built app's window lives. A development window has an address of its own.
const ORIGIN: &str = "cadence-app://ui";

/// Each `localStorage` key and the section of `cadence-ui.json` that replaces it.
const SECTIONS: [(&str, &str); 4] = [
    ("cadence.collection.v1", "collection"),
    ("cadence.prefs.v1", "prefs"),
    ("cadence.sidebar-open.v1", "sidebarOpen"),
    ("cadence.search-recents.v1", "searchRecents"),
];

/// Fill `cadence-ui.json` from the Electron window's storage, once: it does nothing when the file
/// exists or the profile has no such storage. Blocks on disk; call it before the window opens.
pub fn run_once(profile: &Path) {
    let target = profile.join("cadence-ui.json");
    let source = profile.join("Local Storage").join("leveldb");
    if target.exists() || !source.is_dir() {
        return;
    }
    let storage = match read_local_storage(&source) {
        Ok(storage) => storage,
        Err(e) => return log::warn!("could not read the previous app's favourites: {e}"),
    };
    let store = SettingsStore::at(target);
    for (section, value) in sections(&storage) {
        if let Err(e) = store.save_section(section, value) {
            log::warn!("could not bring over {section}: {e}");
        }
    }
}

type Origins = HashMap<String, HashMap<String, String>>;

/// The values worth keeping, from the app's own origin or else the one that has favourites.
fn sections(storage: &Origins) -> Vec<(&'static str, Value)> {
    let (collection, _) = SECTIONS[0];
    let origin = storage.get(ORIGIN).filter(|o| o.contains_key(collection));
    let Some(origin) = origin.or_else(|| storage.values().find(|o| o.contains_key(collection))).or_else(|| storage.get(ORIGIN)) else {
        return Vec::new();
    };
    let value = |key: &str| origin.get(key).and_then(|text| serde_json::from_str(text).ok());
    SECTIONS.iter().filter_map(|&(key, section)| Some((section, value(key)?))).collect()
}

fn read_local_storage(source: &Path) -> Result<Origins, Box<dyn Error>> {
    let copy = tempfile::tempdir()?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        // The lock belongs to the running app; the copy gets its own.
        if entry.file_type()?.is_file() && entry.file_name() != "LOCK" {
            fs::copy(entry.path(), copy.path().join(entry.file_name()))?;
        }
    }
    let mut db = DB::open(copy.path(), Options { create_if_missing: false, ..Options::default() })?;
    let mut storage = Origins::new();
    let mut entries = db.new_iter()?;
    while let Some((key, value)) = entries.next() {
        if let Some((origin, key)) = parse_key(&key)
            && let Some(value) = decode(&value)
        {
            storage.entry(origin).or_default().insert(key, value);
        }
    }
    drop(entries);
    db.close()?;
    Ok(storage)
}

/// `_<origin>\0<key>`. Other records are Chromium's own bookkeeping.
fn parse_key(key: &[u8]) -> Option<(String, String)> {
    let key = key.strip_prefix(b"_")?;
    let split = key.iter().position(|&b| b == 0)?;
    Some((std::str::from_utf8(&key[..split]).ok()?.to_owned(), decode(&key[split + 1..])?))
}

/// Chromium marks each string: 1 for Latin-1 bytes, 0 for little-endian UTF-16.
fn decode(bytes: &[u8]) -> Option<String> {
    match bytes.split_first()? {
        (1, latin1) => Some(latin1.iter().map(|&b| char::from(b)).collect()),
        (0, utf16) => {
            let (units, rest) = utf16.as_chunks::<2>();
            let text = String::from_utf16(&units.iter().map(|&u| u16::from_le_bytes(u)).collect::<Vec<_>>()).ok()?;
            rest.is_empty().then_some(text)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// Profiles written by Electron 45's own `localStorage`, for `cadence-app://ui`.
    fn profile(fixture: &str) -> tempfile::TempDir {
        let profile = tempfile::tempdir().unwrap();
        let storage = profile.path().join("Local Storage/leveldb");
        fs::create_dir_all(&storage).unwrap();
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(fixture);
        for file in fs::read_dir(fixture).unwrap() {
            let file = file.unwrap();
            fs::copy(file.path(), storage.join(file.file_name())).unwrap();
        }
        profile
    }

    fn imported(profile: &Path) -> impl Fn(&str) -> Option<Value> {
        let store = SettingsStore::at(profile.join("cadence-ui.json"));
        move |section| store.load_section(section)
    }

    #[test]
    fn reads_a_profile_that_was_never_compacted() {
        let profile = profile("fresh");
        run_once(profile.path());
        let collection = imported(profile.path())("collection").unwrap();
        assert_eq!(collection["favorites"][0]["id"], "local:39", "the last write wins");
        assert_eq!(collection["favorites"][0]["title"], "Jóga");
        assert_eq!(collection["recent"][0], "Homogenic\0Björk");
    }

    #[test]
    fn reads_a_compacted_profile_with_text_beyond_latin_1() {
        let profile = profile("compacted");
        run_once(profile.path());
        let section = imported(profile.path());
        assert_eq!(section("collection").unwrap()["favorites"][0]["title"], "夜に駆ける");
        assert_eq!(section("prefs").unwrap()["skipSeconds"], 15);
        assert_eq!(section("sidebarOpen").unwrap(), false);
        assert_eq!(section("searchRecents").unwrap(), serde_json::json!([]));
    }

    #[test]
    fn leaves_the_old_profile_and_an_existing_file_alone() {
        let profile = profile("compacted");
        let storage = profile.path().join("Local Storage/leveldb");
        let names = || {
            let mut names: Vec<_> =
                fs::read_dir(&storage).unwrap().map(|f| f.unwrap()).map(|f| (f.file_name(), f.metadata().unwrap().len())).collect();
            names.sort();
            names
        };
        let before = names();
        fs::write(profile.path().join("cadence-ui.json"), r#"{"sidebarOpen":true}"#).unwrap();
        run_once(profile.path());
        assert_eq!(imported(profile.path())("sidebarOpen").unwrap(), true);
        fs::remove_file(profile.path().join("cadence-ui.json")).unwrap();
        run_once(profile.path());
        assert_eq!(imported(profile.path())("sidebarOpen").unwrap(), false);
        assert_eq!(names(), before);
    }

    #[test]
    fn damage_or_no_profile_means_starting_empty() {
        let empty = tempfile::tempdir().unwrap();
        run_once(empty.path());
        assert!(!empty.path().join("cadence-ui.json").exists());

        let damaged = profile("compacted");
        for file in fs::read_dir(damaged.path().join("Local Storage/leveldb")).unwrap() {
            fs::write(file.unwrap().path(), b"not a database").unwrap();
        }
        run_once(damaged.path());
        assert!(!damaged.path().join("cadence-ui.json").exists());
    }

    #[test]
    fn a_development_window_counts_when_the_built_one_has_no_favourites() {
        let origin = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect::<HashMap<_, _>>();
        let mut storage = Origins::from([
            (ORIGIN.to_owned(), origin(&[("cadence.sidebar-open.v1", "false")])),
            ("http://localhost:5173".to_owned(), origin(&[("cadence.collection.v1", r#"{"pins":[]}"#)])),
        ]);
        assert_eq!(sections(&storage)[0].0, "collection");
        storage.remove("http://localhost:5173");
        assert_eq!(sections(&storage), [("sidebarOpen", Value::Bool(false))]);
    }
}
