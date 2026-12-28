#![allow(clippy::needless_range_loop)]
//! Frame-exact lyric parity harness: steps the real native UI on a 60 Hz virtual clock with a
//! synthetic playback/spectrum trace and writes the same per-line, per-word and per-glyph
//! metrics as the Electron harness. Run through
//! `.agents/skills/verify-cadence-native/helpers/lyrics-parity/run_pair.sh`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use cadence_protocol::{
    ArtistRef, Availability, FftFrame, PlaybackLease, PlaybackSnapshot, PlaybackStatus, ProviderId, QueueItem, QueueState, RouteId,
    TrackRef, TrackSource,
};
use cadence_ui::Ui;
use rune::ElementInfo;
use rune::tooling::HeadlessStepperConfig;

use crate::{app, install};

const WARMUP_FRAMES: usize = 90;
const BG_WARMUP_FRAMES: usize = 300;

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn num(v: &serde_json::Value, k: &str) -> f64 {
    v.get(k).and_then(serde_json::Value::as_f64).unwrap_or(0.0)
}

fn track(t: &serde_json::Value) -> Arc<TrackRef> {
    let s = |k: &str| t.get(k).and_then(serde_json::Value::as_str).unwrap_or_default().to_owned();
    let id = s("id");
    Arc::new(TrackRef {
        id: id.clone(),
        route: RouteId::AppleMusickit,
        provider: ProviderId::Apple,
        title: s("title"),
        artists: vec![ArtistRef { name: s("artist"), provider_id: None }],
        album: Some(s("album")),
        duration_ms: num(t, "durationMs").max(60_000.0),
        track_number: None,
        disc_number: None,
        year: None,
        genre: None,
        artwork: None,
        source: TrackSource::Provider { provider_item_id: id, uri: None, catalog_id: None },
        replay_gain_db: None,
        lyrics: t.get("lrc").and_then(serde_json::Value::as_str).map(str::to_owned),
        lyrics_offset_ms: None,
        availability: Availability::Available,
        availability_detail: None,
    })
}

fn item_for(tr: &Arc<TrackRef>) -> QueueItem {
    QueueItem { queue_id: format!("parity-{}", tr.id).into(), track: tr.clone(), origin: None }
}

fn snapshot_with(ui: &Ui, status: PlaybackStatus, tr: &Arc<TrackRef>, base: f64) -> PlaybackSnapshot {
    let item = item_for(tr);
    PlaybackSnapshot {
        status,
        lease: Some(PlaybackLease { generation_id: 7, route: tr.route, queue_id: item.queue_id.clone(), issued_at_ms: base }),
        current: Some(item),
        position_ms: ui.player.clock.position_ms,
        position_at_ms: ui.player.clock.at_ms,
        duration_ms: tr.duration_ms,
        ..ui.player.snapshot.clone()
    }
}

fn install_track(ui: &mut Ui, status: PlaybackStatus, tr: &Arc<TrackRef>, base: f64) {
    let snapshot = snapshot_with(ui, status, tr, base);
    let item = snapshot.current.clone().expect("current");
    ui.player.snapshot = snapshot.clone();
    ui.player.local_snapshot = snapshot;
    ui.player.queue = Arc::new(QueueState {
        owner: Default::default(),
        items: vec![item],
        current_index: 0,
        shuffle: false,
        shuffle_order: None,
        repeat: Default::default(),
    });
}

fn apply(ui: &mut Ui, trace: &serde_json::Value, tracks: &[Arc<TrackRef>], f: &serde_json::Value, prev: &mut (i64, PlaybackStatus)) {
    let clock = &f["clock"];
    ui.player.clock.position_ms = num(clock, "positionMs");
    ui.player.clock.at_ms = num(clock, "atMs");
    ui.player.clock.playing = clock.get("playing").and_then(serde_json::Value::as_bool).unwrap_or(false);
    ui.player.clock.duration_ms = num(clock, "durationMs");
    ui.player.clock.seek_revision = clock.get("seekRevision").and_then(serde_json::Value::as_u64).unwrap_or(0);
    let index = f.get("trackIndex").and_then(serde_json::Value::as_i64).unwrap_or(0);
    let status = match f.get("status").and_then(serde_json::Value::as_str).unwrap_or("playing") {
        "playing" => PlaybackStatus::Playing,
        "paused" => PlaybackStatus::Paused,
        "loading" => PlaybackStatus::Loading,
        "buffering" => PlaybackStatus::Buffering,
        "error" => PlaybackStatus::Error,
        _ => PlaybackStatus::Stopped,
    };
    if *prev != (index, status) {
        let tr = &tracks[index as usize];
        let mut snapshot = snapshot_with(ui, status, tr, num(trace, "baseWallMs"));
        snapshot.position_ms = ui.player.clock.position_ms;
        snapshot.position_at_ms = ui.player.clock.at_ms;
        snapshot.duration_ms = ui.player.clock.duration_ms;
        ui.player.snapshot = snapshot.clone();
        ui.player.local_snapshot = snapshot;
        if prev.0 != index {
            ui.player.queue = Arc::new(QueueState {
                owner: Default::default(),
                items: vec![item_for(tr)],
                current_index: 0,
                shuffle: false,
                shuffle_order: None,
                repeat: Default::default(),
            });
        }
        *prev = (index, status);
    }
    if let Some(frame) = f.get("spectrum").filter(|v| !v.is_null()) {
        let bands: Vec<f32> =
            frame["bands"].as_array().map(|a| a.iter().map(|v| v.as_f64().unwrap_or(-100.0) as f32).collect()).unwrap_or_default();
        ui.ear().hear(FftFrame {
            bands: bands.into(),
            peak: num(frame, "peak") as f32,
            at_ms: num(frame, "atMs"),
            generation_id: frame["generationId"].as_i64().unwrap_or(0),
        });
    }
}

fn save_png(path: &PathBuf, frame: &rune::tooling::RgbaFrame) {
    std::fs::write(path, crate::pixel_tests::png(frame.width, frame.height, &frame.bytes)).expect("png");
}

