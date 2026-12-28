//! The library page: Albums, Artists and Songs under one header with search, folder management
//! and scan progress. Songs and the grids are virtual; artists filter client-side.

use std::borrow::Cow;
use std::sync::Arc;

use cadence_protocol::{OriginKind, PlaybackStatus, QueueOrigin, ScanPhase, TrackRef};
use cadence_ui::{LibraryTab, Location, Ui, tokens, tokens::font};
use cadence_widgets::card_look::look;
use cadence_widgets::{CardActions, Icon, icon, motion, skeleton};
use rune::{Color, Cursor, Cx, El, FileDialogOptions, GrowthSpec, Tx, col, el, row, text};

use crate::state::Library;
use cadence_widgets::stage::{list_scroll, narrow_tracks, stage_pad};

fn tab_title(tab: LibraryTab) -> &'static str {
    match tab {
        LibraryTab::Albums => "Albums",
        LibraryTab::Artists => "Artists",
        LibraryTab::Songs | LibraryTab::Playlists => "Songs",
    }
}

/// The pill buttons of the library bar (`btn btn-ghost` restyled by `.lib .lib-bar .btn`).
fn lib_button(
    key: impl Into<String>,
    label_text: impl Into<std::rc::Rc<str>>,
    leading: Option<El>,
    action: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let t = tokens();
    let label_text = label_text.into();
    let mut content = row().key("content").center_y().gap(7.0);
    if let Some(leading) = leading {
        content = content.child(leading.group_color(t.t1));
    }
    content = content.child(text(label_text.clone()).font(font::small(650.0)).color(t.t2).group_color(t.t1).single_line());
    el().key(key.into())
        .role("button")
        .label(label_text.to_string())
        .focusable(true)
        .cursor(Cursor::Pointer)
        .h(32.0)
        .px(14.0)
        .radius(16.0)
        .center()
        .hover_group()
        .fill(t.well)
        .hover_fill(t.well_hi)
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .press_scale(0.965)
        .press_motion(motion::PRESS, motion::PRESS)
        .focus_ring(2.0, 2.0, t.focus_ring)
        .child(content)
        .on_press(action)
}

/// One row of the folders panel: the path in mono, a quiet remove cross.
fn root_row(path: &str) -> El {
    let t = tokens();
    let owned = path.to_owned();
    row()
        .key(format!("root-{path}"))
        .w_full()
        .center_y()
        .gap(8.0)
        .child(text(path.to_owned()).font(font::caption(400.0)).color(t.t2).grow(1.0).shrink().truncate().help(path.to_owned()))
        .child(
            el().key("remove")
                .role("button")
                .label(format!("Remove {path}"))
                .focusable(true)
                .cursor(Cursor::Pointer)
                .px(8.0)
                .center()
                .child(text("×").font(font::small(400.0)).color(t.t2).single_line())
                .on_press(move |ui: &mut Ui, _: &mut Tx| {
                    let task = ui.backend().library_remove_roots(vec![owned.clone().into()]);
                    let path = owned.clone();
                    ui.run(task, move |ui, tx, result| match result {
                        Ok(()) => {
                            let st = ui.feature_mut::<Library>();
                            let mut roots = st.roots.as_ref().clone();
                            roots.retain(|r| r.as_os_str() != path.as_str());
                            st.roots = std::rc::Rc::new(roots);
                        }
                        Err(e) => ui.toast(tx, cadence_protocol::RouteId::Local, e.message, true),
                    });
                }),
        )
}

fn scan_bar(ui: &Ui) -> Option<El> {
    let scan = &ui.player.scan;
    if scan.phase != ScanPhase::Scanning {
        return None;
    }
    let t = tokens();
    let fraction = scan.total.map_or(0.05, |total| (scan.scanned as f32 / total.max(1) as f32).min(1.0));
    let label = match scan.total {
        Some(total) => format!("Scanning {}/{total}…", scan.scanned),
        None => format!("Scanning {}…", scan.scanned),
    };
    let fill = row()
        .key("scan-fill")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .a11y_hidden()
        .child(el().key("fill").grow(fraction.max(0.001)).h_full().fill(ui.accent().alpha(0.35)))
        .child(el().key("rest").grow((1.0 - fraction).max(0.001)).h_full());
    Some(
        el().key("scan").w_full().h(20.0).radius(10.0).clip_rounded(10.0).fill(t.well).label("Library scan progress").child(fill).child(
            row()
                .key("scan-label")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .a11y_hidden()
                .child(text(label).font(font::tabular(font::caption(400.0))).color(t.t3).single_line()),
        ),
    )
}

