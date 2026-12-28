//! The hooks behind search and streaming catalog pages: startup state, instant-search
//! debouncing, unified cached catalog reads, background streaming, derived detail lists,
//! page tints and scroll restoration.

use std::rc::Rc;
use std::sync::Arc;

use cadence_protocol::{
    CatalogCollection, CatalogContainer, CatalogEntry, CatalogPage, CatalogRequest, ContainerKind, ProviderId, RouteId, RouteState,
};
use cadence_ui::cache::{DETAIL_FIRST_PAGE, DETAIL_NEXT_PAGE};
use cadence_ui::{CacheHit, CacheKey, CacheKind, CatalogCache, FetchPriority, LibraryTab, Location, Ui};
use rune::{Key, KeyEvent, Tx, Waker};

use crate::actions;
use crate::state::{DetailRest, LIBRARY_PAGE_SIZE, PageRead, TrackSort, collection_of};

/// Songs of one playlist that load by themselves while it is open. The rest wait to be asked for.
const DETAIL_BY_ITSELF: usize = 5000;

fn clean(error: &cadence_protocol::CadenceError) -> String {
    error.message.clone()
}

fn authorized(ui: &Ui, route: RouteId) -> bool {
    ui.player.route_state(route) == Some(RouteState::Ready)
}

fn library_scope(tab: LibraryTab) -> &'static str {
    match collection_of(tab) {
        CatalogCollection::Songs => "library:songs",
        CatalogCollection::Albums => "library:albums",
        CatalogCollection::Artists => "library:artists",
        CatalogCollection::Playlists => "library:playlists",
    }
}

fn search_timer(ui: &mut Ui, tx: &mut Tx) {
    // YouTube's search is the one its own page uses, so it is asked per word rather than per key.
    let wait = if ui.player.platform == ProviderId::Youtube { 0.18 } else { 0.04 };
    ui.after(tx, ("catalog-search", 0), wait, |ui, _tx| {
        let Some(route) = actions::search_route(ui) else { return false };
        let query = ui.feature::<crate::Catalog>().search_edit.text.trim().to_owned();
        fetch_search(ui, route, &query);
        true
    });
}

/// Ask the provider for one trimmed query. Cache hits and in-flight duplicates do nothing.
pub fn fetch_search(ui: &mut Ui, route: RouteId, query: &str) {
    if query.is_empty() {
        return;
    }
    {
        let instant = ui.feature_mut::<crate::Catalog>().instant.entry(route).or_default();
        if instant.cache.contains_key(query) || instant.inflight.contains(query) {
            return;
        }
        instant.inflight.insert(query.to_owned());
        instant.errors.remove(query);
    }
    let query_owned = query.to_owned();
    let request = CatalogRequest::Search { text: query.to_owned(), types: None, limit: Some(10), offset: None };
    let task = ui.backend().catalog(route, request);
    ui.run(task, move |ui, tx, result| {
        tx.animated();
        let instant = ui.feature_mut::<crate::Catalog>().instant.entry(route).or_default();
        instant.inflight.remove(&query_owned);
        match result {
            Ok(page) => {
                instant.errors.remove(&query_owned);
                instant.remember(&query_owned, &page);
            }
            Err(error) => instant.remember_error(&query_owned, clean(&error)),
        }
    });
}

/// Ask again for what failed while offline: the open page and the searches. Signing in is what
/// the others wait for.
pub fn retry_failed(ui: &mut Ui) {
    retry_page(ui);
    let failed: Vec<(RouteId, String)> = ui
        .feature::<crate::Catalog>()
        .instant
        .iter()
        .flat_map(|(route, instant)| instant.errors.iter().map(|(query, message)| (*route, query, message)))
        .filter(|(_, _, message)| !crate::search::needs_sign_in(message))
        .map(|(route, query, _)| (route, query.clone()))
        .collect();
    for (route, query) in failed {
        fetch_search(ui, route, &query);
    }
}

/// Ask again for the open page, or the part of it that did not come.
pub(crate) fn retry_page(ui: &mut Ui) {
    let location = ui.nav.location().clone();
    let st = ui.feature_mut::<crate::Catalog>();
    st.detail_rest.error = None;
    let read = match location {
        Location::Home => &mut st.home,
        Location::Browse => &mut st.browse,
        Location::Radio => &mut st.radio,
        Location::Detail(_) => &mut st.detail,
        Location::Artist(_) => &mut st.artist,
        Location::Library { .. } => {
            let library = &mut st.provider_library;
            if library.error.take().is_some() && library.entries.is_empty() {
                library.key = None;
            }
            return;
        }
        _ => return,
    };
    if read.error.is_some() {
        read.clear();
    }
}

fn page_tracks(page: &CatalogPage) -> Vec<&CatalogEntry> {
    page.sections.iter().flat_map(|s| s.entries.iter()).filter(|e| matches!(e, CatalogEntry::Song { .. })).collect()
}

