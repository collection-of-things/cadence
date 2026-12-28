//! Artwork fetching, decoding, caching and palette extraction.
//!
//! Call [`install`] once while wiring the app. Then [`artwork`] draws a cover or the note
//! placeholder. Four fetch workers read local files, data URIs and HTTPS artwork; two decode
//! workers resize it off the UI thread at the drawn point size multiplied by the display scale.
//! Covers are fetched once they come on screen, newest first. Decoded covers share one `Pixels`
//! image per URL and device-pixel size and are capped at 24 MB, not counting those some element
//! still draws; HTTPS source bytes use a 64 MB disk cache under the directory passed to
//! [`install`].
//!
//! ```rust,ignore
//! art::artwork(ui, track.artwork.as_ref(), 42.0, 6.0)
//! ```

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Weak};

use cadence_protocol::ArtworkRef;
use cadence_ui::color::CoverColors;
use cadence_ui::{Light, Ui, UiHandle};
use rune::{Color, El, Pixels, PixelsWrap, SurfaceFit, Tx, el};

use crate::{Icon, icon};

const DECODED_CAP: usize = 24 * 1024 * 1024;
/// 48 MB of HTTPS source artwork + 16 MB catalog cache = 64 MB total disk budget.
const DISK_CAP: u64 = 48 * 1024 * 1024;
const TRIM_EVERY_WRITES: u32 = 24;
const MAX_SIDE: u32 = 8192;
const FETCH_WORKERS: usize = 4;
const DECODE_WORKERS: usize = 2;
const FETCH_QUEUE: usize = 1;
const DECODE_QUEUE: usize = 4;
const LIGHTS_CAP: usize = 256;
const PALETTES_CAP: usize = 8;
const DRAWN_PRUNE_AT: usize = 256;
const RETRY_AFTER_SECONDS: f64 = 20.0;
const SOURCE_BYTES_CAP: usize = 32 * 1024 * 1024;
const FAILED_CAP: usize = 1024;
/// The pixel widths photographs are decoded at. Fixed steps let a resized window keep its picture.
const PHOTO_WIDTHS: [u32; 4] = [640, 1200, 1800, 2400];

/// The pixel sides [`cover_pixels`] picks from.
const COVER_SIDES: [u32; 5] = [128, 320, 640, 960, 1440];

type Rgba = Arc<[u8]>;
type DecodeOutput = Result<(u32, u32, Rgba), String>;
type PaletteDone = Arc<dyn Fn(&mut Ui, &mut Tx, CoverColors) + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CacheKey {
    url: Arc<str>,
    px: u32,
    /// The whole picture `px` wide in its own proportions, not a square cut from it.
    whole: bool,
}

struct Entry {
    pixels: Pixels,
    /// Ready with the thumbnail, before anyone can click it.
    light: Option<Light>,
    bytes: usize,
    last: u64,
}

struct Waiting {
    path: PathBuf,
    last: u64,
}

struct PaletteRequest {
    url: String,
    done: PaletteDone,
}

/// `drawn` dies with the last element that draws the cover, so a worker can skip a cover that
/// has left the page without asking the UI thread.
enum FetchJob {
    Cover { key: CacheKey, path: PathBuf, handle: UiHandle, decode: SyncSender<DecodeJob>, drawn: Weak<()> },
    Palette { request: PaletteRequest, path: PathBuf, handle: UiHandle, decode: SyncSender<DecodeJob> },
}

enum DecodeJob {
    Cover { key: CacheKey, bytes: Vec<u8>, handle: UiHandle, drawn: Weak<()> },
    Palette { done: PaletteDone, bytes: Vec<u8>, handle: UiHandle },
}

/// Artwork subsystem state installed in [`Ui`].
pub struct ArtState {
    cache: HashMap<CacheKey, Entry>,
    inflight: HashSet<CacheKey>,
    waiting: HashMap<CacheKey, Waiting>,
    /// Alive for as long as an element in the tree draws the cover: each of them holds the `Arc`.
    drawn: RefCell<HashMap<CacheKey, Weak<()>>>,
    failed_until: HashMap<CacheKey, f64>,
    palettes: VecDeque<PaletteRequest>,
    fetchers: Vec<SyncSender<FetchJob>>,
    decoders: Vec<SyncSender<DecodeJob>>,
    next_fetcher: usize,
    disk: PathBuf,
    clock: u64,
    now: f64,
    decoded_bytes: usize,
    display_scale: f32,
    /// The page that is lit and the cover that lights it.
    lit: (String, Option<String>),
    /// The light of covers read before, by address, so that going back to a page finds it lit.
    lights: HashMap<String, cadence_ui::Light>,
    /// The cover whose colours the app follows; `None` until the first poll has looked.
    followed: Option<Option<String>>,
}

impl ArtState {
    fn new(disk: PathBuf, fetchers: Vec<SyncSender<FetchJob>>, decoders: Vec<SyncSender<DecodeJob>>) -> Self {
        Self {
            cache: HashMap::new(),
            inflight: HashSet::new(),
            waiting: HashMap::new(),
            drawn: RefCell::new(HashMap::new()),
            failed_until: HashMap::new(),
            palettes: VecDeque::new(),
            fetchers,
            decoders,
            next_fetcher: 0,
            disk,
            clock: 0,
            now: 0.0,
            decoded_bytes: 0,
            display_scale: 1.0,
            lit: Default::default(),
            lights: HashMap::new(),
            followed: None,
        }
    }

    /// The token an element that draws `key` keeps.
    fn draw(&self, key: &CacheKey) -> Arc<()> {
        let mut drawn = self.drawn.borrow_mut();
        if let Some(token) = drawn.get(key).and_then(Weak::upgrade) {
            return token;
        }
        if drawn.len() >= DRAWN_PRUNE_AT {
            drawn.retain(|_, token| token.strong_count() > 0);
        }
        let token = Arc::new(());
        drawn.insert(key.clone(), Arc::downgrade(&token));
        token
    }

