//! `Location::Artist`: their picture, what to play now, everything they released, and who to
//! hear next, in that order.

use std::rc::Rc;
use std::sync::Arc;

use cadence_protocol::{
    ArtistDetails, CatalogArtist, CatalogContainer, CatalogEntry, CatalogPage, CatalogSection, OriginKind, PlaybackStatus, QueueOrigin,
    TrackRef, now_ms,
};
use cadence_ui::{Location, Ui, tokens, tokens::font};
use cadence_widgets::card_look::look;
use cadence_widgets::cards::{Press, grid, usual};
use cadence_widgets::hero::BarTitle;
use cadence_widgets::stage::{narrow_stage, stage_pad};
use cadence_widgets::{CardActions, Hero, HeroPicture, Icon, Shelf, art, icon, motion, play_pill, record, round_action, skeleton};
use rune::{Anim, Color, Cursor, Cx, El, Transition, Tx, col, el, row, text};

use crate::actions;
use crate::pages::{authish, card_for_entry, empty_with_sign_in, menu_items_for_track, section_view, shelf_title};
use crate::state::ArtistShown;

const TOP_SONGS: &str = "artist-top-songs";
const LATEST: &str = "artist-latest-release";
const ESSENTIAL: &str = "artist-featured-albums";
const PLAYLISTS: &str = "artist-featured-playlists";
const APPEARS_ON: &str = "artist-appears-on-albums";
const SIMILAR: &str = "artist-similar-artists";
/// The discography's filters, in order.
const RELEASES: [(&str, &str); 4] = [
    ("artist-full-albums", "Albums"),
    ("artist-singles", "Singles & EPs"),
    ("artist-live-albums", "Live"),
    ("artist-compilation-albums", "Compilations"),
];

/// Songs in a column before "Show all"; the latest release beside them is as high.
const SONG_ROWS: usize = 5;
const SONG_H: f32 = 58.0;
/// The narrowest a song row reads well at, with its time and menu.
const SONG_MIN_W: f32 = 430.0;
const SONG_GAP: f32 = 28.0;
const LATEST_W: f32 = 212.0;
/// Rows of covers before "Show all".
const RELEASE_ROWS: usize = 2;
/// A release counts as new for this long.
const NEW_DAYS: i64 = 45;
/// About this many letters of a biography fit the lines it shows closed.
const BIO_LINES: usize = 4;
const BIO_LETTERS: usize = 440;

pub(crate) fn scroll_key(artist: &CatalogArtist) -> String {
    format!("catalog-artist-scroll:{}", artist.id)
}

fn section<'a>(page: &'a CatalogPage, id: &str) -> &'a [CatalogEntry] {
    page.sections.iter().find(|section| section.id == id).map_or(&[], |section| section.entries.as_slice())
}

fn albums<'a>(page: &'a CatalogPage, id: &str) -> Vec<&'a Arc<CatalogContainer>> {
    section(page, id)
        .iter()
        .filter_map(|entry| match entry {
            CatalogEntry::Album { album } => Some(album),
            _ => None,
        })
        .collect()
}

fn origin(artist: &CatalogArtist) -> QueueOrigin {
    QueueOrigin { kind: OriginKind::Provider, id: Some(artist.id.clone()), name: Some(artist.name.clone()) }
}

/// Whether the loaded song came from this artist's page.
fn is_playing_from(ui: &Ui, artist: &CatalogArtist) -> bool {
    let current = ui.player.queue.current().and_then(|item| item.origin.as_ref());
    current.is_some_and(|origin| origin.kind == OriginKind::Provider && origin.id.as_deref() == Some(artist.id.as_str()))
}

fn shown(ui: &Ui, artist: &CatalogArtist) -> ArtistShown {
    ui.feature::<crate::Catalog>().artist_shown.get(&artist.id).copied().unwrap_or_default()
}