/// True when a refreshed page-0 of a playlist/album matches the prefix of the already-loaded full
/// cached page, so we don't flash a 100-song cached playlist back down to 25 songs when nothing changed.
fn detail_prefix_unchanged(cached: &CatalogPage, fresh: &CatalogPage) -> bool {
    if fresh.next_offset.is_none() {
        return cached == fresh;
    }
    if cached.title != fresh.title || cached.subtitle != fresh.subtitle || cached.artwork != fresh.artwork {
        return false;
    }
    let cached_tracks = page_tracks(cached);
    let fresh_tracks = page_tracks(fresh);
    if cached_tracks.len() < fresh_tracks.len() {
        return false;
    }
    if let Some(total) = fresh.total_count
        && cached.next_offset.is_none()
        && total as usize != cached_tracks.len()
    {
        return false;
    }
    cached_tracks[..fresh_tracks.len()] == fresh_tracks[..]
}

/// Serve `scope` from the unified cache when present, quietly refreshing stale entries behind the
/// displayed page, or fetch from the provider on a miss (joining duplicate in-flight requests).
#[allow(clippy::too_many_arguments)]
fn ensure_page(
    ui: &mut Ui,
    route: RouteId,
    scope: String,
    kind: CacheKind,
    request: CatalogRequest,
    key: String,
    pick: fn(&mut crate::Catalog) -> &mut PageRead,
) {
    if !ui.cache.is_disk_ready() {
        return;
    }
    let bucket = CatalogCache::account_bucket(ui, route);
    let cache_key = CacheKey::new(route, bucket.clone(), scope.clone());

    let (already_loaded, already_loading, already_refreshing) = {
        let read = pick(ui.feature_mut::<crate::Catalog>());
        (
            read.key.as_deref() == Some(key.as_str()) && (read.value.is_some() || read.error.is_some()),
            read.loading.as_deref() == Some(key.as_str()),
            read.refreshing.as_deref() == Some(key.as_str()),
        )
    };
    if already_loading {
        // Disk read may have landed while `loading` was set; check cache before giving up.
        if !matches!(CatalogCache::lookup(ui, &cache_key), CacheHit::Fresh(_) | CacheHit::Stale(_)) {
            return;
        }
    }

    match CatalogCache::lookup(ui, &cache_key) {
        CacheHit::Fresh(page) => {
            let read = pick(ui.feature_mut::<crate::Catalog>());
            let unchanged = read.key.as_deref() == Some(key.as_str())
                && read.value.as_ref().is_some_and(|had| Arc::ptr_eq(had, &page) || had.as_ref() == page.as_ref());
            read.key = Some(key);
            read.loading = None;
            read.refreshing = None;
            read.error = None;
            if !unchanged {
                read.value = Some(page);
                read.revision = read.revision.wrapping_add(1);
            }
            return;
        }
        CacheHit::Stale(page) => {
            let need_refresh = {
                let read = pick(ui.feature_mut::<crate::Catalog>());
                let unchanged = read.key.as_deref() == Some(key.as_str())
                    && read.value.as_ref().is_some_and(|had| Arc::ptr_eq(had, &page) || had.as_ref() == page.as_ref());
                read.key = Some(key.clone());
                read.loading = None;
                read.error = None;
                if !unchanged {
                    read.value = Some(page.clone());
                    read.revision = read.revision.wrapping_add(1);
                }
                if already_refreshing || read.refreshing.as_deref() == Some(key.as_str()) {
                    false
                } else {
                    read.refreshing = Some(key.clone());
                    true
                }
            };
            if !need_refresh {
                return;
            }
            let cached_before = page;
            let key_done = key.clone();
            let cache_key_done = cache_key.clone();
            let is_detail = matches!(kind, CacheKind::Album | CacheKind::Playlist);
            CatalogCache::fetch(ui, route, bucket, scope, request, FetchPriority::Background, None, move |ui, tx, result| {
                let read = pick(ui.feature_mut::<crate::Catalog>());
                if read.refreshing.as_deref() == Some(key_done.as_str()) {
                    read.refreshing = None;
                }
                if let Ok(fresh) = result {
                    if is_detail && detail_prefix_unchanged(&cached_before, fresh) {
                        // Refresh freshness timestamp without truncating the full cached list.
                        CatalogCache::put(ui, cache_key_done, cached_before, kind, false);
                        return;
                    }
                    let same = cached_before.as_ref() == fresh.as_ref();
                    CatalogCache::put(ui, cache_key_done, fresh.clone(), kind, true);
                    let read = pick(ui.feature_mut::<crate::Catalog>());
                    if read.key.as_deref() == Some(key_done.as_str()) && !same {
                        tx.animated();
                        read.value = Some(fresh.clone());
                        read.error = None;
                        read.revision = read.revision.wrapping_add(1);
                    }
                }
                // On refresh failure, keep the stale cached page quietly.
            });
            return;
        }
        CacheHit::LoadingDisk => {
            let read = pick(ui.feature_mut::<crate::Catalog>());
            if read.key.as_deref() != Some(key.as_str()) {
                read.value = None;
                read.error = None;
                read.revision = read.revision.wrapping_add(1);
            }
            read.loading = Some(key);
            return;
        }
        CacheHit::Miss => {
            if already_loaded {
                return;
            }
        }
    }

    let rev = {
        let read = pick(ui.feature_mut::<crate::Catalog>());
        read.loading = Some(key.clone());
        read.refreshing = None;
        read.error = None;
        if read.key.as_deref() != Some(key.as_str()) {
            read.value = None;
        }
        read.revision = read.revision.wrapping_add(1);
        read.revision
    };
    let key_done = key.clone();
    CatalogCache::fetch(
        ui,
        route,
        bucket,
        scope,
        request,
        FetchPriority::Foreground,
        Some((cache_key, kind, true)),
        move |ui, tx, result| {
            tx.animated();
            let read = pick(ui.feature_mut::<crate::Catalog>());
            if read.loading.as_deref() != Some(key_done.as_str()) || read.revision != rev {
                return;
            }
            read.loading = None;
            read.key = Some(key_done);
            match result {
                Ok(page) => {
                    read.value = Some(page.clone());
                    read.error = None;
                    read.revision = read.revision.wrapping_add(1);
                }
                Err(error) => {
                    read.value = None;
                    read.error = Some(clean(error));
                    read.revision = read.revision.wrapping_add(1);
                }
            }
        },
    );
}

