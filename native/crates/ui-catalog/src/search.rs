//! Instant search derivation, keyboard ordering and result rendering helpers.

use std::rc::Rc;

use cadence_protocol::{CatalogEntry, RouteId};
use cadence_ui::Ui;

use crate::rank::{self, Group, Item};
use crate::state::{RECENTS_SHOWN, SearchResults};
use cadence_protocol::CatalogEntryKind as Kind;

/// Ranks the current query against its cache, falling back to the local pool while it loads.
pub fn results_for(ui: &Ui, route: Option<RouteId>, text: &str) -> SearchResults {
    let query = text.trim().to_owned();
    let empty = SearchResults {
        query: query.clone(),
        all: Rc::new(Vec::new()),
        top: None,
        sections: Rc::new(Vec::new()),
        settled: true,
        error: None,
    };
    let Some(route) = route else { return empty };
    if query.is_empty() {
        return empty;
    }
    let st = ui.feature::<crate::Catalog>();
    let Some(route_state) = st.instant.get(&route) else { return empty };
    let error = route_state.errors.get(&query).cloned();
    let cached = route_state.cache.get(&query).cloned();
    let has_cached = cached.is_some();
    let all = if let Some(cached) = cached {
        cached
    } else {
        let pool_keys = route_state.pool.keys().cloned().collect::<std::collections::HashSet<_>>();
        // Recent picks are known before any request. As in the TypeScript, they precede the
        // provider pool in insertion order, but a pool entry wins a duplicate key.
        let mut items = st
            .recents
            .iter()
            .filter(|entry| crate::state::entry_route(entry) == route)
            .map(|entry| Rc::new(Item::new(entry.clone(), 0.3)))
            .filter(|item| !pool_keys.contains(item.key.as_ref()))
            .collect::<Vec<_>>();
        items.extend(route_state.pool_order.iter().filter_map(|key| route_state.pool.get(key).cloned()));
        Rc::new(rank::rank(&query, items.iter()))
    };
    let mut copy = all.clone();
    if error.is_some() {
        copy = Rc::new(Vec::new());
    }
    let sections = Rc::new(rank::group(&copy));
    let top = rank::top_hit(&copy).cloned();
    SearchResults { query, all: copy, top, sections, settled: has_cached || error.is_some(), error }
}

/// One row in the keyboard/pointer order of the floating panel.
#[derive(Clone, Debug)]
pub enum PanelRow {
    Item { item: Rc<Item> },
    All,
}

impl PanelRow {
    pub fn key(&self) -> String {
        match self {
            Self::Item { item } => item.key.to_string(),
            Self::All => "all".to_owned(),
        }
    }
}

/// Rows per type in the panel; the top hit's type gets one more.
pub fn panel_limit(kind: Kind) -> usize {
    match kind {
        Kind::Song => 3,
        Kind::Artist | Kind::Album | Kind::Playlist => 2,
        Kind::Station => 1,
    }
}

/// The React app's flat selection order: the top hit, a few rows per type, then
/// “See all results” only when there is anything to see.
pub fn panel_rows(results: &SearchResults, recents: &[CatalogEntry], route: Option<RouteId>) -> Vec<PanelRow> {
    let mut rows = Vec::new();
    if results.query.is_empty() {
        let Some(route) = route else { return rows };
        let mut count = 0;
        let mut seen = std::collections::HashSet::new();
        for entry in recents.iter().filter(|entry| crate::state::entry_route(entry) == route) {
            if count >= RECENTS_SHOWN {
                break;
            }
            let item = Rc::new(Item::new(entry.clone(), 0.0));
            if seen.insert(item.key.to_string()) {
                count += 1;
                rows.push(PanelRow::Item { item });
            }
        }
        return rows;
    }
    let top = results.top.as_ref().map(|hit| hit.item.clone());
    if let Some(top) = &top {
        rows.push(PanelRow::Item { item: top.clone() });
    }
    for section in results.sections.iter() {
        let extra = usize::from(top.as_ref().is_some_and(|top| top.kind == section.kind));
        let limit = panel_limit(section.kind) + extra;
        let mut taken = 0;
        for hit in &section.items {
            if top.as_ref().is_some_and(|top| top.key == hit.item.key) {
                continue;
            }
            if taken >= limit {
                break;
            }
            taken += 1;
            rows.push(PanelRow::Item { item: hit.item.clone() });
        }
    }
    if !results.all.is_empty() {
        rows.push(PanelRow::All);
    }
    rows
}

/// Keyboard position, matching `selectedIndex` in `SearchPanel`: no deliberate
/// choice means the first row, and a vanished choice falls back to “all”.
pub fn selected_index(rows: &[PanelRow], active_key: Option<&str>) -> Option<usize> {
    if rows.is_empty() {
        return None;
    }
    let Some(key) = active_key else { return Some(0) };
    rows.iter().position(|row| row.key() == key).or_else(|| rows.iter().position(|row| matches!(row, PanelRow::All))).or(Some(0))
}

/// True when a failure means signing in, which retrying will not fix.
pub fn needs_sign_in(message: &str) -> bool {
    let lower = message.to_lowercase().replace('-', " ");
    lower.contains("sign in")
        || lower.contains("signin")
        || lower.contains("authoriz")
        || lower.contains("unauth")
        || lower.contains("401")
        || lower.contains("403")
}

pub fn kind_order() -> [Kind; 4] {
    [Kind::Song, Kind::Album, Kind::Artist, Kind::Playlist]
}

pub fn group_title(group: &Group) -> &'static str {
    rank::kind_title(group.kind)
}
