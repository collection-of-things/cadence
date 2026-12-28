//! The sidebar attached to the window's left edge: brand, service switcher, then the open
//! service's navigation, pins and playlists. `Sidebar.tsx` and the sidebar part of `shell.css`
//! are the specification of everything but the switcher and what follows from the service.

pub(crate) mod kit;
mod neat;
mod spaces;
mod stack;

use std::sync::Arc;

use cadence_protocol::{CatalogCollection, CatalogContainer, CatalogEntry, CatalogRequest, ContainerKind, RouteId, RouteState};
use cadence_ui::prefs::SidebarStyle;
use cadence_ui::services::{Account, Service};
use cadence_ui::{CacheHit, CacheKey, CacheKind, CatalogCache, FetchPriority, LibraryTab, Location, Ui, font, metrics, tokens};
use cadence_widgets::art;
use cadence_widgets::{Icon, icon, motion};
use rune::{Anim, Color, Cursor, Curve, Cx, Easing, El, ScrollSpec, Tx, col, el, row, text};

use crate::ShellState;
use crate::switcher::switcher;

/// Picking a page in the sidebar leaves Now Playing for it, as `.npf-nav`'s rows do; the shell's
/// own sidebar is inert while covered, so closing is a no-op for it.
fn go_page(ui: &mut Ui, to: Location, tx: &mut Tx) {
    ui.navigate(to, tx);
    if ui.now_playing_open() {
        ui.set_now_playing_open(false);
    }
}

pub(crate) const SECTION_MUSIC: usize = 0;
pub(crate) const SECTION_LIBRARY: usize = 1;
pub(crate) const SECTION_PINS: usize = 2;
pub(crate) const SECTION_PLAYLISTS: usize = 3;

/// The sidebar, mounted whether open or not: hiding slides it 20px left and fades it out while
/// the stage crosses over it.
pub fn sidebar(ui: &Ui, cx: &mut Cx<Ui>, ww: f32, wh: f32, moves: bool) -> El {
    sidebar_with(ui, cx, ww, wh, moves, ui.shell.sidebar_open, "side")
}

/// The sidebar drawn inside the Now Playing overlay drawer: always open and interactive, even
/// when the main shell's sidebar is collapsed.
pub fn drawer_sidebar(ui: &Ui, cx: &mut Cx<Ui>, ww: f32, wh: f32, moves: bool) -> El {
    sidebar_with(ui, cx, ww, wh, moves, true, "drawer")
}

fn sidebar_with(ui: &Ui, cx: &mut Cx<Ui>, ww: f32, wh: f32, moves: bool, open: bool, place: &'static str) -> El {
    let narrow = ww <= metrics::ICON_RAIL_MAX_W;
    let width = metrics::sidebar_w(ww);
    let drawer = crate::drawer_or_instant(moves);
    // Reduced motion keeps the opacity fade and drops the travel; keyboard toggles snap.
    let fade = if ui.moves() { Anim::new(Curve::tween(if open { 0.2 } else { 0.09 }, Easing::EASE_OUT)) } else { Anim::INSTANT };
    ui.feature::<ShellState>().kit.reduced.set(cx.system_reduced_motion());

    let mut side = col()
        .key("sidebar")
        .label("Sidebar")
        .absolute(0.0, 0.0)
        .size(width, wh)
        .offset(if open { 0.0 } else { -20.0 }, 0.0)
        .offset_motion(drawer)
        .opacity(if open { 1.0 } else { 0.0 })
        .opacity_motion(fade);
    side = match ui.prefs.sidebar_style {
        SidebarStyle::Classic => side.child(side_top(ui, place, narrow, moves)).child(side_scroll(ui, narrow)),
        SidebarStyle::Neat => side.children(neat::body(ui, place, narrow, moves)),
        SidebarStyle::Spaces => side.children(spaces::body(ui, place, width, wh, moves)),
        SidebarStyle::Stack => side.children(stack::body(ui, place, width, moves)),
    };
    if !open {
        side = side.inert();
    }

    let service = ui.service();
    // In Spaces every service has its own.
    if let Some(route) = service.route
        && ui.prefs.sidebar_style != SidebarStyle::Spaces
        && matches!(service.account(ui), Account::SignedOut | Account::SigningIn)
    {
        side = side.child(sign_in_footer(service, route, service.account(ui) == Account::SigningIn, narrow));
    }
    side
}

