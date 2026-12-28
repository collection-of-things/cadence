//! The panel that hangs from the search field: the top hit in its cover's colour, a few rows per
//! type, and “See all results” pinned under them.

use cadence_glass::Glass;
use cadence_protocol::{ArtworkRef, CatalogEntry, CatalogEntryKind as Kind, PlaybackStatus, RouteId};
use cadence_ui::{Ui, metrics, tokens, tokens::font};
use cadence_widgets::{ButtonKind, Icon, art::artwork, button, icon, motion};
use rune::{Anim, Color, Cursor, El, ScrollSpec, Shadow, Span, Spring, Transition, Tx, col, el, row, text};

use crate::actions;
use crate::rank::{self, Item};
use crate::search::{PanelRow, group_title, needs_sign_in, panel_limit, panel_rows, selected_index};
use crate::search_view::take_row;
use crate::state::SearchResults;

/// The scrolling list, for bringing the keyboard's row into view.
pub const LIST: &str = "catalog-search-list";

pub fn row_key(row: &PanelRow) -> String {
    format!("search-row-{}", row.key())
}

pub fn art_of(entry: &CatalogEntry) -> Option<&ArtworkRef> {
    match entry {
        CatalogEntry::Song { track } => track.artwork.as_ref(),
        CatalogEntry::Album { album } => album.artwork.as_ref(),
        CatalogEntry::Playlist { playlist } => playlist.artwork.as_ref(),
        CatalogEntry::Artist { artist } => artist.artwork.as_ref(),
        CatalogEntry::Station { station } => station.artwork.as_ref(),
    }
}

/// The line under a result's name. Empty when there is nothing to add.
pub fn sub_of(item: &Item) -> String {
    let joined = |a: &str, b: &str| [a, b].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
    match &item.entry {
        CatalogEntry::Song { .. } => joined(&item.secondary, &item.tertiary),
        CatalogEntry::Album { album } => joined(&item.secondary, &album.year.map(|year| format!("{year:.0}")).unwrap_or_default()),
        CatalogEntry::Playlist { .. } => item.secondary.clone(),
        // The genre tells apart artists who share a name.
        CatalogEntry::Artist { artist } => artist.genre.clone().unwrap_or_default(),
        CatalogEntry::Station { station } => station.subtitle.clone().unwrap_or_default(),
    }
}

/// `name` with the parts that match `query` brighter and heavier.
fn highlighted(name: &str, query: &str) -> El {
    let t = tokens();
    let mut spans = Vec::new();
    let mut at = 0;
    for (part, hit) in rank::highlight(name, query) {
        let end = at + part.len();
        if hit {
            spans.push(Span::new(at, end).color(t.t1).weight(650.0));
        }
        at = end;
    }
    text(name.to_owned()).font(font::body(550.0)).color(t.t2).spans(spans).truncate()
}

pub fn kbd(label: &str) -> El {
    text(label.to_owned())
        .font(font::micro(650.0))
        .color(tokens().t2)
        .h(19.0)
        .min_w(19.0)
        .px(5.0)
        .center()
        .radius(5.0)
        .align_y(rune::Align::Center)
        .fill(Color::WHITE.alpha(0.08))
}

/// The round Play button of the best match.
fn play_disc(ui: &Ui, key: &str, title: &str) -> El {
    el().key(key.to_owned())
        .role("button")
        .label(format!("Play {title}"))
        .cursor(Cursor::Pointer)
        .size(42.0, 42.0)
        .radius(21.0)
        .center()
        .fill(ui.paper())
        .hover_fill(Color::WHITE)
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .press_scale(0.94)
        .press_motion(motion::PRESS, motion::PRESS)
        .child(icon(Icon::Play, 18.0, ui.accent_ink()).ml(2.0))
}

fn thumb(ui: &Ui, item: &Item, size: f32, radius: f32, rim: f32) -> El {
    let radius = if item.kind == Kind::Artist { size / 2.0 } else { radius };
    el().key("thumb").size(size, size).radius(radius).shadow_outside().child(artwork(ui, art_of(&item.entry), size, radius)).child(
        el().key("thumb-rim")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .radius(radius)
            .border(1.0, Color::WHITE.alpha(rim))
            .a11y_hidden(),
    )
}

fn plays(kind: Kind) -> bool {
    matches!(kind, Kind::Song | Kind::Station)
}

/// What every row shares: what it is called, and that pointing at it selects it.
fn option(out: El, label: &str, panel_row: &PanelRow, results: &SearchResults, selected: bool) -> El {
    let (pointed, pressed, results) = (panel_row.key(), panel_row.clone(), results.clone());
    out.key(row_key(panel_row))
        .role("option")
        .label(label.to_owned())
        .a11y_selected(selected)
        .cursor(Cursor::Pointer)
        .on_hover(move |ui: &mut Ui| ui.feature_mut::<crate::Catalog>().active_key = Some(pointed.clone()))
        .on_press(move |ui: &mut Ui, tx: &mut Tx| take_row(ui, tx, &pressed, &results, false))
}