/// Continue streaming remaining shelves for YouTube Music Home / Explore without layout jumps.
fn ensure_shelves_rest(ui: &mut Ui, route: RouteId, scope: &'static str, kind: CacheKind, pick: fn(&mut crate::Catalog) -> &mut PageRead) {
    if route != RouteId::YoutubeMusic {
        return;
    }
    let (key, offset) = {
        let st = ui.feature::<crate::Catalog>();
        if st.shelves_rest_loading.is_some() {
            return;
        }
        let read = match kind {
            CacheKind::Home => &st.home,
            CacheKind::Browse => &st.browse,
            _ => return,
        };
        let (Some(page), Some(key)) = (&read.value, &read.key) else { return };
        let Some(offset) = page.next_offset else { return };
        (key.clone(), offset)
    };
    let bucket = CatalogCache::account_bucket(ui, route);
    let cache_key = CacheKey::new(route, bucket.clone(), scope);
    let req_key = format!("{scope}:offset:{offset}");
    ui.feature_mut::<crate::Catalog>().shelves_rest_loading = Some(req_key.clone());
    let request = match kind {
        CacheKind::Home => CatalogRequest::Home { offset: Some(offset) },
        _ => CatalogRequest::Browse { offset: Some(offset) },
    };
    CatalogCache::fetch(ui, route, bucket, req_key.clone(), request, FetchPriority::Background, None, move |ui, _, result| {
        let st = ui.feature_mut::<crate::Catalog>();
        if st.shelves_rest_loading.as_deref() != Some(req_key.as_str()) {
            return;
        }
        st.shelves_rest_loading = None;
        let read = pick(st);
        if read.key.as_deref() != Some(key.as_str()) {
            return;
        }
        if let Ok(more) = result
            && let Some(current) = &read.value
        {
            let mut merged = (**current).clone();
            let mut added = false;
            for section in &more.sections {
                if !merged.sections.iter().any(|existing| existing.id == section.id) {
                    merged.sections.push(section.clone());
                    added = true;
                }
            }
            merged.next_offset = more.next_offset.filter(|next| *next > offset && added);
            let done = merged.next_offset.is_none();
            let updated = Arc::new(merged);
            read.value = Some(updated.clone());
            read.revision = read.revision.wrapping_add(1);
            CatalogCache::put(ui, cache_key, updated, kind, done);
        }
    });
}

