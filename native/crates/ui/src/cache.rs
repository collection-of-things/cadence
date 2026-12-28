//! Unified in-memory and bounded on-disk cache for streaming catalog pages, plus in-flight
//! request joining and account-scoped invalidation.
//!
//! All disk I/O runs on a single parked background worker thread fed by a bounded channel — the UI
//! thread never blocks on disk, and idle CPU is zero. Every cache entry is scoped to
//! `(route, account_bucket, scope)` so signing out or switching accounts immediately removes the
//! previous account's data from memory and disk. No cookies, tokens, or credentials are ever
//! written here.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::time::Duration;

use cadence_protocol::{
    CadenceError, CatalogArtist, CatalogCollection, CatalogContainer, CatalogPage, CatalogRequest, ContainerKind, PlatformId, RouteId,
    RouteState, now_ms,
};
use serde::{Deserialize, Serialize};

use crate::{Ui, UiHandle};

/// On-disk schema version. Anything older or unrecognized is ignored and rebuilt.
const CACHE_VERSION: u32 = 1;
/// Memory bounds for decoded `CatalogPage` entries.
const MEM_MAX_ENTRIES: usize = 64;
const MEM_MAX_BYTES: usize = 16 * 1024 * 1024;
/// Disk bounds for catalog JSON files (artwork has its own 48 MB cap; total cache <= 64 MB).
pub const CATALOG_DISK_CAP: u64 = 16 * 1024 * 1024;
const DISK_MAX_ENTRIES: usize = 256;
const MAX_SINGLE_ENTRY_DISK_BYTES: u64 = 2 * 1024 * 1024;
/// At most this many bytes are eagerly preloaded into RAM at startup.
const STARTUP_PRELOAD_BYTES: u64 = 4 * 1024 * 1024;
const STARTUP_PRELOAD_RECENTS: usize = 8;
/// First page size when opening a streaming album or playlist.
pub const DETAIL_FIRST_PAGE: u32 = 25;
/// Subsequent page size when streaming the rest of a long album or playlist.
pub const DETAIL_NEXT_PAGE: u32 = 300;
/// Cap concurrent background prefetches so hover/scroll never floods providers.
const MAX_CONCURRENT_PREFETCHES: usize = 1;
/// Pointer dwell before hover prefetch starts (avoids firing while sweeping across cards).
const HOVER_DWELL_SECONDS: f64 = 0.08;
/// Bounded queue for the background disk worker.
const DISK_QUEUE_CAP: usize = 64;

/// What kind of catalog page an entry holds, which decides how long it stays fresh.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CacheKind {
    Home,
    Browse,
    Radio,
    Library,
    Playlist,
    Album,
    Artist,
}

impl CacheKind {
    /// Age below which a cached page is served without a background refresh.
    pub fn fresh_ms(self) -> u64 {
        match self {
            Self::Library => 2 * 60 * 1000,
            Self::Home | Self::Browse | Self::Radio | Self::Playlist => 5 * 60 * 1000,
            Self::Artist => 6 * 60 * 60 * 1000,
            Self::Album => 24 * 60 * 60 * 1000,
        }
    }

    /// Maximum age a stale cached page may be shown while refreshing (or offline).
    pub fn max_stale_ms(self) -> u64 {
        match self {
            Self::Home | Self::Browse | Self::Radio | Self::Library | Self::Playlist => 7 * 24 * 60 * 60 * 1000,
            Self::Artist => 14 * 24 * 60 * 60 * 1000,
            Self::Album => 30 * 24 * 60 * 60 * 1000,
        }
    }
}

/// Priority of a catalog network fetch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchPriority {
    Foreground,
    Background,
    Prefetch,
}

/// Canonical cache address: one service, one account bucket, one logical page.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CacheKey {
    pub route: RouteId,
    pub bucket: String,
    pub scope: String,
}

impl CacheKey {
    pub fn new(route: RouteId, bucket: impl Into<String>, scope: impl Into<String>) -> Self {
        Self { route, bucket: bucket.into(), scope: scope.into() }
    }

    /// Canonical scope string for a catalog container detail page.
    pub fn detail_scope(container: &CatalogContainer) -> String {
        let prefix = match (container.is_library_item, container.kind) {
            (true, ContainerKind::Album) => "lib-album",
            (true, ContainerKind::Playlist) => "lib-playlist",
            (false, ContainerKind::Album) => "album",
            (false, ContainerKind::Playlist) => "playlist",
        };
        format!("detail:{prefix}:{}", container.id)
    }