fn credit(item: &Item, line: &str) -> El {
    let face = font::caption(400.0);
    let ink = tokens().on_glass;
    match cadence_widgets::credits::Credit::entry(&item.entry) {
        Some(by) => by.line(line, face, ink),
        None => text(line.to_owned()).font(face).color(ink).truncate(),
    }
}

/// The best match: a card of its own.
fn top_row(ui: &Ui, item: &Item, panel_row: &PanelRow, results: &SearchResults, selected: bool) -> El {
    let t = tokens();
    let sub = sub_of(item);
    let (play, play_results) = (panel_row.clone(), results.clone());
    let mut words = col()
        .grow(1.0)
        .shrink()
        .gap(1.0)
        .child(text(rank::kind_label(item.kind).to_uppercase()).font(font::caps(650.0)).color(Color::WHITE.alpha(0.72)).single_line())
        .child(text(item.name.to_string()).font(font::title_3(700.0)).color(t.t1).truncate());
    if !sub.is_empty() {
        words = words.child(credit(item, &sub));
    }
    let card = row()
        .w_full()
        .center_y()
        .gap(14.0)
        .padding(12.0)
        .pr(14.0)
        .mb(4.0)
        .radius(14.0)
        .motion(Spring::NONE)
        .fill(if selected { t.glass_on } else { Color::WHITE.alpha(0.08) })
        .child(thumb(ui, item, 64.0, 10.0, 0.1).box_shadow(Shadow {
            y: 8.0,
            blur: 20.0,
            spread: -8.0,
            color: Color::BLACK.alpha(0.6),
            ..Shadow::default()
        }))
        .child(words)
        .child(
            play_disc(ui, "top-play", &item.name).on_press(move |ui: &mut Ui, tx: &mut Tx| take_row(ui, tx, &play, &play_results, true)),
        );
    option(card, &format!("{}, {sub}", item.name), panel_row, results, selected)
}

fn item_row(ui: &Ui, item: &Item, panel_row: &PanelRow, results: &SearchResults, selected: bool) -> El {
    let t = tokens();
    let sub = sub_of(item);
    let kind = rank::kind_label(item.kind);
    // Artists say what they are, then their genre: "Artist · Grunge".
    let line = match (item.kind, sub.is_empty()) {
        (_, true) => kind.to_owned(),
        (Kind::Artist, false) => format!("{kind} · {sub}"),
        _ => sub,
    };
    let current = matches!(&item.entry, CatalogEntry::Song { track } if ui.player.track().is_some_and(|now| now.id == track.id));
    let mut out = row()
        .w_full()
        .min_h(48.0)
        .center_y()
        .gap(12.0)
        .px(10.0)
        .py(6.0)
        .radius(11.0)
        .motion(Spring::NONE)
        .child(thumb(ui, item, 36.0, 7.0, 0.08))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(1.0)
                .child(highlighted(&item.name, &results.query))
                .child(credit(item, &line)),
        );
    if current && ui.player.snapshot.status == PlaybackStatus::Playing {
        out = out.child(cadence_widgets::now_bars(ui.moves(), ui.accent()));
    }
    if selected {
        out = out.fill(t.glass_on).child(
            row()
                .center_y()
                .gap(6.0)
                .child(text(if plays(item.kind) { "Play" } else { "Open" }).font(font::caption(400.0)).color(t.t2).single_line())
                .child(kbd("↩")),
        );
    }
    option(out, &format!("{}, {line}", item.name), panel_row, results, selected)
}

fn see_all_row(results: &SearchResults, selected: bool) -> El {
    let t = tokens();
    let label = format!("See all results for “{}”", results.query);
    let out = row()
        .w_full()
        .min_h(40.0)
        .center_y()
        .gap(12.0)
        .px(18.0)
        .py(4.0)
        .fill(if selected { t.glass_on } else { Color::WHITE.alpha(0.04) })
        .child(el().size(36.0, 30.0).center().child(icon(Icon::Search, 15.0, t.t2)))
        .child(text(label.clone()).font(font::body(550.0)).color(t.t1).truncate().grow(1.0).shrink())
        .child(text("⇧ ↩").font(font::body(400.0)).color(t.on_glass).single_line());
    col().w_full().child(hairline()).child(option(out, &label, &PanelRow::All, results, selected))
}