fn path_rect(e: &ElementInfo) -> [f64; 4] {
    [f64::from(e.rect[0]), f64::from(e.rect[1]), f64::from(e.rect[2]), f64::from(e.rect[3])]
}

struct GlyphGeom {
    word: usize,
    letter: usize,
    split: bool,
    text: String,
    em: f64,
    rect: [f64; 4],
}

struct WordGeom {
    word: usize,
    split: bool,
    text: String,
    em: f64,
    rect: [f64; 4],
}

struct LineGeom {
    index: usize,
    active: bool,
    sung: bool,
    em: f64,
    rect: [f64; 4],
    glyphs: Vec<GlyphGeom>,
    words: Vec<WordGeom>,
}

struct BoxGeom {
    text: String,
    rect: [f64; 4],
}

struct Geometry {
    scroller: [f64; 4],
    lines: Vec<LineGeom>,
    msg: Option<BoxGeom>,
    credit: Option<BoxGeom>,
}

fn scroller_rect(elements: &[ElementInfo], mode: &str) -> Option<[f64; 4]> {
    let key = if mode == "now" { "lyrics-scroll-now" } else { "lyrics-scroll-panel" };
    elements.iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(path_rect)
}

/// Line rows visible in the tree, keyed by the line index (0-based).
fn row_rects(elements: &[ElementInfo]) -> HashMap<usize, ([f64; 4], String, [f64; 4])> {
    let mut out = HashMap::new();
    for e in elements.iter().filter(|e| !e.exiting) {
        let Some(parent) = e.path.strip_suffix("/line") else { continue };
        if !parent.contains("/lines/") {
            continue;
        }
        let Some(row) = parent.rsplit('/').next().and_then(|s| s.parse::<usize>().ok()) else { continue };
        if row == 0 {
            continue;
        }
        let Some(pe) = elements.iter().find(|p| p.path == parent && !p.exiting) else { continue };
        out.insert(row - 1, (path_rect(pe), parent.to_owned(), path_rect(e)));
    }
    out
}

fn geometry(stepper: &rune::tooling::HeadlessStepper<Ui>, mode: &str, size: (f32, f32)) -> Geometry {
    let elements = stepper.runtime().elements();
    let scroller = scroller_rect(&elements, mode).unwrap_or([0.0, 0.0, f64::from(size.0), f64::from(size.1)]);
    let parity = cadence_ui_lyrics::parity_lines(&stepper.runtime().state, mode == "now");
    let rows = row_rects(&elements);
    let mut lines = Vec::new();
    for line in parity {
        let Some((row_rect, row_path, body_rect)) = rows.get(&line.index) else { continue };
        // The row frame spans the scroller; the line body carries the column inset and width.
        // getBoundingClientRect includes the transform on the paragraph,
        // including its padding. Rune scales only the inner line body.
        let height = row_rect[3] * f64::from(line.scale);
        let rect = [body_rect[0], row_rect[1] + (row_rect[3] - height) / 2.0, body_rect[2], height];
        let prefix = format!("{row_path}/line/");
        let mut found: Vec<(usize, &ElementInfo)> = elements
            .iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| {
                let rest = e.path.strip_prefix(&prefix)?;
                let rest = rest.strip_prefix("shadow/").unwrap_or(rest);
                let glyph = rest.strip_suffix("/waiting")?;
                glyph.parse::<usize>().ok().map(|g| (g, e))
            })
            .collect();
        found.sort_by_key(|(g, _)| *g);
        let mut glyphs: Vec<GlyphGeom> = Vec::new();
        for (gi, e) in found {
            let word = line.word_of_glyph.get(gi).copied().unwrap_or(0);
            let letter = glyphs.iter().filter(|g| g.word == word).count();
            let em = e.text_style.as_ref().map(|s| f64::from(s.size)).unwrap_or(f64::from(line.em));
            glyphs.push(GlyphGeom { word, letter, split: false, text: e.text.clone().unwrap_or_default(), em, rect: path_rect(e) });
        }
        let mut counts: HashMap<usize, usize> = HashMap::new();
        for g in &glyphs {
            *counts.entry(g.word).or_default() += 1;
        }
        for g in &mut glyphs {
            g.split = counts.get(&g.word).copied().unwrap_or(0) > 1;
        }
        let mut words: Vec<WordGeom> = Vec::new();
        for g in &glyphs {
            if let Some(w) = words.iter_mut().find(|w| w.word == g.word) {
                w.text.push_str(&g.text);
                w.rect[0] = w.rect[0].min(g.rect[0]);
                w.rect[1] = w.rect[1].min(g.rect[1]);
                w.rect[2] = w.rect[2].max(g.rect[0] + g.rect[2]) - w.rect[0];
                w.rect[3] = w.rect[3].max(g.rect[1] + g.rect[3]) - w.rect[1];
            } else {
                words.push(WordGeom {
                    word: g.word,
                    split: counts.get(&g.word).copied().unwrap_or(0) > 1,
                    text: g.text.clone(),
                    em: g.em,
                    rect: g.rect,
                });
            }
        }
        // Recompute the union after all glyphs are in (left/top may have moved).
        for w in &mut words {
            let mut r = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
            for g in glyphs.iter().filter(|g| g.word == w.word) {
                r[0] = r[0].min(g.rect[0]);
                r[1] = r[1].min(g.rect[1]);
                r[2] = r[2].max(g.rect[0] + g.rect[2]);
                r[3] = r[3].max(g.rect[1] + g.rect[3]);
            }
            w.rect = [r[0], r[1], r[2] - r[0], r[3] - r[1]];
        }
        lines.push(LineGeom { index: line.index, active: line.active, sung: line.sung, em: f64::from(line.em), rect, glyphs, words });
    }
    let box_of = |keys: &[&str]| -> Option<BoxGeom> {
        let e = elements.iter().find(|e| !e.exiting && e.key.as_deref().is_some_and(|k| keys.contains(&k)))?;
        let text = e.text.clone().or_else(|| {
            let prefix = format!("{}/", e.path);
            elements.iter().filter(|c| c.path.starts_with(&prefix)).find_map(|c| c.text.clone().filter(|t| !t.trim().is_empty()))
        })?;
        Some(BoxGeom { text, rect: path_rect(e) })
    };
    let msg = box_of(&["lyrics-empty", "lyrics-loading"]);
    let credit = box_of(&["lyrics-credit"]);
    Geometry { scroller, lines, msg, credit }
}