    /// The same cover as it was decoded for another place, to stand in until its own size is there.
    fn in_another_size(&self, wanted: &CacheKey) -> Option<Pixels> {
        let same = self.cache.iter().filter(|(key, _)| !key.whole && key.url == wanted.url);
        same.max_by_key(|(key, _)| key.px).map(|(_, entry)| entry.pixels.clone())
    }

    fn preview(&self, url: &str) -> Option<Light> {
        self.lights.get(url).copied().or_else(|| {
            self.cache
                .iter()
                .filter(|(key, _)| key.url.as_ref() == url)
                .max_by_key(|(key, _)| key.px)
                .and_then(|(_, entry)| entry.light)
        })
    }

    fn is_drawn(&self, key: &CacheKey) -> bool {
        self.drawn.borrow().get(key).is_some_and(|token| token.strong_count() > 0)
    }

    /// Give `job` to whichever fetch worker has room, or hand it back.
    fn send(&mut self, mut job: FetchJob) -> Result<(), FetchJob> {
        let count = self.fetchers.len();
        for offset in 0..count {
            let index = (self.next_fetcher + offset) % count;
            match self.fetchers[index].try_send(job) {
                Ok(()) => {
                    self.next_fetcher = (index + 1) % count;
                    return Ok(());
                }
                Err(mpsc::TrySendError::Full(back) | mpsc::TrySendError::Disconnected(back)) => job = back,
            }
        }
        Err(job)
    }
}

/// Install artwork state and hooks. `cache_dir` is created on first HTTPS use and holds at most
/// 64 MB of fetched source images.
pub fn install(ui: &mut Ui, cache_dir: impl Into<PathBuf>) {
    crate::install(ui);
    let client = reqwest::blocking::Client::builder().user_agent("Cadence/0.1").build().ok();

    let mut decoders = Vec::with_capacity(DECODE_WORKERS);
    for index in 0..DECODE_WORKERS {
        let (sender, receiver) = mpsc::sync_channel::<DecodeJob>(DECODE_QUEUE);
        decoders.push(sender);
        let _ = std::thread::Builder::new().name(format!("cadence-art-decode-{index}")).spawn(move || decode_worker(receiver));
    }

    let mut fetchers = Vec::with_capacity(FETCH_WORKERS);
    for index in 0..FETCH_WORKERS {
        let (sender, receiver) = mpsc::sync_channel::<FetchJob>(FETCH_QUEUE);
        fetchers.push(sender);
        let client = client.clone();
        let _ = std::thread::Builder::new().name(format!("cadence-art-fetch-{index}")).spawn(move || fetch_worker(receiver, client));
    }

    ui.install(ArtState::new(cache_dir.into(), fetchers, decoders));
    ui.cache.set_clear_art_hook(rest);
    ui.hooks.poll.push(|ui, now, tx| {
        let scale = tx.scale();
        let state = ui.feature_mut::<ArtState>();
        state.now = now;
        let rescaled = (state.display_scale - scale).abs() > f32::EPSILON;
        if rescaled {
            // Covers are decoded to the device pixel, so none of them fits the new scale.
            state.display_scale = scale;
            state.cache.clear();
            state.decoded_bytes = 0;
            state.inflight.clear();
            state.waiting.clear();
            state.failed_until.clear();
        }
        // The track that is already there at launch causes no `track_changed`.
        if state.followed.is_none() {
            follow_track(ui);
        }
        rescaled
    });
    ui.hooks.navigated.push(|ui, _| ui.feature_mut::<ArtState>().lit = Default::default());
    ui.hooks.track_changed.push(|ui, _tx| follow_track(ui));
}

/// Take the theme from the playing track's cover, once per cover.
fn follow_track(ui: &mut Ui) {
    let url = ui.player.track().and_then(|track| track.artwork.as_ref()).map(|art| art.url.clone());
    let state = ui.feature_mut::<ArtState>();
    if state.followed.as_ref() == Some(&url) {
        return;
    }
    state.followed = Some(url.clone());
    let Some(url) = url else {
        ui.set_palette(Vec::new());
        return;
    };
    if let Some(light) = state.preview(&url) {
        ui.preview_cover_light(light);
    }
    let asked = url.clone();
    cover_colors(ui, &url, move |ui, _tx, colors| {
        // A slow cover must not recolour the track that followed it.
        if ui.feature::<ArtState>().followed.as_ref().and_then(Option::as_ref) == Some(&asked) {
            ui.set_cover_colors(colors);
        }
    });
}

fn fetch_worker(receiver: mpsc::Receiver<FetchJob>, client: Option<reqwest::blocking::Client>) {
    while let Ok(job) = receiver.recv() {
        match job {
            FetchJob::Cover { key, path, handle, decode, drawn } => {
                if drawn.strong_count() == 0 {
                    handle.update_if(move |ui, _tx| cancel_cover(ui, key));
                    continue;
                }
                let source = source_of(&key);
                let mut loaded = load_bytes(&source, &path, client.as_ref());
                if loaded.is_err() && *source != *key.url {
                    loaded = load_bytes(&key.url, &path, client.as_ref());
                }
                match loaded {
                    Ok(bytes) => {
                        let job = DecodeJob::Cover { key: key.clone(), bytes, handle: handle.clone(), drawn };
                        if decode.send(job).is_err() {
                            handle.update_if(move |ui, tx| complete_cover(ui, key, Err("artwork decoder stopped".into()), None, tx.clock()));
                        }
                    }
                    Err(error) => {
                        handle.update_if(move |ui, tx| complete_cover(ui, key, Err(error), None, tx.clock()));
                    }
                }
            }
            FetchJob::Palette { request, path, handle, decode } => {
                let PaletteRequest { url, done } = request;
                let failed = match load_bytes(&url, &path, client.as_ref()) {
                    Ok(bytes) => decode.send(DecodeJob::Palette { done: done.clone(), bytes, handle: handle.clone() }).is_err(),
                    Err(_) => true,
                };
                if failed {
                    handle.update(move |ui, tx| complete_palette(ui, tx, &done, CoverColors::default()));
                }
            }
        }
    }
}