fn recent_tile(ui: &Ui, item: &Item, panel_row: &PanelRow, results: &SearchResults, selected: bool) -> El {
    let t = tokens();
    let mut tile = col()
        .w(100.0)
        .items_center()
        .gap(2.0)
        .px(6.0)
        .pt(10.0)
        .pb(9.0)
        .radius(14.0)
        .motion(Spring::NONE)
        .child(el().pb(7.0).child(thumb(ui, item, 72.0, 10.0, 0.1).box_shadow(Shadow {
            y: 8.0,
            blur: 18.0,
            spread: -8.0,
            color: Color::BLACK.alpha(0.6),
            ..Shadow::default()
        })))
        .child(
            text(item.name.to_string())
                .font(rune::TextStyle { line_height: 12.0 * 1.3, ..font::caption(650.0) })
                .color(t.t1)
                .w_full()
                .align(rune::Align::Center)
                .wrap()
                .max_lines(2),
        )
        .child(text(rank::kind_label(item.kind)).font(font::micro(400.0)).color(t.on_glass).single_line());
    if selected {
        tile = tile.fill(t.glass_on);
    }
    option(tile, &format!("{}, {}", item.name, rank::kind_label(item.kind)), panel_row, results, selected)
}

fn hairline() -> El {
    el().h(1.0).w_full().fill(Color::WHITE.alpha(0.1)).a11y_hidden()
}

/// A heading and a line under it, with something to press when that can help.
fn message(title: Option<String>, body: String, action: Option<El>) -> El {
    let t = tokens();
    let mut out = col().key("search-empty").w_full().gap(4.0).px(14.0).py(22.0);
    if let Some(title) = title {
        out = out.child(text(title).font(font::body(650.0)).color(t.t1).wrap());
    }
    out = out.child(text(body).font(font::small(400.0)).color(t.on_glass).wrap());
    if let Some(action) = action {
        out = out.child(row().pt(10.0).child(action));
    }
    out
}

/// What the panel says when no result matches, or none can.
fn nothing_found(ui: &Ui, results: &SearchResults, route: Option<RouteId>) -> El {
    let place = route.map(cadence_ui::routes::route_label).unwrap_or("the catalog");
    let Some(error) = &results.error else {
        return if results.settled {
            message(
                Some(format!("No results for “{}”", results.query)),
                "Check the spelling, or try an artist, song or album name.".into(),
                None,
            )
        } else {
            message(None, format!("Searching {place}…"), None)
        };
    };
    if needs_sign_in(error) {
        let sign_in = button(ButtonKind::Primary(ui.paper()), "catalog-search-panel-signin", "Sign in", false, move |ui: &mut Ui, _| {
            if let Some(route) = route {
                ui.sign_in(route);
            }
        });
        return message(Some(format!("Sign in to search {place}")), "Results appear here once you're signed in.".into(), Some(sign_in));
    }
    let query = results.query.clone();
    let retry = button(ButtonKind::Secondary, "catalog-search-panel-retry", "Try again", false, move |ui: &mut Ui, _| {
        if let Some(route) = actions::search_route(ui) {
            let instant = ui.feature_mut::<crate::Catalog>().instant.entry(route).or_default();
            instant.errors.remove(&query);
            instant.inflight.remove(&query);
            crate::load::fetch_search(ui, route, &query);
        }
    })
    // The panel is open for as long as the field has the focus.
    .preserve_focus_on_press(true);
    message(Some(format!("Couldn't search {place}")), error.clone(), Some(retry))
}

/// The groups of a query's results, in the order the keyboard walks them.
fn groups(ui: &Ui, results: &SearchResults, selected: Option<usize>) -> Vec<El> {
    let t = tokens();
    let mut out = Vec::new();
    let mut index = 0;
    let top = results.top.as_ref().map(|hit| hit.item.clone());
    if let Some(item) = &top {
        let panel_row = PanelRow::Item { item: item.clone() };
        out.push(top_row(ui, item, &panel_row, results, selected == Some(0)));
        index += 1;
    }
    for section in results.sections.iter() {
        let limit = panel_limit(section.kind) + usize::from(top.as_ref().is_some_and(|top| top.kind == section.kind));
        let rows = section.items.iter().filter(|hit| top.as_ref().is_none_or(|top| top.key != hit.item.key)).take(limit);
        let mut group = col().key(format!("search-group-{}", rank::kind_label(section.kind))).w_full();
        let before = index;
        let glyph = match section.kind {
            Kind::Song => Icon::Song,
            Kind::Artist => Icon::Artist,
            Kind::Album => Icon::Albums,
            Kind::Playlist => Icon::Note,
            Kind::Station => Icon::Radio,
        };
        group = group.child(
            row()
                .center_y()
                .gap(6.0)
                .px(10.0)
                .pt(10.0)
                .pb(5.0)
                .child(icon(glyph, 13.0, t.on_glass))
                .child(text(group_title(section)).font(font::caption(650.0)).color(t.on_glass).single_line()),
        );
        for hit in rows {
            let panel_row = PanelRow::Item { item: hit.item.clone() };
            group = group.child(item_row(ui, &hit.item, &panel_row, results, selected == Some(index)));
            index += 1;
        }
        if index > before {
            out.push(group);
        }
    }
    out
}