fn inject_event(stepper: &mut rune::tooling::HeadlessStepper<Ui>, e: &serde_json::Value, mode: &str) {
    let kind = e.get("kind").and_then(serde_json::Value::as_str).unwrap_or("");
    match kind {
        "wheel" => {
            let elements = stepper.runtime().elements();
            let Some(sc) = scroller_rect(&elements, mode) else { return };
            let (x, y) = ((sc[0] + sc[2] / 2.0) as f32, (sc[1] + sc[3] / 2.0) as f32);
            // The trace uses DOM deltaY (positive scrolls down). Rune accepts
            // the platform wheel displacement, with the opposite sign.
            stepper.runtime_mut().pointer_move(x, y);
            let dy = -num(e, "dy") as f32;
            let count = e.get("count").and_then(serde_json::Value::as_u64).unwrap_or(1);
            for _ in 0..count {
                stepper.runtime_mut().wheel_event(rune::WheelEvent::new(0.0, dy).at(x, y));
            }
        }
        "hover" => {
            if e.get("on").and_then(serde_json::Value::as_bool).unwrap_or(false) {
                let elements = stepper.runtime().elements();
                let Some(sc) = scroller_rect(&elements, mode) else { return };
                let rows = row_rects(&elements);
                let mut point = None;
                for idx in [3usize, 2, 1, 0] {
                    if let Some((r, _, _)) = rows.get(&idx) {
                        let cy = r[1] + r[3] / 2.0;
                        if cy > sc[1] + 4.0 && cy < sc[1] + sc[3] - 4.0 {
                            point = Some((r[0] + r[2] / 2.0, cy));
                            break;
                        }
                    }
                }
                if let Some((x, y)) = point {
                    stepper.runtime_mut().pointer_move(x as f32, y as f32);
                }
            } else {
                stepper.runtime_mut().pointer_move(5.0, 5.0);
            }
        }
        "follow" => {
            let elements = stepper.runtime().elements();
            let Some(b) = elements.iter().find(|e| !e.exiting && e.role == "button" && e.label.as_deref() == Some("Follow lyrics")) else {
                return;
            };
            let r = path_rect(b);
            let (x, y) = ((r[0] + r[2] / 2.0) as f32, (r[1] + r[3] / 2.0) as f32);
            stepper.runtime_mut().pointer_move(x, y);
            stepper.runtime_mut().pointer_down(x, y);
            stepper.runtime_mut().pointer_up(x, y);
        }
        _ => {}
    }
}

const INK: f64 = 20.0;
const GLOW_R: usize = 16;
const GLOW_THRESH: f64 = 1.5;
const SHADOW_THRESH: f64 = 1.5;

struct Ink {
    w: usize,
    h: usize,
    a: Vec<f64>,
    r: Vec<f64>,
    g: Vec<f64>,
    b: Vec<f64>,
}

fn lum_rgb(r: f64, g: f64, b: f64) -> f64 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn build_ink(frame: &rune::tooling::RgbaFrame, bg: &rune::tooling::RgbaFrame, scroller: [f64; 4]) -> Ink {
    let (fw, fh) = (frame.width as i32, frame.height as i32);
    // The compact scroller extends beyond both window edges. Keep its local origin
    // so the regions and the sampled pixels use the same coordinates.
    let x0 = scroller[0].round() as i32;
    let y0 = scroller[1].round() as i32;
    let w = scroller[2].round().max(1.0).min(f64::from(fw - x0)) as i32;
    let h = scroller[3].round().max(1.0).min(f64::from(fh - y0)) as i32;
    let (wu, hu) = (w.max(1) as usize, h.max(1) as usize);
    let n = wu * hu;
    let mut a = vec![0.0f64; n];
    let mut rr = vec![0.0f64; n];
    let mut gg = vec![0.0f64; n];
    let mut bb = vec![0.0f64; n];
    for y in 0..hu {
        for x in 0..wu {
            if !(0..fw).contains(&(x0 + x as i32)) || !(0..fh).contains(&(y0 + y as i32)) {
                continue;
            }
            let at = (((y0 + y as i32) as u32 * frame.width + (x0 + x as i32) as u32) * 4) as usize;
            let [pr, pg, pb, _] = frame.bytes[at..at + 4] else { continue };
            let [br, bgc, bbv, _] = bg.bytes[at..at + 4] else { continue };
            let (r, g, b) = (f64::from(pr), f64::from(pg), f64::from(pb));
            let (r0, g0, b0) = (f64::from(br), f64::from(bgc), f64::from(bbv));
            let l = lum_rgb(r, g, b);
            let l0 = lum_rgb(r0, g0, b0);
            let k = y * wu + x;
            let d = l - l0;
            a[k] = if d >= 0.0 { d * 255.0 / (255.0 - l0).max(8.0) } else { d * 255.0 / l0.max(8.0) };
            rr[k] = (r - r0) * 255.0 / (255.0 - r0).max(8.0);
            gg[k] = (g - g0) * 255.0 / (255.0 - g0).max(8.0);
            bb[k] = (b - b0) * 255.0 / (255.0 - b0).max(8.0);
        }
    }
    Ink { w: wu, h: hu, a, r: rr, g: gg, b: bb }
}