fn show(ui: &mut Ui, tx: &mut Tx, artist: &str, change: impl FnOnce(&mut ArtistShown)) {
    change(ui.feature_mut::<crate::Catalog>().artist_shown.entry(artist.to_owned()).or_default());
    tx.animated();
}

/// Play what the artist is known for, or pause it when it is already on.
fn play_or_pause(ui: &mut Ui, tx: &mut Tx, artist: &CatalogArtist, tracks: &[Arc<TrackRef>]) {
    if is_playing_from(ui, artist) {
        ui.toggle_play(tx, true);
    } else {
        ui.play_tracks(tracks, 0, Some(origin(artist)));
    }
}

fn play_state(ui: &Ui, artist: &CatalogArtist) -> (Icon, &'static str) {
    if is_playing_from(ui, artist) && ui.player.shows_pause() { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") }
}

/// The date Apple gives, as exact as it is: year, month, day.
fn date_parts(date: &str) -> (Option<i64>, Option<usize>, Option<i64>) {
    let mut parts = date.split('T').next().unwrap_or_default().split('-');
    let year = parts.next().filter(|year| year.len() == 4).and_then(|year| year.parse().ok());
    let month = parts.next().and_then(|month| month.parse().ok()).filter(|month| (1..=12).contains(month));
    (year, month, parts.next().and_then(|day| day.parse().ok()))
}

/// "17 May 2013", or as much of it as is known.
fn long_date(date: &str) -> Option<String> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sept", "Oct", "Nov", "Dec"];
    match date_parts(date) {
        (Some(year), Some(month), Some(day)) => Some(format!("{day} {} {year}", MONTHS[month - 1])),
        (Some(year), Some(month), None) => Some(format!("{} {year}", MONTHS[month - 1])),
        (Some(year), ..) => Some(year.to_string()),
        _ => None,
    }
}

/// Whole days from `date` until now; negative for one still to come.
fn days_since(date: &str) -> Option<i64> {
    let (Some(year), Some(month), Some(day)) = date_parts(date) else { return None };
    // Days since 1970 in the civil calendar, counting years from March so a leap day comes last.
    let (year, month) = if month <= 2 { (year - 1, month as i64 + 9) } else { (year, month as i64 - 3) };
    let days = year * 365 + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400) + (month * 153 + 2) / 5 + day - 719_469;
    Some((now_ms() / 86_400_000.0) as i64 - days)
}

/// Apple writes the kind of a short release into its title: "Get Lucky - Single".
fn release_title(album: &CatalogContainer) -> (&str, &'static str) {
    for (ending, kind) in [(" - Single", "Single"), (" - EP", "EP")] {
        if let Some(title) = album.title.strip_suffix(ending) {
            return (title, kind);
        }
    }
    (&album.title, "Album")
}

fn year(album: &CatalogContainer) -> Option<String> {
    album.year.map(|year| format!("{}", year as i64))
}