fn decode_worker(receiver: mpsc::Receiver<DecodeJob>) {
    while let Ok(job) = receiver.recv() {
        match job {
            DecodeJob::Cover { key, bytes, handle, drawn } => {
                if drawn.strong_count() == 0 {
                    handle.update_if(move |ui, _tx| cancel_cover(ui, key));
                    continue;
                }
                let result = if key.whole { decode_photo(&bytes, key.px) } else { decode_cover(&bytes, key.px) };
                // Sample only the decoded pixels, off the UI thread. The source palette
                // will refine this when the listener opens the page.
                let light = result.as_ref().ok().and_then(|(w, h, rgba)| {
                    let small = image::RgbaImage::from_fn(24, 24, |x, y| {
                        let at = ((2 * y + 1) * h / 48) * w + (2 * x + 1) * w / 48;
                        image::Rgba(rgba.as_chunks::<4>().0[at as usize])
                    });
                    cadence_ui::light::light_from_pixels(&small)
                });
                handle.update_if(move |ui, tx| complete_cover(ui, key, result, light, tx.clock()));
            }
            DecodeJob::Palette { done, bytes, handle } => {
                let colors = colors_of(&bytes);
                handle.update(move |ui, tx| complete_palette(ui, tx, &done, colors));
            }
        }
    }
}

/// Draw a square cover `size_pt` points wide, clipped to `radius`. Missing, unavailable and
/// still-decoding artwork draw the same quiet note placeholder the React rows use.
pub fn artwork(ui: &Ui, artwork: Option<&ArtworkRef>, size_pt: f32, radius: f32) -> El {
    artwork_or(ui, artwork, size_pt, radius, Icon::Note)
}

/// [`artwork`] with a placeholder that suits what is pictured, such as a person.
pub fn artwork_or(ui: &Ui, artwork: Option<&ArtworkRef>, size_pt: f32, radius: f32, missing: Icon) -> El {
    let tokens = cadence_ui::tokens();
    // The picture follows the corner radius by itself. A clip would also cut the frame's own
    // shadows and keep Rune from moving the row without painting it again.
    let frame = el().size(size_pt, size_pt).radius(radius);
    let placeholder = |frame: El| frame.fill(tokens.blank).center().child(icon(missing, size_pt * 0.42, tokens.t4));
    let Some(art) = artwork else {
        return placeholder(frame.key("art"));
    };

    let (key, drawn, pixels) = find(ui, art, size_pt);
    // The size is part of the key: a new display scale needs a new element, whose first
    // appearance asks for the cover at that scale.
    let frame = frame.key(format!("art-{:x}-{}", url_token(&art.url), key.px));
    let frame = match pixels.or_else(|| ui.feature::<ArtState>().in_another_size(&key)) {
        // A black cover needs an edge on a black page. A large one has its card's or its sleeve's.
        Some(pixels) if size_pt < 64.0 => frame
            .pixels_fit(&pixels, SurfaceFit::Fill)
            .child(el().key("rim").size(size_pt, size_pt).radius(radius).border(1.0, Color::WHITE.alpha(0.11)).a11y_hidden()),
        Some(pixels) => frame.pixels_fit(&pixels, SurfaceFit::Fill),
        None => placeholder(frame),
    };
    ask_when_visible(frame, key, drawn)
}

/// A round portrait `side` points wide, cut from a cover drawn `size` points wide. The cover is
/// centred across and starts `above` points over the circle.
pub fn portrait(ui: &Ui, artwork: &ArtworkRef, side: f32, size: f32, above: f32) -> El {
    picture(ui, artwork, size, |pixels| {
        let frame = el().size(side, side).radius(side / 2.0);
        match pixels {
            Some(pixels) => frame.pixels_wrap(&pixels, [(side - size) / 2.0, -above, size, size], PixelsWrap::Extend),
            None => frame.fill(cadence_ui::tokens().well),
        }
    })
}

/// A cover `size_pt` points wide for a caller that paints it itself, such as a compositor: the
/// decoded square picture once there is one, and `slot` made to ask for it. `slot` gets the key
/// that tells one cover at one size from another.
pub fn picture(ui: &Ui, artwork: &ArtworkRef, size_pt: f32, slot: impl FnOnce(Option<Pixels>) -> El) -> El {
    let (key, drawn, pixels) = find(ui, artwork, size_pt);
    let slot = slot(pixels).key(format!("art-{:x}-{}", url_token(&artwork.url), key.px));
    ask_when_visible(slot, key, drawn)
}

/// A picture in its own proportions for about `width_pt` points of page, such as the photograph
/// across the top of an artist page. Until the size asked for has been decoded, `slot` gets another
/// size of the same picture when there is one.
pub fn photo(ui: &Ui, artwork: &ArtworkRef, width_pt: f32, slot: impl FnOnce(Option<Pixels>) -> El) -> El {
    let state = ui.feature::<ArtState>();
    let wanted = width_pt * state.display_scale.max(1.0);
    let px = PHOTO_WIDTHS.into_iter().find(|px| *px as f32 >= wanted).unwrap_or(PHOTO_WIDTHS[PHOTO_WIDTHS.len() - 1]);
    let key = CacheKey { url: Arc::from(artwork.url.as_str()), px, whole: true };
    let drawn = state.draw(&key);
    let of = |px| state.cache.get(&CacheKey { px, ..key.clone() }).map(|entry| entry.pixels.clone());
    let pixels = of(px).or_else(|| PHOTO_WIDTHS.into_iter().rev().find_map(of));
    // One key for every size: a sharper one replaces the picture without a new entrance. The
    // sensor that asks for a size has to be new for each, so it is a child.
    let sensor = ask_when_visible(el().key(format!("size-{px}")).w_full().h_full().inert(), key, drawn);
    slot(pixels).key(format!("photo-{:x}", url_token(&artwork.url))).child(sensor)
}