fn ensure_provider_library(ui: &mut Ui, route: RouteId, tab: LibraryTab) {
    let auth = authorized(ui, route);
    if !auth {
        let lib = &mut ui.feature_mut::<crate::Catalog>().provider_library;
        lib.entries = Rc::new(Vec::new());
        lib.next_offset = None;
        lib.loading = None;
        lib.refreshing = None;
        lib.error = None;
        lib.key = None;
        return;
    }
    if !ui.cache.is_disk_ready() {
        return;
    }
    let bucket = CatalogCache::account_bucket(ui, route);
    let scope = library_scope(tab);
    let cache_key = CacheKey::new(route, bucket.clone(), scope);
    let key = format!("library|{}|{bucket}|{tab:?}", route.as_str());

    let (already_loaded, already_loading, already_refreshing) = {
        let lib = &ui.feature::<crate::Catalog>().provider_library;
        (
            lib.key.as_deref() == Some(key.as_str()) && (!lib.entries.is_empty() || lib.error.is_some()),
            lib.loading.as_deref() == Some(key.as_str()),
            lib.refreshing.as_deref() == Some(key.as_str()),
        )
    };
    if already_loading && !matches!(CatalogCache::lookup(ui, &cache_key), CacheHit::Fresh(_) | CacheHit::Stale(_)) {
        return;
    }

    match CatalogCache::lookup(ui, &cache_key) {
        CacheHit::Fresh(page) => {
            let entries: Vec<CatalogEntry> = page.sections.iter().flat_map(|s| s.entries.clone()).collect();
            let lib = &mut ui.feature_mut::<crate::Catalog>().provider_library;
            let same = lib.key.as_deref() == Some(key.as_str()) && lib.entries.as_ref() == &entries && lib.next_offset == page.next_offset;
            lib.key = Some(key);
            lib.loading = None;
            lib.refreshing = None;
            lib.error = None;
            if !same {
                lib.entries = Rc::new(entries);
                lib.next_offset = page.next_offset;
            }
            return;
        }
        CacheHit::Stale(page) => {
            let entries: Vec<CatalogEntry> = page.sections.iter().flat_map(|s| s.entries.clone()).collect();
            let need_refresh = {
                let lib = &mut ui.feature_mut::<crate::Catalog>().provider_library;
                let same =
                    lib.key.as_deref() == Some(key.as_str()) && lib.entries.as_ref() == &entries && lib.next_offset == page.next_offset;
                lib.key = Some(key.clone());
                lib.loading = None;
                lib.error = None;
                if !same {
                    lib.entries = Rc::new(entries.clone());
                    lib.next_offset = page.next_offset;
                }
                if already_refreshing || lib.refreshing.as_deref() == Some(key.as_str()) {
                    false
                } else {
                    lib.refreshing = Some(key.clone());
                    true
                }
            };
            if !need_refresh {
                return;
            }
            let request = CatalogRequest::Library { collection: collection_of(tab), offset: None, limit: Some(LIBRARY_PAGE_SIZE) };
            let key_done = key.clone();
            let cache_key_done = cache_key.clone();
            let cached_before = page;
            CatalogCache::fetch(ui, route, bucket, scope.into(), request, FetchPriority::Background, None, move |ui, tx, result| {
                let lib = &mut ui.feature_mut::<crate::Catalog>().provider_library;
                if lib.refreshing.as_deref() == Some(key_done.as_str()) {
                    lib.refreshing = None;
                }
                if let Ok(fresh) = result {
                    let fresh_entries: Vec<CatalogEntry> = fresh.sections.iter().flat_map(|s| s.entries.clone()).collect();
                    let cached_entries: Vec<CatalogEntry> = cached_before.sections.iter().flat_map(|s| s.entries.clone()).collect();
                    if cached_entries.len() >= fresh_entries.len() && cached_entries[..fresh_entries.len()] == fresh_entries[..] {
                        CatalogCache::put(ui, cache_key_done, cached_before, CacheKind::Library, false);
                        return;
                    }
                    CatalogCache::put(ui, cache_key_done, fresh.clone(), CacheKind::Library, true);
                    let lib = &mut ui.feature_mut::<crate::Catalog>().provider_library;
                    if lib.key.as_deref() == Some(key_done.as_str()) {
                        tx.animated();
                        lib.entries = Rc::new(fresh_entries);
                        lib.next_offset = fresh.next_offset;
                        lib.error = None;
                    }
                }
            });
            return;
        }
        CacheHit::LoadingDisk => {
            let lib = &mut ui.feature_mut::<crate::Catalog>().provider_library;
            if lib.key.as_deref() != Some(key.as_str()) {
                lib.entries = Rc::new(Vec::new());
                lib.next_offset = None;
                lib.error = None;
            }
            lib.loading = Some(key);
            return;
        }
        CacheHit::Miss => {
            if already_loaded {
                return;
            }
        }
    }

    {
        let lib = &mut ui.feature_mut::<crate::Catalog>().provider_library;
        lib.loading = Some(key.clone());
        lib.refreshing = None;
        lib.error = None;
        if lib.key.as_deref() != Some(key.as_str()) {
            lib.entries = Rc::new(Vec::new());
            lib.next_offset = None;
        }
    }
    let request = CatalogRequest::Library { collection: collection_of(tab), offset: None, limit: Some(LIBRARY_PAGE_SIZE) };
    let key_done = key.clone();
    CatalogCache::fetch(
        ui,
        route,
        bucket,
        scope.into(),
        request,
        FetchPriority::Foreground,
        Some((cache_key, CacheKind::Library, true)),
        move |ui, tx, result| {
            tx.animated();
            let lib = &mut ui.feature_mut::<crate::Catalog>().provider_library;
            if lib.loading.as_deref() != Some(key_done.as_str()) {
                return;
            }
            lib.loading = None;
            lib.key = Some(key_done);
            match result {
                Ok(page) => {
                    lib.entries = Rc::new(page.sections.iter().flat_map(|section| section.entries.clone()).collect());
                    lib.next_offset = page.next_offset;
                    lib.error = None;
                }
                Err(error) => lib.error = Some(clean(error)),
            }
        },
    );
}