fn joined(parts: impl IntoIterator<Item = Option<String>>) -> String {
    parts.into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// "Electronic · Paris, France · Formed 1993".
fn meta_line(artist: &CatalogArtist, details: Option<&ArtistDetails>) -> String {
    let born = details.and_then(|d| Some((d.is_group, date_parts(d.born_or_formed.as_deref()?).0?)));
    joined([
        details.and_then(|d| d.genre.clone()).or_else(|| artist.genre.clone()),
        details.and_then(|d| d.origin.clone()),
        born.map(|(group, year)| format!("{} {year}", if group { "Formed" } else { "Born" })),
        details.and_then(|d| d.audience.clone()),
    ])
}

/// A quiet text button at the end of a section's heading or under its content.
fn more_button(key: &str, label: &str, action: impl Fn(&mut Ui, &mut Tx) + 'static) -> El {
    let t = tokens();
    el().key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .focusable(true)
        .cursor(Cursor::Pointer)
        .h(30.0)
        .px(12.0)
        .radius(15.0)
        .center()
        .hover_group()
        .hover_fill(t.well)
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .press_scale(0.96)
        .press_motion(motion::PRESS, motion::PRESS)
        .focus_ring(2.0, 2.0, t.focus_ring)
        .child(text(label.to_owned()).font(font::small(650.0)).color(t.t2).group_color(t.t1).single_line())
        .on_press(action)
}

fn heading(title: &str, trailing: Option<El>) -> El {
    row().key("head").w_full().h(34.0).center_y().justify_between().gap(16.0).mb(12.0).child(shelf_title(title, None)).children(trailing)
}

/// Rows that arrive when a list opens or its filter changes fade in; the ones they replace go at once.
fn changing(list: El, ui: &Ui) -> El {
    if ui.moves() { list.animated_changes().child_exit(Transition::none()) } else { list }
}

fn arriving(item: El) -> El {
    item.transition(Transition::opacity().combined(Transition::offset(0.0, 6.0))).transition_motion(motion::REVEAL_MOVE, Anim::INSTANT)
}

/// `Location::Artist`.
pub fn artist(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let Location::Artist(artist) = ui.nav.location() else { return el() };
    let artist: Arc<CatalogArtist> = artist.clone();
    let st = ui.feature::<crate::Catalog>();
    let page = st.artist.value.clone();
    let details = page.as_ref().and_then(|page| page.artist.as_ref());
    let error = if page.is_none() { st.artist.error.as_deref() } else { None };

    // The picture waits for the page, which may have a better one; one that is swapped a moment
    // after it appeared is worse than a short wait on the page's colour.
    let picture = match (details.and_then(|d| d.wide_artwork.as_ref()), &page) {
        (Some(wide), _) => Some(HeroPicture::Wide(wide)),
        (None, Some(page)) => page.artwork.as_ref().or(artist.artwork.as_ref()).map(HeroPicture::Square),
        (None, None) if error.is_some() => artist.artwork.as_ref().map(HeroPicture::Square),
        (None, None) => None,
    };
    let body = match (&page, error) {
        (Some(page), _) => sections(ui, cx, &artist, page),
        (None, Some(error)) => failed(ui, &artist, error),
        (None, None) => loading(ui, cx, &artist),
    };
    let hero = Hero { name: &artist.name, meta: meta_line(&artist, details), picture, actions: actions_row(ui, &artist, page.as_deref()) };
    cadence_widgets::hero_page(ui, cx, scroll_key(&artist), &st.scroll, hero, body)
}

/// The artist's name in the top bar while the page's own is out of sight.
pub fn bar_title(ui: &Ui, room: f32) -> El {
    let Location::Artist(artist) = ui.nav.location() else { return el() };
    let page = ui.feature::<crate::Catalog>().artist.value.as_ref();
    let tracks = page.map(|page| actions::songs_of(section(page, TOP_SONGS))).filter(|tracks| !tracks.is_empty());
    let from = artist.clone();
    let title = BarTitle {
        page: &scroll_key(artist),
        name: &artist.name,
        playing: is_playing_from(ui, artist) && ui.player.shows_pause(),
        play: tracks.map(|tracks| Box::new(move |ui: &mut Ui, tx: &mut Tx| play_or_pause(ui, tx, &from, &tracks)) as Press),
        room,
    };
    cadence_widgets::hero::bar_title(ui, title)
}

fn actions_row(ui: &Ui, artist: &Arc<CatalogArtist>, page: Option<&CatalogPage>) -> El {
    let tracks = page.map(|page| actions::songs_of(section(page, TOP_SONGS))).unwrap_or_default();
    let ready = !tracks.is_empty();
    let line = row().key("catalog-artist-actions").center_y().gap(12.0);
    if cadence_ui::routes::needs_sign_in(&ui.player.capabilities, artist.route) {
        let route = artist.route;
        return line
            .child(play_pill(ui, "catalog-artist-play", Icon::Play, "Sign in to play", true, move |ui: &mut Ui, _| ui.sign_in(route)));
    }
    let (which, label) = play_state(ui, artist);
    let (play_artist, play_tracks) = (artist.clone(), tracks.clone());
    let play = play_pill(ui, "catalog-artist-play", which, label, ready, move |ui: &mut Ui, tx: &mut Tx| {
        play_or_pause(ui, tx, &play_artist, &play_tracks);
    });
    let shuffle_artist = artist.clone();
    let shuffle_label = format!("Shuffle {}", artist.name);
    let shuffle = round_action(
        "catalog-artist-shuffle",
        icon(Icon::Shuffle, 18.0, tokens().t1),
        &shuffle_label,
        ready,
        move |ui: &mut Ui, _: &mut Tx| ui.play_shuffled(&tracks, Some(origin(&shuffle_artist))),
    )
    .help("Shuffle");
    let station = page.and_then(|page| page.artist.as_ref()?.station.as_ref()).map(|station| {
        let track = Arc::new(station.to_track());
        let label = format!("Start {} station", artist.name);
        round_action("catalog-artist-station", icon(Icon::Radio, 19.0, tokens().t1), &label, true, move |ui: &mut Ui, _: &mut Tx| {
            ui.play_tracks(std::slice::from_ref(&track), 0, Some(crate::pages::provider_origin(None)));
        })
        .help("Start station")
    });
    line.child(play).child(shuffle).children(station)
}

fn failed(ui: &Ui, artist: &CatalogArtist, error: &str) -> El {
    if authish(error) {
        return empty_with_sign_in(
            ui,
            artist.route,
            format!("Sign in to {}", cadence_ui::routes::route_label(artist.route)),
            format!("{}'s music appears here once you're signed in.", artist.name),
        );
    }
    cadence_widgets::error_state("catalog-error", error.to_owned(), |ui: &mut Ui, _| {
        ui.feature_mut::<crate::Catalog>().artist.clear();
    })
    .role("alert")
}

/// The first section's outline, so that nothing moves when it arrives.
fn loading(ui: &Ui, cx: &mut Cx<Ui>, artist: &CatalogArtist) -> El {
    let beside = !narrow_stage(ui, cx);
    let mut rows = col().key("rows").grow(1.0).gap(6.0).pt(46.0);
    for index in 0..SONG_ROWS {
        rows = rows.child(skeleton(format!("row-{index}"), 0.0, 52.0, 10.0).w_full());
    }
    row()
        .key("catalog-artist-loading")
        .role("status")
        .label(format!("Loading {}", artist.name))
        .w_full()
        .gap(32.0)
        .children(beside.then(|| skeleton("latest", LATEST_W, 290.0, 14.0).mt(46.0)))
        .child(rows)
}

fn sections(ui: &Ui, cx: &mut Cx<Ui>, artist: &Arc<CatalogArtist>, page: &Arc<CatalogPage>) -> El {
    let width = ui.stage_w(cx.window_size().0) - 2.0 * stage_pad(ui, cx);
    let mut body = col().key("catalog-artist-body").w_full();
    if page.sections.iter().all(|section| section.entries.is_empty()) {
        body = body.child(cadence_widgets::empty_state(
            "catalog-page-empty",
            Icon::Note,
            "Nothing here yet",
            format!("There is no music by {} here.", artist.name),
        ));
    }

    let songs = Rc::new(actions::songs_of(section(page, TOP_SONGS)));
    let latest = albums(page, LATEST).into_iter().next();
    let beside = !narrow_stage(ui, cx) && !songs.is_empty();
    let songs_w = if beside && latest.is_some() { width - LATEST_W - 32.0 } else { width };
    let latest = latest.map(|album| latest_release(ui, album, beside));
    let songs = (!songs.is_empty()).then(|| top_songs(ui, artist, &songs, songs_w));
    body = body.child(if beside {
        // The card is as high as the first few songs, but not as all of them.
        let lead = if shown(ui, artist).all_songs { row().items_start() } else { row() };
        lead.key("lead").w_full().gap(32.0).mb(38.0).children(latest).children(songs)
    } else {
        col().key("lead").w_full().gap(28.0).mb(38.0).children(latest).children(songs)
    });

    body = body.children(discography(ui, artist, page, width));
    for (id, key) in [(PLAYLISTS, "catalog-artist-playlists"), (SIMILAR, "catalog-artist-similar"), (APPEARS_ON, "catalog-artist-appears")]
    {
        body = body.children(page.sections.iter().find(|section| section.id == id).and_then(|section| shelf(ui, key, section, width)));
    }
    let known =
        |id: &str| [TOP_SONGS, LATEST, ESSENTIAL, PLAYLISTS, SIMILAR, APPEARS_ON].contains(&id) || RELEASES.iter().any(|r| r.0 == id);
    for section in page.sections.iter().filter(|section| !known(&section.id)) {
        body = body.child(section_view(ui, cx, &section.id, &section.title, section.subtitle.as_deref(), &section.entries, false, false));
    }
    body.children(page.artist.as_ref().and_then(|details| about(ui, artist, details, width)))
}

fn song_columns(width: f32) -> usize {
    (((width + SONG_GAP) / (SONG_MIN_W + SONG_GAP)) as usize).clamp(1, 4)
}

/// The top songs, down one column and then the next.
fn top_songs(ui: &Ui, artist: &Arc<CatalogArtist>, songs: &Rc<Vec<Arc<TrackRef>>>, width: f32) -> El {
    let columns = song_columns(width).min(songs.len().div_ceil(SONG_ROWS)).max(1);
    let all = shown(ui, artist).all_songs;
    let count = if all { songs.len() } else { songs.len().min(columns * SONG_ROWS) };
    let rows = count.div_ceil(columns).max(1);
    let toggle = (songs.len() > columns * SONG_ROWS).then(|| {
        let id = artist.id.clone();
        more_button("catalog-artist-songs-all", if all { "Show less" } else { "Show all" }, move |ui: &mut Ui, tx: &mut Tx| {
            show(ui, tx, &id, |shown| shown.all_songs = !shown.all_songs);
        })
    });
    // A row's number starts well inside it; reaching out brings the covers nearer the heading's edge.
    let mut grid = row().key("catalog-artist-songs").ml(-12.0).gap(SONG_GAP);
    for column in 0..columns {
        let mut lane = changing(col().key(format!("songs-{column}")).grow(1.0).min_w(0.0).gap(2.0), ui);
        for index in (column * rows)..((column + 1) * rows).min(count) {
            lane = lane.child(arriving(song_row(ui, artist, songs, index)));
        }
        grid = grid.child(lane);
    }
    col().key("catalog-artist-top").grow(1.0).min_w(0.0).child(heading("Top Songs", toggle)).child(grid)
}

fn song_row(ui: &Ui, artist: &Arc<CatalogArtist>, songs: &Rc<Vec<Arc<TrackRef>>>, index: usize) -> El {
    let track = &songs[index];
    let current = ui.player.track().is_some_and(|current| current.id == track.id);
    let playing = current && ui.player.snapshot.status == PlaybackStatus::Playing;
    let (tracks, from) = (songs.clone(), artist.clone());
    let row = cadence_widgets::TrackRow::new(track.clone(), index)
        .height(SONG_H)
        .light(ui.page_light())
        .current(current, playing)
        .favorite(ui.collection.is_favorite(&track.id))
        .row_hover(Color::WHITE.alpha(0.07))
        .narrow(true)
        // Everything here is by this artist; which record it is on is the news.
        .second_line(track.album.clone().unwrap_or_else(|| track.artist_line()))
        .menu_items(menu_items_for_track(ui, track))
        .on_play(move |ui: &mut Ui, _: &mut Tx| ui.play_tracks(&tracks, index, Some(origin(&from))));
    el().key(format!("catalog-track-row-{index}")).w_full().child(row.build(ui))
}

/// The newest record: a tall card beside the songs, or a wide one above them.
fn latest_release(ui: &Ui, album: &Arc<CatalogContainer>, tall: bool) -> El {
    let t = tokens();
    let (title, kind) = release_title(album);
    let title: Rc<str> = Rc::from(title);
    let age = album.release_date.as_deref().and_then(days_since);
    let date = album.release_date.as_deref().and_then(long_date).or_else(|| year(album));
    let date = date.map(|date| if age.is_some_and(|days| days < 0) { format!("Out {date}") } else { date });
    let songs = album.item_count.filter(|count| *count > 1.0).map(|count| format!("{} songs", count as u64));
    let is_new = age.is_some_and(|days| (0..=NEW_DAYS).contains(&days));

    let side = if tall { LATEST_W } else { 104.0 };
    let radius = look(ui).corner;
    // Beside the songs it is a card like those below it. The wide one has its words beside the cover.
    let tinted = tall && ui.prefs.card_style == cadence_ui::prefs::CardStyle::Tint;
    let centred = tall && ui.prefs.card_style == cadence_ui::prefs::CardStyle::Soft;
    let corners = if tinted { [radius, radius, 0.0, 0.0] } else { [radius; 4] };
    let flight = format!("latest/album:{}", album.id);
    let record = el().key("vinyl").size(side - 8.0, side - 8.0);
    let sleeve = record::sleeve(art::artwork(ui, album.artwork.as_ref(), side, radius).size(side, side), &flight);
    let cover = el().key("cover").size(side, side).radius(radius).child(record::inside(record, &flight).absolute(4.0, 4.0).inert()).child(
        el().key("clip")
            .size(side, side)
            .clip_corners(corners)
            .child(sleeve.group_scale(1.035).group_motion(motion::COVER_ZOOM, motion::COVER_ZOOM)),
    );
    let badge = is_new.then(|| {
        let [_, near, _] = ui.page_light();
        el().key("new")
            .h(18.0)
            .px(7.0)
            .radius(9.0)
            .center()
            .fill(near)
            .child(text("New").font(font::micro(700.0)).color(ui.room.stage()).single_line())
    });
    let quiet = |line: String| text(line).font(font::tabular(font::caption(400.0))).color(t.t3).truncate();
    let words = col()
        .key("words")
        .min_w(0.0)
        .child(
            text(title.clone())
                .font(cadence_widgets::card_look::words(ui.prefs.card_style).title)
                .color(t.t1)
                .max_lines(2)
                .align(if centred { rune::Align::Center } else { rune::Align::Start }),
        )
        .child(row().mt(4.0).gap(7.0).center_y().children(badge).child(quiet(joined([Some(kind.to_owned()), date])).shrink().min_w(0.0)))
        .children(songs.map(|songs| quiet(songs).mt(1.0)));
    let words = if tinted { words.px(12.0).pb(14.0) } else { words };
    let words = if centred { words.w_full().items_center() } else { words };
    let (open_album, play_album) = (album.clone(), album.clone());
    let inner = if tall { col().gap(12.0) } else { row().center_y().gap(16.0).pr(56.0) };
    let card = inner
        .key("catalog-artist-latest-open")
        .role("button")
        .label(format!("Open {title}"))
        .focusable(true)
        .cursor(Cursor::Pointer)
        .w_full()
        .grow(if tinted { 0.0 } else { 1.0 })
        .radius(radius)
        .press_scale(0.985)
        .press_motion(motion::PRESS, motion::PRESS)
        .focus_ring(2.0, 2.0, t.focus_ring)
        .children(tinted.then(|| cadence_widgets::cards::behind(ui, album.artwork.as_ref(), side)).flatten())
        .child(cover)
        .child(if tall { words } else { words.grow(1.0) })
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            ui.feature_mut::<crate::Catalog>().sleeve = Some(flight.clone());
            ui.navigate(Location::Detail(open_album.clone()), tx)
        });
    let play = cadence_widgets::cards::play_disc(
        "catalog-artist-latest-play",
        &title,
        ui,
        Box::new(move |ui: &mut Ui, _: &mut Tx| actions::play_container_entry(ui, play_album.clone())),
    );
    let at = side - 44.0;
    let card = el().key("card").w_full().grow(1.0).hover_group().child(card).child(play.absolute(at, at));
    let section = col().key("catalog-artist-latest").child(heading("Latest Release", None)).child(card);
    if tall { section.w(LATEST_W) } else { section.w_full() }
}