/// Padding above the brand: room for the window's controls. macOS traffic lights need 48px,
/// which do not zoom with the app;
/// embedded macOS-style controls need 21px and shift the brand right.
fn top_pad(ui: &Ui, narrow: bool) -> f32 {
    if cfg!(target_os = "macos") {
        48.0 / ui.zoom()
    } else if crate::controls::embedded_macos_style(ui) {
        21.0
    } else if narrow {
        12.0
    } else {
        14.0
    }
}

fn side_top(ui: &Ui, place: &'static str, narrow: bool, moves: bool) -> El {
    let embedded_macos =
        !cfg!(target_os = "macos") && matches!(ui.prefs.window_control_style, cadence_ui::prefs::WindowControlStyle::Macos);
    let brand_x = if embedded_macos && !narrow { 74.0 } else { 0.0 };
    let side_px = if narrow { 8.0 } else { 10.0 };

    let mut brand = row()
        .key("side-brand")
        .h(30.0)
        .px(if narrow { 0.0 } else { 8.0 })
        .ml(brand_x)
        .center_y()
        .gap(8.0)
        .child(ui.feature::<ShellState>().startup.brand(ui.room, moves));
    brand = if narrow {
        brand.justify_center()
    } else {
        brand.child(text(cadence_ui::NAME).font(cadence_widgets::record::display(19.0)).color(tokens().t1).single_line())
    };

    col()
        .key("side-top")
        .pt(top_pad(ui, narrow))
        .px(side_px)
        .pb(4.0)
        .window_drag()
        .child(brand)
        .child(switcher(ui, place, narrow, moves).mt(12.0).no_window_drag())
}

/// Which glyph a row shows: a catalog icon or an artwork thumbnail.
enum RowGlyph {
    Icon(Icon),
    Thumb(Option<cadence_protocol::ArtworkRef>),
}

#[allow(clippy::too_many_arguments)]
fn side_row(
    ui: &Ui,
    key: impl AsRef<str>,
    label: String,
    glyph: RowGlyph,
    active: bool,
    trailing: Option<El>,
    narrow: bool,
    go: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let t = tokens();
    let near = ui.accent();
    let key = key.as_ref();
    let glyph = match glyph {
        RowGlyph::Thumb(Some(artwork)) => art::artwork(ui, Some(&artwork), 20.0, 5.0),
        RowGlyph::Thumb(None) => icon(Icon::Albums, 17.0, if active { near } else { t.t2 }),
        RowGlyph::Icon(which) => icon(which, 17.0, if active { near } else { t.t2 }),
    };
    let leading = el().key("icon").size(19.0, 19.0).center().child(glyph);

    let mut button = row()
        .key(format!("side-row-{key}"))
        .role("button")
        .label(label.clone())
        .help(label.clone())
        .focusable(true)
        .keyboard_focus_only()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(if narrow { 40.0 } else { 36.0 })
        .radius(10.0)
        .center_y()
        .gap(10.0)
        .press_scale(0.985)
        .press_motion(motion::PRESS, motion::PRESS)
        .transition(rune::Transition::none())
        .focus_ring(2.0, 2.0, t.focus_ring)
        .hover_group()
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .hover_fill(if active { t.chosen } else { t.well })
        .child(leading);
    if narrow {
        button = button.justify_center();
    } else {
        let label_color = if active { t.t1 } else { t.t2 };
        let mut label_el = text(label).font(font::small(if active { 650.0 } else { 550.0 })).color(label_color).truncate().grow(1.0);
        if !active {
            label_el = label_el.group_color(t.t1);
        }
        button = button.pl(14.0).pr(10.0).child(label_el);
    }
    if active {
        button = cadence_widgets::light::chosen(button);
    }
    if !narrow && let Some(trailing) = trailing {
        button = button.child(trailing);
    }
    button.on_press(go)
}