// --- songs -------------------------------------------------------------------

fn track_head(ui: &Ui, cx: &Cx<Ui>) -> El {
    let t = tokens();
    let narrow = cadence_widgets::stage::narrow_tracks(ui, cx);
    let header = |key: &'static str, label: &'static str| text(label).font(font::caption(550.0)).color(t.t3).truncate().key(key);
    let mut head = row()
        .key("track-head")
        .w_full()
        .h(28.0)
        .center_y()
        .gap(14.0)
        .pl(28.0)
        .pr(10.0)
        .mb(4.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair_soft)
        .a11y_hidden()
        .child(el().key("num").w(36.0).pr(4.0).justify_end().child(header("h-num", "#")))
        .child(el().key("art").w(42.0))
        .child(el().key("title").w(0.0).grow(if narrow { 1.0 } else { 1.4 }).shrink().min_w(0.0).child(header("h-title", "Title")))
        .children((cadence_widgets::TrackRowVariant::list(ui, cx) == cadence_widgets::TrackRowVariant::List).then(|| {
            el().key("artist").w(0.0).grow(if narrow { 0.8 } else { 1.0 }).shrink().min_w(0.0).child(header("h-artist", "Artist"))
        }));
    if !narrow {
        head = head.child(el().key("album").w(0.0).grow(1.0).shrink().min_w(0.0).child(header("h-album", "Album")));
    }
    head.child(el().key("time").w(if narrow { 56.0 } else { 64.0 }).justify_end().child(header("h-time", "Time")))
        .child(el().key("menu").w(40.0))
}

fn song_row(ui: &Ui, index: usize, narrow: bool, variant: cadence_widgets::TrackRowVariant) -> El {
    let st = ui.feature::<Library>();
    let Some(tracks) = st.songs.value.clone() else { return el() };
    let Some(track) = tracks.get(index).cloned() else { return el() };
    track_row_list(ui, tracks, index, track, narrow, variant)
}

/// A library-list row: playing it replaces the queue with the shown list.
fn track_row_list(
    ui: &Ui,
    tracks: std::rc::Rc<Vec<Arc<TrackRef>>>,
    index: usize,
    track: Arc<TrackRef>,
    narrow: bool,
    variant: cadence_widgets::TrackRowVariant,
) -> El {
    let current = ui.player.track().is_some_and(|t| t.id == track.id);
    let playing = current && ui.player.snapshot.status == PlaybackStatus::Playing;
    let favorite = ui.collection.is_favorite(&track.id);
    let row = cadence_widgets::TrackRow::new(track, index)
        .variant(variant)
        .current(current, playing)
        .favorite(favorite)
        // `.tr-row-wrap`: a 51 px row with 5 px below it, a pitch of 56.
        .height(51.0)
        .narrow(narrow)
        .on_play(move |ui: &mut Ui, _: &mut Tx| {
            let origin = QueueOrigin { kind: OriginKind::Manual, id: None, name: None };
            ui.play_tracks(&tracks, index, Some(origin));
        })
        .build(ui);
    el().w_full().h(56.0).child(row)
}

fn songs_tab(ui: &Ui, cx: &Cx<Ui>, mem: &std::rc::Rc<std::cell::RefCell<cadence_widgets::stage::ScrollMem>>) -> El {
    let st = ui.feature::<Library>();
    if st.songs.value.is_none() {
        return skeleton_rows("songs-skeleton", 8);
    }
    let count = st.songs.value.as_deref().map_or(0, |t| t.len());
    if count == 0 {
        return status_line("No songs match.");
    }
    let version = st.songs.key.clone().unwrap_or_default();
    let variant = cadence_widgets::TrackRowVariant::list(ui, cx);
    let narrow = narrow_tracks(ui, cx);
    let rows = col()
        .key("songs-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            count,
            56.0,
            |ui: &Ui, row| {
                ui.feature::<Library>()
                    .songs
                    .value
                    .as_deref()
                    .and_then(|t| t.get(row))
                    .map_or(Cow::Owned(format!("missing-{row}")), |t| Cow::Owned(t.id.clone()))
            },
            move |ui: &Ui, row| song_row(ui, row, narrow, variant),
        )
        .virtual_rows_version(version);
    let content = col().key("songs-content").w_full().pb(cadence_ui::metrics::PLAYER_CLEAR + 60.0).child(track_head(ui, cx)).child(rows);
    list_scroll("lib-songs-scroll", mem, content)
}