/// Everything the artist released, one kind at a time.
fn discography(ui: &Ui, artist: &Arc<CatalogArtist>, page: &CatalogPage, width: f32) -> Option<El> {
    let essential = albums(page, ESSENTIAL);
    let mut kinds: Vec<(&str, &str, Vec<&Arc<CatalogContainer>>)> =
        RELEASES.iter().map(|(id, label)| (*id, *label, albums(page, id))).filter(|(.., list)| !list.is_empty()).collect();
    if kinds.is_empty() && !essential.is_empty() {
        kinds.push((ESSENTIAL, "Albums", essential.clone()));
    }
    let shown = shown(ui, artist);
    let open = shown.release.min(kinds.len().checked_sub(1)?);
    let (kind, _, releases) = &kinds[open];

    // The covers fill the page from edge to edge.
    let (columns, side) = grid(ui, width);
    let few = few_releases(releases.len(), columns);
    let count = if shown.all_releases { releases.len() } else { few };
    let toggle = (releases.len() > few).then(|| {
        let id = artist.id.clone();
        let label = if shown.all_releases { "Show less".to_owned() } else { format!("Show all {}", releases.len()) };
        more_button("catalog-artist-releases-all", &label, move |ui: &mut Ui, tx: &mut Tx| {
            show(ui, tx, &id, |shown| shown.all_releases = !shown.all_releases);
        })
    });
    let mut chips = row().key("catalog-artist-kinds").role("group").label("Kind of release").gap(6.0).mb(12.0).flex_wrap();
    for (index, (id, label, _)) in kinds.iter().enumerate() {
        let artist = artist.id.clone();
        chips =
            chips.child(cadence_widgets::toggle_chip(ui, format!("chip-{id}"), *label, index == open, move |ui: &mut Ui, tx: &mut Tx| {
                show(ui, tx, &artist, |shown| (shown.release, shown.all_releases) = (index, false));
            }));
    }
    let mut grid = changing(col().key("catalog-artist-releases").gap(look(ui).rows), ui);
    for (line, chunk) in releases[..count].chunks(columns).enumerate() {
        let mut cards = row().key(format!("{kind}-{line}")).gap(look(ui).gap);
        for album in chunk {
            let is_essential = *kind == RELEASES[0].0 && essential.iter().any(|other| other.id == album.id);
            cards = cards.child(release_card(ui, album, side, is_essential));
        }
        grid = grid.child(arriving(cards));
    }
    let title = if kinds.len() == 1 { kinds[0].1 } else { "Discography" };
    Some(
        col()
            .key("catalog-artist-discography")
            .w_full()
            .mb(36.0)
            .child(heading(title, toggle))
            .children((kinds.len() > 1).then_some(chips))
            .child(grid),
    )
}