/// The best decoded square cover for `size_pt` points: the step of [`COVER_SIDES`] that fits, or
/// any other until that is there. For a cover that changes size on screen, which must neither ask
/// for every size on the way nor go blank. [`wants_cover`] is what asks.
pub fn cover_pixels(ui: &Ui, artwork: &ArtworkRef, size_pt: f32) -> Option<Pixels> {
    let state = ui.feature::<ArtState>();
    let wanted = cover_key(ui, artwork, size_pt);
    state.cache.get(&wanted).map(|entry| entry.pixels.clone()).or_else(|| state.in_another_size(&wanted))
}

/// An empty point that asks for what [`cover_pixels`] shows. It has to stand where it is on
/// screen, but the cover itself may be hidden, so the next song's is there before it is played.
pub fn wants_cover(ui: &Ui, artwork: &ArtworkRef, size_pt: f32) -> El {
    let key = cover_key(ui, artwork, size_pt);
    let drawn = ui.feature::<ArtState>().draw(&key);
    let sensor = el().key(format!("wants-{:x}-{}", url_token(&artwork.url), key.px)).size(1.0, 1.0).inert().a11y_hidden();
    ask_when_visible(sensor, key, drawn)
}

fn cover_key(ui: &Ui, artwork: &ArtworkRef, size_pt: f32) -> CacheKey {
    let wanted = size_pt * ui.feature::<ArtState>().display_scale.max(1.0);
    // A hair under a step is as good as the step.
    let px = COVER_SIDES.into_iter().find(|px| *px as f32 * 1.05 >= wanted).unwrap_or(COVER_SIDES[COVER_SIDES.len() - 1]);
    CacheKey { url: Arc::from(artwork.url.as_str()), px, whole: false }
}

fn find(ui: &Ui, art: &ArtworkRef, size_pt: f32) -> (CacheKey, Arc<()>, Option<Pixels>) {
    let state = ui.feature::<ArtState>();
    let px = (size_pt * state.display_scale.max(1.0)).clamp(1.0, MAX_SIDE as f32).round() as u32;
    let key = CacheKey { url: Arc::from(art.url.as_str()), px, whole: false };
    let drawn = state.draw(&key);
    let pixels = state.cache.get(&key).map(|entry| entry.pixels.clone());
    (key, drawn, pixels)
}

fn ask_when_visible(el: El, key: CacheKey, drawn: Arc<()>) -> El {
    el.on_visible(move |ui: &mut Ui, visible: bool, tx: &mut Tx| {
        let _keep = &drawn;
        if visible {
            request_cover(ui, &key);
        }
        tx.live_only();
    })
}

/// The light of a cover that is drawn at `size_pt`, once it is decoded.
pub(crate) fn light(ui: &Ui, art: &ArtworkRef, size_pt: f32) -> Option<Light> {
    let state = ui.feature::<ArtState>();
    let px = (size_pt * state.display_scale.max(1.0)).clamp(1.0, MAX_SIDE as f32).round() as u32;
    let key = CacheKey { url: Arc::from(art.url.as_str()), px, whole: false };
    state.cache.get(&key).map_or_else(|| state.preview(&art.url), |entry| entry.light)
}

/// The worker found nobody drawing the cover. A row that came back meanwhile waits again.
fn cancel_cover(ui: &mut Ui, key: CacheKey) -> bool {
    let state = ui.feature_mut::<ArtState>();
    state.inflight.remove(&key);
    if state.is_drawn(&key) && !state.cache.contains_key(&key) {
        wait_for(state, &key);
    }
    dispatch(ui);
    false
}

fn complete_cover(ui: &mut Ui, key: CacheKey, result: DecodeOutput, light: Option<Light>, now: f64) -> bool {
    // A click can overtake the thumbnail. Use it as soon as it gets here.
    let lights_page = light.is_some()
        && ui.page_tint.active
        && ui.page_tint.light.is_none()
        && ui.feature::<ArtState>().lit.1.as_deref() == Some(key.url.as_ref());
    if lights_page {
        ui.set_page_light(light);
    }
    let state = ui.feature_mut::<ArtState>();
    state.inflight.remove(&key);
    state.now = now;
    let shown = match result {
        Ok((width, height, rgba)) => {
            let pixels = Pixels::new();
            let bytes = rgba.len();
            pixels.set_shared(width, height, rgba);
            state.clock += 1;
            state.decoded_bytes += bytes;
            state.failed_until.remove(&key);
            let drawn = state.is_drawn(&key);
            if let Some(old) = state.cache.insert(key, Entry { pixels, light, bytes, last: state.clock }) {
                state.decoded_bytes = state.decoded_bytes.saturating_sub(old.bytes);
            }
            evict_covers(state, DECODED_CAP);
            drawn
        }
        Err(_) => {
            if state.failed_until.len() >= FAILED_CAP {
                state.failed_until.retain(|_, until| *until > now);
            }
            if state.failed_until.len() < FAILED_CAP {
                state.failed_until.insert(key, now + RETRY_AFTER_SECONDS);
            }
            false
        }
    };
    dispatch(ui);
    shown || lights_page
}

fn complete_palette(ui: &mut Ui, tx: &mut Tx, done: &PaletteDone, colors: CoverColors) {
    done(ui, tx, colors);
    dispatch(ui);
}

/// Let go of every cover that is not on the page, for a window that rests.
pub fn rest(ui: &mut Ui) {
    evict_covers(ui.feature_mut::<ArtState>(), 0);
}

/// Drop the least recently requested covers that no element draws until the rest fit `cap`.
fn evict_covers(state: &mut ArtState, cap: usize) {
    if state.decoded_bytes <= cap {
        return;
    }
    let mut idle: Vec<(u64, CacheKey)> =
        state.cache.iter().filter(|(key, _)| !state.is_drawn(key)).map(|(key, entry)| (entry.last, key.clone())).collect();
    idle.sort_unstable_by_key(|(last, _)| *last);
    for (_, key) in idle {
        if state.decoded_bytes <= cap {
            break;
        }
        if let Some(entry) = state.cache.remove(&key) {
            state.decoded_bytes = state.decoded_bytes.saturating_sub(entry.bytes);
        }
    }
}