/// Placeholder rows while the first read is out, as `SkeletonRows` renders.
fn skeleton_rows(key: &str, count: usize) -> El {
    let mut list = col().key(key).w_full().a11y_hidden();
    for index in 0..count {
        list = list.child(skeleton(format!("{key}-{index}"), 0.0, 42.0, 10.0).w_full().mb(4.0));
    }
    list
}

fn status_line(message: &'static str) -> El {
    text(message).font(font::body(400.0)).color(tokens().t3).key("lib-status").py(40.0).w_full().align(rune::Align::Center)
}

/// How far a grid's scroller reaches past the page's edges, so that it does not cut what a card has around it.
const BLEED: f32 = 20.0;

// --- albums ------------------------------------------------------------------

/// The grid of albums and artists: its width, its columns, and how wide a cover is drawn.
fn grid(ui: &Ui, cx: &Cx<Ui>, pad: f32) -> (f32, usize, f32) {
    let width = cadence_widgets::stage::container_w(ui, cx.window_size().0) - pad * 2.0;
    let (columns, side) = cadence_widgets::cards::grid(ui, width);
    (width, columns, side)
}

fn album_grid_row(ui: &Ui, columns: usize, side: f32, row_index: usize) -> El {
    let st = ui.feature::<Library>();
    let Some(albums) = st.lib_albums.value.clone() else { return el() };
    let mut line = row().key(format!("album-row-{row_index}")).w_full().gap(look(ui).gap).pb(look(ui).rows);
    for column in 0..columns {
        let index = row_index * columns + column;
        match albums.get(index) {
            Some(album) => {
                let by = match album.year {
                    Some(year) => format!("{} · {}", album.artist, year as u64),
                    None => album.artist.clone(),
                };
                line = line.child(crate::home::album_card(ui, album, "card", side, by));
            }
            None => line = line.child(el().key(format!("pad-{column}")).grow(1.0).shrink().min_w(0.0)),
        }
    }
    line
}

fn albums_tab(ui: &Ui, cx: &Cx<Ui>, pad: f32, mem: &std::rc::Rc<std::cell::RefCell<cadence_widgets::stage::ScrollMem>>) -> El {
    let st = ui.feature::<Library>();
    if st.lib_albums.value.is_none() {
        // Twelve square placeholders, as the React skeleton grid shows.
        let mut grid = col().key("albums-skeleton").w_full().a11y_hidden();
        for index in 0..4 {
            let mut line = row().key(format!("sk-row-{index}")).w_full().gap(look(ui).gap).mb(look(ui).rows + look(ui).words);
            for cell in 0..3 {
                line = line.child(skeleton(format!("sk-{index}-{cell}"), 0.0, 0.0, 8.0).grow(1.0).aspect_ratio(1.0));
            }
            grid = grid.child(line);
        }
        return grid;
    }
    let total = st.lib_albums.value.as_deref().map_or(0, |a| a.len());
    if total == 0 {
        return status_line("No albums match.");
    }
    let (width, columns, side) = grid(ui, cx, pad);
    let rows_count = total.div_ceil(columns);
    let version = format!("{}|{columns}|{width:.0}|{}", st.lib_albums.key.clone().unwrap_or_default(), ui.prefs.card_style.slug());
    let rows = col()
        .key("album-grid-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            rows_count,
            side + look(ui).words + look(ui).rows,
            move |_: &Ui, row| Cow::Owned(format!("arow-{row}")),
            move |ui: &Ui, row| album_grid_row(ui, columns, side, row),
        )
        .virtual_rows_version(version);
    let content = col().key("albums-content").w_full().px(BLEED).pt(10.0).pb(cadence_ui::metrics::PLAYER_CLEAR + 60.0).child(rows);
    list_scroll("lib-albums-scroll", mem, content).w(width + 2.0 * BLEED).ml(-BLEED)
}