    /// Build the paged catalog request for a container from `offset` with `limit`.
    pub fn container_request(container: &CatalogContainer, offset: Option<u32>, limit: Option<u32>) -> CatalogRequest {
        if container.is_library_item {
            CatalogRequest::LibraryDetail {
                collection: match container.kind {
                    ContainerKind::Album => CatalogCollection::Albums,
                    ContainerKind::Playlist => CatalogCollection::Playlists,
                },
                id: container.id.clone(),
                offset,
                limit,
            }
        } else {
            match container.kind {
                ContainerKind::Album => CatalogRequest::Album { id: container.id.clone(), offset, limit },
                ContainerKind::Playlist => CatalogRequest::Playlist { id: container.id.clone(), offset, limit },
            }
        }
    }

    fn file_stem(&self) -> String {
        let mut hash = 0xcbf29ce484222325u64;
        for part in [self.route.as_str(), "|", &self.bucket, "|", &self.scope] {
            for &byte in part.as_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x100000001b3);
            }
        }
        format!("{hash:016x}")
    }
}

/// One cached page in memory.
#[derive(Clone)]
pub struct CachedPage {
    pub page: Arc<CatalogPage>,
    pub kind: CacheKind,
    pub stored_at_ms: u64,
    pub last_used: u64,
    pub estimated_bytes: usize,
    /// Marked stale by a local mutation (e.g. Add to Library).
    pub dirty: bool,
}

impl CachedPage {
    pub fn is_fresh(&self, now: u64) -> bool {
        !self.dirty && now.saturating_sub(self.stored_at_ms) < self.kind.fresh_ms()
    }

    pub fn is_usable(&self, now: u64) -> bool {
        now.saturating_sub(self.stored_at_ms) <= self.kind.max_stale_ms()
    }
}