/// Sign in to the service that is open. While its window is up a press brings that forward.
fn sign_in_footer(service: &Service, route: RouteId, waiting: bool, narrow: bool) -> El {
    let label = if waiting { "Waiting for sign-in…".to_owned() } else { format!("Sign in to {}", service.name) };
    let color = service.color();
    let mut button = row()
        .key("sidebar-signin")
        .role("button")
        .label(label.clone())
        .help(if waiting { "Show the sign-in window".into() } else { label.clone() })
        .focusable(true)
        .keyboard_focus_only()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(36.0)
        .radius(11.0)
        .center()
        .center_y()
        .gap(8.0)
        .fill(if waiting { tokens().well_hi } else { cadence_ui::color::mix(color, Color::BLACK, 0.24) })
        .hover_brightness(1.08)
        .press_scale(0.97)
        .press_motion(motion::PRESS, motion::PRESS)
        .transition(rune::Transition::none())
        .focus_ring(2.0, 2.0, tokens().focus_ring);
    button = if narrow {
        button.child(icon(Icon::Artist, 17.0, Color::WHITE))
    } else {
        button.child(text(label).font(font::small(650.0)).color(Color::WHITE).single_line())
    };
    col()
        .key("side-foot")
        .padding(10.0)
        .pt(0.0)
        .transition(rune::Transition::none())
        .child(button.on_press(move |ui: &mut Ui, _tx: &mut Tx| ui.sign_in(route)))
}

/// The platform-fade binding: on a switch the nav snaps to transparent and eases back over
/// `--t-fade` (160ms). View-time bookkeeping like the shell's geometry, UI thread only.
fn platform_fade(ui: &Ui) -> rune::live::Binding<f32> {
    let st = ui.feature::<ShellState>();
    let platform = ui.player.platform;
    let previous = st.platform_seen.replace(Some(platform));
    if previous != Some(platform) {
        if ui.moves() && previous.is_some() {
            st.platform_fade.snap(0.0);
            st.platform_fade.set(1.0);
        } else {
            st.platform_fade.snap(1.0);
        }
    }
    st.platform_fade.smooth_with(Anim::new(Curve::tween(0.16, Easing::EASE_OUT)))
}