/// The panel, `width` wide like the field it hangs from.
pub fn panel(ui: &Ui, width: f32, window_h: f32, results: &SearchResults) -> El {
    let t = tokens();
    let route = actions::search_route(ui);
    let st = ui.feature::<crate::Catalog>();
    let rows = panel_rows(results, &st.recents, route);
    let selected = selected_index(&rows, st.active_key.as_deref());

    let mut list = col().w_full().padding(8.0).gap(2.0);
    if results.query.is_empty() {
        if rows.is_empty() {
            let place = route.map(cadence_ui::routes::route_label).unwrap_or("the catalog");
            list = list.child(message(Some(format!("Search {place}")), "Songs, artists, albums, playlists and radio.".into(), None));
        } else {
            let mut rail = row().key("catalog-recents-rail").w_full().scroll_x().gap(4.0).px(2.0).pt(2.0).pb(6.0);
            for (index, panel_row) in rows.iter().enumerate() {
                if let PanelRow::Item { item } = panel_row {
                    rail = rail.child(recent_tile(ui, item, panel_row, results, selected == Some(index)));
                }
            }
            list =
                list.child(text("Recent").font(font::caption(650.0)).color(t.on_glass).single_line().px(10.0).pt(10.0).pb(5.0)).child(rail);
        }
    } else if results.all.is_empty() {
        list = list.child(nothing_found(ui, results, route));
    } else {
        list = list.children(groups(ui, results, selected));
    }

    let max_h = (window_h - metrics::PLAYER_CLEAR - 78.0 - 36.0).min(540.0);
    let footed = selected.is_some_and(|index| index < rows.len());
    let foot = if footed { 0.0 } else { 20.0 };
    let mut body = col().key("body").w_full().max_h(max_h).clip_corners([20.0, 20.0, foot, foot]).instant_changes().child(
        col().key(LIST).role("listbox").label("Search results").w_full().min_h(0.0).shrink().scroll(ScrollSpec::default()).child(list),
    );
    if !results.all.is_empty() {
        body = body.child(see_all_row(results, selected == Some(rows.len() - 1)));
    }

    let width = width.max(362.0);
    let mut pop = Glass::THICK
        .from(col().key("catalog-search-pop").radius(20.0).continuous_corners(), "search-panel", "catalog-search-shell")
        // Over the page, which must not get the presses and hover beside the results.
        .no_window_drag()
        .w(width)
        .transition(Transition::asymmetric(Transition::none(), if ui.moves() { Transition::opacity() } else { Transition::none() }))
        .transition_opacity_motion(Anim::INSTANT, motion::MENU_LEAVE)
        .preserve_focus_on_press(true)
        .child(cadence_widgets::menu::contents(ui, body));
    if let Some(selected) = selected.and_then(|index| rows.get(index)) {
        pop = pop.child(footer(selected, !results.query.is_empty(), width));
    }
    pop
}

/// What the keys do for the selected row.
fn footer(selected: &PanelRow, has_query: bool, width: f32) -> El {
    let t = tokens();
    let kind = match selected {
        PanelRow::Item { item } => Some(item.kind),
        PanelRow::All => None,
    };
    let plays = kind.is_some_and(plays);
    let hint = |keys: &[&str], what: &str| {
        row()
            .gap(6.0)
            .center_y()
            .child(row().gap(6.0).children(keys.iter().map(|key| kbd(key)).collect::<Vec<_>>()))
            .child(text(what.to_owned()).font(font::caption(400.0)).color(t.on_glass).single_line())
    };
    let mut keys = row()
        .w_full()
        .center_y()
        .gap(16.0)
        .px(16.0)
        .py(8.0)
        .fill(Color::BLACK.alpha(0.12))
        .corners([0.0, 0.0, 20.0, 20.0])
        .child(hint(if has_query { &["↑", "↓"] } else { &["←", "→"] }, "Move"))
        .child(hint(&["↩"], if plays { "Play" } else { "Open" }));
    if kind.is_some() && !plays {
        keys = keys.child(hint(&[if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" }, "↩"], "Play"));
    }
    if width > 400.0 {
        keys = keys.child(el().grow(1.0)).child(hint(&["esc"], "Close"));
    }
    col().key("catalog-search-footer").w_full().a11y_hidden().instant_changes().child(hairline()).child(keys)
}