#[derive(Clone, Copy)]
struct Region {
    top: Option<i32>,
    bottom: Option<i32>,
    left: Option<i32>,
    right: Option<i32>,
    h: i32,
    cy: f64,
    cx: f64,
    peak: f64,
    sum: f64,
    ink: i32,
    r: f64,
    g: f64,
    b: f64,
    sharp: f64,
}

fn region(ink: &Ink, rx0: f64, ry0: f64, rx1: f64, ry1: f64, cluster: bool) -> Region {
    let (w, h) = (ink.w as i32, ink.h as i32);
    let x0 = rx0.floor().clamp(0.0, w as f64) as i32;
    let y0 = ry0.floor().clamp(0.0, h as f64) as i32;
    let x1 = rx1.ceil().clamp(0.0, w as f64) as i32;
    let y1 = ry1.ceil().clamp(0.0, h as f64) as i32;
    let (mut peak, mut sum, mut n_ink) = (0.0f64, 0.0f64, 0i32);
    let (mut sr, mut sg, mut sb) = (0.0f64, 0.0f64, 0.0f64);
    let wu = ink.w;
    for y in y0..y1 {
        for x in x0..x1 {
            let k = y as usize * wu + x as usize;
            let e = ink.a[k];
            if e > INK {
                peak = peak.max(e);
                sum += e;
                n_ink += 1;
                sr += ink.r[k] * e;
                sg += ink.g[k] * e;
                sb += ink.b[k] * e;
            }
        }
    }
    if peak <= 0.0 {
        return Region {
            top: None,
            bottom: None,
            left: None,
            right: None,
            h: 0,
            cy: 0.0,
            cx: 0.0,
            peak: 0.0,
            sum: 0.0,
            ink: 0,
            r: 0.0,
            g: 0.0,
            b: 0.0,
            sharp: 0.0,
        };
    }
    let gt = (peak * 0.5).max(30.0);
    let (mut gy0, mut gy1) = (y0, y1);
    if cluster {
        let mut row_max = Vec::with_capacity((y1 - y0).max(0) as usize);
        let mut peak_row = y0;
        for y in y0..y1 {
            let mut rm = 0.0f64;
            for x in x0..x1 {
                rm = rm.max(ink.a[y as usize * wu + x as usize]);
            }
            row_max.push(rm);
            if rm >= peak {
                peak_row = y;
            }
        }
        let mut runs: Vec<(i32, i32)> = Vec::new();
        for (i, rm) in row_max.iter().enumerate() {
            let i = i as i32;
            if *rm > gt {
                if let Some(last) = runs.last_mut()
                    && i - last.1 <= 3
                {
                    last.1 = i;
                } else {
                    runs.push((i, i));
                }
            }
        }
        let rel = peak_row - y0;
        let pick = runs.iter().find(|(a, b)| rel >= *a && rel <= *b).copied().or_else(|| runs.first().copied());
        if let Some((a, b)) = pick {
            gy0 = y0 + a;
            gy1 = y0 + b + 1;
        }
    }
    let (mut gx0, mut gx1, mut gy_min, mut gy_max) = (w, -1i32, h, -1i32);
    let (mut gsum, mut gcx, mut gcy) = (0.0f64, 0.0f64, 0.0f64);
    let mut max_grad = 0.0f64;
    let core_thr = (peak * 0.95).max(INK);
    let (mut csr, mut csg, mut csb, mut cw) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for y in y0..y1 {
        for x in x0..x1 {
            let k = y as usize * wu + x as usize;
            let e = ink.a[k];
            if e >= core_thr {
                csr += ink.r[k] * e;
                csg += ink.g[k] * e;
                csb += ink.b[k] * e;
                cw += e;
            }
            if e > gt && y >= gy0 && y < gy1 {
                gx0 = gx0.min(x);
                gx1 = gx1.max(x);
                gy_min = gy_min.min(y);
                gy_max = gy_max.max(y);
                gsum += e;
                gcx += f64::from(x) * e;
                gcy += f64::from(y) * e;
            }
            if y > y0 {
                let d = (e - ink.a[(y - 1) as usize * wu + x as usize]).abs();
                if d > max_grad {
                    max_grad = d;
                }
            }
        }
    }
    if gx1 < 0 {
        return Region {
            top: None,
            bottom: None,
            left: None,
            right: None,
            h: 0,
            cy: 0.0,
            cx: 0.0,
            peak,
            sum,
            ink: n_ink,
            r: 0.0,
            g: 0.0,
            b: 0.0,
            sharp: 0.0,
        };
    }
    let (cr, cg, cb) = if cw > 0.0 {
        (csr / cw, csg / cw, csb / cw)
    } else if n_ink > 0 {
        (sr / sum, sg / sum, sb / sum)
    } else {
        (0.0, 0.0, 0.0)
    };
    Region {
        top: Some(gy_min),
        bottom: Some(gy_max),
        left: Some(gx0),
        right: Some(gx1),
        h: gy_max - gy_min + 1,
        cy: gcy / gsum,
        cx: gcx / gsum,
        peak,
        sum,
        ink: n_ink,
        r: cr,
        g: cg,
        b: cb,
        sharp: if peak > 0.0 { max_grad / peak } else { 0.0 },
    }
}

fn r3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn region_json(m: &Region) -> serde_json::Value {
    serde_json::json!({
        "top": m.top, "bottom": m.bottom, "left": m.left, "right": m.right, "h": m.h,
        "cy": r3(m.cy), "cx": r3(m.cx), "peak": r3(m.peak), "sum": r3(m.sum), "ink": m.ink,
        "r": r3(m.r), "g": r3(m.g), "b": r3(m.b), "sharp": r3(m.sharp),
    })
}

