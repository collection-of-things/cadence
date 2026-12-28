//! Pixels drawn off screen on the real GPU, checked against the Electron reference: the volume
//! bar's stretch, the window surface after a resize, the cover on its way into
//! Now Playing and back, and the shell slides. No window, no occlusion, no live-latch suppression.

use std::path::{Path, PathBuf};
use std::time::Duration;

use cadence_ui::Ui;
use cadence_ui_shell::Slots;
use rune::tooling::{HeadlessStepper, HeadlessStepperConfig, RgbaFrame};
use rune::{App, AppSpec, Color, Cx, El, el};

use crate::{app, install, scenes};

pub(crate) const SIZE: (f32, f32) = (1280.0, 800.0);
pub(crate) const FPS: f64 = 60.0;

fn out_dir(name: &str) -> PathBuf {
    let dir = std::env::var_os("CADENCE_PIXEL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join(format!("cadence-pixels-{}", std::process::id())))
        .join(name);
    std::fs::create_dir_all(&dir).expect("a pixel output directory");
    dir
}

// --- a small PNG writer (stored deflate blocks), so the crops are plain files to look at ---

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in bytes {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

pub(crate) fn png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((width as usize * 4 + 1) * height as usize);
    for y in 0..height as usize {
        raw.push(0);
        let start = y * width as usize * 4;
        raw.extend_from_slice(&rgba[start..start + width as usize * 4]);
    }
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let mut crc_in = kind.to_vec();
        crc_in.extend_from_slice(data);
        out.extend_from_slice(&crc32(&crc_in).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, block) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        let len = block.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(block);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

pub(crate) fn crop(frame: &RgbaFrame, x0: u32, y0: u32, w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in y0..y0 + h {
        let start = ((y * frame.width + x0) * 4) as usize;
        out.extend_from_slice(&frame.bytes[start..start + (w * 4) as usize]);
    }
    out
}

fn save_crop(dir: &Path, name: &str, frame: &RgbaFrame, rect: (u32, u32, u32, u32)) -> PathBuf {
    let (x, y, w, h) = rect;
    let w = w.min(frame.width.saturating_sub(x));
    let h = h.min(frame.height.saturating_sub(y));
    let path = dir.join(format!("{name}.png"));
    std::fs::write(&path, png(w, h, &crop(frame, x, y, w, h))).expect("a PNG crop");
    path
}

pub(crate) fn lum(frame: &RgbaFrame, x: i32, y: i32) -> f32 {
    if x < 0 || y < 0 || x >= frame.width as i32 || y >= frame.height as i32 {
        return 0.0;
    }
    let at = ((y as u32 * frame.width + x as u32) * 4) as usize;
    let [r, g, b, _] = frame.bytes[at..at + 4] else { return 0.0 };
    0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)
}

fn pixel_stepper(size: (f32, f32)) -> HeadlessStepper<cadence_ui::Ui> {
    let mut ui = cadence_ui::Ui::new(cadence_mock::MockBackend::new(Default::default()), cadence_ui::Storage::in_memory());
    install(&mut ui, std::env::temp_dir().join("cadence-pixel-artwork"));
    let config = HeadlessStepperConfig::default().size(size.0, size.1).scale(1.0).fps(FPS).gpu_timestamps(false);
    let mut stepper = app().with_state(ui).headless_stepper(config).expect("a GPU");
    stepper.runtime_mut().window_focus(true);
    stepper
}

fn rect_of(stepper: &HeadlessStepper<cadence_ui::Ui>, key: &str) -> Option<[f32; 4]> {
    stepper.runtime().elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect)
}