fn request_cover(ui: &mut Ui, key: &CacheKey) {
    let state = ui.feature_mut::<ArtState>();
    state.clock += 1;
    if let Some(entry) = state.cache.get_mut(key) {
        entry.last = state.clock;
        return;
    }
    if state.failed_until.get(key).is_some_and(|until| *until > state.now) || state.inflight.contains(key) {
        return;
    }
    wait_for(state, key);
    dispatch(ui);
}

fn wait_for(state: &mut ArtState, key: &CacheKey) {
    state.clock += 1;
    let last = state.clock;
    match state.waiting.get_mut(key) {
        Some(waiting) => waiting.last = last,
        None => {
            let path = disk_path(&state.disk, &source_of(key));
            state.waiting.insert(key.clone(), Waiting { path, last });
        }
    }
}

/// Give waiting work to the fetch workers that have room: palettes first, then the page's large
/// picture, then covers newest first. Work that finds no room stays, and the next completion calls this again, so nothing is
/// lost and the UI thread never blocks.
fn dispatch(ui: &mut Ui) {
    let handle = ui.handle();
    let state = ui.feature_mut::<ArtState>();
    if state.fetchers.is_empty() {
        return;
    }
    while let Some(request) = state.palettes.pop_front() {
        let path = disk_path(&state.disk, &request.url);
        let decode = state.decoders[state.next_fetcher % state.decoders.len()].clone();
        let job = FetchJob::Palette { request, path, handle: handle.clone(), decode };
        if let Err(FetchJob::Palette { request, .. }) = state.send(job) {
            state.palettes.push_front(request);
            return;
        }
    }
    state.waiting.retain(|key, _| state.drawn.borrow().get(key).is_some_and(|token| token.strong_count() > 0));
    let mut ordered: Vec<(u64, CacheKey)> = state.waiting.iter().map(|(key, waiting)| (waiting.last, key.clone())).collect();
    ordered.sort_unstable_by_key(|(last, key)| std::cmp::Reverse((key.whole, *last)));
    for (_, key) in ordered {
        let Some(waiting) = state.waiting.remove(&key) else { continue };
        let drawn = state.drawn.borrow().get(&key).cloned().unwrap_or_default();
        let decode = state.decoders[state.next_fetcher % state.decoders.len()].clone();
        let job = FetchJob::Cover { key: key.clone(), path: waiting.path.clone(), handle: handle.clone(), decode, drawn };
        if state.send(job).is_err() {
            state.waiting.insert(key, waiting);
            return;
        }
        state.inflight.insert(key);
    }
}

/// Light the open page, which the caller calls `page`, with its cover. Call it as often as the
/// page is looked at: only a new page or another cover does anything.
/// A shelf or sidebar can have a different address for the same picture.
pub fn light_page(ui: &mut Ui, page: &str, cover: Option<&str>, thumbnail: Option<&str>) {
    let remembered = ui.page_tint.light;
    let known = ui.page_tint.active;
    let state = ui.feature_mut::<ArtState>();
    let same_page = known && state.lit.0 == page;
    if same_page && state.lit.1.as_deref() == cover {
        return;
    }
    let wanted = (page.to_owned(), cover.map(str::to_owned));
    state.lit = wanted.clone();
    let light = cover.and_then(|url| state.lights.get(url).copied());
    let preview = light
        .or(remembered)
        .or_else(|| cover.and_then(|url| state.preview(url)))
        .or_else(|| thumbnail.and_then(|url| state.preview(url)));
    if preview.is_none() && cover.is_some() {
        ui.await_page_light();
    } else {
        ui.set_page_light(preview);
    }
    let (Some(url), None) = (cover, light) else { return };
    cover_colors(ui, url, move |ui, tx, colors| {
        let state = ui.feature_mut::<ArtState>();
        if let (Some(url), Some(light)) = (&wanted.1, colors.light) {
            if state.lights.len() >= LIGHTS_CAP {
                state.lights.clear();
            }
            state.lights.insert(url.clone(), light);
        }
        if state.lit == wanted && ui.page_tint.active {
            ui.set_page_light(colors.light.or(ui.page_tint.light));
            tx.animated();
        }
    });
}

/// A cover's colours as its bytes give them, for looking at the field without an app around it.
pub fn colors_of(bytes: &[u8]) -> CoverColors {
    sample_cover(bytes, [24, 64]).map(|[small, fine]| CoverColors::from_pixels(&small, &fine)).unwrap_or_default()
}

fn cover_colors(ui: &mut Ui, url: &str, done: impl Fn(&mut Ui, &mut Tx, CoverColors) + Send + Sync + 'static) {
    let state = ui.feature_mut::<ArtState>();
    while state.palettes.len() >= PALETTES_CAP {
        state.palettes.pop_front();
    }
    state.palettes.push_back(PaletteRequest { url: url.to_owned(), done: Arc::new(done) });
    dispatch(ui);
}

/// Parse the data portion of a `data:` URI. Returns `(mime, bytes)`; base64 and percent-encoded
/// payloads are both accepted, matching browser URLs.
pub fn parse_data_uri(url: &str) -> Option<(String, Vec<u8>)> {
    let rest = url.strip_prefix("data:")?;
    let (meta, data) = rest.split_once(',')?;
    let mime = meta.split(';').next().unwrap_or("").to_owned();
    let bytes = if meta.ends_with(";base64") { decode_base64(data)? } else { percent_decode(data).into_bytes() };
    Some((mime, bytes))
}

/// Percent-decode UTF-8 text. Invalid sequences pass through unchanged, as a browser URL does.
pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = hex(bytes[i + 1]);
            let lo = hex(bytes[i + 2]);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut table = [255u8; 256];
    for (i, byte) in b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".iter().enumerate() {
        table[*byte as usize] = i as u8;
    }
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !clean.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    for chunk in clean.chunks(4) {
        let pad = chunk.iter().rev().take_while(|&&b| b == b'=').count();
        if pad > 2 {
            return None;
        }
        let mut n = 0u32;
        for (i, &byte) in chunk.iter().enumerate() {
            let value = if byte == b'=' { 0 } else { table[byte as usize] };
            if value == 255 && byte != b'=' {
                return None;
            }
            n |= u32::from(value) << (18 - i * 6);
        }
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Some(out)
}