fn word_fill(ink: &Ink, rect: [f64; 4], em: f64) -> (i32, i32, i32) {
    let (w, h) = (ink.w as i32, ink.h as i32);
    let x0 = (rect[0] - 0.12 * em).floor().clamp(0.0, w as f64) as i32;
    let x1 = (rect[0] + rect[2] + 0.12 * em).ceil().clamp(0.0, w as f64) as i32;
    let y0 = rect[1].round().clamp(0.0, h as f64) as i32;
    let y1 = (rect[1] + rect[3]).round().clamp(0.0, h as f64) as i32;
    let mut col = vec![0.0f64; (x1 - x0).max(0) as usize];
    let mut peak = 0.0f64;
    for y in y0..y1 {
        for x in x0..x1 {
            let e = ink.a[y as usize * ink.w + x as usize];
            let c = &mut col[(x - x0) as usize];
            if e > *c {
                *c = e;
            }
            if e > peak {
                peak = e;
            }
        }
    }
    if peak < 185.0 {
        return (-1, -1, 0);
    }
    let thr = 0.5 * (peak + 174.0);
    let (mut fl, mut fr) = (-1i32, -1i32);
    for (i, c) in col.iter().enumerate() {
        if *c >= thr {
            if fl < 0 {
                fl = x0 + i as i32;
            }
            fr = x0 + i as i32;
        }
    }
    (fl, fr, if fl >= 0 { fr - fl + 1 } else { 0 })
}

struct Profile {
    gl: Vec<f64>,
    gl_l: f64,
    gl_w: i32,
    sh: Vec<f64>,
    sh_l: f64,
    sh_w: i32,
}

fn profiles(ink: &Ink, rect: [f64; 4], m: &Region) -> Profile {
    let empty = Profile { gl: Vec::new(), gl_l: 0.0, gl_w: 0, sh: Vec::new(), sh_l: 0.0, sh_w: 0 };
    if m.top.is_none() {
        return empty;
    }
    let top = rect[1].round() as i32;
    let bottom = (rect[1] + rect[3]).round() as i32;
    let x0 = rect[0].round().clamp(0.0, ink.w as f64) as i32;
    let x1 = (rect[0] + rect[2]).round().clamp(0.0, ink.w as f64) as i32;
    if x1 <= x0 {
        return empty;
    }
    let mean = |y: i32, neg: bool| -> Option<f64> {
        if y < 0 || y >= ink.h as i32 {
            return None;
        }
        let mut s = 0.0;
        for x in x0..x1 {
            let v = ink.a[y as usize * ink.w + x as usize];
            s += if neg { (-v).max(0.0) } else { v.max(0.0) };
        }
        Some(s / f64::from(x1 - x0))
    };
    let side = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (None, None) => 0.0,
        (Some(v), None) | (None, Some(v)) => v,
        (Some(a), Some(b)) => a.min(b),
    };
    let mut gp = Vec::with_capacity(GLOW_R);
    let mut sp = Vec::with_capacity(GLOW_R);
    for d in 1..=GLOW_R {
        let (up, down) = (top - d as i32, bottom + d as i32);
        gp.push(side(mean(up, false), mean(down, false)));
        sp.push(side(mean(up, true), mean(down, true)));
    }
    let mut gw = 0;
    let mut sw = 0;
    for d in 0..GLOW_R {
        if gp[d] > GLOW_THRESH {
            gw = d as i32 + 1;
        }
        if sp[d] > SHADOW_THRESH {
            sw = d as i32 + 1;
        }
    }
    let pick = |p: &[f64]| -> Vec<f64> { [0usize, 1, 3, 7, 11, 15].iter().map(|&i| r3(p[i])).collect() };
    Profile {
        gl: pick(&gp),
        gl_l: r3(gp[..8].iter().sum::<f64>() / 8.0),
        gl_w: gw,
        sh: pick(&sp),
        sh_l: r3(sp[..8].iter().sum::<f64>() / 8.0),
        sh_w: sw,
    }
}

fn rect_json(r: [f64; 4]) -> serde_json::Value {
    serde_json::json!([r3(r[0]), r3(r[1]), r3(r[2]), r3(r[3])])
}

