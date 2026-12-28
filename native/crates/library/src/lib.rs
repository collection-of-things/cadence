mod db;
mod scanner;

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Weak, mpsc};
use std::time::{Duration, Instant};

use cadence_protocol::{CadenceError, LibraryAlbum, LibraryArtist, LibraryCounts, LibraryQuery, Result, ScanPhase, ScanProgress, TrackRef};
use cadence_settings::SettingsStore;
use notify::event::{ModifyKind, RenameMode};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use parking_lot::Mutex;
use serde_json::{Value, json};

use db::{LibraryDb, TrackRecord};
use scanner::{Scanner, is_audio_path, mtime_ms, path_to_string, read_lyrics_file, sidecar_lyrics_path};

type ProgressListener = Arc<dyn Fn(ScanProgress) + Send + Sync>;

pub struct LibraryDeps {
    pub data_dir: PathBuf,
    pub store: Arc<SettingsStore>,
    pub runtime: tokio::runtime::Handle,
}

pub struct Library {
    db: Arc<LibraryDb>,
    scanner: Scanner,
    store: Arc<SettingsStore>,
    runtime: tokio::runtime::Handle,
    thumbnail_dir: PathBuf,
    me: Weak<Library>,
    listeners: Mutex<Vec<ProgressListener>>,
    watcher: Mutex<Option<WatcherState>>,
    scan_lock: Mutex<()>,
    scan_backlog: AtomicUsize,
    pending_full_scan: AtomicBool,
    started: AtomicBool,
}

struct WatcherState {
    _watcher: RecommendedWatcher,
    stop: Arc<AtomicBool>,
}

#[derive(Clone, Copy)]
enum FsChange {
    Upsert,
    Remove,
}

const SCAN_CONCURRENCY: usize = 4;
const SCAN_BATCH_SIZE: usize = 25;
const MAX_SCAN_BACKLOG: usize = 4;
const WATCH_DEBOUNCE: Duration = Duration::from_millis(400);
const WATCH_CHANNEL_CAPACITY: usize = 256;

impl Library {
    pub fn open(deps: LibraryDeps) -> Result<Arc<Self>> {
        std::fs::create_dir_all(&deps.data_dir).map_err(|e| CadenceError::new(format!("Could not create the library directory: {e}")))?;
        let thumbnail_dir = deps.data_dir.join("thumbnails");
        std::fs::create_dir_all(&thumbnail_dir).map_err(|e| CadenceError::new(format!("Could not create the artwork directory: {e}")))?;
        let db = Arc::new(LibraryDb::open(&deps.data_dir.join("library.db"))?);
        Ok(Arc::new_cyclic(|me| Self {
            db,
            scanner: Scanner::new(thumbnail_dir.clone()),
            store: deps.store,
            runtime: deps.runtime,
            thumbnail_dir,
            me: me.clone(),
            listeners: Mutex::new(Vec::new()),
            watcher: Mutex::new(None),
            scan_lock: Mutex::new(()),
            scan_backlog: AtomicUsize::new(0),
            pending_full_scan: AtomicBool::new(false),
            started: AtomicBool::new(false),
        }))
    }