/// Load another streaming-library page and append it.
pub fn load_more_library(ui: &mut Ui) {
    let Some(route) = actions::search_route(ui) else { return };
    let Location::Library { tab, .. } = *ui.nav.location() else { return };
    let (offset, busy) = {
        let lib = &ui.feature::<crate::Catalog>().provider_library;
        (lib.next_offset, lib.loading.is_some())
    };
    let Some(offset) = offset else { return };
    if busy {
        return;
    }
    let bucket = CatalogCache::account_bucket(ui, route);
    let scope = library_scope(tab);
    let cache_key = CacheKey::new(route, bucket.clone(), scope);
    let key = format!("library-more|{}|{bucket}|{tab:?}|{offset}", route.as_str());
    {
        let library = &mut ui.feature_mut::<crate::Catalog>().provider_library;
        library.loading = Some(key.clone());
        library.error = None;
    }
    let request = CatalogRequest::Library { collection: collection_of(tab), offset: Some(offset), limit: Some(LIBRARY_PAGE_SIZE) };
    let req_key = format!("{scope}:offset:{offset}");
    CatalogCache::fetch(ui, route, bucket, req_key, request, FetchPriority::Background, None, move |ui, tx, result| {
        tx.animated();
        let updated_page = {
            let lib = &mut ui.feature_mut::<crate::Catalog>().provider_library;
            if lib.loading.as_deref() != Some(key.as_str()) {
                return;
            }
            lib.loading = None;
            match result {
                Ok(page) => {
                    let mut entries = lib.entries.as_ref().clone();
                    entries.extend(page.sections.iter().flat_map(|section| section.entries.clone()));
                    lib.entries = Rc::new(entries.clone());
                    lib.next_offset = page.next_offset;
                    lib.error = None;
                    Some(Arc::new(CatalogPage {
                        title: page.title.clone(),
                        sections: vec![cadence_protocol::CatalogSection {
                            id: scope.replace(':', "-"),
                            title: format!("{tab:?}"),
                            subtitle: None,
                            entries,
                        }],
                        next_offset: page.next_offset,
                        ..CatalogPage::default()
                    }))
                }
                Err(error) => {
                    lib.error = Some(clean(error));
                    None
                }
            }
        };
        if let Some(merged) = updated_page {
            // Keep extended library pages in memory; persist when small or complete.
            let persist = merged.next_offset.is_none();
            CatalogCache::put(ui, cache_key, merged, CacheKind::Library, persist);
        }
    });
}

pub(crate) fn detail_key(ui: &Ui, container: &CatalogContainer) -> String {
    let bucket = CatalogCache::account_bucket(ui, container.route);
    let scope = CacheKey::detail_scope(container);
    format!("{}|{bucket}|{scope}", container.route.as_str())
}

/// The next songs of the open album or playlist.
fn ensure_detail_rest(ui: &mut Ui, container: &CatalogContainer) {
    let st = ui.feature_mut::<crate::Catalog>();
    let (Some(page), Some(key)) = (&st.detail.value, &st.detail.key) else { return };
    if st.detail_rest.of != *key {
        st.detail_rest = DetailRest { of: key.clone(), ..DetailRest::default() };
    }
    if st.detail_rest.loading.is_some() || st.detail_rest.error.is_some() {
        return;
    }
    let key = key.clone();
    let Some(offset) = page.next_offset else { return };
    if offset as usize >= DETAIL_BY_ITSELF * (st.detail_rest.asked + 1) {
        return;
    }
    st.detail_rest.loading = Some(offset);
    let route = container.route;
    let bucket = CatalogCache::account_bucket(ui, route);
    let scope = CacheKey::detail_scope(container);
    let cache_key = CacheKey::new(route, bucket.clone(), scope.clone());
    let kind = match container.kind {
        ContainerKind::Album => CacheKind::Album,
        ContainerKind::Playlist => CacheKind::Playlist,
    };
    let req_key = format!("{scope}:offset:{offset}");
    let request = CacheKey::container_request(container, Some(offset), Some(DETAIL_NEXT_PAGE));
    CatalogCache::fetch(ui, route, bucket, req_key, request, FetchPriority::Background, None, move |ui, _, result| {
        let updated = {
            let st = ui.feature_mut::<crate::Catalog>();
            if st.detail.key.as_deref() != Some(key.as_str()) || st.detail_rest.of != key || st.detail_rest.loading != Some(offset) {
                return;
            }
            st.detail_rest.loading = None;
            match result {
                Ok(more) => {
                    let Some(page) = &mut st.detail.value else { return };
                    let mut merged = (**page).clone();
                    let songs = more.sections.iter().flat_map(|section| section.entries.clone()).collect::<Vec<_>>();
                    // An empty stretch is the end, whatever it says comes after it.
                    merged.next_offset = more.next_offset.filter(|next| *next > offset && !songs.is_empty());
                    if merged.total_count.is_none() {
                        merged.total_count = more.total_count;
                    }
                    let idx = merged.sections.iter().position(|s| s.id == "tracks").unwrap_or(0);
                    if let Some(section) = merged.sections.get_mut(idx) {
                        section.entries.extend(songs);
                    }
                    let next_arc = Arc::new(merged);
                    *page = next_arc.clone();
                    st.detail.revision = st.detail.revision.wrapping_add(1);
                    Some(next_arc)
                }
                Err(error) => {
                    st.detail_rest.error = Some(clean(error));
                    None
                }
            }
        };
        if let Some(merged) = updated {
            // Persist to disk once the playlist finishes streaming (avoids rewriting every chunk).
            let persist = merged.next_offset.is_none();
            CatalogCache::put(ui, cache_key, merged, kind, persist);
        }
    });
}

/// Load the songs past the ones that come by themselves.
pub(crate) fn load_more_detail(ui: &mut Ui) {
    let rest = &mut ui.feature_mut::<crate::Catalog>().detail_rest;
    rest.error = None;
    rest.asked += 1;
}