fn compute_frame(frame: &rune::tooling::RgbaFrame, bg: &rune::tooling::RgbaFrame, g: &Geometry) -> serde_json::Value {
    let sc = g.scroller;
    let x0 = sc[0].round();
    let y0 = sc[1].round();
    let ink = build_ink(frame, bg, sc);
    let local = |r: [f64; 4]| [r[0] - x0, r[1] - y0, r[2], r[3]];
    let (sw, sh) = (ink.w as f64, ink.h as f64);
    let visible = |r: [f64; 4]| r[1] + r[3] > -8.0 && r[1] < sh + 8.0;
    let mut out_lines = Vec::new();
    for line in &g.lines {
        let r = local(line.rect);
        if !visible(r) {
            continue;
        }
        let m = region(&ink, 0.0, r[1].round(), sw, (r[1] + r[3]).round(), false);
        out_lines.push(serde_json::json!({
            "i": line.index, "a": i32::from(line.active), "s": i32::from(line.sung),
            "r": rect_json(r), "em": r3(line.em), "m": region_json(&m),
        }));
    }
    let mut out_glyphs = Vec::new();
    let mut out_words = Vec::new();
    for line in &g.lines {
        if !(line.active || line.sung) {
            continue;
        }
        let lr = local(line.rect);
        if !visible(lr) {
            continue;
        }
        let mut glyph_regions: Vec<(usize, Region)> = Vec::new();
        for glyph in &line.glyphs {
            let r = local(glyph.rect);
            if !visible(r) {
                continue;
            }
            let m = region(&ink, r[0].round(), r[1].ceil(), (r[0] + r[2]).round(), (r[1] + r[3]).ceil(), false);
            glyph_regions.push((glyph.word, m));
            out_glyphs.push(serde_json::json!({
                "l": line.index, "w": glyph.word, "k": glyph.letter, "sp": i32::from(glyph.split),
                "t": glyph.text, "r": rect_json(r), "em": r3(glyph.em), "m": region_json(&m),
            }));
        }
        for word in &line.words {
            let mut rx = f64::INFINITY;
            let mut ry = f64::INFINITY;
            let mut rr = f64::NEG_INFINITY;
            let mut rb = f64::NEG_INFINITY;
            for glyph in line.glyphs.iter().filter(|g| g.word == word.word) {
                let r = local(glyph.rect);
                rx = rx.min(r[0]);
                ry = ry.min(r[1]);
                rr = rr.max(r[0] + r[2]);
                rb = rb.max(r[1] + r[3]);
            }
            let r = [rx, ry, rr - rx, rb - ry];
            if !visible(r) {
                continue;
            }
            let mut m = region(&ink, r[0].round() - 1.0, r[1].round(), (r[0] + r[2]).round() + 1.0, (r[1] + r[3]).round(), false);
            let regs: Vec<Region> =
                glyph_regions.iter().filter(|(wi, rm)| *wi == word.word && rm.top.is_some()).map(|(_, rm)| *rm).collect();
            if !regs.is_empty() {
                let mut top = i32::MAX;
                let mut bottom = i32::MIN;
                let mut left = i32::MAX;
                let mut right = i32::MIN;
                let (mut wsum, mut cy, mut cx) = (0.0f64, 0.0f64, 0.0f64);
                for rm in &regs {
                    top = top.min(rm.top.unwrap_or(top));
                    bottom = bottom.max(rm.bottom.unwrap_or(bottom));
                    left = left.min(rm.left.unwrap_or(left));
                    right = right.max(rm.right.unwrap_or(right));
                    let wt = rm.sum.max(1e-6);
                    wsum += wt;
                    cy += rm.cy * wt;
                    cx += rm.cx * wt;
                }
                if wsum > 0.0 {
                    m.top = Some(top);
                    m.bottom = Some(bottom);
                    m.left = Some(left);
                    m.right = Some(right);
                    m.h = bottom - top + 1;
                    m.cy = cy / wsum;
                    m.cx = cx / wsum;
                }
            }
            let (fl, fr, fw) = word_fill(&ink, r, word.em);
            let prof = profiles(&ink, r, &m);
            out_words.push(serde_json::json!({
                "l": line.index, "w": word.word, "sp": i32::from(word.split), "t": word.text,
                "r": rect_json(r), "em": r3(word.em), "m": region_json(&m),
                "fl": fl, "fr": fr, "fw": fw,
                "gl": prof.gl, "glL": prof.gl_l, "glW": prof.gl_w,
                "sh": prof.sh, "shL": prof.sh_l, "shW": prof.sh_w,
            }));
        }
    }
    let box_json = |b: &Option<BoxGeom>| -> serde_json::Value {
        match b {
            None => serde_json::Value::Null,
            Some(b) => {
                let r = local(b.rect);
                let m = region(&ink, r[0] - 2.0, r[1] - 2.0, r[0] + r[2] + 2.0, r[1] + r[3] + 2.0, false);
                serde_json::json!({ "t": b.text, "r": rect_json(r), "m": region_json(&m) })
            }
        }
    };
    serde_json::json!({
        "lines": out_lines, "glyphs": out_glyphs, "words": out_words,
        "msg": box_json(&g.msg), "credit": box_json(&g.credit),
    })
}