    pub fn start(&self) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        self.restart_watcher();
        let roots = self.roots();
        if !roots.is_empty() {
            self.queue_scan(roots);
        }
    }

    pub async fn tracks(&self, q: LibraryQuery) -> Result<Vec<Arc<TrackRef>>> {
        let db = self.db.clone();
        self.run_query(move || db.tracks(&q).map(|tracks| tracks.into_iter().map(Arc::new).collect())).await
    }

    pub async fn albums(&self, q: LibraryQuery) -> Result<Vec<Arc<LibraryAlbum>>> {
        let db = self.db.clone();
        self.run_query(move || db.albums(&q).map(|albums| albums.into_iter().map(Arc::new).collect())).await
    }

    pub async fn artists(&self, q: LibraryQuery) -> Result<Vec<LibraryArtist>> {
        let db = self.db.clone();
        self.run_query(move || db.artists(&q)).await
    }

    pub async fn track(&self, id: &str) -> Result<Option<Arc<TrackRef>>> {
        let db = self.db.clone();
        let id = id.to_string();
        self.run_query(move || db.track(&id).map(|track| track.map(Arc::new))).await
    }

    pub async fn counts(&self) -> Result<LibraryCounts> {
        let db = self.db.clone();
        self.run_query(move || db.counts()).await
    }

    pub fn roots(&self) -> Vec<PathBuf> {
        let Some(section) = self.store.load_section("library") else { return Vec::new() };
        let Some(roots) = section.get("roots").and_then(Value::as_array) else { return Vec::new() };
        roots.iter().filter_map(Value::as_str).map(PathBuf::from).collect()
    }

    pub async fn add_roots(&self, paths: Vec<PathBuf>) -> Result<()> {
        let library = self.me();
        self.runtime
            .spawn_blocking(move || {
                let mut merged = library.roots().into_iter().map(|p| path_to_string(&p)).collect::<Vec<_>>();
                let mut added = Vec::new();
                for path in paths {
                    let root = path_to_string(&path);
                    if !root.is_empty() && !merged.contains(&root) {
                        merged.push(root.clone());
                        added.push(PathBuf::from(root));
                    }
                }
                save_roots(&library.store, &merged)?;
                library.restart_watcher();
                if !added.is_empty() {
                    library.queue_scan(added);
                }
                Ok(())
            })
            .await
            .map_err(join_error)?
    }

    pub async fn remove_roots(&self, paths: Vec<PathBuf>) -> Result<()> {
        let library = self.me();
        self.runtime
            .spawn_blocking(move || {
                let remove = paths.iter().map(|p| path_to_string(p)).collect::<HashSet<_>>();
                let remaining = library.roots().into_iter().map(|p| path_to_string(&p)).filter(|p| !remove.contains(p)).collect::<Vec<_>>();
                save_roots(&library.store, &remaining)?;
                for indexed in library.db.file_stamps()?.into_keys() {
                    if remove.iter().any(|root| path_under_root(&indexed, Path::new(root))) {
                        library.db.delete_by_path(&indexed)?;
                    }
                }
                library.restart_watcher();
                Ok(())
            })
            .await
            .map_err(join_error)?
    }

    pub async fn rescan(&self) -> Result<()> {
        self.scan_paths(self.roots()).await
    }

    pub async fn import_lyrics(&self, track_id: &str, file: &Path) -> Result<Arc<TrackRef>> {
        let db = self.db.clone();
        let track_id = track_id.to_string();
        let file = file.to_path_buf();
        self.runtime
            .spawn_blocking(move || {
                if db.track(&track_id)?.is_none() {
                    return Err(CadenceError::new("Track not in library"));
                }
                let Some(lyrics) = read_lyrics_file(&file) else {
                    return Err(CadenceError::new("That file has no lyrics in it"));
                };
                db.set_lyrics_override(&track_id, &lyrics)?;
                db.track(&track_id)?.map(Arc::new).ok_or_else(|| CadenceError::new("Track not in library"))
            })
            .await
            .map_err(join_error)?
    }

    pub async fn set_lyrics_offset(&self, track_id: &str, offset_ms: f64) -> Result<Arc<TrackRef>> {
        let db = self.db.clone();
        let track_id = track_id.to_string();
        self.runtime
            .spawn_blocking(move || {
                if db.track(&track_id)?.is_none() {
                    return Err(CadenceError::new("Track not in library"));
                }
                db.set_lyrics_offset(&track_id, offset_ms)?;
                db.track(&track_id)?.map(Arc::new).ok_or_else(|| CadenceError::new("Track not in library"))
            })
            .await
            .map_err(join_error)?
    }

    pub fn media_file(&self, track_id: &str) -> Option<PathBuf> {
        self.db.media_path(track_id).ok().flatten().map(PathBuf::from)
    }

    pub fn artwork_file(&self, track_id: &str) -> Option<PathBuf> {
        let stored = self.db.artwork_path(track_id).ok().flatten()?;
        let candidate = normalize_absolute(Path::new(&stored));
        let root = normalize_absolute(&self.thumbnail_dir);
        if !candidate.starts_with(&root) {
            return None;
        }
        let canonical_root = std::fs::canonicalize(&root).ok()?;
        let canonical_candidate = std::fs::canonicalize(&candidate).ok()?;
        canonical_candidate.starts_with(&canonical_root).then_some(candidate)
    }

    pub fn subscribe(&self, f: ProgressListener) {
        self.listeners.lock().push(f);
    }

    fn me(&self) -> Arc<Library> {
        self.me.upgrade().unwrap_or_else(|| unreachable!("Library methods are only reachable while the Arc is alive"))
    }

    async fn run_query<T: Send + 'static>(&self, f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
        self.runtime.spawn_blocking(f).await.map_err(join_error)?
    }

    fn queue_scan(&self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let depth = self.scan_backlog.fetch_add(1, Ordering::SeqCst) + 1;
        if depth > MAX_SCAN_BACKLOG {
            self.scan_backlog.fetch_sub(1, Ordering::SeqCst);
            self.pending_full_scan.store(true, Ordering::SeqCst);
            return;
        }
        let Some(library) = self.me.upgrade() else { return };
        self.runtime.spawn(async move {
            let _ = library.scan_paths(paths).await;
            library.scan_backlog.fetch_sub(1, Ordering::SeqCst);
        });
    }

    async fn scan_paths(&self, paths: Vec<PathBuf>) -> Result<()> {
        let library = self.me();
        self.runtime.spawn_blocking(move || library.scan_paths_blocking(paths)).await.map_err(join_error)?
    }

    fn scan_paths_blocking(&self, mut paths: Vec<PathBuf>) -> Result<()> {
        let _scan = self.scan_lock.lock();
        loop {
            self.run_scan(&paths)?;
            if self.pending_full_scan.swap(false, Ordering::SeqCst) {
                let roots = self.roots();
                if !roots.is_empty() {
                    paths = roots;
                    continue;
                }
            }
            break;
        }
        Ok(())
    }

    fn run_scan(&self, paths: &[PathBuf]) -> Result<()> {
        let mut files = Vec::new();
        for root in paths {
            files.extend(self.scanner.walk_audio_files(root));
        }
        let total = u32::try_from(files.len()).unwrap_or(u32::MAX);
        self.emit_progress(ScanProgress { phase: ScanPhase::Scanning, scanned: 0, total: Some(total), current_path: None });
        // Read once: a question per file took most of a launch's scan.
        let stamps = self.db.file_stamps()?;
        let mut seen = HashSet::with_capacity(files.len());
        let mut scanned = 0u32;
        let mut last_emit = Instant::now();
        for batch in files.chunks(SCAN_BATCH_SIZE) {
            let mut work = Vec::new();
            for (index, file) in batch.iter().enumerate() {
                let path = path_to_string(file);
                let stamp = stamps.get(&path);
                // A folder inside another one was walked twice.
                if !seen.insert(path) {
                    continue;
                }
                if is_unchanged(file, stamp) {
                    self.sync_sidecar_lyrics(file)?;
                } else {
                    work.push((index, file.clone()));
                }
            }
            let parsed = self.scan_files_parallel(work)?;
            let records = parsed.into_iter().filter_map(|(_, rec)| rec).collect::<Vec<_>>();
            self.db.upsert_tracks(&records)?;
            scanned = scanned.saturating_add(u32::try_from(batch.len()).unwrap_or(u32::MAX));
            if batch.len() == SCAN_BATCH_SIZE && last_emit.elapsed() >= Duration::from_millis(100) {
                last_emit = Instant::now();
                self.emit_progress(ScanProgress {
                    phase: ScanPhase::Scanning,
                    scanned,
                    total: Some(total),
                    current_path: batch.last().map(|p| path_to_string(p)),
                });
            }
        }
        if !paths.is_empty() {
            for path in stamps.keys() {
                if !seen.contains(path) && paths.iter().any(|root| path_under_root(path, root)) {
                    self.db.delete_by_path(path)?;
                }
            }
        }
        let phase = if self.watcher.lock().is_some() { ScanPhase::Watching } else { ScanPhase::Idle };
        self.emit_progress(ScanProgress { phase, scanned, total: Some(total), current_path: None });
        Ok(())
    }

    fn scan_files_parallel(&self, items: Vec<(usize, PathBuf)>) -> Result<Vec<(usize, Option<TrackRecord>)>> {
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let worker_count = items.len().min(SCAN_CONCURRENCY);
        let mut buckets = (0..worker_count).map(|_| Vec::new()).collect::<Vec<Vec<(usize, PathBuf)>>>();
        for (position, item) in items.into_iter().enumerate() {
            buckets[position % worker_count].push(item);
        }
        let scanner = &self.scanner;
        std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(worker_count);
            for bucket in buckets {
                handles.push(
                    scope.spawn(move || bucket.into_iter().map(|(index, path)| (index, scanner.scan_file(&path))).collect::<Vec<_>>()),
                );
            }
            let mut out = Vec::new();
            let mut worker_failed = false;
            for handle in handles {
                match handle.join() {
                    Ok(mut part) => out.append(&mut part),
                    Err(_) => worker_failed = true,
                }
            }
            if worker_failed {
                return Err(CadenceError::new("A metadata worker stopped unexpectedly"));
            }
            out.sort_by_key(|(index, _)| *index);
            Ok(out)
        })
    }

    fn sync_sidecar_lyrics(&self, audio_path: &Path) -> Result<()> {
        let Some(lyrics) = read_lyrics_file(&sidecar_lyrics_path(audio_path)) else { return Ok(()) };
        let path = path_to_string(audio_path);
        if let Some(stored) = self.db.scanned_lyrics(&path)?
            && stored.as_deref() != Some(lyrics.as_str())
        {
            self.db.set_scanned_lyrics(&path, &lyrics)?;
        }
        Ok(())
    }

    fn restart_watcher(&self) {
        if let Some(old) = self.watcher.lock().take() {
            old.stop.store(true, Ordering::SeqCst);
        }
        let roots = self.roots();
        if roots.is_empty() {
            return;
        }
        let Some(library) = self.me.upgrade() else { return };
        if let Some(state) = start_watcher(&library, &roots) {
            *self.watcher.lock() = Some(state);
            self.emit_progress(ScanProgress { phase: ScanPhase::Watching, scanned: 0, total: None, current_path: None });
        }
    }

    fn handle_fs_change(&self, path: PathBuf, change: FsChange) {
        if is_audio_path(&path) {
            match change {
                FsChange::Upsert => self.queue_scan(vec![path]),
                FsChange::Remove => {
                    let _ = self.db.delete_by_path(&path_to_string(&path));
                }
            }
        } else if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("lrc")) && matches!(change, FsChange::Upsert) {
            for audio_ext in scanner::AUDIO_EXTENSIONS {
                let audio_path = replace_extension(&path, audio_ext.trim_start_matches('.'));
                if audio_path.exists() {
                    let _ = self.sync_sidecar_lyrics(&audio_path);
                }
            }
        }
    }

    fn emit_progress(&self, progress: ScanProgress) {
        let listeners = self.listeners.lock().clone();
        for listener in listeners {
            listener(progress.clone());
        }
    }
}