/// The next page of the library once the listener has scrolled near the end of this one.
fn ensure_library_rest(ui: &mut Ui) {
    let st = ui.feature::<crate::Catalog>();
    let library = &st.provider_library;
    if library.next_offset.is_none() || library.loading.is_some() || library.error.is_some() || library.entries.is_empty() {
        return;
    }
    let near = {
        let mem = st.scroll.borrow();
        let y = mem.positions.get(LIBRARY_SCROLL).map_or(0.0, |at| at[1]);
        mem.max.get(LIBRARY_SCROLL).is_some_and(|max| max - y < 1400.0)
    };
    if near {
        load_more_library(ui);
    }
}

pub(crate) const LIBRARY_SCROLL: &str = "catalog-library-scroll";

fn ensure_location_reads(ui: &mut Ui, location: &Location) {
    match location {
        // Detail and artist pages carry their own route, so they still load if the user
        // navigated to them while Local platform is selected (matching Electron).
        Location::Detail(container) => {
            let scope = CacheKey::detail_scope(container);
            let kind = match container.kind {
                ContainerKind::Album => CacheKind::Album,
                ContainerKind::Playlist => CacheKind::Playlist,
            };
            let request = CacheKey::container_request(container, None, Some(DETAIL_FIRST_PAGE));
            let key = detail_key(ui, container);
            ensure_page(ui, container.route, scope, kind, request, key, |st| &mut st.detail);
            ensure_detail_rest(ui, container);
            return;
        }
        Location::Artist(artist) => {
            let bucket = CatalogCache::account_bucket(ui, artist.route);
            let scope = format!("artist:{}", artist.id);
            let request = CatalogRequest::Artist { id: artist.id.clone() };
            let key = format!("{}|{bucket}|{scope}", artist.route.as_str());
            ensure_page(ui, artist.route, scope, CacheKind::Artist, request, key, |st| &mut st.artist);
            return;
        }
        _ => {}
    }
    let Some(route) = actions::search_route(ui) else { return };
    let bucket = CatalogCache::account_bucket(ui, route);
    match location {
        Location::Home => {
            let request = CatalogRequest::Home { offset: (route == RouteId::YoutubeMusic).then_some(0) };
            let key = format!("{}|{bucket}|home", route.as_str());
            ensure_page(ui, route, "home".into(), CacheKind::Home, request, key, |st| &mut st.home);
            ensure_shelves_rest(ui, route, "home", CacheKind::Home, |st| &mut st.home);
        }
        Location::Browse => {
            let request = CatalogRequest::Browse { offset: (route == RouteId::YoutubeMusic).then_some(0) };
            let key = format!("{}|{bucket}|browse", route.as_str());
            ensure_page(ui, route, "browse".into(), CacheKind::Browse, request, key, |st| &mut st.browse);
            ensure_shelves_rest(ui, route, "browse", CacheKind::Browse, |st| &mut st.browse);
        }
        Location::Radio => {
            let request = CatalogRequest::Radio;
            let key = format!("{}|{bucket}|radio", route.as_str());
            ensure_page(ui, route, "radio".into(), CacheKind::Radio, request, key, |st| &mut st.radio);
        }
        Location::Library { tab, .. } => ensure_provider_library(ui, route, *tab),
        _ => {}
    }
}

fn adopt_search_location(ui: &mut Ui) {
    let (query, nonce) = match ui.nav.location() {
        Location::Search { query, nonce } => (query.clone(), *nonce),
        _ => return,
    };
    let st = ui.feature_mut::<crate::Catalog>();
    if st.search_nonce_seen == Some(nonce) {
        return;
    }
    st.search_nonce_seen = Some(nonce);
    st.search_edit.replace_text(query.clone().unwrap_or_default());
    st.dismissed = false;
    st.active_key = None;
    st.focus_requests += 1;
}

pub(crate) fn rebuild_detail_shown(ui: &mut Ui) {
    let (page, revision, filter, sort, old_tracks_rev, old_key) = {
        let st = ui.feature::<crate::Catalog>();
        (
            st.detail.value.clone(),
            st.detail.revision,
            st.detail_filter.text.trim().to_lowercase(),
            st.detail_sort,
            st.detail_tracks_rev,
            st.detail_shown_key.clone(),
        )
    };
    let Some(page) = page else {
        let st = ui.feature_mut::<crate::Catalog>();
        if !st.detail_tracks.is_empty() || !st.detail_shown.is_empty() || !st.detail_shown_key.is_empty() {
            st.detail_tracks = Rc::new(Vec::new());
            st.detail_total_ms = 0.0;
            st.detail_tracks_rev = u64::MAX;
            st.detail_shown = Rc::new(Vec::new());
            st.detail_shown_key.clear();
        }
        return;
    };
    if revision != old_tracks_rev {
        let tracks = page
            .sections
            .iter()
            .flat_map(|section| section.entries.iter())
            .filter_map(|entry| match entry {
                CatalogEntry::Song { track } => Some(track.clone()),
                _ => None,
            })
            .collect::<Vec<_>>();
        let total_ms = tracks.iter().map(|t| t.duration_ms).sum::<f64>();
        let st = ui.feature_mut::<crate::Catalog>();
        st.detail_tracks = Rc::new(tracks);
        st.detail_total_ms = total_ms;
        st.detail_tracks_rev = revision;
    }
    let key = format!("{revision}|{filter}|{sort:?}");
    if key == old_key {
        return;
    }
    if filter.is_empty() && sort == TrackSort::Track {
        // Zero-copy path while streaming tracks in default order.
        let st = ui.feature_mut::<crate::Catalog>();
        st.detail_shown = st.detail_tracks.clone();
        st.detail_shown_key = key;
        return;
    }
    let mut tracks = ui.feature::<crate::Catalog>().detail_tracks.as_ref().clone();
    if !filter.is_empty() {
        tracks.retain(|track| track.title.to_lowercase().contains(&filter));
    }
    match sort {
        TrackSort::Track => {}
        TrackSort::Title => tracks.sort_by(|a, b| cadence_ui_library::locale_compare(&a.title, &b.title)),
        TrackSort::Duration => tracks.sort_by(|a, b| a.duration_ms.total_cmp(&b.duration_ms)),
    }
    let st = ui.feature_mut::<crate::Catalog>();
    st.detail_shown = Rc::new(tracks);
    st.detail_shown_key = key;
}