#[test]
#[ignore = "a frame-exact parity capture; run through the harness"]
fn capture_parity_case() {
    let trace_path = PathBuf::from(env("PARITY_TRACE").expect("PARITY_TRACE"));
    let out = PathBuf::from(env("PARITY_OUT").expect("PARITY_OUT"));
    let mode = env("PARITY_MODE").unwrap_or_else(|| "panel".into());
    let size_arg = env("PARITY_SIZE").unwrap_or_else(|| "1280x800".into());
    let mut parts = size_arg.split('x');
    let size = (parts.next().expect("w").parse::<f32>().expect("w"), parts.next().expect("h").parse::<f32>().expect("h"));
    let wanted: Option<Vec<usize>> =
        env("PARITY_FRAMES").filter(|s| s != "none" && s != "all").map(|s| s.split(',').filter_map(|v| v.parse().ok()).collect());
    let trace: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&trace_path).expect("trace")).expect("trace json");
    let tracks: Vec<Arc<TrackRef>> = trace["tracks"].as_array().expect("tracks").iter().map(track).collect();
    let frames = trace["frames"].as_array().expect("frames");
    let base = num(&trace, "baseWallMs");
    std::fs::create_dir_all(&out).expect("out dir");

    let backend = cadence_mock::MockBackend::new(Default::default());
    let vclock = backend.enable_virtual_clock();
    let mut ui = Ui::new(backend, cadence_ui::Storage::in_memory());
    install(&mut ui, std::env::temp_dir().join("cadence-parity-artwork"));
    let config = HeadlessStepperConfig::default().size(size.0, size.1).scale(1.0).fps(60.0).gpu_timestamps(false);
    let mut stepper = app().with_state(ui).headless_stepper(config).expect("a GPU");
    stepper.runtime_mut().window_focus(true);
    if trace.get("reduced").and_then(serde_json::Value::as_bool).unwrap_or(false) {
        stepper.runtime_mut().set_system_reduced_motion(true);
    }
    let f0 = &frames[0];
    let start_pos = num(&f0["clock"], "positionMs");
    let first = tracks[0].clone();
    let palette: Option<Vec<cadence_ui::color::Rgb>> = trace.get("palette").and_then(serde_json::Value::as_array).map(|p| {
        p.iter()
            .map(|c| {
                let a = c.as_array().expect("rgb");
                [
                    a[0].as_f64().unwrap_or(0.0).round().clamp(0.0, 255.0) as u8,
                    a[1].as_f64().unwrap_or(0.0).round().clamp(0.0, 255.0) as u8,
                    a[2].as_f64().unwrap_or(0.0).round().clamp(0.0, 255.0) as u8,
                ]
            })
            .collect()
    });
    let (palette, mode_owned) = (palette, mode.clone());
    stepper.update(|ui, _| {
        ui.prefs.moving_background = false;
        cadence_ambient::draw_whole(ui, true);
        if let Some(p) = palette {
            ui.set_palette(p);
        }
        ui.player.clock.position_ms = start_pos;
        ui.player.clock.at_ms = base;
        ui.player.clock.playing = false;
        ui.player.clock.duration_ms = first.duration_ms;
        ui.player.clock.seek_revision = 0;
        install_track(ui, PlaybackStatus::Playing, &first, base);
        if mode_owned == "now" {
            cadence_ui_lyrics::parity_place(ui);
            ui.set_now_playing_open(true);
        } else {
            ui.set_panel(Some(cadence_ui::PanelTab::Lyrics));
        }
    });
    let mut warm_steps = 0usize;
    for _ in 0..BG_WARMUP_FRAMES {
        stepper.step_frame().expect("frame");
        warm_steps += 1;
    }
    stepper.update(|ui, _| cadence_ui_lyrics::parity_hide(ui, true));
    stepper.step_frame().expect("frame");
    let bg_frame = stepper.read_rgba_buffer().expect("background frame");
    save_png(&out.join("bg.png"), &bg_frame);
    stepper.update(|ui, _| cadence_ui_lyrics::parity_hide(ui, false));
    stepper.step_frame().expect("frame");
    warm_steps += 2;
    stepper.update(|ui, _| cadence_ui_lyrics::parity_reset(ui));
    stepper.update(|ui, _| {
        ui.player.clock.position_ms = start_pos;
        ui.player.clock.at_ms = base;
        ui.player.clock.playing = false;
        ui.player.clock.duration_ms = first.duration_ms;
        ui.player.clock.seek_revision = 0;
        install_track(ui, PlaybackStatus::Playing, &first, base);
    });
    // Let the first track's lyric lookup (if it has none of its own) settle, as Electron's setup
    // does before its virtual clock starts.
    vclock.advance_to(0.0);
    stepper.step_frame().expect("frame");
    warm_steps += 1;
    vclock.advance_to(120.0);
    stepper.step_frame().expect("frame");
    warm_steps += 1;
    vclock.advance_to(0.0);
    for _ in 0..WARMUP_FRAMES {
        stepper.step_frame().expect("frame");
        warm_steps += 1;
    }
    let warm = warm_steps as f64;
    let wall_base = base - (warm / 60.0) * 1000.0;
    stepper.update(|ui, _| ui.wall_clock_base = Some(wall_base));
    let mut prev = (-1i64, PlaybackStatus::Stopped);
    let mut scroller: Option<[f64; 4]> = None;
    let mut all_metrics: Vec<serde_json::Value> = Vec::with_capacity(frames.len());
    for (i, f) in frames.iter().enumerate() {
        stepper.update(|ui, _| apply(ui, &trace, &tracks, f, &mut prev));
        for e in f["events"].as_array().map(Vec::as_slice).unwrap_or_default() {
            inject_event(&mut stepper, e, &mode);
        }
        vclock.advance_to(num(f, "relMs"));
        stepper.step_frame().expect("frame");
        let g = geometry(&stepper, &mode, size);
        if scroller.is_none() {
            scroller = Some(g.scroller);
        }
        let frame = stepper.read_rgba_buffer().expect("frame readback");
        let mut m = compute_frame(&frame, &bg_frame, &g);
        if let Some(p) = cadence_ui_lyrics::parity_position(&stepper.runtime().state, mode == "now") {
            m["p"] = serde_json::json!(p);
        }
        all_metrics.push(m);
        if wanted.as_ref().is_some_and(|w| w.contains(&i)) {
            save_png(&out.join(format!("f{i:04}.png")), &frame);
        }
    }
    let meta = serde_json::json!({
        "case": trace.get("name").and_then(serde_json::Value::as_str).unwrap_or(""),
        "mode": mode,
        "size": [size.0, size.1],
        "frames": frames.len(),
        "dt": 1000.0 / 60.0,
        "scroller": scroller,
    });
    std::fs::write(out.join("meta.json"), serde_json::to_string_pretty(&meta).expect("meta")).expect("write meta");
    let metrics = serde_json::json!({
        "case": trace.get("name").and_then(serde_json::Value::as_str).unwrap_or(""),
        "mode": mode,
        "size": [size.0, size.1],
        "dt": 1000.0 / 60.0,
        "scroller": scroller,
        "frames": all_metrics,
    });
    std::fs::write(out.join("metrics.json"), serde_json::to_string(&metrics).expect("metrics")).expect("write metrics");
}