/// How many covers show before "Show all": two rows, or one when the second would be mostly empty.
fn few_releases(count: usize, columns: usize) -> usize {
    let second = count.saturating_sub(columns);
    if second > 0 && second * 2 < columns { columns } else { count.min(columns * RELEASE_ROWS) }
}

fn release_card(ui: &Ui, album: &Arc<CatalogContainer>, side: f32, essential: bool) -> El {
    let (title, kind) = release_title(album);
    let note = if essential { Some("Essential".to_owned()) } else { (kind != "Album").then(|| kind.to_owned()) };
    let (open, play, hover) = (album.clone(), album.clone(), album.clone());
    let flight = format!("release/album:{}", album.id);
    let source = flight.clone();
    cadence_widgets::square_card(
        ui,
        side,
        format!("album:{}", album.id),
        album.artwork.as_ref(),
        title,
        joined([year(album), note]),
        CardActions::open(format!("Open {title}"), move |ui, tx| {
            ui.feature_mut::<crate::Catalog>().sleeve = Some(source.clone());
            ui.navigate(Location::Detail(open.clone()), tx)
        })
        .flight(flight)
        .album(ui.playing_from(OriginKind::Album, &album.id) && ui.player.shows_pause())
        .play(move |ui, _| actions::play_container_entry(ui, play.clone())),
    )
    .on_hover(move |ui: &mut Ui| cadence_ui::CatalogCache::hover_container(ui, &hover))
}