/// Light the open page with its cover.
fn light_page(ui: &mut Ui, location: &Location) {
    let st = ui.feature::<crate::Catalog>();
    let (page, cover, thumbnail, loading) = match location {
        Location::Detail(container) => {
            let cover = st.detail.value.as_ref().and_then(|page| page.artwork.clone()).or_else(|| container.artwork.clone());
            (format!("detail:{}", container.id), cover, container.artwork.as_ref(), st.detail.loading.is_some())
        }
        // The page's picture melts into this colour, so it comes from the same picture.
        Location::Artist(artist) => {
            let page = st.artist.value.as_ref();
            let wide = page.and_then(|page| page.artist.as_ref()?.wide_artwork.clone());
            let cover = wide.or_else(|| page.and_then(|page| page.artwork.clone())).or_else(|| artist.artwork.clone());
            (format!("artist:{}", artist.id), cover, artist.artwork.as_ref(), st.artist.loading.is_some())
        }
        _ => return,
    };
    if loading && cover.is_none() {
        ui.await_page_light();
        return;
    }
    cadence_widgets::art::light_page(ui, &page, cover.as_ref().map(|art| art.url.as_str()), thumbnail.map(|art| art.url.as_str()));
}

fn restore_scroll(ui: &mut Ui, tx: &mut Tx) {
    let pending = std::mem::take(&mut ui.feature_mut::<crate::Catalog>().pending_restore);
    if pending.is_empty() {
        return;
    }
    let mut keep = Vec::new();
    let mut fire = Vec::new();
    {
        let mem = ui.feature::<crate::Catalog>().scroll.borrow();
        for (key, y, frames) in pending {
            let frames = frames.saturating_sub(1);
            let tall_enough = mem.max.get(&key).is_some_and(|max| *max >= y - 1.0);
            if tall_enough || frames == 0 {
                fire.push((key, y));
            } else {
                keep.push((key, y, frames));
            }
        }
    }
    ui.feature_mut::<crate::Catalog>().pending_restore = keep;
    for (key, y) in fire {
        tx.scroll_to_instant(key, 0.0, y);
    }
}

pub fn setup(ui: &mut Ui, _: &Waker) {
    let recents: Vec<CatalogEntry> = ui.storage().load(actions::RECENTS_KEY);
    let cache_gen = ui.cache.generation();
    let st = ui.feature_mut::<crate::Catalog>();
    st.recents = recents;
    st.text_seen = st.search_edit.text.clone();
    st.cache_gen_seen = cache_gen;
}

/// After a location change: queue the scroll positions this page had for restoration and
/// start detail/catalog reads immediately so frame 0 shows cached pages with zero flash.
pub fn navigated(ui: &mut Ui, _: &mut Tx) {
    let location = ui.nav.location().clone();
    let keys = scroller_keys_for(ui, &location);
    {
        let st = ui.feature_mut::<crate::Catalog>();
        st.pending_restore.clear();
        st.detail_filter_open = false;
        st.detail_filter.replace_text("");
        st.detail_sort = TrackSort::Track;
        st.detail_added = false;
        let mem = st.scroll.borrow();
        for key in keys {
            if let Some(pos) = mem.positions.get(&key)
                && pos[1] > 1.0
            {
                st.pending_restore.push((key.clone(), pos[1], 120));
            }
        }
    }
    if let Location::Detail(container) = &location {
        let wanted = detail_key(ui, container);
        let matches = {
            let st = ui.feature::<crate::Catalog>();
            st.detail.key.as_deref() == Some(wanted.as_str()) || st.detail.loading.as_deref() == Some(wanted.as_str())
        };
        if !matches {
            let st = ui.feature_mut::<crate::Catalog>();
            st.detail.clear();
            st.detail_tracks = Rc::new(Vec::new());
            st.detail_total_ms = 0.0;
            st.detail_tracks_rev = u64::MAX;
            st.detail_shown = Rc::new(Vec::new());
            st.detail_shown_key.clear();
        }
    }
    ensure_location_reads(ui, &location);
    rebuild_detail_shown(ui);
    light_page(ui, &location);
}