fn source_bytes(url: &str, client: Option<&reqwest::blocking::Client>) -> Result<Vec<u8>, String> {
    if let Some(path) = url.strip_prefix("cadence-art://artwork/") {
        return fs::read(percent_decode(path)).map_err(|e| e.to_string());
    }
    if let Some(path) = url.strip_prefix("file://") {
        return fs::read(percent_decode(path)).map_err(|e| e.to_string());
    }
    if url.starts_with("data:") {
        return parse_data_uri(url).map(|(_, bytes)| bytes).ok_or_else(|| "invalid data URI".into());
    }
    if url.starts_with("https://") {
        let client = client.ok_or_else(|| "HTTP client unavailable".to_owned())?;
        let response = client.get(url).send().map_err(|e| e.to_string())?;
        if !response.status().is_success() {
            return Err(format!("HTTP {}", response.status()));
        }
        if response.content_length().is_some_and(|len| len > SOURCE_BYTES_CAP as u64) {
            return Err("artwork response too large".into());
        }
        let mut bytes = Vec::new();
        use std::io::Read as _;
        response.take(SOURCE_BYTES_CAP as u64 + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        if bytes.len() > SOURCE_BYTES_CAP {
            return Err("artwork response too large".into());
        }
        return Ok(bytes);
    }
    Err("unsupported artwork URL".into())
}

fn load_bytes(url: &str, cache_path: &Path, client: Option<&reqwest::blocking::Client>) -> Result<Vec<u8>, String> {
    if !url.starts_with("https://") {
        return source_bytes(url, client);
    }
    if let Ok(bytes) = fs::read(cache_path) {
        return Ok(bytes);
    }
    let bytes = source_bytes(url, client)?;
    if let Some(parent) = cache_path.parent() {
        let _ = fs::create_dir_all(parent);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    let tmp = cache_path.with_extension(format!("tmp.{}", std::process::id()));
    if fs::write(&tmp, &bytes).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
        }
        let _ = fs::rename(&tmp, cache_path);
        static WRITES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed).is_multiple_of(TRIM_EVERY_WRITES) {
            trim_disk_cache(cache_path.parent().unwrap_or_else(|| Path::new(".")), DISK_CAP);
        }
    }
    Ok(bytes)
}

fn decode_cover(bytes: &[u8], px: u32) -> DecodeOutput {
    let px = px.clamp(1, MAX_SIDE);
    if looks_like_svg(bytes) {
        let rgba = rune::image::svg_rgba_cover(bytes, px).map_err(|e| e.to_string())?;
        return Ok((px, px, Arc::from(rgba)));
    }
    let image = load_image(bytes)?;
    // The GPU stretches a small cover as well as this would, and for a fraction of the memory.
    let px = px.min(image.width().min(image.height())).max(1);
    Ok((px, px, Arc::from(scaled(image, px, px)?)))
}

/// The whole picture, no more than `width` pixels wide.
fn decode_photo(bytes: &[u8], width: u32) -> DecodeOutput {
    if looks_like_svg(bytes) {
        return decode_cover(bytes, width);
    }
    let image = load_image(bytes)?;
    if image.width() <= width {
        let rgba = image.to_rgba8();
        return Ok((rgba.width(), rgba.height(), Arc::from(rgba.into_raw())));
    }
    let height = (f64::from(image.height()) * f64::from(width) / f64::from(image.width())).round().max(1.0) as u32;
    Ok((width, height, Arc::from(scaled(image, width, height)?)))
}

/// The middle of the picture that fills `width` by `height`, scaled to it.
fn scaled(image: image::DynamicImage, width: u32, height: u32) -> Result<Vec<u8>, String> {
    use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer, images};
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear)).fit_into_destination(None).use_alpha(false);
    let resize = |from: Vec<u8>, size: (u32, u32), pixel: PixelType| {
        let from = images::Image::from_vec_u8(size.0, size.1, from, pixel).map_err(|e| e.to_string())?;
        let mut to = images::Image::new(width, height, pixel);
        Resizer::new().resize(&from, &mut to, &options).map_err(|e| e.to_string())?;
        Ok::<_, String>(to.into_vec())
    };
    let size = (image.width(), image.height());
    // Most covers are opaque, and three channels cost less than four.
    if image.color().has_alpha() {
        return resize(image.into_rgba8().into_raw(), size, PixelType::U8x4);
    }
    let rgb = resize(image.into_rgb8().into_raw(), size, PixelType::U8x3)?;
    Ok(rgb.as_chunks::<3>().0.iter().flat_map(|&[r, g, b]| [r, g, b, 255]).collect())
}

fn load_image(bytes: &[u8]) -> Result<image::DynamicImage, String> {
    if let Ok(reader) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()
        && let Ok((source_w, source_h)) = reader.into_dimensions()
        && (source_w > MAX_SIDE || source_h > MAX_SIDE)
    {
        return Err("artwork dimensions too large".into());
    }
    image::load_from_memory(bytes).map_err(|e| e.to_string())
}

/// The cover on two square canvases of these sides.
fn sample_cover(bytes: &[u8], sides: [u32; 2]) -> Option<[Vec<u8>; 2]> {
    if looks_like_svg(bytes) {
        let [first, second] = sides.map(|side| rune::image::svg_rgba_cover(bytes, side).ok());
        return Some([first?, second?]);
    }
    let image = match decode_jpeg(bytes) {
        Some(image) => image,
        None => image::load_from_memory(bytes).ok()?.to_rgba8(),
    };
    Some(sides.map(|side| on_canvas(&image, side)))
}