/// The scrollable navigation: Music, Library, Pins and Playlists for the active platform.
fn side_scroll(ui: &Ui, narrow: bool) -> El {
    let service = ui.service();
    let streaming = service.route.is_some();
    let loc = ui.nav.location();

    let page = |key, label, which, to: Location| {
        let active = to.same_page(loc);
        nav_row(ui, key, label, which, active, narrow, move |ui, tx| go_page(ui, to.clone(), tx))
    };
    let mut music_rows = vec![page("home", service.home, Icon::Home, Location::Home)];
    music_rows.extend(service.browse.map(|label| page("browse", label, Icon::Browse, Location::Browse)));
    music_rows.extend(service.radio.map(|label| page("radio", label, Icon::Radio, Location::Radio)));

    let mut library_rows = Vec::new();
    if let (Some(route), Some((id, title))) = (service.route, service.liked) {
        library_rows.push(page("liked", title, Icon::ThumbUp, Location::Detail(Arc::new(liked_songs(service, route, id, title)))));
    }
    for (key, label, which, tab) in [
        ("songs", "Songs", Icon::Song, LibraryTab::Songs),
        ("albums", "Albums", Icon::Albums, LibraryTab::Albums),
        ("artists", "Artists", Icon::Artist, LibraryTab::Artists),
    ] {
        library_rows.push(page(key, label, which, Location::library(tab)));
    }
    let sources = page("sources", "Sources", Icon::Sources, Location::Sources);
    if streaming { &mut library_rows } else { &mut music_rows }.push(sources);

    let pin_rows: Vec<El> = ui
        .collection
        .pins
        .iter()
        .map(|album| {
            let active = matches!(loc, Location::Album(a) if a.id == album.id);
            let title = album.title.clone();
            let thumb = album.artwork.clone();
            let go = album.clone();
            side_row(ui, format!("pin-{}", album.id), title, RowGlyph::Thumb(thumb), active, None, narrow, move |ui, tx| {
                go_page(ui, Location::Album(go.clone()), tx)
            })
        })
        .collect();

    let count = ui.collection.favorites.len();
    let mut playlist_rows = vec![nav_row_trailing(
        ui,
        "favorites",
        "Favourite Songs",
        Icon::Star,
        matches!(loc, Location::Favorites),
        narrow,
        if count > 0 { Some(text(format!("{count}")).font(font::micro(650.0)).color(tokens().t4).single_line()) } else { None },
        |ui, tx| go_page(ui, Location::Favorites, tx),
    )];
    let state = ui.feature::<ShellState>();
    // The songs the listener liked have their own row above.
    let own = |playlist: &&Arc<CatalogContainer>| service.liked.is_none_or(|(id, _)| playlist.id != id);
    for playlist in state.playlists.iter().filter(own) {
        let active = matches!(loc, Location::Detail(c) if c.id == playlist.id);
        let title = playlist.title.clone();
        let thumb = playlist.artwork.clone();
        let go = playlist.clone();
        let hover_target = playlist.clone();
        let row = side_row(ui, format!("playlist-{}", playlist.id), title, RowGlyph::Thumb(thumb), active, None, narrow, move |ui, tx| {
            go_page(ui, Location::Detail(go.clone()), tx)
        })
        .on_hover(move |ui: &mut Ui| CatalogCache::hover_container(ui, &hover_target));
        // They come in after the rest of the sidebar.
        let arrives = if ui.moves() { rune::Transition::opacity() } else { rune::Transition::none() };
        playlist_rows.push(row.transition(rune::Transition::asymmetric(arrives, rune::Transition::none())));
    }

    if state.playlists_more {
        playlist_rows.push(page("all-playlists", "All Playlists", Icon::Queue, Location::library(LibraryTab::Playlists)));
    }

    let scroll_mem = state.sidebar_scroll.clone();
    let scroll_key = format!("side-scroll-{:?}", ui.player.platform);
    col()
        .key(scroll_key.clone())
        .label("Main navigation")
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .growth(rune::GrowthSpec::default())
        .on_scroll_offset(cadence_widgets::stage::watch_scroll(&scroll_mem, scroll_key))
        .clip_fade_linear(0.0, 10.0, 0.0, 40.0)
        .transition(rune::Transition::none())
        .live_opacity(platform_fade(ui))
        .px(if narrow { 8.0 } else { 10.0 })
        .py(if narrow { 8.0 } else { 4.0 })
        .pb(if narrow { 14.0 } else { 24.0 })
        .child(section(ui, SECTION_MUSIC, "Music", music_rows, narrow))
        .child(section(ui, SECTION_LIBRARY, "Library", library_rows, narrow))
        .child(if pin_rows.is_empty() {
            el().key("pins-empty").size(0.0, 0.0).a11y_hidden()
        } else {
            section(ui, SECTION_PINS, "Pins", pin_rows, narrow)
        })
        .child(section(ui, SECTION_PLAYLISTS, "Playlists", playlist_rows, narrow))
}

fn nav_row(
    ui: &Ui,
    key: &'static str,
    label: &'static str,
    which: Icon,
    active: bool,
    narrow: bool,
    go: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    nav_row_trailing(ui, key, label, which, active, narrow, None, go)
}

#[allow(clippy::too_many_arguments)]
fn nav_row_trailing(
    ui: &Ui,
    key: &'static str,
    label: &'static str,
    which: Icon,
    active: bool,
    narrow: bool,
    trailing: Option<El>,
    go: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    side_row(ui, key, label.to_string(), RowGlyph::Icon(which), active, trailing, narrow, go)
}