/// What a synchronous cache lookup returns.
pub enum CacheHit {
    /// Page is in memory and fresh (no network needed).
    Fresh(Arc<CatalogPage>),
    /// Page is in memory and usable, but should be refreshed quietly in the background.
    Stale(Arc<CatalogPage>),
    /// Page is indexed on disk and an async disk read has been started (or is already running).
    LoadingDisk,
    /// Not in memory or on disk.
    Miss,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DiskEntryMeta {
    key: CacheKey,
    kind: CacheKind,
    file: String,
    stored_at_ms: u64,
    last_used_ms: u64,
    bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DiskIndex {
    version: u32,
    entries: Vec<DiskEntryMeta>,
}

#[derive(Serialize, Deserialize)]
struct DiskPayload {
    version: u32,
    key: CacheKey,
    kind: CacheKind,
    stored_at_ms: u64,
    page: CatalogPage,
}

type FetchWaiter = Box<dyn FnOnce(&mut Ui, &mut rune::Tx, &Result<Arc<CatalogPage>, CadenceError>)>;

struct InflightCall {
    priority: FetchPriority,
    waiters: Vec<FetchWaiter>,
}

struct PendingHover {
    route: RouteId,
    scope: String,
    kind: CacheKind,
    request: CatalogRequest,
    armed: bool,
}

enum DiskJob {
    Preload { preferred_route: Option<RouteId>, preferred_buckets: HashMap<RouteId, String>, handle: UiHandle, generation: u64 },
    Read { key: CacheKey, meta: DiskEntryMeta, handle: UiHandle, generation: u64 },
    Write { key: CacheKey, kind: CacheKind, stored_at_ms: u64, page: Arc<CatalogPage>, handle: UiHandle, generation: u64 },
    PurgeRoute { route: RouteId, keep_bucket: Option<String> },
    RefreshUsage { handle: UiHandle },
    ClearAll { handle: UiHandle },
    Flush(SyncSender<()>),
}

struct DiskWorkerState {
    catalog_dir: PathBuf,
    artwork_dir: PathBuf,
    catalog_bytes: Arc<AtomicU64>,
    artwork_bytes: Arc<AtomicU64>,
}

impl DiskWorkerState {
    fn refresh_artwork_bytes(&self) {
        self.artwork_bytes.store(dir_bytes(&self.artwork_dir), Ordering::Relaxed);
    }
}

struct DiskHandle {
    tx: SyncSender<DiskJob>,
    catalog_bytes: Arc<AtomicU64>,
    artwork_bytes: Arc<AtomicU64>,
}

impl DiskHandle {
    fn spawn(data_dir: &Path) -> Self {
        let catalog_bytes = Arc::new(AtomicU64::new(0));
        let artwork_bytes = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::sync_channel::<DiskJob>(DISK_QUEUE_CAP);
        let state = DiskWorkerState {
            catalog_dir: data_dir.join("cache").join("catalog"),
            artwork_dir: data_dir.join("artwork"),
            catalog_bytes: catalog_bytes.clone(),
            artwork_bytes: artwork_bytes.clone(),
        };
        let _ = std::thread::Builder::new().name("cadence-cache-io".into()).spawn(move || disk_worker(rx, state));
        Self { tx, catalog_bytes, artwork_bytes }
    }

    fn total_bytes(&self) -> u64 {
        self.catalog_bytes.load(Ordering::Relaxed).saturating_add(self.artwork_bytes.load(Ordering::Relaxed))
    }

    fn send(&self, job: DiskJob) {
        let _ = self.tx.try_send(job);
    }

    /// Wait briefly for pending writes to land before quitting.
    fn flush(&self) {
        let (done_tx, done_rx) = mpsc::sync_channel(1);
        if self.tx.try_send(DiskJob::Flush(done_tx)).is_ok() {
            let _ = done_rx.recv_timeout(Duration::from_millis(500));
        }
    }
}

pub struct CatalogCache {
    mem: HashMap<CacheKey, CachedPage>,
    mem_bytes: usize,
    clock: u64,
    disk: Option<DiskHandle>,
    /// Keys known to exist on disk (not yet loaded into `mem`).
    disk_index: HashMap<CacheKey, DiskEntryMeta>,
    /// Keys currently being read from disk.
    disk_reading: HashSet<CacheKey>,
    /// True once the initial background index/preload finishes (or immediately if no disk).
    disk_ready: bool,
    /// In-flight network requests keyed by `(route, request_key)`.
    /// Auth transitions clear in-flight entries for `route` and bump `generation`.
    inflight: HashMap<(RouteId, String), InflightCall>,
    /// Last observed account bucket per route, so sign-out and account switches purge cleanly.
    seen_buckets: HashMap<RouteId, String>,
    /// Routes that have observed a completed signed-out response or an interactive sign-in.
    seen_signed_out_activity: HashSet<RouteId>,
    /// Monotonic counter bumped on sign-out, account switch, or Clear Cache.
    generation: u64,
    /// Optional hook to also clear in-memory artwork when Clear Cache runs.
    clear_art_hook: Option<fn(&mut Ui)>,
    /// Session start wall time: entries written before this launch revalidate once quietly.
    session_started_ms: u64,
    /// Pending hover target waiting for pointer dwell before firing a prefetch.
    pending_hover: Option<PendingHover>,
}

impl CatalogCache {
    pub fn new(data_dir: Option<&Path>) -> Self {
        let disk = data_dir.map(DiskHandle::spawn);
        let disk_ready = disk.is_none();
        Self {
            mem: HashMap::new(),
            mem_bytes: 0,
            clock: 0,
            disk,
            disk_index: HashMap::new(),
            disk_reading: HashSet::new(),
            disk_ready,
            inflight: HashMap::new(),
            seen_buckets: HashMap::new(),
            seen_signed_out_activity: HashSet::new(),
            generation: 0,
            clear_art_hook: None,
            session_started_ms: now_ms() as u64,
            pending_hover: None,
        }
    }

    pub fn set_clear_art_hook(&mut self, hook: fn(&mut Ui)) {
        self.clear_art_hook = Some(hook);
    }

    /// True once the initial non-blocking disk preload has completed (or when running in-memory).
    pub fn is_disk_ready(&self) -> bool {
        self.disk_ready
    }

    /// Monotonic generation bumped on cache clears, sign-outs, and account switches.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Current total cache size on disk in bytes (catalog + artwork).
    pub fn disk_bytes(&self) -> u64 {
        self.disk.as_ref().map_or(0, DiskHandle::total_bytes)
    }

    /// Finish pending background writes before exiting.
    pub fn flush(&self) {
        if let Some(disk) = &self.disk {
            disk.flush();
        }
    }

    /// Confirmed account bucket for `route` once capabilities have been reported.
    fn observed_bucket(ui: &Ui, route: RouteId) -> Option<String> {
        ui.player.capabilities_of(route).map(|cap| match cap.state {
            RouteState::Ready => match &cap.account_id {
                Some(id) if !id.is_empty() => format!("acct-{id}"),
                _ => "signed-in".to_owned(),
            },
            _ => "anon".to_owned(),
        })
    }

    /// Account bucket for `route` based on current capabilities: `"anon"` when signed out,
    /// `"acct-<hash>"` when signed in with an account fingerprint, `"signed-in"` otherwise.
    pub fn account_bucket(ui: &Ui, route: RouteId) -> String {
        Self::observed_bucket(ui, route).unwrap_or_else(|| "anon".to_owned())
    }

    /// Kick off non-blocking startup preload from disk on the background worker thread.
    pub fn start_preload(ui: &mut Ui) {
        if ui.cache.disk.is_none() {
            return;
        }
        let platform = ui.player.platform;
        let preferred_route = match platform {
            PlatformId::Apple => Some(RouteId::AppleMusickit),
            PlatformId::Youtube => Some(RouteId::YoutubeMusic),
            _ => None,
        };
        let preferred_buckets: HashMap<RouteId, String> =
            [RouteId::AppleMusickit, RouteId::YoutubeMusic].into_iter().map(|r| (r, Self::account_bucket(ui, r))).collect();
        for route in [RouteId::AppleMusickit, RouteId::YoutubeMusic] {
            if let Some(bucket) = Self::observed_bucket(ui, route) {
                ui.cache.seen_buckets.insert(route, bucket);
            }
        }
        let handle = ui.handle();
        let generation = ui.cache.generation;
        if let Some(disk) = &ui.cache.disk {
            disk.send(DiskJob::Preload { preferred_route, preferred_buckets, handle, generation });
        }
    }

    /// Check whether a route's auth/account changed; purge signed-in data on sign-out or switch.
    pub fn reconcile_account(ui: &mut Ui, route: RouteId) {
        if ui.player.capabilities_of(route).is_some_and(|c| c.signing_in) {
            ui.cache.seen_signed_out_activity.insert(route);
        }
        let Some(next) = Self::observed_bucket(ui, route) else { return };
        let prev = ui.cache.seen_buckets.insert(route, next.clone());
        let Some(prev) = prev else { return };
        if prev == next {
            return;
        }
        // Upgrading a legacy/unfingerprinted "signed-in" capability to its real account id
        // does not mean the account changed — keep in-flight requests alive.
        if prev == "signed-in" && next.starts_with("acct-") {
            return;
        }
        if prev != "anon" {
            let keep_bucket = (next != "anon").then_some(next);
            Self::purge_route_signed_in(ui, route, keep_bucket.as_deref());
        } else if ui.cache.seen_signed_out_activity.remove(&route) {
            // Transitioned from confirmed signed-out activity / interactive sign-in to signed-in:
            // drop any stale signed-out in-flight calls so they do not populate signed-in views.
            ui.cache.generation = ui.cache.generation.wrapping_add(1);
            ui.cache.inflight.retain(|(r, _), _| *r != route);
        }
    }

    /// Immediately remove all signed-in cache data for `route` from memory and disk.
    pub fn purge_route_signed_in(ui: &mut Ui, route: RouteId, keep_bucket: Option<&str>) {
        ui.cache.generation = ui.cache.generation.wrapping_add(1);
        let should_drop = |key: &CacheKey| key.route == route && key.bucket != "anon" && keep_bucket != Some(key.bucket.as_str());
        ui.cache.mem.retain(|key, entry| {
            if should_drop(key) {
                ui.cache.mem_bytes = ui.cache.mem_bytes.saturating_sub(entry.estimated_bytes);
                false
            } else {
                true
            }
        });
        ui.cache.disk_index.retain(|key, _| !should_drop(key));
        ui.cache.disk_reading.retain(|key| !should_drop(key));
        ui.cache.inflight.retain(|(r, _), _| *r != route);

        if let Some(disk) = &ui.cache.disk {
            disk.send(DiskJob::PurgeRoute { route, keep_bucket: keep_bucket.map(str::to_owned) });
        }
    }

    /// Look up `key` synchronously in memory; if it lives only on disk, trigger an async read and
    /// return [`CacheHit::LoadingDisk`].
    pub fn lookup(ui: &mut Ui, key: &CacheKey) -> CacheHit {
        let now = now_ms() as u64;
        let session_started = ui.cache.session_started_ms;
        ui.cache.clock = ui.cache.clock.wrapping_add(1);
        let tick = ui.cache.clock;
        if let Some(entry) = ui.cache.mem.get_mut(key) {
            if entry.is_usable(now) {
                entry.last_used = tick;
                let page = entry.page.clone();
                // Entries loaded from a previous app session revalidate quietly once so remote
                // changes appear without hiding the instant cached view.
                let fresh = entry.is_fresh(now) && entry.stored_at_ms >= session_started;
                return if fresh { CacheHit::Fresh(page) } else { CacheHit::Stale(page) };
            }
            let bytes = entry.estimated_bytes;
            ui.cache.mem.remove(key);
            ui.cache.mem_bytes = ui.cache.mem_bytes.saturating_sub(bytes);
        }

        if let Some(meta) = ui.cache.disk_index.get(key).cloned() {
            if now.saturating_sub(meta.stored_at_ms) <= meta.kind.max_stale_ms() {
                if ui.cache.disk_reading.insert(key.clone()) {
                    let handle = ui.handle();
                    let generation = ui.cache.generation;
                    if let Some(disk) = &ui.cache.disk {
                        disk.send(DiskJob::Read { key: key.clone(), meta, handle, generation });
                    }
                }
                return CacheHit::LoadingDisk;
            }
            ui.cache.disk_index.remove(key);
        }
        CacheHit::Miss
    }

    /// Store a page in memory and optionally persist it to disk in the background.
    pub fn put(ui: &mut Ui, key: CacheKey, page: Arc<CatalogPage>, kind: CacheKind, persist: bool) {
        let stored_at_ms = now_ms() as u64;
        ui.cache.insert_mem(key.clone(), page.clone(), kind, stored_at_ms, false);
        if persist {
            let handle = ui.handle();
            let generation = ui.cache.generation;
            if let Some(disk) = &ui.cache.disk {
                disk.send(DiskJob::Write { key, kind, stored_at_ms, page, handle, generation });
            }
        }
    }

    /// Mark cached entries matching `predicate` dirty so they revalidate quietly on next view.
    pub fn mark_dirty(&mut self, mut predicate: impl FnMut(&CacheKey) -> bool) {
        for (key, entry) in &mut self.mem {
            if predicate(key) {
                entry.dirty = true;
            }
        }
    }

    pub fn has_foreground_inflight(&self) -> bool {
        self.inflight.values().any(|call| call.priority == FetchPriority::Foreground)
    }

    pub fn prefetch_inflight_count(&self) -> usize {
        self.inflight.values().filter(|call| call.priority == FetchPriority::Prefetch).count()
    }

    pub fn is_inflight(&self, route: RouteId, _bucket: &str, req_key: &str) -> bool {
        self.inflight.contains_key(&(route, req_key.to_owned()))
    }

    /// Fetch `request` from `route`, joining any identical in-flight call.
    ///
    /// If `cache_as` is `Some((key, kind, persist))`, successful answers are automatically stored
    /// in the cache before waiters run.
    #[allow(clippy::too_many_arguments)]
    pub fn fetch(
        ui: &mut Ui,
        route: RouteId,
        _bucket: String,
        req_key: String,
        request: CatalogRequest,
        priority: FetchPriority,
        cache_as: Option<(CacheKey, CacheKind, bool)>,
        on_done: impl FnOnce(&mut Ui, &mut rune::Tx, &Result<Arc<CatalogPage>, CadenceError>) + 'static,
    ) {
        if priority == FetchPriority::Prefetch
            && (ui.cache.has_foreground_inflight() || ui.cache.prefetch_inflight_count() >= MAX_CONCURRENT_PREFETCHES)
        {
            return;
        }
        let inflight_key = (route, req_key);
        if let Some(existing) = ui.cache.inflight.get_mut(&inflight_key) {
            if priority == FetchPriority::Foreground {
                existing.priority = FetchPriority::Foreground;
            }
            existing.waiters.push(Box::new(on_done));
            return;
        }
        ui.cache.inflight.insert(inflight_key.clone(), InflightCall { priority, waiters: vec![Box::new(on_done)] });
        let generation = ui.cache.generation;
        let task = ui.backend().catalog(route, request);
        ui.run(task, move |ui, tx, result| {
            let Some(call) = ui.cache.inflight.remove(&inflight_key) else { return };
            if ui.cache.generation != generation {
                return;
            }
            let wrapped = result.map(Arc::new);
            if let (Ok(page), Some((mut key, kind, persist))) = (&wrapped, cache_as) {
                let confirmed = Self::observed_bucket(ui, route);
                if let Some(bucket) = &confirmed {
                    if bucket == "anon" {
                        ui.cache.seen_signed_out_activity.insert(route);
                    }
                    key.bucket = bucket.clone();
                }
                Self::put(ui, key, page.clone(), kind, persist && confirmed.is_some());
            }
            for waiter in call.waiters {
                waiter(ui, tx, &wrapped);
            }
        });
    }

    /// Schedule a sparing hover prefetch for a catalog container (after pointer dwell).
    pub fn hover_container(ui: &mut Ui, container: &CatalogContainer) {
        let kind = match container.kind {
            ContainerKind::Album => CacheKind::Album,
            ContainerKind::Playlist => CacheKind::Playlist,
        };
        let scope = CacheKey::detail_scope(container);
        let request = CacheKey::container_request(container, None, Some(DETAIL_FIRST_PAGE));
        ui.cache.pending_hover = Some(PendingHover { route: container.route, scope, kind, request, armed: false });
    }

    /// Schedule a sparing hover prefetch for a catalog artist (after pointer dwell).
    pub fn hover_artist(ui: &mut Ui, artist: &CatalogArtist) {
        let scope = format!("artist:{}", artist.id);
        let request = CatalogRequest::Artist { id: artist.id.clone() };
        ui.cache.pending_hover = Some(PendingHover { route: artist.route, scope, kind: CacheKind::Artist, request, armed: false });
    }

    /// Arm the pointer-dwell timer for any newly hovered target (called from `Ui::poll`).
    pub(crate) fn arm_hover_prefetch(ui: &mut Ui, tx: &mut rune::Tx) {
        let needs_arm = ui.cache.pending_hover.as_ref().is_some_and(|h| !h.armed);
        if !needs_arm {
            return;
        }
        if let Some(h) = &mut ui.cache.pending_hover {
            h.armed = true;
        }
        ui.after(tx, ("cache-prefetch", 0), HOVER_DWELL_SECONDS, |ui, _| {
            Self::run_pending_prefetch(ui);
            false
        });
    }

    fn run_pending_prefetch(ui: &mut Ui) {
        let Some(target) = ui.cache.pending_hover.take() else { return };
        if !ui.cache.disk_ready || ui.cache.has_foreground_inflight() || ui.cache.prefetch_inflight_count() >= MAX_CONCURRENT_PREFETCHES {
            return;
        }
        let bucket = Self::account_bucket(ui, target.route);
        let key = CacheKey::new(target.route, bucket.clone(), target.scope.clone());
        // Skip if already in memory (fresh or stale) or being read from disk.
        if !matches!(Self::lookup(ui, &key), CacheHit::Miss) {
            return;
        }
        Self::fetch(
            ui,
            target.route,
            bucket,
            target.scope,
            target.request,
            FetchPriority::Prefetch,
            Some((key, target.kind, true)),
            |_, _, _| {},
        );
    }

    /// Refresh the reported disk cache byte count (catalog + artwork) asynchronously.
    pub fn refresh_disk_usage(ui: &Ui) {
        if let Some(disk) = &ui.cache.disk {
            disk.send(DiskJob::RefreshUsage { handle: ui.handle() });
        }
    }

    /// Wipe both catalog and artwork caches from memory and disk.
    pub fn clear_all(ui: &mut Ui) {
        ui.cache.generation = ui.cache.generation.wrapping_add(1);
        ui.cache.mem.clear();
        ui.cache.mem_bytes = 0;
        ui.cache.disk_index.clear();
        ui.cache.disk_reading.clear();
        ui.cache.inflight.clear();
        if let Some(hook) = ui.cache.clear_art_hook {
            hook(ui);
        }
        let handle = ui.handle();
        if let Some(disk) = &ui.cache.disk {
            disk.catalog_bytes.store(0, Ordering::Relaxed);
            disk.artwork_bytes.store(0, Ordering::Relaxed);
            disk.send(DiskJob::ClearAll { handle });
        }
    }

    fn insert_mem(&mut self, key: CacheKey, page: Arc<CatalogPage>, kind: CacheKind, stored_at_ms: u64, dirty: bool) {
        self.clock = self.clock.wrapping_add(1);
        let estimated_bytes = estimate_page_bytes(&page);
        if let Some(old) = self.mem.remove(&key) {
            self.mem_bytes = self.mem_bytes.saturating_sub(old.estimated_bytes);
        }
        self.mem_bytes = self.mem_bytes.saturating_add(estimated_bytes);
        self.mem.insert(key, CachedPage { page, kind, stored_at_ms, last_used: self.clock, estimated_bytes, dirty });
        self.evict_mem();
    }

    fn evict_mem(&mut self) {
        if self.mem.len() <= MEM_MAX_ENTRIES && self.mem_bytes <= MEM_MAX_BYTES {
            return;
        }
        let mut order: Vec<(u64, CacheKey)> = self.mem.iter().map(|(k, v)| (v.last_used, k.clone())).collect();
        order.sort_unstable_by_key(|(last, _)| *last);
        for (_, key) in order {
            if self.mem.len() <= MEM_MAX_ENTRIES && self.mem_bytes <= MEM_MAX_BYTES {
                break;
            }
            if let Some(removed) = self.mem.remove(&key) {
                self.mem_bytes = self.mem_bytes.saturating_sub(removed.estimated_bytes);
            }
        }
    }
}

fn estimate_page_bytes(page: &CatalogPage) -> usize {
    let entries: usize = page.sections.iter().map(|s| s.entries.len()).sum();
    1024 + entries * 420 + page.artist.as_ref().and_then(|a| a.bio.as_ref()).map_or(0, String::len)
}

// --- disk worker (runs on one parked background thread) -----------------------

fn disk_worker(rx: mpsc::Receiver<DiskJob>, state: DiskWorkerState) {
    while let Ok(job) = rx.recv() {
        match job {
            DiskJob::Preload { preferred_route, preferred_buckets, handle, generation } => {
                let loaded = preload_from_disk(&state, preferred_route, &preferred_buckets);
                handle.update(move |ui, _tx| {
                    if ui.cache.generation != generation {
                        ui.cache.disk_ready = true;
                        return;
                    }
                    ui.cache.disk_index = loaded.index;
                    for (key, kind, stored_at_ms, page) in loaded.preloaded {
                        ui.cache.insert_mem(key, page, kind, stored_at_ms, false);
                    }
                    ui.cache.disk_ready = true;
                });
            }
            DiskJob::Read { key, meta, handle, generation } => {
                let loaded = read_disk_entry(&state, &meta);
                handle.update(move |ui, _tx| {
                    ui.cache.disk_reading.remove(&key);
                    if ui.cache.generation != generation {
                        return;
                    }
                    match loaded {
                        Some((kind, stored_at_ms, page)) => {
                            ui.cache.insert_mem(key, Arc::new(page), kind, stored_at_ms, false);
                        }
                        None => {
                            ui.cache.disk_index.remove(&key);
                        }
                    }
                });
            }
            DiskJob::Write { key, kind, stored_at_ms, page, handle, generation } => {
                if let Some(meta) = write_disk_entry(&state, key, kind, stored_at_ms, &page) {
                    handle.update_if(move |ui, _tx| {
                        if ui.cache.generation == generation {
                            ui.cache.disk_index.insert(meta.key.clone(), meta);
                        }
                        false
                    });
                }
            }
            DiskJob::PurgeRoute { route, keep_bucket } => {
                purge_disk_route(&state, route, keep_bucket.as_deref());
            }
            DiskJob::RefreshUsage { handle } => {
                state.refresh_artwork_bytes();
                let cat = dir_bytes(&state.catalog_dir);
                state.catalog_bytes.store(cat, Ordering::Relaxed);
                handle.update(|_, _| {});
            }
            DiskJob::ClearAll { handle } => {
                let _ = fs::remove_dir_all(&state.catalog_dir);
                let _ = fs::remove_dir_all(&state.artwork_dir);
                state.catalog_bytes.store(0, Ordering::Relaxed);
                state.artwork_bytes.store(0, Ordering::Relaxed);
                handle.update(|_, _| {});
            }
            DiskJob::Flush(done) => {
                let _ = done.send(());
            }
        }
    }
}

struct PreloadResult {
    index: HashMap<CacheKey, DiskEntryMeta>,
    preloaded: Vec<(CacheKey, CacheKind, u64, Arc<CatalogPage>)>,
}

fn ensure_private_dir(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
        if let Some(parent) = dir.parent()
            && parent.file_name().is_some_and(|n| n == "cache")
        {
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    Ok(())
}

fn write_private_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

fn dir_bytes(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .map(|entries| entries.filter_map(Result::ok).filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum())
        .unwrap_or(0)
}

fn index_path(state: &DiskWorkerState) -> PathBuf {
    state.catalog_dir.join("index.json")
}

fn load_index(state: &DiskWorkerState) -> DiskIndex {
    let path = index_path(state);
    let Ok(bytes) = fs::read(&path) else {
        return DiskIndex { version: CACHE_VERSION, entries: Vec::new() };
    };
    match serde_json::from_slice::<DiskIndex>(&bytes) {
        Ok(index) if index.version == CACHE_VERSION => index,
        _ => {
            // Damaged or older-format index: wipe cleanly and rebuild.
            let _ = fs::remove_dir_all(&state.catalog_dir);
            DiskIndex { version: CACHE_VERSION, entries: Vec::new() }
        }
    }
}

fn save_index(state: &DiskWorkerState, index: &DiskIndex) {
    if let Ok(bytes) = serde_json::to_vec(index) {
        let _ = write_private_atomic(&index_path(state), &bytes);
    }
}

fn cleanup_orphans(state: &DiskWorkerState, index: &DiskIndex) {
    let kept: HashSet<&str> = index.entries.iter().map(|e| e.file.as_str()).collect();
    if let Ok(entries) = fs::read_dir(&state.catalog_dir) {
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else { continue };
            if name_str == "index.json" {
                continue;
            }
            if name_str.contains(".tmp") || !kept.contains(name_str) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

fn preload_from_disk(
    state: &DiskWorkerState,
    preferred_route: Option<RouteId>,
    preferred_buckets: &HashMap<RouteId, String>,
) -> PreloadResult {
    state.refresh_artwork_bytes();
    let now = now_ms() as u64;
    let mut raw = load_index(state);
    let before = raw.entries.len();
    raw.entries.retain(|meta| {
        let path = state.catalog_dir.join(&meta.file);
        now.saturating_sub(meta.stored_at_ms) <= meta.kind.max_stale_ms() && path.is_file()
    });
    if raw.entries.len() != before {
        save_index(state, &raw);
    }
    cleanup_orphans(state, &raw);
    let total_cat: u64 = raw.entries.iter().map(|e| e.bytes).sum();
    state.catalog_bytes.store(total_cat, Ordering::Relaxed);

    let mut priority: Vec<&DiskEntryMeta> =
        raw.entries.iter().filter(|m| preferred_buckets.get(&m.key.route).is_some_and(|b| b == &m.key.bucket)).collect();
    priority.sort_by_key(|m| {
        let active_route = preferred_route == Some(m.key.route);
        let hot = matches!(m.kind, CacheKind::Home | CacheKind::Library);
        (std::cmp::Reverse(active_route), std::cmp::Reverse(hot), std::cmp::Reverse(m.last_used_ms))
    });

    let mut preloaded = Vec::new();
    let mut preload_bytes = 0u64;
    let mut recents_count = 0usize;
    let mut corrupt_files = Vec::new();
    for meta in priority {
        let hot = matches!(meta.kind, CacheKind::Home | CacheKind::Library);
        if !hot && recents_count >= STARTUP_PRELOAD_RECENTS {
            continue;
        }
        if preload_bytes.saturating_add(meta.bytes) > STARTUP_PRELOAD_BYTES {
            continue;
        }
        match read_disk_payload(&state.catalog_dir.join(&meta.file), &meta.key) {
            Some(payload) => {
                preload_bytes = preload_bytes.saturating_add(meta.bytes);
                if !hot {
                    recents_count += 1;
                }
                preloaded.push((meta.key.clone(), payload.kind, payload.stored_at_ms, Arc::new(payload.page)));
            }
            None => {
                corrupt_files.push(meta.file.clone());
            }
        }
    }
    if !corrupt_files.is_empty() {
        for file in &corrupt_files {
            let _ = fs::remove_file(state.catalog_dir.join(file));
        }
        raw.entries.retain(|m| !corrupt_files.contains(&m.file));
        save_index(state, &raw);
        state.catalog_bytes.store(raw.entries.iter().map(|e| e.bytes).sum(), Ordering::Relaxed);
    }

    let index = raw.entries.into_iter().map(|m| (m.key.clone(), m)).collect();
    PreloadResult { index, preloaded }
}

fn read_disk_payload(path: &Path, expected_key: &CacheKey) -> Option<DiskPayload> {
    let bytes = fs::read(path).ok()?;
    let payload: DiskPayload = serde_json::from_slice(&bytes).ok()?;
    if payload.version != CACHE_VERSION || payload.key != *expected_key {
        return None;
    }
    Some(payload)
}

fn read_disk_entry(state: &DiskWorkerState, meta: &DiskEntryMeta) -> Option<(CacheKind, u64, CatalogPage)> {
    let path = state.catalog_dir.join(&meta.file);
    match read_disk_payload(&path, &meta.key) {
        Some(payload) => Some((payload.kind, payload.stored_at_ms, payload.page)),
        None => {
            let _ = fs::remove_file(&path);
            let mut index = load_index(state);
            index.entries.retain(|e| e.file != meta.file);
            save_index(state, &index);
            state.catalog_bytes.store(index.entries.iter().map(|e| e.bytes).sum(), Ordering::Relaxed);
            None
        }
    }
}

fn write_disk_entry(
    state: &DiskWorkerState,
    key: CacheKey,
    kind: CacheKind,
    stored_at_ms: u64,
    page: &CatalogPage,
) -> Option<DiskEntryMeta> {
    let payload = DiskPayload { version: CACHE_VERSION, key: key.clone(), kind, stored_at_ms, page: page.clone() };
    let bytes = serde_json::to_vec(&payload).ok()?;
    if bytes.len() as u64 > MAX_SINGLE_ENTRY_DISK_BYTES {
        return None;
    }
    let file = format!("{}.json", key.file_stem());
    let path = state.catalog_dir.join(&file);
    if write_private_atomic(&path, &bytes).is_err() {
        return None;
    }
    let meta = DiskEntryMeta { key, kind, file, stored_at_ms, last_used_ms: stored_at_ms, bytes: bytes.len() as u64 };
    let mut index = load_index(state);
    index.entries.retain(|e| e.key != meta.key);
    index.entries.push(meta.clone());
    let mut total: u64 = index.entries.iter().map(|e| e.bytes).sum();
    if total > CATALOG_DISK_CAP || index.entries.len() > DISK_MAX_ENTRIES {
        index.entries.sort_by_key(|e| e.last_used_ms);
        let mut drop_count = 0usize;
        while drop_count < index.entries.len() && (total > CATALOG_DISK_CAP || index.entries.len() - drop_count > DISK_MAX_ENTRIES) {
            let evicted = &index.entries[drop_count];
            if evicted.key == meta.key {
                break;
            }
            let _ = fs::remove_file(state.catalog_dir.join(&evicted.file));
            total = total.saturating_sub(evicted.bytes);
            drop_count += 1;
        }
        if drop_count > 0 {
            index.entries.drain(0..drop_count);
        }
    }
    save_index(state, &index);
    state.catalog_bytes.store(total, Ordering::Relaxed);
    Some(meta)
}

fn purge_disk_route(state: &DiskWorkerState, route: RouteId, keep_bucket: Option<&str>) {
    let mut index = load_index(state);
    let mut kept = Vec::with_capacity(index.entries.len());
    for entry in index.entries {
        let drop = entry.key.route == route && entry.key.bucket != "anon" && keep_bucket != Some(entry.key.bucket.as_str());
        if drop {
            let _ = fs::remove_file(state.catalog_dir.join(&entry.file));
        } else {
            kept.push(entry);
        }
    }
    index.entries = kept;
    let total: u64 = index.entries.iter().map(|e| e.bytes).sum();
    save_index(state, &index);
    state.catalog_bytes.store(total, Ordering::Relaxed);
}