#[test]
fn lyrics_parity_curves_match_electron() {
    // Full replay takes several minutes and requires Node and Python. The regular
    // smoke fixtures below remain available on Rust-only build hosts.
    if std::env::var_os("PARITY_MATRIX").is_some() {
        let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.agents/skills/verify-cadence-native/helpers/lyrics-parity/matrix_gate.py");
        let status = std::process::Command::new("python3")
            .arg(script)
            .arg("--replay")
            .arg(std::env::current_exe().expect("mock test binary"))
            .status()
            .expect("run matrix gate");
        assert!(status.success(), "full lyric matrix failed: {status}");
        return;
    }
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lyrics-parity");
    let Ok(entries) = std::fs::read_dir(&fixtures) else { return };
    let tmp = std::env::temp_dir().join(format!("cadence-parity-fixtures-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).expect("tmp");
    let mut checked = 0usize;
    for entry in entries {
        let path = entry.expect("fixture").path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let fixture: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).expect("fixture")).expect("fixture json");
        let case = fixture["case"].as_str().unwrap_or("").to_owned();
        let mode = fixture["mode"].as_str().unwrap_or("panel").to_owned();
        let size = fixture["size"]
            .as_array()
            .map(|a| format!("{}x{}", a[0].as_f64().unwrap_or(1280.0) as u32, a[1].as_f64().unwrap_or(800.0) as u32))
            .unwrap_or_else(|| "1280x800".into());
        let trace_path = tmp.join(format!("{case}-{mode}-{size}.trace.json"));
        let out_dir = tmp.join(format!("{case}-{mode}-{size}"));
        std::fs::write(&trace_path, serde_json::to_string(&fixture["trace"]).expect("trace")).expect("write trace");
        // SAFETY: this test is the only one driving the parity harness in this process.
        unsafe {
            std::env::set_var("PARITY_TRACE", &trace_path);
            std::env::set_var("PARITY_OUT", &out_dir);
            std::env::set_var("PARITY_MODE", &mode);
            std::env::set_var("PARITY_SIZE", &size);
            std::env::set_var("PARITY_FRAMES", "none");
        }
        capture_parity_case();
        let native: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(out_dir.join("metrics.json")).expect("metrics")).expect("metrics json");
        let curve = fixture["curve"].as_array().expect("curve");
        let nframes = native["frames"].as_array().expect("native frames");
        assert_eq!(curve.len(), nframes.len(), "{case}-{mode}-{size} frame count");
        let (mut max_line_cy, mut max_line_peak, mut max_word_cy, mut max_word_peak) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
        let (mut max_fill, mut max_glow, mut max_color) = (0.0f64, 0.0f64, 0.0f64);
        for (i, (ref_frame, native_frame)) in curve.iter().zip(nframes).enumerate() {
            let rb = ref_frame["lines"].as_array().expect("lines");
            let nb = native_frame["lines"].as_array().expect("lines");
            assert_eq!(rb.len(), nb.len(), "{case}-{mode}-{size} frame {i}: line count");
            for (r, n) in rb.iter().zip(nb) {
                assert_eq!(r["i"], n["i"], "{case}-{mode}-{size} frame {i}: line index");
                let (rm, nm) = (&r["m"], &n["m"]);
                let rp = rm["peak"].as_f64().unwrap_or(0.0);
                let np = nm["peak"].as_f64().unwrap_or(0.0);
                let cy = (rm["cy"].as_f64().unwrap_or(0.0) - nm["cy"].as_f64().unwrap_or(0.0)).abs();
                let peak = (rp - np).abs();
                max_line_peak = max_line_peak.max(peak);
                if rp >= 50.0 && np >= 50.0 {
                    max_line_cy = max_line_cy.max(cy);
                    assert!(cy <= 2.0, "{case}-{mode}-{size} frame {i}: line cy {cy:.2}px");
                }
                let active_line = r["s"].as_i64() == Some(1);
                let peak_limit = if active_line { 45.0 } else { 15.0 };
                assert!(peak <= peak_limit, "{case}-{mode}-{size} frame {i}: line peak {peak:.1}");
                if let (Some(rt), Some(nt)) = (rm["top"].as_i64(), nm["top"].as_i64()) {
                    assert!((rt - nt).abs() <= 3, "{case}-{mode}-{size} frame {i}: line top {rt} vs {nt}");
                }
            }
            let rw = ref_frame["words"].as_array().expect("words");
            let nw = native_frame["words"].as_array().expect("words");
            for w in rw {
                let (Some(l), Some(word)) = (w["l"].as_u64(), w["w"].as_u64()) else { continue };
                let Some(n) = nw.iter().find(|x| x["l"].as_u64() == Some(l) && x["w"].as_u64() == Some(word)) else { continue };
                let (wm, nm) = (&w["m"], &n["m"]);
                let wp = wm["peak"].as_f64().unwrap_or(0.0);
                let nwp = nm["peak"].as_f64().unwrap_or(0.0);
                let cy = (wm["cy"].as_f64().unwrap_or(0.0) - nm["cy"].as_f64().unwrap_or(0.0)).abs();
                let peak = (wp - nwp).abs();
                max_word_peak = max_word_peak.max(peak);
                if wp >= 50.0 && nwp >= 50.0 {
                    max_word_cy = max_word_cy.max(cy);
                    assert!(cy <= 7.0, "{case}-{mode}-{size} frame {i} word {l}/{word}: cy {cy:.2}px");
                }
                let mid_sweep = w["fr"].as_i64().is_some_and(|v| v >= 0) || n["fr"].as_i64().is_some_and(|v| v >= 0);
                let word_peak_limit = if mid_sweep { 65.0 } else { 20.0 };
                assert!(peak <= word_peak_limit, "{case}-{mode}-{size} frame {i} word {l}/{word}: peak {peak:.1}");
                if let (Some(rf), Some(nf)) = (w["fr"].as_i64(), n["fr"].as_i64())
                    && rf >= 0
                    && nf >= 0
                {
                    let d = (rf - nf).abs() as f64;
                    max_fill = max_fill.max(d);
                    // Phonetic syllable/silent-letter pacing intentionally places mid-word fill
                    // edges on the sung vowel rather than raw pixel width; verify the edge stays
                    // within the same word region rather than matching legacy pixel-width drift.
                    assert!(d <= 48.0, "{case}-{mode}-{size} frame {i} word {l}/{word}: fill {d}");
                }
                let glow = (w["glL"].as_f64().unwrap_or(0.0) - n["glL"].as_f64().unwrap_or(0.0)).abs();
                max_glow = max_glow.max(glow);
                assert!(glow <= 5.0, "{case}-{mode}-{size} frame {i} word {l}/{word}: glow {glow:.2}");
                let color = (wm["r"].as_f64().unwrap_or(0.0) - nm["r"].as_f64().unwrap_or(0.0)).abs();
                max_color = max_color.max(color);
                let color_limit = if mid_sweep { 65.0 } else { 25.0 };
                assert!(color <= color_limit, "{case}-{mode}-{size} frame {i} word {l}/{word}: red {color:.1}");
            }
        }
        eprintln!(
            "parity fixture {case}-{mode}-{size}: line cy {max_line_cy:.2} peak {max_line_peak:.1}, word cy {max_word_cy:.2} peak {max_word_peak:.1}, fill {max_fill:.0} glow {max_glow:.2} colour {max_color:.1}"
        );
        checked += 1;
    }
    assert!(checked > 0, "no parity fixtures found");
}