fn is_unchanged(path: &Path, stamp: Option<&(i64, i64)>) -> bool {
    let Some(stamp) = stamp else { return false };
    std::fs::metadata(path).is_ok_and(|st| st.is_file() && *stamp == (mtime_ms(&st), st.len() as i64))
}

fn start_watcher(library: &Arc<Library>, roots: &[PathBuf]) -> Option<WatcherState> {
    let (tx, rx) = mpsc::sync_channel::<notify::Result<Event>>(WATCH_CHANNEL_CAPACITY);
    let overflow = Arc::new(AtomicBool::new(false));
    let overflow_in_callback = overflow.clone();
    let mut watcher = notify::recommended_watcher(move |event| {
        if tx.try_send(event).is_err() {
            overflow_in_callback.store(true, Ordering::SeqCst);
        }
    })
    .ok()?;
    let mut watched = false;
    for root in roots {
        watched |= watcher.watch(root, RecursiveMode::Recursive).is_ok();
    }
    if !watched {
        return None;
    }
    let stop = Arc::new(AtomicBool::new(false));
    let stop_in_thread = stop.clone();
    let overflow_in_thread = overflow.clone();
    let weak = Arc::downgrade(library);
    std::thread::spawn(move || watcher_debounce_loop(rx, weak, stop_in_thread, overflow_in_thread));
    Some(WatcherState { _watcher: watcher, stop })
}