/// Playlists, similar artists and the records of others, each on a shelf of its own.
fn shelf(ui: &Ui, key: &str, section: &CatalogSection, width: f32) -> Option<El> {
    // As in the discography above it, so that the columns line up down the page.
    let side = grid(ui, width).1.min(usual(ui, width) * 1.15);
    let cards: Vec<El> = section
        .entries
        .iter()
        .filter(|entry| !matches!(entry, CatalogEntry::Song { .. }))
        .map(|entry| card_for_entry(ui, entry, key, side, false))
        .collect();
    (!cards.is_empty()).then(|| Shelf::new(key, section.title.clone()).children(cards).build(ui))
}

/// The biography, with the facts beside it where there is room.
fn about(ui: &Ui, artist: &Arc<CatalogArtist>, details: &ArtistDetails, width: f32) -> Option<El> {
    let t = tokens();
    let bio = details.bio.as_deref().filter(|bio| !bio.is_empty())?;
    let open = shown(ui, artist).bio;
    let long = bio.chars().count() > BIO_LETTERS || bio.lines().count() > BIO_LINES;
    let id = artist.id.clone();
    let mut words = col().key("bio").grow(1.0).min_w(0.0).max_w(720.0).items_start().child(
        text(bio.replace('\n', "\n\n")).key("bio-text").font(font::lead(400.0)).color(t.t2).wrap().selectable(true).max_lines(if open {
            0
        } else {
            BIO_LINES
        }),
    );
    if long {
        words = words.child(
            more_button("catalog-artist-bio-more", if open { "Read less" } else { "Read more" }, move |ui: &mut Ui, tx: &mut Tx| {
                show(ui, tx, &id, |shown| shown.bio = !shown.bio);
            })
            .ml(-12.0)
            .mt(6.0),
        );
    }
    let facts = [
        ("From", details.origin.clone()),
        (if details.is_group { "Formed" } else { "Born" }, details.born_or_formed.as_deref().and_then(long_date)),
        ("Genre", details.genre.clone().or_else(|| artist.genre.clone())),
    ];
    let mut list = col().key("facts").w(240.0).gap(14.0);
    for (name, fact) in facts.into_iter().filter_map(|(name, fact)| Some((name, fact?))) {
        list = list.child(
            col()
                .key(name)
                .gap(2.0)
                .child(text(name).font(font::caption(550.0)).color(t.t4).single_line())
                .child(text(fact).font(font::body(550.0)).color(t.t1).wrap()),
        );
    }
    let both = if width > 760.0 { row().gap(56.0) } else { col().gap(24.0) };
    Some(
        col()
            .key("catalog-artist-about")
            .w_full()
            .mb(36.0)
            .child(heading(&format!("About {}", artist.name), None))
            .child(both.key("about").w_full().child(words).child(list)),
    )
}