/// A collapsible section: small caps head with a chevron, rows in a 1px grid. The narrow rail
/// hides the heads and always shows the rows.
fn section(ui: &Ui, id: usize, title: &'static str, rows: Vec<El>, narrow: bool) -> El {
    let closed = ui.feature::<ShellState>().closed[id] && !narrow;
    let chevron_el = el().key("chevron").center().child(
        icon(Icon::ChevronDown, 13.0, tokens().t3)
            .rotate(if closed { -std::f32::consts::FRAC_PI_2 } else { 0.0 })
            .rotate_motion(Curve::tween(0.16, Easing::EASE_OUT)),
    );
    let chevron_el =
        if closed { chevron_el.opacity(1.0) } else { chevron_el.group_opacity(0.45, 1.0).group_motion(motion::CONTROL, motion::CONTROL) };
    let head = row()
        .key(format!("side-section-head-{title}"))
        .role("button")
        .label(title)
        .focusable(true)
        .keyboard_focus_only()
        .cursor(Cursor::Pointer)
        .hover_group()
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .transition(rune::Transition::none())
        .focus_ring(2.0, 2.0, tokens().focus_ring)
        .w_full()
        .center_y()
        .gap(6.0)
        .padding(10.0)
        .pt(16.0)
        .pb(6.0)
        .child(
            text(title)
                .font(rune::TextStyle { line_height: 12.0 * 1.2, ..rune::TextStyle::new(12.0, 550.0) })
                .color(tokens().t3)
                .group_color(tokens().t2)
                .single_line()
                .grow(1.0),
        )
        .child(chevron_el)
        .on_press(move |ui: &mut Ui, _tx: &mut Tx| {
            let st = ui.feature_mut::<ShellState>();
            st.closed[id] = !st.closed[id];
        });

    // The section opens and shuts at its lower edge, so that the ones below never pass over its rows.
    let mut section = col()
        .key(format!("side-section-{title}"))
        .label(title)
        .transition(rune::Transition::none())
        .fold_glide(rune::Spring::new(0.22, 0.0))
        .fold_feather(10.0);
    if narrow && id != SECTION_MUSIC {
        section = section.mt(8.0).pt(8.0);
    }
    if !narrow {
        section = section.child(head);
    }
    if !closed {
        section = section.child(
            col()
                .key("rows")
                .w_full()
                .gap(1.0)
                .transition(rune::Transition::opacity())
                .transition_opacity_motion(rune::Anim::INSTANT, motion::FADE)
                .children(rows),
        );
    }
    section
}

/// The playlist a service keeps of everything the listener liked.
fn liked_songs(service: &Service, route: RouteId, id: &str, title: &str) -> CatalogContainer {
    CatalogContainer {
        kind: ContainerKind::Playlist,
        id: id.to_owned(),
        route,
        provider: service.platform,
        title: title.to_owned(),
        subtitle: None,
        artwork: None,
        item_count: None,
        year: None,
        release_date: None,
        is_library_item: true,
    }
}

/// The service whose playlists belong in the sidebar: the open one, once it is signed in.
fn wanted_playlists(ui: &Ui) -> Option<RouteId> {
    ui.service().route.filter(|route| ui.player.route_state(*route) == Some(RouteState::Ready))
}

/// Reset playlist retry backoff when the network comes back so failed sidebar loads recover.
pub fn retry_playlists(ui: &mut Ui) {
    let st = ui.feature_mut::<ShellState>();
    if !st.playlists_loaded && !st.playlists_inflight {
        st.playlists_failures = 0;
        st.playlists_retry_at = None;
    }
}

fn playlists_from_page(page: &cadence_protocol::CatalogPage) -> (Vec<Arc<CatalogContainer>>, bool) {
    let list = page
        .sections
        .iter()
        .flat_map(|s| s.entries.iter())
        .filter_map(|entry| match entry {
            CatalogEntry::Playlist { playlist } => Some(playlist.clone()),
            _ => None,
        })
        .collect();
    (list, page.next_offset.is_some())
}