fn watcher_debounce_loop(rx: mpsc::Receiver<notify::Result<Event>>, weak: Weak<Library>, stop: Arc<AtomicBool>, overflow: Arc<AtomicBool>) {
    let mut pending: HashMap<PathBuf, (FsChange, Instant)> = HashMap::new();
    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        if overflow.swap(false, Ordering::SeqCst)
            && let Some(library) = weak.upgrade()
        {
            library.queue_scan(library.roots());
        }
        let timeout = pending.values().map(|(_, at)| (*at + WATCH_DEBOUNCE).saturating_duration_since(Instant::now())).min();
        let incoming = match timeout {
            None => match rx.recv() {
                Ok(event) => Some(event),
                Err(_) => break,
            },
            Some(wait) => match rx.recv_timeout(wait) {
                Ok(event) => Some(event),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            },
        };
        if let Some(event) = incoming {
            enqueue_fs_event(event, &mut pending, &overflow);
        }
        if overflow.swap(false, Ordering::SeqCst)
            && let Some(library) = weak.upgrade()
        {
            library.queue_scan(library.roots());
        }
        let now = Instant::now();
        let due = pending
            .iter()
            .filter(|(_, (_, at))| now.duration_since(*at) >= WATCH_DEBOUNCE)
            .map(|(path, _)| path.clone())
            .collect::<Vec<_>>();
        for path in due {
            if let Some((change, _)) = pending.remove(&path)
                && let Some(library) = weak.upgrade()
            {
                library.handle_fs_change(path, change);
            }
        }
    }
}