/// A picture sampled as Chromium's `drawImage` samples it: halved to the mip level just above the
/// canvas, then one bilinear tap per pixel. A plain average of the whole area comes out duller and
/// picks other colours for the palette.
fn on_canvas(image: &image::RgbaImage, side: u32) -> Vec<u8> {
    let mut image = std::borrow::Cow::Borrowed(image);
    while image.width().min(image.height()) >= side * 2 {
        image = std::borrow::Cow::Owned(half(&image));
    }
    let (width, height) = image.dimensions();
    // Skia's fixed point: sixteenths of a texel, and the result rounded down.
    let axis = |at: u32, size: u32| {
        let sixteenths = (((2 * at + 1) * size * 8 / side).saturating_sub(8)).min((size - 1) * 16);
        (sixteenths / 16, (sixteenths / 16 + 1).min(size - 1), sixteenths % 16)
    };
    let mut out = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        let (top, bottom, down) = axis(y, height);
        for x in 0..side {
            let (left, right, along) = axis(x, width);
            for c in 0..4 {
                let at = |x, y| u32::from(image.get_pixel(x, y).0[c]);
                let upper = at(left, top) * (16 - along) + at(right, top) * along;
                let lower = at(left, bottom) * (16 - along) + at(right, bottom) * along;
                out.push(((upper * (16 - down) + lower * down) / 256) as u8);
            }
        }
    }
    out
}

/// A colour JPEG decoded within a fraction of a level of what Chromium gets. `image`'s decoder is
/// faster but further off, enough to swap two hue groups of nearly the same weight.
fn decode_jpeg(bytes: &[u8]) -> Option<image::RgbaImage> {
    if !bytes.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut decoder = jpeg_decoder::Decoder::new(bytes);
    decoder.read_info().ok()?;
    if decoder.info().is_none_or(|info| u32::from(info.width.max(info.height)) > MAX_SIDE) {
        return None;
    }
    let rgb = decoder.decode().ok()?;
    let info = decoder.info()?;
    if info.pixel_format != jpeg_decoder::PixelFormat::RGB24 {
        return None;
    }
    let image = image::RgbImage::from_raw(info.width.into(), info.height.into(), rgb)?;
    Some(image::DynamicImage::ImageRgb8(image).to_rgba8())
}

/// The next mip level down, as Skia builds it: pairs of texels on an even side, weights of
/// 1-2-1 on an odd one, rounded down.
fn half(image: &image::RgbaImage) -> image::RgbaImage {
    let (width, height) = image.dimensions();
    let weights = |size: u32| if size.is_multiple_of(2) { [1u32, 1, 0] } else { [1, 2, 1] };
    let (across, down) = (weights(width), weights(height));
    let total = across.iter().sum::<u32>() * down.iter().sum::<u32>();
    let (stride, texels) = (width as usize * 4, image.as_raw());
    image::RgbaImage::from_fn(width / 2, height / 2, |x, y| {
        let mut sum = [0u32; 4];
        for (row, &v) in down.iter().enumerate().filter(|(_, v)| **v > 0) {
            for (col, &h) in across.iter().enumerate().filter(|(_, h)| **h > 0) {
                let at = (y as usize * 2 + row) * stride + (x as usize * 2 + col) * 4;
                for (sum, &texel) in sum.iter_mut().zip(&texels[at..at + 4]) {
                    *sum += u32::from(texel) * v * h;
                }
            }
        }
        image::Rgba(sum.map(|sum| (sum / total) as u8))
    })
}

fn looks_like_svg(bytes: &[u8]) -> bool {
    let head = bytes.iter().take(512).copied().collect::<Vec<_>>();
    let head = String::from_utf8_lossy(&head);
    let trimmed = head.trim_start();
    trimmed.starts_with("<svg") || trimmed.starts_with("<?xml") && trimmed.contains("<svg")
}

fn hash64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn url_token(url: &str) -> u64 {
    hash64(url.as_bytes())
}

/// Where the picture for `key` comes from. The services name their covers in the size that a list
/// or a framed cover needs. One that fills the window is asked for larger, at the same address.
fn source_of(key: &CacheKey) -> std::borrow::Cow<'_, str> {
    let url = &*key.url;
    if key.whole || key.px <= COVER_SIDES[2] || !url.starts_with("https://") {
        return url.into();
    }
    if url.contains(".mzstatic.com/") {
        url.replacen("/600x600", "/1440x1440", 1).into()
    } else if url.contains(".googleusercontent.com/") {
        url.replacen("=w544-h544", "=w1440-h1440", 1).into()
    } else {
        url.into()
    }
}

fn disk_path(disk: &Path, url: &str) -> PathBuf {
    disk.join(format!("{:016x}.img", url_token(url)))
}