/// Load the open service's playlists for the sidebar when its route is ready. Serves from the
/// unified catalog cache immediately on reopen/switch and revalidates quietly in the background.
pub fn load_playlists(ui: &mut Ui, now: f64, tx: &mut Tx) -> bool {
    let want = wanted_playlists(ui);
    let cache_gen = ui.cache.generation();
    let mut cleared = false;
    {
        let st = ui.feature_mut::<ShellState>();
        if st.playlists_of != want || st.playlists_cache_gen != cache_gen {
            st.playlists_of = want;
            st.playlists_cache_gen = cache_gen;
            st.playlists_gen = st.playlists_gen.wrapping_add(1);
            st.playlists.clear();
            st.playlists_more = false;
            st.playlists_inflight = false;
            st.playlists_loaded = false;
            st.playlists_refreshing = false;
            st.playlists_failures = 0;
            st.playlists_retry_at = None;
            cleared = true;
        }
    }
    let Some(route) = want else { return cleared };
    if !ui.cache.is_disk_ready() {
        return cleared;
    }
    {
        let st = ui.feature::<ShellState>();
        if (st.playlists_loaded && !st.playlists_refreshing) || st.playlists_inflight || st.playlists_failures > 4 {
            // Check if cached playlists became dirty/updated (e.g. after Add to Library or disk load).
            if st.playlists_loaded {
                return cleared;
            }
            return cleared;
        }
        if st.playlists_retry_at.is_some_and(|at| now < at) {
            return cleared;
        }
    }

    let bucket = CatalogCache::account_bucket(ui, route);
    let cache_key = CacheKey::new(route, bucket.clone(), "library:playlists");
    let hit = CatalogCache::lookup(ui, &cache_key);
    let mut background = false;
    match hit {
        CacheHit::Fresh(page) => {
            let (list, more) = playlists_from_page(&page);
            let st = ui.feature_mut::<ShellState>();
            st.playlists = list;
            st.playlists_more = more;
            st.playlists_loaded = true;
            st.playlists_refreshing = false;
            st.playlists_failures = 0;
            return true;
        }
        CacheHit::Stale(page) => {
            let (list, more) = playlists_from_page(&page);
            let st = ui.feature_mut::<ShellState>();
            let changed = st.playlists != list || st.playlists_more != more;
            st.playlists = list;
            st.playlists_more = more;
            st.playlists_loaded = true;
            if st.playlists_refreshing {
                return cleared || changed;
            }
            st.playlists_refreshing = true;
            background = true;
            cleared |= changed;
        }
        CacheHit::LoadingDisk => return cleared,
        CacheHit::Miss => {}
    }

    let generation = {
        let st = ui.feature_mut::<ShellState>();
        st.playlists_gen = st.playlists_gen.wrapping_add(1);
        st.playlists_inflight = true;
        st.playlists_retry_at = None;
        st.playlists_gen
    };
    let _ = tx;
    let request = CatalogRequest::Library { collection: CatalogCollection::Playlists, offset: None, limit: Some(50) };
    let priority = if background { FetchPriority::Background } else { FetchPriority::Foreground };
    CatalogCache::fetch(
        ui,
        route,
        bucket,
        "library:playlists".into(),
        request,
        priority,
        Some((cache_key, CacheKind::Library, true)),
        move |ui, tx, result| {
            let stale = wanted_playlists(ui) != Some(route) || ui.feature::<ShellState>().playlists_gen != generation;
            if stale {
                return;
            }
            match result {
                Ok(page) => {
                    let (list, more) = playlists_from_page(page);
                    let st = ui.feature_mut::<ShellState>();
                    st.playlists_inflight = false;
                    st.playlists_refreshing = false;
                    st.playlists_loaded = true;
                    st.playlists_failures = 0;
                    st.playlists_retry_at = None;
                    if st.playlists != list || st.playlists_more != more {
                        st.playlists = list;
                        st.playlists_more = more;
                    }
                }
                Err(_) => {
                    let (failures, had_cached) = {
                        let st = ui.feature_mut::<ShellState>();
                        st.playlists_inflight = false;
                        st.playlists_refreshing = false;
                        if st.playlists_loaded {
                            // Keep showing cached playlists quietly when a background refresh fails.
                            (0, true)
                        } else {
                            st.playlists_failures = st.playlists_failures.saturating_add(1);
                            (st.playlists_failures, false)
                        }
                    };
                    if !had_cached && failures <= 4 {
                        let delay = f64::from(1u32 << (failures - 1));
                        ui.feature_mut::<ShellState>().playlists_retry_at = Some(tx.clock() + delay);
                        ui.after(tx, ("sidebar-playlists-retry", generation), delay, |_, _| true);
                    }
                }
            }
        },
    );
    cleared
}