fn enqueue_fs_event(event: notify::Result<Event>, pending: &mut HashMap<PathBuf, (FsChange, Instant)>, overflow: &Arc<AtomicBool>) {
    let Ok(event) = event else {
        overflow.store(true, Ordering::SeqCst);
        return;
    };
    let change = match event.kind {
        EventKind::Remove(_) => Some(FsChange::Remove),
        EventKind::Modify(ModifyKind::Name(RenameMode::From)) => Some(FsChange::Remove),
        EventKind::Access(_) => None,
        EventKind::Other => {
            overflow.store(true, Ordering::SeqCst);
            None
        }
        _ => Some(FsChange::Upsert),
    };
    if let Some(change) = change {
        for path in event.paths {
            if is_audio_path(&path) || path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("lrc")) {
                pending.insert(path, (change, Instant::now()));
            }
        }
    }
}

fn replace_extension(path: &Path, extension: &str) -> PathBuf {
    let mut out = path.to_path_buf();
    out.set_extension(extension);
    out
}

fn path_under_root(path: &str, root: &Path) -> bool {
    let mut root_text = path_to_string(root);
    if !root_text.ends_with(std::path::MAIN_SEPARATOR) {
        root_text.push(std::path::MAIN_SEPARATOR);
    }
    path.starts_with(&root_text)
}

fn save_roots(store: &SettingsStore, roots: &[String]) -> Result<()> {
    store
        .save_section("library", json!({ "roots": roots }))
        .map_err(|e| CadenceError::new(format!("Could not save the library settings: {e}")))
}

fn normalize_absolute(path: &Path) -> PathBuf {
    let mut out = if path.is_absolute() { PathBuf::new() } else { std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")) };
    for component in path.components() {
        match component {
            Component::RootDir => out.push(Path::new(&std::path::MAIN_SEPARATOR.to_string())),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(part) => out.push(part),
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
        }
    }
    out
}

pub(crate) fn artwork_url_for_path(path: &str) -> String {
    format!("cadence-art://artwork/{}", encode_uri_component_js(path))
}

fn encode_uri_component_js(input: &str) -> String {
    let mut out = String::new();
    for byte in input.as_bytes() {
        let keep = matches!(byte, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')');
        if keep {
            out.push(*byte as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn join_error(error: tokio::task::JoinError) -> CadenceError {
    CadenceError::new(format!("A library worker stopped unexpectedly: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_uri_component_matches_javascript() {
        assert_eq!(encode_uri_component_js("/a b/é:?'()!~*"), "%2Fa%20b%2F%C3%A9%3A%3F'()!~*");
        assert_eq!(artwork_url_for_path("/art/a b.png"), "cadence-art://artwork/%2Fart%2Fa%20b.png");
    }

    #[test]
    fn root_matching_requires_a_separator_boundary() {
        assert!(path_under_root("/music/a/file.flac", Path::new("/music/a")));
        assert!(!path_under_root("/music/ab/file.flac", Path::new("/music/a")));
    }
}