fn trim_disk_cache(dir: &Path, cap: u64) {
    let mut files: Vec<(u64, u64, PathBuf)> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter_map(|entry| {
                    let meta = entry.metadata().ok()?;
                    let age = meta.modified().ok()?.elapsed().ok()?.as_secs();
                    Some((age, meta.len(), entry.path()))
                })
                .collect()
        })
        .unwrap_or_default();
    let mut total: u64 = files.iter().map(|(_, len, _)| *len).sum();
    // Older files have a larger elapsed age and leave first.
    files.sort_by_key(|(age, _, _)| std::cmp::Reverse(*age));
    for (_, len, path) in files {
        if total <= cap {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("/tmp/a%20b%25c"), "/tmp/a b%c");
        assert_eq!(percent_decode("%E2%99%AA"), "♪");
    }

    #[test]
    fn data_uri_parsing() {
        let (mime, bytes) = parse_data_uri("data:image/png;base64,aGVsbG8=").unwrap();
        assert_eq!(mime, "image/png");
        assert_eq!(bytes, b"hello");
        let (_, plain) = parse_data_uri("data:text/plain,hello%20world").unwrap();
        assert_eq!(plain, b"hello world");
        assert!(parse_data_uri("data:image/png;base64,!!!!").is_none());
    }

    fn state() -> ArtState {
        ArtState::new(PathBuf::new(), Vec::new(), Vec::new())
    }

    fn key(name: &str) -> CacheKey {
        CacheKey { url: Arc::from(name), px: 8, whole: false }
    }

    fn put_cover(state: &mut ArtState, name: &str, bytes: usize) {
        state.clock += 1;
        state.cache.insert(key(name), Entry { pixels: Pixels::new(), light: None, bytes, last: state.clock });
        state.decoded_bytes += bytes;
    }

    #[test]
    fn decoded_cache_evicts_the_least_recent_cover_no_element_draws() {
        let mut state = state();
        put_cover(&mut state, "drawn-old", 10 * 1024 * 1024);
        put_cover(&mut state, "idle-middle", 10 * 1024 * 1024);
        put_cover(&mut state, "idle-new", 10 * 1024 * 1024);
        let _element = state.draw(&key("drawn-old"));
        evict_covers(&mut state, DECODED_CAP);
        assert!(state.cache.contains_key(&key("drawn-old")), "a cover on the page is never dropped");
        assert!(!state.cache.contains_key(&key("idle-middle")), "the least recent idle cover leaves first");
        assert!(state.cache.contains_key(&key("idle-new")));
        assert_eq!(state.decoded_bytes, 20 * 1024 * 1024);
        evict_covers(&mut state, 0);
        assert_eq!(state.cache.keys().collect::<Vec<_>>(), [&key("drawn-old")], "at rest only the page keeps its covers");
    }

    #[test]
    fn a_cover_counts_as_drawn_until_its_last_element_goes() {
        let state = state();
        let cover = key("shared");
        let (row, bar) = (state.draw(&cover), state.draw(&cover));
        drop(row);
        assert!(state.is_drawn(&cover));
        drop(bar);
        assert!(!state.is_drawn(&cover));
        for index in 0..DRAWN_PRUNE_AT * 2 {
            state.draw(&key(&format!("passing-{index}")));
        }
        assert!(state.drawn.borrow().len() <= DRAWN_PRUNE_AT, "covers that have left are forgotten");
    }

    struct Page {
        open: bool,
    }

    fn cover_page(ui: &Ui, _: &mut rune::Cx<Ui>) -> El {
        let cover = ArtworkRef { url: "file:///nowhere/cover.jpg".into(), ..ArtworkRef::default() };
        el().w_full().h_full().children(ui.feature::<Page>().open.then(|| artwork(ui, Some(&cover), 40.0, 4.0)))
    }

    #[test]
    fn a_cover_is_free_to_leave_once_its_page_has_closed() {
        let backend = cadence_mock::MockBackend::new(cadence_mock::MockOptions::default());
        let mut ui = Ui::new(backend, cadence_ui::Storage::in_memory());
        let dir = tempfile::tempdir().unwrap();
        install(&mut ui, dir.path());
        ui.install(Page { open: true });
        let spec = rune::AppSpec {
            setup: Some(Ui::setup),
            poll: Some(Ui::poll),
            ..rune::AppSpec::new("cover test", (200.0, 200.0), || unreachable!("state is supplied"), cover_page)
        };
        let mut rt = spec.with_state(ui).headless_runtime((200.0, 200.0), rune::Env::new(true, 1.0));
        for _ in 0..3 {
            rt.frame(1.0 / 60.0);
        }
        let key = CacheKey { url: Arc::from("file:///nowhere/cover.jpg"), px: 40, whole: false };
        assert!(rt.state.feature::<ArtState>().is_drawn(&key));
        rt.update(|ui, _| ui.feature_mut::<Page>().open = false);
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
        }
        assert!(!rt.state.feature::<ArtState>().is_drawn(&key));
    }

    #[test]
    fn palettes_sample_the_mip_level_above_the_canvas() {
        let encode = |image: &image::RgbaImage| {
            let mut png = Vec::new();
            image.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
            png
        };
        // Two halvings of 96 land on the canvas itself: each pixel is the mean of 4 by 4 texels.
        let bars = image::RgbaImage::from_fn(96, 96, |x, _| image::Rgba([if x % 4 == 0 { 203 } else { 0 }, 0, 100, 255]));
        let [pixels, _] = sample_cover(&encode(&bars), [24, 64]).unwrap();
        assert_eq!(pixels.len(), 24 * 24 * 4);
        assert_eq!(&pixels[..4], &[50, 0, 100, 255], "203 / 2 is 101, 101 / 2 is 50");
        // An odd side weighs three texels 1-2-1.
        let odd = image::RgbaImage::from_fn(5, 4, |x, _| image::Rgba([[0, 100, 200, 40, 0][x as usize], 0, 0, 255]));
        let halved = half(&odd);
        assert_eq!(halved.dimensions(), (2, 2));
        assert_eq!((halved.get_pixel(0, 0).0[0], halved.get_pixel(1, 1).0[0]), (100, 70));
    }

    #[test]
    fn a_cover_gives_the_palette_chromium_gives() {
        // Two hue groups nearly tie on this cover: one level of sampling error swaps them.
        let cover = include_bytes!("../../../../apps/web/public/demo-art/in-rainbows.jpg");
        let palette = colors_of(cover).hues;
        let chromium: [[u8; 3]; 3] = [[163, 115, 42], [154, 40, 46], [57, 91, 136]];
        assert_eq!(palette.len(), chromium.len(), "{palette:?}");
        let off = palette.iter().flatten().zip(chromium.iter().flatten()).map(|(a, b)| a.abs_diff(*b)).max();
        assert!(off <= Some(1), "{palette:?}");
    }

    #[test]
    fn local_artwork_urls_read_their_percent_decoded_paths() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cover one.jpg");
        fs::write(&path, b"cover").unwrap();
        let encoded = path.display().to_string().replace(' ', "%20");
        assert_eq!(source_bytes(&format!("file://{encoded}"), None).unwrap(), b"cover");
        assert_eq!(source_bytes(&format!("cadence-art://artwork/{encoded}"), None).unwrap(), b"cover");
        assert!(source_bytes("ftp://example.invalid/cover.jpg", None).is_err());
    }

    #[test]
    fn svg_detection() {
        assert!(looks_like_svg(b"<svg viewBox=\"0 0 1 1\"></svg>"));
        assert!(looks_like_svg(b"  <?xml version=\"1.0\"?><svg viewBox=\"0 0 1 1\"></svg>"));
        assert!(!looks_like_svg(b"\xff\xd8\xff\xe0jpeg"));
    }
}