// --- artists -----------------------------------------------------------------

/// One line of the artists grid: round portraits, as records are square sleeves.
fn artist_line(ui: &Ui, columns: usize, side: f32, line_index: usize) -> El {
    let st = ui.feature::<Library>();
    let plural = |count: u32, one: &str| format!("{count} {one}{}", if count == 1 { "" } else { "s" });
    let from = line_index * columns;
    let mut line = row().key(format!("artist-line-{line_index}")).w_full().gap(look(ui).gap).pb(look(ui).rows);
    for artist in st.artists_shown.iter().skip(from).take(columns) {
        let cover =
            st.artist_covers.get(&artist.name).map(|url| cadence_protocol::ArtworkRef { url: url.clone(), width: None, height: None });
        let name = artist.name.clone();
        let counts = format!("{} · {}", plural(artist.album_count, "album"), plural(artist.track_count, "song"));
        let actions = CardActions::open(format!("Open {name}"), move |ui, tx| ui.navigate(Location::LocalArtist(name.clone()), tx));
        line = line.child(cadence_widgets::round_card(
            ui,
            side,
            format!("artist-{}", artist.name),
            cover.as_ref(),
            artist.name.clone(),
            Some(counts),
            actions,
        ));
    }
    line
}

fn artists_tab(ui: &Ui, cx: &Cx<Ui>, pad: f32, mem: &std::rc::Rc<std::cell::RefCell<cadence_widgets::stage::ScrollMem>>) -> El {
    let st = ui.feature::<Library>();
    if st.artists.value.is_none() {
        return skeleton_rows("artists-skeleton", 8);
    }
    if st.artists_shown.is_empty() {
        return status_line("No artists match.");
    }
    let (width, columns, side) = grid(ui, cx, pad);
    let rows = col()
        .key("artist-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            st.artists_shown.len().div_ceil(columns),
            side + look(ui).words + look(ui).rows,
            |_: &Ui, line| Cow::Owned(format!("artist-line-{line}")),
            move |ui: &Ui, line| artist_line(ui, columns, side, line),
        )
        .virtual_rows_version(format!("{}|{columns}|{width:.0}|{}", st.artists_derived_key, ui.prefs.card_style.slug()));
    let content = col().key("artists-content").w_full().px(BLEED).pt(10.0).pb(cadence_ui::metrics::PLAYER_CLEAR + 60.0).child(rows);
    list_scroll("lib-artists-scroll", mem, content).w(width + 2.0 * BLEED).ml(-BLEED)
}

// --- the page ------------------------------------------------------------------