fn scroller_keys_for(ui: &Ui, location: &Location) -> Vec<String> {
    if matches!(location, Location::Library { .. }) && actions::search_route(ui).is_none() {
        return Vec::new();
    }
    match location {
        Location::Home => vec!["catalog-home-scroll".into()],
        Location::Browse => vec!["catalog-browse-scroll".into()],
        Location::Radio => vec!["catalog-radio-scroll".into()],
        Location::Search { .. } => vec!["catalog-search-scroll".into()],
        Location::Library { .. } => vec![LIBRARY_SCROLL.into()],
        Location::Detail(container) => vec![format!("catalog-detail-scroll:{}", container.id)],
        Location::Artist(artist) => vec![crate::artist::scroll_key(artist)],
        _ => Vec::new(),
    }
}

/// The per-frame hook. It keeps to comparisons and small copies; work happens in backend tasks.
pub fn poll(ui: &mut Ui, _now: f64, tx: &mut Tx) -> bool {
    let cache_gen = ui.cache.generation();
    if ui.feature::<crate::Catalog>().cache_gen_seen != cache_gen {
        let st = ui.feature_mut::<crate::Catalog>();
        st.cache_gen_seen = cache_gen;
        st.home.clear();
        st.browse.clear();
        st.radio.clear();
        st.shelves_rest_loading = None;
        st.detail.clear();
        st.detail_rest = DetailRest::default();
        st.artist.clear();
        st.provider_library = Default::default();
        st.instant.clear();
        st.detail_tracks = Rc::new(Vec::new());
        st.detail_total_ms = 0.0;
        st.detail_tracks_rev = u64::MAX;
        st.detail_shown = Rc::new(Vec::new());
        st.detail_shown_key.clear();
    }

    adopt_search_location(ui);
    let location = ui.nav.location().clone();
    let streaming = actions::search_route(ui).is_some();

    let mut arm_search = false;
    let mut focus = false;
    {
        let st = ui.feature_mut::<crate::Catalog>();
        let edit = if streaming { &st.search_edit } else { &st.local_edit };
        let text = edit.text.clone();
        let focused = edit.focused;
        if focused && !st.focus_was {
            st.dismissed = false;
        }
        st.focus_was = focused;
        if streaming && text != st.text_seen {
            st.text_seen = text.clone();
            arm_search = true;
        }
        if streaming && text.trim() != st.query_for_active {
            st.query_for_active = text.trim().to_owned();
            st.active_key = None;
        }
        if st.focus_requests != st.focus_requests_seen {
            st.focus_requests_seen = st.focus_requests;
            focus = true;
        }
    }
    if focus {
        tx.focus_when_shown("catalog-search-input", false);
    }
    if arm_search {
        let query = ui.feature::<crate::Catalog>().search_edit.text.clone();
        if matches!(ui.nav.location(), Location::Search { .. }) {
            ui.nav.edit_search(&query);
        }
        search_timer(ui, tx);
    }

    if let Some(route) = actions::search_route(ui) {
        let auth = authorized(ui, route);
        let changed = ui.feature::<crate::Catalog>().auth_seen.get(&route).is_none_or(|had| *had != auth);
        if changed {
            ui.feature_mut::<crate::Catalog>().auth_seen.insert(route, auth);
            if !ui.feature::<crate::Catalog>().search_edit.text.trim().is_empty() {
                search_timer(ui, tx);
            }
        }
    }

    ensure_location_reads(ui, &location);
    if streaming && matches!(location, Location::Library { .. }) {
        ensure_library_rest(ui);
    }
    rebuild_detail_shown(ui);
    light_page(ui, &location);
    restore_scroll(ui, tx);
    false
}

/// Cmd/Ctrl+K focuses the shell search everywhere.
pub fn key(ui: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    let command = if cfg!(target_os = "macos") { event.mods.cmd } else { event.mods.ctrl };
    if !command || event.mods.alt {
        return false;
    }
    let is_k = match &event.key {
        Key::Command(c) => c.eq_ignore_ascii_case(&'k'),
        Key::Text(text) => text.eq_ignore_ascii_case("k"),
        _ => false,
    };
    if !is_k {
        return false;
    }
    ui.without_motion(tx, |ui, tx| {
        let streaming = actions::search_route(ui).is_some();
        let st = ui.feature_mut::<crate::Catalog>();
        st.dismissed = false;
        if streaming {
            let end = st.search_edit.text.len();
            st.search_edit.anchor = 0;
            st.search_edit.focus = end;
        } else {
            let end = st.local_edit.text.len();
            st.local_edit.anchor = 0;
            st.local_edit.focus = end;
        }
        tx.focus_when_shown("catalog-search-input", false);
    });
    true
}

/// Plain Up/Down scroll the focused catalog page, as the browser scrolls the nearest scrollable
/// ancestor of a focused row.
pub fn arrow_key(ui: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    let path = tx.focused_path().map(str::to_owned);
    let mem = ui.feature::<crate::Catalog>().scroll.borrow();
    cadence_widgets::stage::arrow_scroll(&mem, path.as_deref(), event, tx)
}