fn settle(stepper: &mut HeadlessStepper<cadence_ui::Ui>, frames: usize) {
    for _ in 0..frames {
        stepper.step_frame().expect("a frame");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The bar's lit extent and height measured from the rendered pixels: the glass behind the rail
/// is sampled on both sides at the bar's centre row, and above and below at a column inside the
/// bar, so the track and fill are measured against what is actually drawn behind them.
struct BarPixels {
    left: f32,
    right: f32,
    height: f32,
    fill_right: Option<f32>,
}

fn measure_bar(frame: &RgbaFrame, rail_left: f32, rail_w: f32, center_y: i32) -> BarPixels {
    let y = center_y;
    let lx = rail_left.round() as i32;
    let rw = rail_w.round() as i32;
    // Both ends of the rail and the stretch stay inside the player bar's glass: the speaker icon
    // ends 12 px before the rail and the right controls start 18 px after it.
    let left_bg_x = lx - 12;
    let right_bg_x = lx + rw + 12;
    let bg_l = lum(frame, left_bg_x, y);
    let bg_r = lum(frame, right_bg_x, y);
    let bg_at = |x: i32| bg_l + (bg_r - bg_l) * ((x - left_bg_x) as f32 / (right_bg_x - left_bg_x) as f32);
    // The bar's track (white 0.2) is about +45 over the glass; the fill (white 0.82..1) is +190.
    // A threshold a little above the antialiasing noise finds the bar's drawn ends.
    let threshold = 12.0;
    let mut left = None;
    let mut right = None;
    for x in left_bg_x..=right_bg_x {
        let excess = lum(frame, x, y) - bg_at(x);
        if excess > threshold {
            left.get_or_insert(x as f32);
            right = Some(x as f32);
        }
    }
    let (left, right) = match (left, right) {
        (Some(l), Some(r)) => (l, r),
        _ => panic!("no bar drawn at y={y} between x={lx} and {}", lx + rw),
    };
    // Vertical extent at a column well inside the bar, using the glass above and below the bar
    // at the same column (the glass is a smooth vertical gradient).
    let col = lx + 20;
    let above = lum(frame, col, y - 10);
    let below = lum(frame, col, y + 10);
    let bg_y = |row: i32| above + (below - above) * ((row - (y - 10)) as f32 / 20.0);
    let center = lum(frame, col, y);
    let peak = (center - bg_y(y)).max(1.0);
    let mut height = 0.0;
    for row in (y - 9)..=(y + 9) {
        let cov = ((lum(frame, col, row) - bg_y(row)) / peak).clamp(0.0, 1.0);
        height += cov;
    }
    // The fill is the near-white part: find the rightmost column whose centre-row luminance is
    // well above the track's (the track sits ~0.2 white over the glass, the fill ~0.82..1.0).
    let track_peak = (0.2_f32 * (255.0 - bg_l)).max(1.0);
    let fill_right = (lx..=(lx + rw + 14)).rfind(|&x| lum(frame, x, y) - bg_at(x) > track_peak * 2.2).map(|x| x as f32 + 1.0);
    BarPixels { left, right: right + 1.0, height, fill_right }
}

/// The bar's drawn height at one pixel column, from the coverage of its track/fill over the glass.
fn bar_height_at(frame: &RgbaFrame, x: i32, center_y: i32) -> f32 {
    let above = lum(frame, x, center_y - 10);
    let below = lum(frame, x, center_y + 10);
    let bg_y = |row: i32| above + (below - above) * ((row - (center_y - 10)) as f32 / 20.0);
    let peak = (lum(frame, x, center_y) - bg_y(center_y)).max(1.0);
    ((center_y - 9)..=(center_y + 9)).map(|row| ((lum(frame, x, row) - bg_y(row)) / peak).clamp(0.0, 1.0)).sum()
}

/// Bright text pixels above the rail: the volume readout only exists while held or keyboard-shown.
fn tip_pixels(frame: &RgbaFrame, rail_left: f32, rail_w: f32, center_y: i32) -> usize {
    let lx = rail_left.round() as i32;
    let rw = rail_w.round() as i32;
    let mut count = 0;
    for y in center_y - 36..center_y - 11 {
        for x in (lx - 32)..=(lx + rw + 40) {
            if lum(frame, x, y) > 140.0 {
                count += 1;
            }
        }
    }
    count
}

fn observe(stepper: &mut HeadlessStepper<cadence_ui::Ui>, dir: &Path, name: &str, left: f32, width: f32, cy: i32) -> (BarPixels, usize) {
    let frame = stepper.read_rgba_buffer().expect("a readback");
    save_crop(dir, &format!("native-{name}"), &frame, (990, 690, 190, 70));
    let bars = measure_bar(&frame, left, width, cy);
    let tip = tip_pixels(&frame, left, width, cy);
    let tree = rect_of(stepper, "vol-bar").unwrap_or([0.0; 4]);
    println!(
        "{name:16} px left={:.2} right={:.2} w={:.2} h={:.2} fill_right={:?} tip_px={tip} | tree {:?}",
        bars.left,
        bars.right,
        bars.right - bars.left,
        bars.height,
        bars.fill_right,
        tree
    );
    (bars, tip)
}

fn close(what: &str, actual: f32, expected: f32, tolerance: f32) {
    assert!((actual - expected).abs() <= tolerance, "{what}: drawn {actual:.2}, expected {expected:.2} ± {tolerance}");
}

#[test]
fn volume_bar_pixels_match_the_react_states() {
    let dir = out_dir("volume");
    let mut stepper = pixel_stepper(SIZE);
    // The other styles have the same slider with a shorter rail.
    stepper.update(|ui, _| ui.prefs.player_style = cadence_ui::prefs::PlayerStyle::Classic);
    stepper.update(|ui, _| scenes::SCENES.iter().find(|(name, _)| *name == "album").expect("album").1(ui));
    stepper.update(|ui, tx| ui.toggle_play(tx, true));
    stepper.update(|ui, _| ui.set_volume(0.5));
    settle(&mut stepper, 90);
    let vol = rect_of(&stepper, "docked-volume").expect("docked-volume");
    let (left, top, width, _height) = (vol[0], vol[1], vol[2], vol[3]);
    let cy = (top + 12.0).round() as i32;
    let cx = left + width / 2.0;
    // Electron's rail is at 1030; the player stands 4 points further from the stage's side here.
    assert!((left - 1026.0).abs() < 0.5 && (width - 104.0).abs() < 0.5, "the rail is Electron's: {vol:?}");
    let hover_h = 8.0;
    let held_h = 12.0;
    let half = left + width * 0.5;
    let small = left + width * (60.0 / 104.0);

    // Rest: 6 px track, fill at 50%, no readout.
    let (bar, tip) = observe(&mut stepper, &dir, "0-rest", left, width, cy);
    close("rest left", bar.left, left, 1.0);
    close("rest width", bar.right - bar.left, 104.0, 1.2);
    close("rest height", bar.height, 6.0, 0.5);
    close("rest fill", bar.fill_right.unwrap_or(0.0), half, 1.5);
    assert_eq!(tip, 0, "the readout is hidden at rest");

    // Hover: 8 px, still no readout.
    stepper.runtime_mut().pointer_move(cx, cy as f32);
    settle(&mut stepper, 24);
    let (bar, tip) = observe(&mut stepper, &dir, "1-hover", left, width, cy);
    close("hover left", bar.left, left, 1.0);
    close("hover width", bar.right - bar.left, 104.0, 1.2);
    close("hover height", bar.height, hover_h, 0.5);
    close("hover fill", bar.fill_right.unwrap_or(0.0), half, 1.5);
    assert_eq!(tip, 0, "the readout stays hidden on hover");

    // Press: 12 px, readout visible, fill at 50%.
    stepper.runtime_mut().pointer_down(cx, cy as f32);
    settle(&mut stepper, 24);
    let (bar, tip) = observe(&mut stepper, &dir, "2-down", left, width, cy);
    close("down left", bar.left, left, 1.0);
    close("down width", bar.right - bar.left, 104.0, 1.2);
    close("down height", bar.height, held_h, 0.5);
    close("down fill", bar.fill_right.unwrap_or(0.0), half, 1.5);
    assert!(tip > 20, "the readout is drawn while held: {tip} bright pixels");

    // A small 8 px drag: the fill follows the pointer 1:1, still 12 px held.
    stepper.runtime_mut().pointer_move(cx + 8.0, cy as f32);
    settle(&mut stepper, 3);
    let (bar, tip) = observe(&mut stepper, &dir, "3-small-drag", left, width, cy);
    close("small width", bar.right - bar.left, 104.0, 1.2);
    close("small height", bar.height, held_h, 0.5);
    close("small fill", bar.fill_right.unwrap_or(0.0), small, 1.5);
    assert!(tip > 20, "the readout is drawn during the drag: {tip}");

    // Past the far end (x=1250 as in the Electron run): the bar stretches right past the track
    // end and squashes vertically; the fill covers the stretched bar and the readout rides it.
    stepper.runtime_mut().pointer_move(left + 220.0, cy as f32);
    settle(&mut stepper, 3);
    let (bar, tip) = observe(&mut stepper, &dir, "4-far-overdrag", left, width, cy);
    close("far left", bar.left, left, 1.0);
    close("far right", bar.right, left + 104.0 + 8.645, 1.2);
    close("far width", bar.right - bar.left, 112.645, 1.5);
    close("far height", bar.height, 10.0, 0.6);
    close("far fill end", bar.fill_right.unwrap_or(0.0), bar.right, 1.0);
    assert!(tip > 20, "the readout rides the far stretched end: {tip}");
    let frame = stepper.read_rgba_buffer().expect("a frame");
    let far_body = bar_height_at(&frame, bar.right as i32 - 8, cy);
    let far_cap = bar_height_at(&frame, bar.right as i32 - 1, cy);
    assert!(far_body > bar.height * 0.85, "the far stretched body keeps its height: {far_body:.2} of {}", bar.height);
    assert!(far_cap < far_body * 0.65, "the far stretched cap rounds off instead of squaring: {far_cap:.2} vs body {far_body:.2}");

    // Past the near end (x=1000): the left end stretches ~6 px left, the right end stays put,
    // the bar squashes vertically, the quiet-end fill stays hidden and the readout shows 0.
    stepper.runtime_mut().pointer_move(left - 30.0, cy as f32);
    settle(&mut stepper, 3);
    let (bar, tip) = observe(&mut stepper, &dir, "5-near-overdrag", left, width, cy);
    close("near left", bar.left, left - 6.226, 1.2);
    close("near right", bar.right, left + 104.0, 1.0);
    close("near width", bar.right - bar.left, 110.226, 1.5);
    close("near height", bar.height, 10.0, 0.6);
    assert!(bar.fill_right.is_none(), "the quiet-end fill is not drawn: {:?}", bar.fill_right);
    assert!(tip > 5, "the readout rides the near stretched end: {tip}");
    let frame = stepper.read_rgba_buffer().expect("a frame");
    let near_body = bar_height_at(&frame, bar.left as i32 + 8, cy);
    let near_cap = bar_height_at(&frame, bar.left as i32, cy);
    assert!(near_body > bar.height * 0.85, "the near stretched body keeps its height: {near_body:.2} of {}", bar.height);
    assert!(near_cap < near_body * 0.65, "the near stretched cap rounds off instead of squaring: {near_cap:.2} vs body {near_body:.2}");

    // Back inside the rail at the small-drag position (x=1090 as in the Electron run): 12 px
    // held again, fill at 58%.
    stepper.runtime_mut().pointer_move(cx + 8.0, cy as f32);
    settle(&mut stepper, 3);
    let (bar, tip) = observe(&mut stepper, &dir, "6-back", left, width, cy);
    close("back width", bar.right - bar.left, 104.0, 1.2);
    close("back height", bar.height, held_h, 0.5);
    close("back fill", bar.fill_right.unwrap_or(0.0), small, 1.5);
    assert!(tip > 20, "the readout is still drawn before release: {tip}");

    // Release: settles home on the spring, hover height, fill stays at 58%, readout hidden.
    stepper.runtime_mut().pointer_up(cx + 8.0, cy as f32);
    settle(&mut stepper, 40);
    let (bar, tip) = observe(&mut stepper, &dir, "7-release", left, width, cy);
    close("release left", bar.left, left, 1.0);
    close("release width", bar.right - bar.left, 104.0, 1.2);
    close("release height", bar.height, hover_h, 0.5);
    close("release fill", bar.fill_right.unwrap_or(0.0), small, 1.5);
    assert_eq!(tip, 0, "release hides the readout");
}

fn pixel_rgb(frame: &RgbaFrame, x: i32, y: i32) -> [u8; 3] {
    let at = ((y as u32 * frame.width + x as u32) * 4) as usize;
    [frame.bytes[at], frame.bytes[at + 1], frame.bytes[at + 2]]
}

fn assert_rgb(what: &str, got: [u8; 3], want: [u8; 3], tolerance: i32) {
    for c in 0..3 {
        assert!((i32::from(got[c]) - i32::from(want[c])).abs() <= tolerance, "{what}: drawn {got:?}, expected {want:?} ± {tolerance}");
    }
}

/// The sidebar and the gaps around the page are one black, in every room and at every size.
#[test]
fn every_room_is_the_same_black_in_pixels() {
    let dir = out_dir("black");
    let mut stepper = pixel_stepper(SIZE);
    settle(&mut stepper, 30);
    for (room, size) in
        [(cadence_ui::Room::Ember, SIZE), (cadence_ui::Room::Stereo, (820.0, 640.0)), (cadence_ui::Room::Grove, (1280.0, 800.0))]
    {
        stepper.resize(size, 1.0).expect("resize");
        stepper.update(|ui, tx| ui.choose_room(room, tx));
        settle(&mut stepper, 40);
        let frame = stepper.read_rgba_buffer().expect("a frame");
        save_crop(&dir, room.name(), &frame, (0, 0, size.0 as u32, size.1 as u32));
        let (right, middle) = (size.0 as i32 - 4, size.1 as i32 / 2);
        for (what, x, y) in [
            ("window edge", 2, middle),
            ("sidebar", 30, size.1 as i32 - 60),
            ("gap over the page", 300, 3),
            ("gap beside it", right, middle),
        ] {
            assert_rgb(&format!("{what} in {}", room.name()), pixel_rgb(&frame, x, y), [5, 5, 6], 1);
        }
    }
}

/// The song's cover, wherever it is: in the docked bar, in Now Playing, or on its way.
fn song_cover(stepper: &HeadlessStepper<Ui>) -> [f32; 4] {
    let flight = stepper.state().player.queue.current().map(|item| cadence_ui_player::cover_flight(&item.queue_id)).expect("a song");
    let elements = stepper.runtime().elements();
    let cover =
        elements.iter().find(|e| e.key.as_deref() == Some(&*flight)).or_else(|| elements.iter().find(|e| e.path.contains("art-cover/")));
    cover.expect("the cover is on screen").rect
}

/// Press the control keyed `key`, and follow the cover for `frames`. It may not jump on its way.
fn press_and_follow(stepper: &mut HeadlessStepper<Ui>, key: &str, frames: usize) -> [f32; 4] {
    let mut last = song_cover(stepper);
    // `Runtime::click` would finish what is moving first.
    let [x, y, w, h] = rect_of(stepper, key).unwrap_or_else(|| panic!("no {key}"));
    let runtime = stepper.runtime_mut();
    runtime.pointer_move(x + w / 2.0, y + h / 2.0);
    runtime.pointer_down(x + w / 2.0, y + h / 2.0);
    runtime.pointer_up(x + w / 2.0, y + h / 2.0);
    for frame in 0..frames {
        stepper.step_frame().expect("frame");
        let now = song_cover(stepper);
        let step = (0..4).map(|i| (now[i] - last[i]).abs()).fold(0.0, f32::max);
        assert!(step < 90.0, "{key}, frame {frame}: the cover jumps from {last:?} to {now:?}");
        last = now;
    }
    last
}

/// The cover flies from the docked bar into Now Playing, from style to style and back, and every
/// one of these can be changed for another halfway. Keys do the same without the flight.
#[test]
fn the_cover_travels_without_a_jump_even_when_sent_elsewhere_halfway() {
    const LANDED: usize = 70;
    for size in [(1280.0, 800.0), (820.0, 640.0)] {
        let mut stepper = pixel_stepper(size);
        stepper.update(|ui, tx| ui.toggle_play(tx, true));
        settle(&mut stepper, 60);
        let docked = song_cover(&stepper);
        let near = |a: [f32; 4], b: [f32; 4], what: &str| {
            assert!((0..4).all(|i| (a[i] - b[i]).abs() < 1.5), "{size:?} {what}: {a:?} instead of {b:?}");
        };

        // The cover and the words of every player style, at every width.
        let into =
            stepper.runtime().elements().into_iter().filter_map(|e| e.key).find(|key| key.starts_with("docked-open-")).expect("a way in");
        let gallery = press_and_follow(&mut stepper, &into, LANDED);
        assert!(gallery[2] > docked[2] * 3.0, "{size:?}: a large cover in the first style: {gallery:?}");
        stepper.runtime_mut().click("npf-style");
        settle(&mut stepper, 30);
        let verse = press_and_follow(&mut stepper, "npf-style-verse", LANDED);
        let deck = press_and_follow(&mut stepper, "npf-style-deck", LANDED);
        assert!(verse[2] < 60.0 && deck[2] > 80.0, "{size:?}: {verse:?} {deck:?}");
        near(press_and_follow(&mut stepper, "npf-style-gallery", LANDED), gallery, "back in the first style");
        for (style, frames) in [("npf-style-verse", 7), ("npf-style-deck", 9), ("npf-style-gallery", 5), ("npf-style-verse", 12)] {
            press_and_follow(&mut stepper, style, frames);
        }
        near(press_and_follow(&mut stepper, "npf-style-gallery", LANDED), gallery, "after changes halfway");

        let press = |stepper: &mut HeadlessStepper<Ui>, key: rune::Key| {
            stepper.runtime_mut().key(rune::KeyEvent { key, mods: Default::default() });
            stepper.step_frame().expect("frame");
        };
        press(&mut stepper, rune::Key::Escape);
        settle(&mut stepper, 30);
        near(press_and_follow(&mut stepper, "npf-back", LANDED), docked, "back in the bar");
        press_and_follow(&mut stepper, &into, 8);
        near(press_and_follow(&mut stepper, "npf-back", LANDED), docked, "back in the bar from halfway");
        press_and_follow(&mut stepper, &into, LANDED);
        press(&mut stepper, rune::Key::Text("v".into()));
        near(song_cover(&stepper), verse, "V lands at once");
        press(&mut stepper, rune::Key::Escape);
        near(song_cover(&stepper), docked, "Escape lands at once");
    }
}

fn blue_page(_ui: &Ui, _cx: &mut Cx<Ui>) -> El {
    el().key("pixel-page").w_full().h_full().fill(Color::srgb_u8(0, 0, 255))
}

fn green_panel(_ui: &Ui, _cx: &mut Cx<Ui>) -> El {
    el().key("pixel-panel").w_full().h_full().fill(Color::srgb_u8(0, 255, 0))
}

fn empty_view(_ui: &Ui, _cx: &mut Cx<Ui>) -> El {
    el().key("pixel-empty").size(0.0, 0.0)
}

fn ambient_stub(_ui: &Ui, _cx: &mut Cx<Ui>) -> El {
    el().key("pixel-ambient").w_full().h_full().fill(Color::srgb_u8(10, 10, 10))
}

fn npf_stub(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let player = cadence_ui_player::pill(ui, cx.window_width() - 36.0);
    el().key("pixel-npf").w_full().h_full().fill(Color::srgb_u8(20, 20, 20)).child(player.absolute(18.0, 400.0))
}

fn slide_stepper(size: (f32, f32)) -> HeadlessStepper<Ui> {
    let mut ui = Ui::new(cadence_mock::MockBackend::new(Default::default()), cadence_ui::Storage::in_memory());
    cadence_widgets::art::install(&mut ui, std::env::temp_dir().join("cadence-pixel-slide-art"));
    cadence_ambient::install(&mut ui);
    cadence_ui_player::install(&mut ui);
    cadence_ui_shell::install(
        &mut ui,
        Slots {
            page: blue_page,
            title: empty_view,
            search: empty_view,
            player_bar: cadence_ui_player::player_bar,
            lyrics_panel: green_panel,
            queue_panel: green_panel,
            now_playing: npf_stub,
            ambient: ambient_stub,
        },
    );
    let spec = AppSpec {
        fonts: cadence_ui::tokens::FONTS,
        families: cadence_ui::tokens::FAMILIES,
        setup: Some(Ui::setup),
        poll: Some(Ui::poll),
        on_key: Some(Ui::on_key),
        ..AppSpec::without_init("Cadence pixel slide", size, cadence_ui_shell::view)
    };
    let app = App::new(spec)
        .standard_menus()
        .on_key_capture(cadence_ui_shell::space_capture)
        .on_key_up_capture(cadence_ui_shell::space_capture_up);
    let config = HeadlessStepperConfig::default().size(size.0, size.1).scale(1.0).fps(FPS).gpu_timestamps(false);
    let mut stepper = app.with_state(ui).headless_stepper(config).expect("a GPU");
    stepper.runtime_mut().window_focus(true);
    settle(&mut stepper, 8);
    stepper
}

fn count_px(frame: &RgbaFrame, x0: u32, x1: u32, y0: u32, y1: u32, test: impl Fn([u8; 3]) -> bool) -> usize {
    let mut count = 0;
    for y in y0..y1.min(frame.height) {
        for x in x0..x1.min(frame.width) {
            if test(pixel_rgb(frame, x as i32, y as i32)) {
                count += 1;
            }
        }
    }
    count
}

fn is_blue([r, g, b]: [u8; 3]) -> bool {
    b > 150 && r < 90 && g < 90
}
fn is_green([r, g, b]: [u8; 3]) -> bool {
    g > 150 && r < 90 && b < 90
}
fn is_near_white([r, g, b]: [u8; 3]) -> bool {
    r > 150 && g > 150 && b > 150
}

/// The slides at wide and narrow sizes: the page stays clipped to the stage, the player bar never
/// paints over the side panel, and the panel is drawn where it belongs. Mid-slide frames are
/// saved as PNGs.
#[test]
fn slide_frames_keep_content_inside_the_stage_in_pixels() {
    let dir = out_dir("slides");
    for size in [(1280.0, 800.0), (820.0, 640.0)] {
        let tag = format!("{}x{}", size.0 as u32, size.1 as u32);
        let mut stepper = slide_stepper(size);
        let stage = |stepper: &HeadlessStepper<Ui>| rect_of(stepper, "stage").expect("stage");
        let (ww, _) = size;
        let wide = cadence_ui::metrics::docks_panel(ww);
        let rail = cadence_ui::metrics::rail_w(ww);
        let panel_left = if wide { ww - rail } else { ww - cadence_ui::metrics::GAP - rail };

        // --- sidebar close and open: the blue page never appears over the sidebar ---
        for (label, _close) in [("close", true), ("open", false)] {
            stepper.update(|ui, _| ui.toggle_sidebar());
            let mut lefts = Vec::new();
            let mut checked = 0;
            for i in 0..24 {
                stepper.step_frame().expect("frame");
                let st = stage(&stepper);
                if matches!(i, 1 | 4 | 7 | 10) {
                    let frame = stepper.read_rgba_buffer().expect("a frame");
                    let crop = (0, (st[1] + 220.0).max(0.0) as u32, 480, 560);
                    save_crop(&dir, &format!("sidebar-{label}-{tag}-frame-{i:02}"), &frame, crop);
                    let edge = (st[0] - 2.0).max(0.0) as u32;
                    assert_eq!(
                        count_px(&frame, 0, edge, 60, 700, is_blue),
                        0,
                        "sidebar {label} {tag} frame {i}: the page paints over the sidebar (stage left {})",
                        st[0]
                    );
                    let inside = count_px(
                        &frame,
                        (st[0] + 20.0) as u32,
                        (st[0] + 220.0).min(st[0] + st[2]).max(st[0] + 21.0) as u32,
                        100,
                        400,
                        is_blue,
                    );
                    assert!(inside > 500, "sidebar {label} {tag} frame {i}: the page is drawn inside the stage: {inside} blue pixels");
                    lefts.push(st[0]);
                    checked += 1;
                }
            }
            assert!(checked == 4);
            let distinct: std::collections::BTreeSet<u32> = lefts.iter().map(|x| (x * 2.0).round() as u32).collect();
            assert!(distinct.len() >= 4, "sidebar {label} {tag}: the stage's left edge moves: {lefts:?}");
        }

        // --- panel open and close ---
        for (label, open) in [("open", true), ("close", false)] {
            stepper.update(|ui, _| ui.set_panel(if open { Some(cadence_ui::PanelTab::Queue) } else { None }));
            let mut rights = Vec::new();
            for i in 0..30 {
                stepper.step_frame().expect("frame");
                let st = stage(&stepper);
                if matches!(i, 1 | 4 | 7 | 10) {
                    let frame = stepper.read_rgba_buffer().expect("a frame");
                    let crop = if wide { (800, 250, 480, 550) } else { (500, 40, 320, 560) };
                    save_crop(&dir, &format!("panel-{label}-{tag}-frame-{i:02}"), &frame, crop);
                    if wide {
                        // Docked panel: beyond the stage's moving right edge, neither the page
                        // nor the player bar's controls may paint into the revealed panel.
                        let revealed = ((st[0] + st[2]).max(panel_left) + 2.0) as u32;
                        assert_eq!(
                            count_px(&frame, revealed, ww as u32, 700, 780, is_near_white),
                            0,
                            "panel {label} {tag} frame {i}: the player bar paints over the panel (stage right {})",
                            st[0] + st[2]
                        );
                        assert_eq!(
                            count_px(&frame, revealed, ww as u32, 100, 680, is_blue),
                            0,
                            "panel {label} {tag} frame {i}: the page paints over the panel (stage right {})",
                            st[0] + st[2]
                        );
                    } else {
                        // Floating panel: the player bar stays inside the stage at its row.
                        let left = (st[0] - 2.0).max(0.0) as u32;
                        let right = (st[0] + st[2] + 2.0).min(ww) as u32;
                        assert_eq!(
                            count_px(&frame, 0, left, 700, 780, is_near_white),
                            0,
                            "panel {label} {tag} frame {i}: the player bar paints left of the stage"
                        );
                        assert_eq!(
                            count_px(&frame, right, ww as u32, 700, 780, is_near_white),
                            0,
                            "panel {label} {tag} frame {i}: the player bar paints right of the stage"
                        );
                    }
                    rights.push(st[0] + st[2]);
                }
            }
            let frame = stepper.read_rgba_buffer().expect("a frame");
            if open {
                if wide {
                    let green = count_px(&frame, panel_left as u32 + 12, ww as u32 - 12, 100, 680, is_green);
                    assert!(green > 2000, "panel open {tag}: the panel is drawn in its column: {green} green pixels");
                    assert_eq!(
                        count_px(&frame, panel_left as u32 + 2, ww as u32, 700, 780, is_near_white),
                        0,
                        "panel open {tag} rest: the bar stays out of the panel"
                    );
                } else {
                    let [x, y, w, h] = rect_of(&stepper, "side-panel-body").expect("the panel");
                    let (x0, x1, y0, y1) = ((x + 2.0) as u32, (x + w - 2.0) as u32, (y + 2.0) as u32, (y + h - 24.0) as u32);
                    let green = count_px(&frame, x0, x1, y0, y1, is_green);
                    let blue = count_px(&frame, x0, x1, y0, y1, is_blue);
                    assert!(green > 2000, "panel open {tag}: the floating panel covers the page: {green} green pixels");
                    assert_eq!(blue, 0, "panel open {tag}: the page does not show through the floating panel: {blue} blue pixels");
                }
                let distinct: std::collections::BTreeSet<u32> = rights.iter().map(|x| (x * 2.0).round() as u32).collect();
                if wide {
                    assert!(distinct.len() >= 4, "panel open {tag}: the stage's right edge moves: {rights:?}");
                }
            } else {
                // Closed: the panel region shows the stage again at the wide size.
                if wide {
                    let st = stage(&stepper);
                    assert!((st[0] + st[2] - (ww - 8.0)).abs() < 1.0, "panel close {tag}: the stage is back to the right edge: {st:?}");
                }
            }
        }
    }
}

fn word_track() -> std::sync::Arc<cadence_protocol::TrackRef> {
    use cadence_protocol::{ArtistRef, Availability, ProviderId, RouteId, TrackRef, TrackSource};
    std::sync::Arc::new(TrackRef {
        id: "sing-words".into(),
        route: RouteId::AppleMusickit,
        provider: ProviderId::Apple,
        title: "Signal".into(),
        artists: vec![ArtistRef { name: "Someone".into(), provider_id: None }],
        album: Some("Waves".into()),
        duration_ms: 200_000.0,
        track_number: None,
        disc_number: None,
        year: None,
        genre: None,
        artwork: None,
        source: TrackSource::Provider { provider_item_id: "sing-words".into(), uri: None, catalog_id: None },
        replay_gain_db: None,
        lyrics: None,
        lyrics_offset_ms: None,
        availability: Availability::Available,
        availability_detail: None,
    })
}

fn lyric_stepper(size: (f32, f32)) -> HeadlessStepper<Ui> {
    let mut stepper = pixel_stepper(size);
    stepper.update(|ui, _| ui.play_tracks(&[word_track()], 0, None));
    for _ in 0..160 {
        stepper.step_frame().expect("frame");
        std::thread::sleep(Duration::from_millis(4));
    }
    stepper
}

/// Render word-timed lyrics at fixed moments and save full frames for the Electron comparison.
#[test]
#[ignore = "a visual capture helper; asserts are added by the parity test"]
fn capture_sung_lyrics() {
    let dir = out_dir("sung");
    for (mode, positions) in
        [("panel", [1000.0, 1500.0, 2500.0, 3300.0, 3990.0, 4300.0]), ("now", [1000.0, 1500.0, 2500.0, 3300.0, 3990.0, 4300.0])]
    {
        let mut stepper = lyric_stepper(SIZE);
        if mode == "panel" {
            stepper.update(|ui, _| ui.set_panel(Some(cadence_ui::PanelTab::Lyrics)));
        } else {
            stepper.update(|ui, _| ui.set_now_playing_open(true));
        }
        for _ in 0..90 {
            stepper.step_frame().expect("frame");
            std::thread::sleep(Duration::from_millis(4));
        }
        stepper.update(|ui, tx| ui.toggle_play(tx, true));
        for _ in 0..20 {
            stepper.step_frame().expect("frame");
            std::thread::sleep(Duration::from_millis(4));
        }
        for position in positions {
            stepper.update(|ui, _| ui.seek(position));
            for _ in 0..21 {
                stepper.step_frame().expect("frame");
            }
            let frame = stepper.read_rgba_buffer().expect("a frame");
            save_crop(&dir, &format!("native-{mode}-{}", position as u32), &frame, (0, 0, SIZE.0 as u32, SIZE.1 as u32));
        }
    }
}

const LINES_LRC: &str = "\
[00:01.00]<00:01.00>First <00:01.50>line <00:02.00>forever <00:03.50>
[00:04.00]<00:04.00>Second <00:04.40>line <00:04.80>shines <00:05.50>
[00:06.00]<00:06.00>Third <00:06.40>line <00:06.80>now <00:07.50>
[00:08.00]<00:08.00>Fourth <00:08.40>line <00:08.80>sings <00:09.50>
[00:10.00]<00:10.00>Fifth <00:10.40>line <00:10.80>stays <00:11.50>
[00:12.00]<00:12.00>Sixth <00:12.40>line <00:12.80>last <00:13.50>
[00:14.00]<00:14.00>Seventh <00:14.40>line <00:14.80>ends <00:15.50>";

fn lrc_track(id: &str, lyrics: &str) -> std::sync::Arc<cadence_protocol::TrackRef> {
    use cadence_protocol::{ArtistRef, Availability, ProviderId, RouteId, TrackRef, TrackSource};
    std::sync::Arc::new(TrackRef {
        id: id.into(),
        route: RouteId::AppleMusickit,
        provider: ProviderId::Apple,
        title: "Lines".into(),
        artists: vec![ArtistRef { name: "Someone".into(), provider_id: None }],
        album: Some("Waves".into()),
        duration_ms: 200_000.0,
        track_number: None,
        disc_number: None,
        year: None,
        genre: None,
        artwork: None,
        source: TrackSource::Provider { provider_item_id: id.into(), uri: None, catalog_id: None },
        replay_gain_db: None,
        lyrics: Some(lyrics.into()),
        lyrics_offset_ms: None,
        availability: Availability::Available,
        availability_detail: None,
    })
}

#[test]
#[ignore = "a visual capture helper"]
fn capture_sung_custom() {
    let dir = out_dir("custom");
    for (mode, positions) in [("panel", [2500.0, 2800.0, 3200.0, 8500.0, 12500.0]), ("now", [2500.0, 2800.0, 3200.0, 8500.0, 12500.0])] {
        let mut stepper = pixel_stepper(SIZE);
        stepper.update(|ui, _| ui.play_tracks(&[lrc_track("custom", LINES_LRC)], 0, None));
        for _ in 0..160 {
            stepper.step_frame().expect("frame");
            std::thread::sleep(Duration::from_millis(4));
        }
        if mode == "panel" {
            stepper.update(|ui, _| ui.set_panel(Some(cadence_ui::PanelTab::Lyrics)));
        } else {
            stepper.update(|ui, _| ui.set_now_playing_open(true));
        }
        for _ in 0..90 {
            stepper.step_frame().expect("frame");
            std::thread::sleep(Duration::from_millis(4));
        }
        stepper.update(|ui, tx| ui.toggle_play(tx, true));
        for _ in 0..20 {
            stepper.step_frame().expect("frame");
            std::thread::sleep(Duration::from_millis(4));
        }
        for position in positions {
            stepper.update(|ui, _| ui.seek(position));
            for _ in 0..66 {
                stepper.step_frame().expect("frame");
            }
            let frame = stepper.read_rgba_buffer().expect("a frame");
            save_crop(&dir, &format!("native-lines-{mode}-{}", position as u32), &frame, (0, 0, SIZE.0 as u32, SIZE.1 as u32));
        }
    }
}

fn lum_at(frame: &RgbaFrame, x: u32, y: u32) -> f32 {
    if x >= frame.width || y >= frame.height {
        return 0.0;
    }
    let at = ((y * frame.width + x) * 4) as usize;
    let [r, g, b, _] = frame.bytes[at..at + 4] else { return 0.0 };
    0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)
}

fn lyric_bbox(frame: &RgbaFrame, x0: u32, x1: u32, y0: u32, y1: u32, threshold: f32) -> (u32, u32, u32, u32) {
    let (mut lx, mut rx, mut ty, mut by) = (u32::MAX, 0, u32::MAX, 0);
    for y in y0..y1.min(frame.height) {
        for x in x0..x1.min(frame.width) {
            if lum_at(frame, x, y) > threshold {
                lx = lx.min(x);
                rx = rx.max(x);
                ty = ty.min(y);
                by = by.max(y);
            }
        }
    }
    assert!(lx != u32::MAX, "no lyric pixels in {x0}..{x1} x {y0}..{y1}");
    (lx, rx, ty, by)
}

fn mean_region_lum(frame: &RgbaFrame, x0: u32, x1: u32, y0: u32, y1: u32, threshold: f32) -> f32 {
    let (mut sum, mut count) = (0.0f32, 0usize);
    for y in y0..y1.min(frame.height) {
        for x in x0..x1.min(frame.width) {
            let l = lum_at(frame, x, y);
            if l > threshold {
                sum += l;
                count += 1;
            }
        }
    }
    if count == 0 { 0.0 } else { sum / count as f32 }
}

fn edge_gradient_p95(frame: &RgbaFrame, x0: u32, x1: u32, y0: u32, y1: u32) -> f32 {
    let mut grads = Vec::new();
    for y in y0..y1.min(frame.height) {
        for x in x0.max(1)..(x1.min(frame.width - 1)) {
            grads.push((lum_at(frame, x + 1, y) - lum_at(frame, x - 1, y)).abs());
        }
    }
    grads.sort_by(f32::total_cmp);
    grads[grads.len() * 95 / 100]
}

fn paused_lyric_frame(stepper: &mut HeadlessStepper<Ui>, position: f64, frames: usize) -> RgbaFrame {
    stepper.update(|ui, _| ui.seek(position));
    for _ in 0..frames {
        stepper.step_frame().expect("frame");
    }
    stepper.read_rgba_buffer().expect("a frame")
}

/// Word-synced lyrics as drawn: the fill sweeps, the light lifts and glows, and Now Playing's
/// neighbours blur and recede, matching the Electron reference pixels.
#[test]
fn sung_word_lyrics_match_the_electron_reference_pixels() {
    let dir = out_dir("sung-word");
    // Side panel: the first line is active; at 2500 the fill is still crossing "wire", at 3300
    // the word is fully sung.
    let mut stepper = lyric_stepper(SIZE);
    stepper.update(|ui, _| ui.set_panel(Some(cadence_ui::PanelTab::Lyrics)));
    for _ in 0..90 {
        stepper.step_frame().expect("frame");
        std::thread::sleep(Duration::from_millis(4));
    }
    stepper.update(|ui, tx| ui.toggle_play(tx, true));
    for _ in 0..20 {
        stepper.step_frame().expect("frame");
        std::thread::sleep(Duration::from_millis(4));
    }
    let panel_2500 = paused_lyric_frame(&mut stepper, 2500.0, 66);
    save_crop(&dir, "panel-2500", &panel_2500, (1020, 290, 260, 80));
    let (x0, x1, y0, y1) = lyric_bbox(&panel_2500, 1030, 1265, 300, 350, 70.0);
    assert!((x0..=x0 + 1).contains(&1037) && x1.abs_diff(1196) <= 1, "the line's drawn extent matches: {x0}..{x1}");
    assert!(y0.abs_diff(317) <= 2 && y1.abs_diff(338) <= 2, "the line sits where Electron draws it: {y0}..{y1}");
    let width = x1 - x0;
    // Compare stroke interiors. Fractional glyph phases change how many
    // partially covered edge pixels clear the bounding-box threshold.
    let stroke = 170.0;
    let left = mean_region_lum(&panel_2500, x0, x0 + width / 2, y0, y1 + 1, stroke);
    let right = mean_region_lum(&panel_2500, x0 + width * 3 / 4, x1 + 1, y0, y1 + 1, stroke);
    assert!(left > 225.0 && right < left - 8.0, "the fill has not reached the end of \"wire\": left {left}, right {right}");
    let panel_3300 = paused_lyric_frame(&mut stepper, 3300.0, 66);
    save_crop(&dir, "panel-3300", &panel_3300, (1020, 290, 260, 80));
    let (x0, x1, y0, y1) = lyric_bbox(&panel_3300, 1030, 1265, 300, 350, 70.0);
    let width = x1 - x0;
    let left = mean_region_lum(&panel_3300, x0, x0 + width / 2, y0, y1 + 1, stroke);
    let right = mean_region_lum(&panel_3300, x0 + width * 3 / 4, x1 + 1, y0, y1 + 1, stroke);
    assert!(right > 225.0 && (right - left).abs() < 4.0, "the whole word is lit: left {left}, right {right}");
    // The active line's light stays subtle: the halo above the line is present but faint.
    let bg = lum_at(&panel_3300, 1265, 330);
    let halo = (310..316)
        .flat_map(|y| (1140..1200).map(move |x| (x, y)))
        .map(|(x, y)| (lum_at(&panel_3300, x, y) - bg).max(0.0))
        .fold(0.0f32, f32::max);
    assert!((3.0..=18.0).contains(&halo), "the glow is visible and restrained: {halo}");

    // Now Playing: at 4300 the first line is past and eased home while the second is sung.
    stepper.update(|ui, _| {
        cadence_ui_lyrics::parity_place(ui);
        // A dark field, so that only letters are bright.
        ui.set_cover_colors(cadence_ui::color::CoverColors {
            hues: vec![[18, 18, 22]],
            tones: Some([[0.12, 0.0, 0.0, 0.5]; 6]),
            light: None,
        });
        ui.set_now_playing_open(true);
    });
    for _ in 0..90 {
        stepper.step_frame().expect("frame");
        std::thread::sleep(Duration::from_millis(4));
    }
    let now_4300 = paused_lyric_frame(&mut stepper, 4300.0, 66);
    save_crop(&dir, "now-4300", &now_4300, (650, 170, 360, 160));
    let past_grad = edge_gradient_p95(&now_4300, 675, 945, 180, 218);
    let active_grad = edge_gradient_p95(&now_4300, 675, 970, 246, 280);
    assert!(past_grad < active_grad * 0.85, "the past line is out of focus: past {past_grad}, active {active_grad}");
    let past_mean = mean_region_lum(&now_4300, 675, 945, 180, 218, 60.0);
    let active_mean = mean_region_lum(&now_4300, 675, 970, 246, 280, 60.0);
    assert!(past_mean < active_mean - 20.0, "the past line recedes: past {past_mean}, active {active_mean}");
    // The backing vocal sits below the lead, smaller and dimmer.
    let backing = lyric_bbox(&now_4300, 675, 800, 290, 316, 60.0);
    assert!(backing.3 - backing.2 <= 20, "the backing vocal is smaller than the lead: {backing:?}");

    // More lines: past/d2/d3 blur, the neighbours stay sharp.
    let mut stepper = pixel_stepper(SIZE);
    stepper.update(|ui, _| ui.play_tracks(&[lrc_track("custom", LINES_LRC)], 0, None));
    for _ in 0..160 {
        stepper.step_frame().expect("frame");
        std::thread::sleep(Duration::from_millis(4));
    }
    stepper.update(|ui, _| {
        cadence_ui_lyrics::parity_place(ui);
        ui.set_now_playing_open(true);
    });
    for _ in 0..90 {
        stepper.step_frame().expect("frame");
        std::thread::sleep(Duration::from_millis(4));
    }
    stepper.update(|ui, tx| ui.toggle_play(tx, true));
    for _ in 0..20 {
        stepper.step_frame().expect("frame");
        std::thread::sleep(Duration::from_millis(4));
    }
    let lines_8500 = paused_lyric_frame(&mut stepper, 8500.0, 66);
    save_crop(&dir, "lines-8500", &lines_8500, (650, 40, 360, 470));
    let past = edge_gradient_p95(&lines_8500, 675, 945, 130, 160);
    let p1 = edge_gradient_p95(&lines_8500, 675, 945, 196, 226);
    let d1 = edge_gradient_p95(&lines_8500, 675, 945, 330, 367);
    let d2 = edge_gradient_p95(&lines_8500, 675, 945, 395, 426);
    let d3 = edge_gradient_p95(&lines_8500, 675, 945, 461, 492);
    assert!(p1 > past * 1.5, "a past line blurs: past {past}, p1 {p1}");
    assert!(d1 > d2 && d2 > d3, "depth of field increases with distance: d1 {d1}, d2 {d2}, d3 {d3}");
    assert!(d2 < p1 * 1.1, "the next line stays sharp: p1 {p1}, d2 {d2}");
}

#[test]
#[ignore = "a visual capture helper"]
fn capture_line_change_frames() {
    let dir = out_dir("linechange");
    let mut stepper = pixel_stepper(SIZE);
    stepper.update(|ui, _| ui.play_tracks(&[lrc_track("custom", LINES_LRC)], 0, None));
    for _ in 0..160 {
        stepper.step_frame().expect("frame");
        std::thread::sleep(Duration::from_millis(4));
    }
    stepper.update(|ui, _| ui.set_now_playing_open(true));
    for _ in 0..90 {
        stepper.step_frame().expect("frame");
        std::thread::sleep(Duration::from_millis(4));
    }
    stepper.update(|ui, _| ui.seek(7_700.0));
    let targets = [8030.0, 8260.0, 8470.0, 8690.0, 8910.0];
    let mut next = 0usize;
    for _ in 0..400 {
        if next >= targets.len() {
            break;
        }
        std::thread::sleep(Duration::from_millis(12));
        stepper.step_frame().expect("frame");
        let pos = stepper.runtime().state.player.clock.now();
        if pos >= targets[next] {
            let frame = stepper.read_rgba_buffer().expect("a frame");
            save_crop(&dir, &format!("native-linechange-{}", targets[next] as u32), &frame, (0, 0, SIZE.0 as u32, SIZE.1 as u32));
            println!("captured {} at {pos:.0}", targets[next]);
            next += 1;
        }
    }
    assert_eq!(next, targets.len(), "all line-change frames were captured");
}

/// The pixels per point of a film: `SCALE=2` for a sharp one.
pub(crate) fn film_scale() -> f32 {
    std::env::var("SCALE").map_or(1.0, |scale| scale.parse().expect("a number"))
}

/// ffmpeg writing the frames given to it to a silent movie, without filling the disk with raw images.
pub(crate) fn movie(path: std::ffi::OsString) -> std::process::Child {
    let (w, h) = (SIZE.0 * film_scale(), SIZE.1 * film_scale());
    let raw = format!("-v error -y -f rawvideo -pixel_format rgba -video_size {w}x{h} -framerate 60 -i -");
    let mp4 = "-an -vcodec libx264 -crf 16 -preset veryfast -pix_fmt yuv420p -movflags +faststart";
    std::process::Command::new("ffmpeg")
        .args(raw.split(' ').chain(mp4.split(' ')))
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .expect("ffmpeg")
}

pub(crate) fn film(movie: &mut std::process::Child, player: &mut HeadlessStepper<Ui>) {
    use std::io::Write;
    let frame = player.read_rgba_buffer().unwrap();
    movie.stdin.as_mut().unwrap().write_all(&frame.bytes).unwrap();
}

pub(crate) fn finish(mut movie: std::process::Child) {
    drop(movie.stdin.take());
    assert!(movie.wait().unwrap().success());
}

/// Clicks the first element with `key` and moves the pointer out of the way again.
fn click(player: &mut HeadlessStepper<Ui>, key: &str) {
    let [x, y, w, h] = rect_of(player, key).unwrap_or_else(|| panic!("missing {key}"));
    let (x, y) = (x + w * 0.5, y + h * 0.5);
    let rt = player.runtime_mut();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.pointer_move(50.0, 30.0);
}

/// Something the player rarely has to show, over the song it has.
fn awkward(ui: &mut Ui, state: &str) {
    use cadence_protocol::{PlaybackError, PlaybackStatus, RemoteActiveOutput, RemoteOutputReport, RouteId, TrackRef};
    let player = &mut ui.player;
    player.snapshot = player.local_snapshot.clone();
    player.remote.active_output = None;
    let Some(item) = player.snapshot.current.clone() else { return };
    let mut song = |change: &dyn Fn(&mut TrackRef)| {
        let mut track = (*item.track).clone();
        change(&mut track);
        player.snapshot.duration_ms = track.duration_ms;
        player.snapshot.current = Some(cadence_protocol::QueueItem { track: track.into(), ..item.clone() });
    };
    match state {
        "loading" => player.snapshot.status = PlaybackStatus::Loading,
        "error" => {
            player.snapshot.status = PlaybackStatus::Error;
            player.snapshot.last_error = Some(PlaybackError {
                route: RouteId::Local,
                queue_id: item.queue_id.clone(),
                message: "This file could not be played.".into(),
                retriable: true,
                code: None,
            });
        }
        "phone" => {
            let report =
                RemoteOutputReport { queue_id: item.queue_id.clone(), playing: true, position_ms: 60_000.0, duration_ms: 0.0, volume: 0.3 };
            player.remote.active_output =
                Some(RemoteActiveOutput { report, device_id: "d".into(), device_name: "Somebody's telephone".into(), reported_at_ms: 0.0 });
        }
        "long" => song(&|track| {
            track.title = "The Dead Flag Blues, Part Two of a Symphony in Several Movements (Remastered 2024)".into();
            track.artists[0].name = "Godspeed You! Black Emperor and the Orchestra of the Northern Plains".into();
        }),
        "hours" => song(&|track| track.duration_ms = 7_523_000.0),
        "rtl" => song(&|track| {
            track.title = "\u{0623}\u{0646}\u{062a} \u{0639}\u{0645}\u{0631}\u{064a}".into();
            track.artists[0].name = "\u{0623}\u{0645} \u{0643}\u{0644}\u{062b}\u{0648}\u{0645}".into();
        }),
        "nothing" => player.snapshot.current = None,
        _ => panic!("no state {state}"),
    }
}

/// Films any journey: `JOURNEY="<scene> <frame>:<key> … <last frame>"` clicks each key at its frame,
/// from two seconds after the scene is opened. `keys` as a key prints the ones on the page.
/// `hover=<key>` only rests the pointer there, `drag=<key>` holds it and goes right until `drop`, `right=<key>` asks for its menu, and `wheel=<points>`
/// scrolls that much in every frame from then on. `state=<name>` puts the player in one of [`awkward`], `state=toast`
/// and `state=zoom` show what those do.
/// `CADENCE_MOCK_PROFILE` starts from the choices in its cadence-ui.json, and
/// `CADENCE_MOCK` picks other canned data.
#[test]
#[ignore = "a visual capture helper; set JOURNEY and SIDEGLOW_MOVIE"]
fn film_a_journey() {
    let journey = std::env::var("JOURNEY").expect("JOURNEY");
    let mut words = journey.split_whitespace();
    let scene = words.next().expect("a scene");
    let steps: Vec<_> = words.map(|w| w.split_once(':').unwrap_or((w, ""))).map(|(i, key)| (i.parse().unwrap(), key)).collect();
    let storage = std::env::var_os("CADENCE_MOCK_PROFILE")
        .map_or_else(cadence_ui::Storage::in_memory, |dir| cadence_ui::Storage::in_dir(std::path::Path::new(&dir)));
    let asked = std::env::var_os("CADENCE_MOCK").is_some();
    let mock = if asked { cadence_mock::MockBackend::from_env() } else { cadence_mock::MockBackend::from_query_value(Some("demo")) };
    let mut ui = Ui::new(mock, storage);
    install(&mut ui, std::env::temp_dir().join("cadence-pixel-artwork"));
    let config = HeadlessStepperConfig::default().size(SIZE.0, SIZE.1).scale(film_scale()).fps(FPS).gpu_timestamps(false);
    let mut player = app().with_state(ui).headless_stepper(config).unwrap();
    player.runtime_mut().window_focus(true);
    player.runtime_mut().set_system_reduced_motion(std::env::var_os("REDUCED").is_some());
    let open = crate::scenes::SCENES.iter().find(|(name, _)| *name == scene).expect("a scene").1;
    player.update(|ui, _| open(ui));
    settle(&mut player, 120);
    let mut movie = std::env::var_os("SIDEGLOW_MOVIE").map(movie);
    let (mut wheel, mut drag) = (0.0, None::<[f32; 2]>);
    for i in 0..=steps.iter().map(|(i, _)| *i).max().unwrap_or(0) {
        for (_, key) in steps.iter().filter(|(at, key)| *at == i && !key.is_empty()) {
            if *key == "keys" {
                let keys: Vec<_> = player.runtime().elements().into_iter().filter_map(|e| e.key).collect();
                println!("{i}: {}", keys.join(" "));
            } else if let Some([x, y]) = drag.take_if(|_| *key == "drop") {
                player.runtime_mut().pointer_up(x, y);
            } else if let Some(points) = key.strip_prefix("wheel=") {
                wheel = points.parse().expect("wheel=points");
            } else if let Some(state) = key.strip_prefix("state=") {
                match state {
                    "toast" => player.update(|ui, tx| {
                        ui.toast(tx, cadence_protocol::RouteId::Local, "This file could not be played.", true);
                        ui.toast(tx, cadence_protocol::RouteId::Local, "Added to Late Night Rotation", false);
                    }),
                    "zoom" => {
                        let mods = rune::Mods { cmd: true, ..Default::default() };
                        player.runtime_mut().key(rune::KeyEvent { key: rune::Key::Command('='), mods });
                    }
                    state => player.update(|ui, _| awkward(ui, state)),
                }
            } else if let Some((how, key)) = key.split_once('=') {
                let [x, y, w, h] = rect_of(&player, key).unwrap_or_else(|| panic!("missing {key}"));
                let rt = player.runtime_mut();
                rt.pointer_move(x + w * 0.5, y + h * 0.5);
                match how {
                    "hover" => {}
                    "drag" => {
                        rt.pointer_down(x + w * 0.5, y + h * 0.5);
                        drag = Some([x + w * 0.5, y + h * 0.5]);
                    }
                    "right" => {
                        rt.secondary_down(x + w * 0.5, y + h * 0.5);
                        rt.secondary_up(x + w * 0.5, y + h * 0.5);
                    }
                    _ => panic!("no step {how}"),
                }
            } else {
                click(&mut player, key);
            }
        }
        if let Some(at) = &mut drag {
            at[0] += 8.0;
            player.runtime_mut().pointer_move(at[0], at[1]);
        }
        if wheel != 0.0 {
            player.runtime_mut().wheel(700.0, 400.0, wheel);
        }
        settle(&mut player, 1);
        if let Some(movie) = movie.as_mut() {
            film(movie, &mut player);
        }
    }
    if let Some(movie) = movie {
        finish(movie);
    }
}

/// A pointer journey at a fixed frame rate. Set SIDEGLOW_MOVIE to an mp4 path to
/// keep the frames as a silent movie.
#[test]
fn first_listen_and_cover_flights() {
    let mut ui = Ui::new(cadence_mock::MockBackend::from_query_value(Some("demo")), cadence_ui::Storage::in_memory());
    install(&mut ui, std::env::temp_dir().join("cadence-pixel-artwork"));
    ui.wall_clock_base = Some(0.0);
    ui.show_welcome();
    let config = HeadlessStepperConfig::default().size(SIZE.0, SIZE.1).scale(film_scale()).fps(FPS).gpu_timestamps(false);
    let mut player = app().with_state(ui).headless_stepper(config).unwrap();
    player.runtime_mut().window_focus(true);
    let mut movie = std::env::var_os("SIDEGLOW_MOVIE").map(movie);
    let mut disc = Vec::new();
    let mut slide = Vec::new();
    let mut song = Vec::new();
    for i in 0..576 {
        match i {
            90 => click(&mut player, "welcome-start"),
            143 => click(&mut player, "welcome-local"),
            188 => click(&mut player, "room-Stereo"),
            218 => click(&mut player, "room-Grove"),
            248 => click(&mut player, "room-Ember"),
            284 => click(&mut player, "welcome-finish"),
            326 => click(&mut player, "spin-play"),
            359 | 410 => click(&mut player, "spin-cover"),
            397 | 416 => click(&mut player, "topbar-back"),
            457 => click(&mut player, "side-row-songs"),
            509 => {
                let key = player
                    .runtime()
                    .elements()
                    .into_iter()
                    .filter_map(|e| e.key)
                    .filter(|k| k.starts_with("track-") && k.ends_with("-play"))
                    .nth(3)
                    .expect("four songs");
                click(&mut player, &key);
            }
            _ => {}
        }
        player.step_frame().unwrap();
        if (321..356).contains(&i) {
            disc.push(rect_of(&player, "vinyl").expect("record on Home")[0]);
        }
        if (359..397).contains(&i) || (410..440).contains(&i) {
            let art = player.runtime().elements().into_iter().find(|e| {
                (e.path.contains("/album-art/") || e.path.contains("/spin-cover/"))
                    && e.key.as_deref().is_some_and(|k| k.starts_with("art-"))
            });
            if let Some(el) = art {
                slide.push((i, el.rect[0]));
            }
        }
        if (505..557).contains(&i)
            && let Some(art) =
                player.runtime().elements().into_iter().find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("docked-art-")))
        {
            song.push((i, art.rect[1]));
        }
        if let Some(movie) = movie.as_mut() {
            film(movie, &mut player);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    if let Some(movie) = movie {
        finish(movie);
    }
    assert!(disc.last().unwrap() - disc[0] > 12.0, "play draws out the record: {disc:?}");
    assert!(disc.windows(2).filter(|w| w[1] > w[0] + 0.2).count() >= 3, "the record moves over several frames");
    assert!(slide.windows(2).all(|w| w[1].0 != w[0].0 + 1 || (w[0].1 - w[1].1).abs() < 100.0), "cover jumped: {slide:?}");
    assert!(slide.iter().filter(|(i, x)| *i < 397 && *x > 280.0 && *x < 845.0).count() >= 3, "a sleeve crosses the stage");
    assert!(slide.iter().filter(|(i, x)| *i >= 416 && *x < 845.0).count() >= 2, "Back takes the sleeve from where it was");
    assert!(
        song.iter().filter(|(i, y)| *i >= 509 && *y > 400.0 && *y < 695.0).count() >= 2,
        "the song reaches the bar over several frames"
    );
}

/// The first drawn sidebar is usable while the label separates. The same click
/// under Reduce Motion must land on the same page with no travel.
#[test]
fn first_frame_accepts_navigation() {
    let dir = out_dir("startup");
    for reduced in [false, true] {
        let mut player = pixel_stepper(SIZE);
        player.runtime_mut().set_system_reduced_motion(reduced);
        let mut x = Vec::new();
        for frame in 0..12 {
            player.step_frame().unwrap();
            if !reduced && frame < 8 {
                save_crop(&dir, &format!("mark-{frame}"), &player.read_rgba_buffer().unwrap(), (8, 40, 153, 46));
            }
            x.push(
                player
                    .runtime()
                    .elements()
                    .into_iter()
                    .find(|el| el.path.contains("side-brand/") && el.key.as_deref() == Some("pressing-2"))
                    .unwrap()
                    .rect[0],
            );
            if frame == 0 {
                let [x, y, w, h] = rect_of(&player, "side-row-songs").expect("Songs on first paint");
                let p = player.runtime_mut();
                p.pointer_move(x + w / 2., y + h / 2.);
                p.pointer_down(x + w / 2., y + h / 2.);
                p.pointer_up(x + w / 2., y + h / 2.);
            }
            if frame == 1 {
                assert!(rect_of(&player, "lib").is_some(), "a first-frame click did not open Songs");
            }
        }
        if reduced {
            assert!(x.iter().all(|v| (*v - x[0]).abs() < 0.1), "unexpected motion: {x:?}");
        } else {
            assert!(x[7] - x[0] > 3.0 && (x[11] - x[7]).abs() < 0.1, "the label should open and settle: {x:?}");
        }
    }
}