pub fn library(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let st = ui.feature::<Library>();
    let pad = stage_pad(ui, cx);
    let scan_margin = if cadence_widgets::stage::narrow_stage(ui, cx) { 24.0 } else { 32.0 };
    let window_w = cx.window_size().0;
    let tab = match ui.nav.location() {
        Location::Library { tab, .. } => *tab,
        _ => LibraryTab::Songs,
    };

    // Header: the tab's title and what the list holds, or what the filter is showing.
    let count_text = if !st.lib_query.is_empty() {
        format!("Results for “{}”", st.lib_query)
    } else if tab == LibraryTab::Artists {
        st.artists.value.as_deref().map_or(String::new(), |a| format!("{} {}", a.len(), if a.len() == 1 { "artist" } else { "artists" }))
    } else {
        st.counts.value.map_or(String::new(), |c| {
            format!(
                "{} {} · {} {}",
                c.albums,
                if c.albums == 1 { "album" } else { "albums" },
                c.tracks,
                if c.tracks == 1 { "song" } else { "songs" }
            )
        })
    };
    let head = row()
        .key("lib-head")
        .w_full()
        .px(pad)
        .items_baseline()
        .gap(12.0)
        .child(text(tab_title(tab)).role("heading").level(1).font(font::title_1(window_w, 700.0)).color(tokens().t1).single_line())
        .child(text(count_text).font(font::tabular(font::small(400.0))).color(tokens().t3).truncate().shrink());

    // Bar: capsule search, then the folder actions pushed to the trailing edge.
    let focused = st.lib_search.focused;
    let search = row()
        .key("lib-search")
        .h(34.0)
        .w(380.0)
        .shrink()
        .min_w(0.0)
        .center_y()
        .gap(8.0)
        .px(12.0)
        .radius(17.0)
        .fill(if focused { tokens().capsule_hi } else { tokens().capsule })
        .border(1.0, Color::WHITE.alpha(if focused { 0.16 } else { 0.07 }))
        .box_shadow(if focused {
            rune::Shadow { spread: 3.0, color: ui.accent().alpha(0.22), ..rune::Shadow::default() }
        } else {
            rune::Shadow { y: 1.0, color: Color::WHITE.alpha(0.06), inset: true, ..rune::Shadow::default() }
        })
        .motion(rune::Spring::new(0.32, 0.0))
        .child(icon(Icon::Search, 16.0, Color::WHITE.alpha(0.55)))
        .child(
            rune::text_input(&st.lib_search, font::small(400.0))
                .key("lib-search-input")
                .label("Search library")
                .placeholder("Search songs, artists, albums", tokens().t3)
                .color(tokens().t1)
                .caret_color(tokens().t1)
                .grow(1.0)
                .shrink()
                .single_line()
                .on_edit(|ui: &mut Ui| &mut ui.feature_mut::<Library>().lib_search)
                .on_input_key(|ui: &mut Ui, event, tx| {
                    // A plain search field keeps focus on Escape; the app's layers still get it.
                    if event.key == rune::Key::Escape {
                        ui.on_key(event, tx);
                        true
                    } else {
                        false
                    }
                }),
        );
    let add = lib_button("lib-add", "Add folders", Some(icon(Icon::Folder, 16.0, tokens().t2)), |_ui, tx| {
        tx.open_folder(
            FileDialogOptions { title: "Add music folder".into(), ..FileDialogOptions::default() },
            |ui: &mut Ui, result, tx: &mut Tx| match result {
                Ok(Some(path)) => {
                    let task = ui.backend().library_add_roots(vec![path]);
                    ui.run(task, |ui, tx, result| {
                        if let Err(e) = result {
                            ui.toast(tx, cadence_protocol::RouteId::Local, e.message, true);
                        }
                    });
                }
                Ok(None) => {}
                Err(e) => ui.toast(tx, cadence_protocol::RouteId::Local, e.to_string(), true),
            },
        );
    });
    let folders = lib_button("lib-folders", "Folders", None, |ui, _| {
        let roots = ui.backend().library_roots();
        let st = ui.feature_mut::<Library>();
        st.roots_open = !st.roots_open;
        if st.roots_open {
            st.roots = std::rc::Rc::new(roots);
        }
    });
    let bar = row()
        .key("lib-bar")
        .w_full()
        .px(pad)
        .pt(16.0)
        .pb(12.0)
        .center_y()
        .gap(8.0)
        .child(search)
        .child(el().key("spacer").grow(1.0))
        .child(add)
        .child(folders);

    let mut page = col()
        .key("lib")
        .w_full()
        .h_full()
        .pt(cadence_widgets::EYEBROW_TOP)
        .child(cadence_widgets::service_eyebrow(ui.service()).px(pad))
        .child(head)
        .child(bar);

    if st.roots_open {
        let mut panel = col().key("lib-roots").w_full().py(4.0).label("Library folders");
        if st.roots.is_empty() {
            panel = panel.child(text("No folders indexed.").font(font::caption(400.0)).color(tokens().t3).key("empty").py(2.0));
        }
        for root in st.roots.iter() {
            panel = panel.child(root_row(&root.to_string_lossy()));
        }
        page = page.child(el().key("lib-roots-wrap").w_full().px(scan_margin).mb(10.0).child(panel));
    }
    if let Some(scan) = scan_bar(ui) {
        page = page.child(el().key("scan-wrap").w_full().px(scan_margin).mb(8.0).child(scan));
    }

    let body_content = match tab {
        LibraryTab::Songs | LibraryTab::Playlists => songs_tab(ui, cx, &st.scroll),
        LibraryTab::Albums => albums_tab(ui, cx, pad, &st.scroll),
        LibraryTab::Artists => artists_tab(ui, cx, pad, &st.scroll),
    };
    page.child(col().key("lib-body").w_full().grow(1.0).min_h(0.0).px(pad).pt(4.0).child(body_content))
}
