//! The interface looks the same whether a frame is drawn whole or from its kept parts.

use rune::tooling::{HeadlessStepper, HeadlessStepperConfig};

use crate::{app, install, scenes};

/// Levels of 255 that a kept colour may be off by, since each layer of it is rounded once more on its way.
const ROUNDING: u8 = 4;

/// The rows with the playhead and its clock, which go on between the two pictures.
const PLAYHEAD: std::ops::Range<usize> = 704..724;
/// Pixels that a word being sung may change in the same time.
const SUNG: usize = 60;

/// The place of a pixel, and its colour in both pictures.
type Difference = ((usize, usize), [u8; 4], [u8; 4]);

fn playing(scene: &str) -> HeadlessStepper<cadence_ui::Ui> {
    let mut ui = cadence_ui::Ui::new(cadence_mock::MockBackend::new(Default::default()), cadence_ui::Storage::in_memory());
    install(&mut ui, std::env::temp_dir().join("cadence-kept-artwork"));
    let config = HeadlessStepperConfig::default().size(1280.0, 800.0).scale(1.0).fps(30.0);
    let mut stepper = app().with_state(ui).headless_stepper(config).expect("a GPU");
    stepper.runtime_mut().window_focus(true);
    // Many pages paint so little that keeping them saves nothing. What is kept has to be right all the same.
    stepper.update(|ui, _| cadence_ambient::keep_eagerly(ui));
    let open = scenes::SCENES.iter().find(|(name, _)| *name == scene).expect("a scene").1;
    stepper.update(|ui, _| open(ui));
    stepper.update(|ui, tx| ui.toggle_play(tx, true));
    stepper
}

/// Where the last frame differs from the same one drawn whole, and by what.
///
/// Lyrics follow the song on the computer's clock, so a line may begin between two pictures. Then the
/// next frame from kept parts shows it too; a part that was kept too long would still be the old one.
fn differing(stepper: &mut HeadlessStepper<cadence_ui::Ui>) -> Vec<Difference> {
    let mut off = Vec::new();
    for _ in 0..3 {
        let pieces = stepper.read_rgba_buffer().unwrap();
        stepper.update(|ui, _| cadence_ambient::draw_whole(ui, true));
        stepper.step_by(0.0).unwrap();
        let whole = stepper.read_rgba_buffer().unwrap();
        stepper.update(|ui, _| cadence_ambient::draw_whole(ui, false));
        off = pieces
            .bytes
            .as_chunks::<4>()
            .0
            .iter()
            .zip(whole.bytes.as_chunks::<4>().0)
            .enumerate()
            .filter(|(_, (a, b))| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > ROUNDING))
            .map(|(at, (a, b))| ((at % 1280, at / 1280), *a, *b))
            .filter(|((_, y), _, _)| !PLAYHEAD.contains(y))
            .collect();
        if off.len() <= SUNG {
            break;
        }
        stepper.step_frame().unwrap();
        if cadence_ambient::stats(stepper.state()).kept_texture_bytes == 0 {
            break;
        }
    }
    off
}

#[test]
fn a_frame_from_kept_parts_matches_one_drawn_whole() {
    for scene in ["home", "songs", "queue", "now-playing", "settings", "lyrics"] {
        let mut stepper = playing(scene);
        let mut compared = 0;
        for frame in 0..180 {
            stepper.step_frame().unwrap();
            // Artwork and pages arrive from workers, in real time.
            std::thread::sleep(std::time::Duration::from_millis(3));
            let kept = cadence_ambient::stats(stepper.state()).kept_frames;
            if frame % 20 != 19 || kept == 0 {
                continue;
            }
            let off = differing(&mut stepper);
            assert!(off.len() <= SUNG, "{scene}, frame {frame}: {} pixels differ, such as {:?}", off.len(), &off[..off.len().min(4)]);
            compared += 1;
        }
        assert!(compared >= 4, "{scene}: the interface was kept for only {compared} of the frames looked at");
    }
}

#[test]
fn a_scrolled_page_matches_one_drawn_whole() {
    for scene in ["home", "songs", "albums", "artists", "album", "local-artist", "apple-artist", "apple-artist-wide", "settings"] {
        let mut stepper = playing(scene);
        for _ in 0..90 {
            stepper.step_frame().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        let mut in_pieces = 0;
        for frame in 0..60 {
            let before = cadence_ambient::stats(stepper.state()).kept_frames;
            stepper.runtime_mut().wheel(700.0, 400.0, if frame / 15 % 2 == 0 { 9.0 } else { -9.0 });
            stepper.step_frame().unwrap();
            let kept = cadence_ambient::stats(stepper.state()).kept_frames > before;
            in_pieces += u32::from(kept);
            if !kept || frame % 5 != 4 {
                continue;
            }
            let off = differing(&mut stepper);
            assert!(off.len() <= SUNG, "{scene}, frame {frame}: {} pixels differ, such as {:?}", off.len(), &off[..off.len().min(4)]);
        }
        println!("{scene}: {in_pieces} of 60 frames");
        // Come to rest partway down, where a header has faded and what followed it is under the top bar.
        for wheel in [-6.0, -20.0, -40.0] {
            for _ in 0..10 {
                stepper.runtime_mut().wheel(700.0, 400.0, wheel);
                stepper.step_frame().unwrap();
            }
            for _ in 0..90 {
                stepper.step_frame().unwrap();
            }
            let before = cadence_ambient::stats(stepper.state()).kept_frames;
            for _ in 0..30 {
                stepper.step_frame().unwrap();
            }
            let at_rest = cadence_ambient::stats(stepper.state()).kept_frames - before;
            assert!(at_rest >= 25, "{scene}: only {at_rest} of 30 frames were drawn in pieces after a scroll by {wheel}");
        }
        assert!(in_pieces >= 40, "{scene}: only {in_pieces} of 60 frames were drawn in pieces");
    }
}

#[test]
fn a_resting_window_gives_the_kept_parts_back_and_stops_waking() {
    let mut stepper = playing("songs");
    for _ in 0..60 {
        stepper.step_frame().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    assert_ne!(cadence_ambient::stats(stepper.state()).kept_texture_bytes, 0);
    stepper.update(|ui, tx| ui.toggle_play(tx, true));
    stepper.step_frames(300).unwrap();
    // From here a frame comes only when something asks for one.
    let mut woken = 0;
    while stepper.runtime().wake_deadline().is_some() {
        stepper.step_by(2.1).unwrap();
        woken += 1;
        assert!(woken < 5, "the window keeps waking itself");
    }
    assert!(woken > 0, "nothing would give the texture back");
    assert_eq!(cadence_ambient::stats(stepper.state()).kept_texture_bytes, 0);
}

fn slide_stepper(size: (f32, f32)) -> HeadlessStepper<cadence_ui::Ui> {
    let mut ui = cadence_ui::Ui::new(cadence_mock::MockBackend::new(Default::default()), cadence_ui::Storage::in_memory());
    install(&mut ui, std::env::temp_dir().join("cadence-slide-artwork"));
    let config = HeadlessStepperConfig::default().size(size.0, size.1).scale(1.0).fps(60.0);
    let mut stepper = app().with_state(ui).headless_stepper(config).expect("a GPU");
    stepper.runtime_mut().window_focus(true);
    stepper.step_frame().unwrap();
    stepper
}

fn rect_of(stepper: &HeadlessStepper<cadence_ui::Ui>, key: &str) -> Option<[f32; 4]> {
    stepper.runtime().elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect)
}

/// One frame of a slide: the stage's moving edges stay within the window, the docked player bar
/// never spills past the stage's moving edge (so it cannot cover the side panel), and the
/// floating player's controls stay inside the window.
fn assert_slide_frame(stepper: &HeadlessStepper<cadence_ui::Ui>, label: &str, size: (f32, f32)) {
    let elements = stepper.runtime().elements();
    let stage = elements.iter().find(|e| e.key.as_deref() == Some("stage")).expect("stage").rect;
    let ambient = elements.iter().find(|e| e.key.as_deref() == Some("ambient")).map(|e| e.rect);
    let npf = elements.iter().find(|e| e.key.as_deref() == Some("npf")).map(|e| e.rect);
    for e in &elements {
        let path = e.path.as_str();
        let r = e.rect;
        if r[2] <= 0.0 || r[3] <= 0.0 {
            continue;
        }
        let box_or_control = matches!(e.role, "button" | "slider" | "contentinfo")
            || matches!(
                e.key.as_deref(),
                Some(
                    "docked-bar" | "floating-bar" | "content" | "left" | "docked-right" | "floating-right" | "docked-vol" | "floating-vol"
                )
            );
        if path.contains("docked-bar") && box_or_control {
            assert!(
                r[0] >= stage[0] - 0.6 && r[0] + r[2] <= stage[0] + stage[2] + 0.6,
                "{label} {size:?}: {} {:?} spills past the stage {stage:?}",
                e.key.as_deref().unwrap_or(""),
                r
            );
        }
        if path.contains("floating-bar") && box_or_control {
            assert!(
                r[0] >= -0.6 && r[0] + r[2] <= size.0 + 0.6 && r[1] >= -0.6 && r[1] + r[3] <= size.1 + 0.6,
                "{label} {size:?}: floating {} {:?} leaves the window",
                e.key.as_deref().unwrap_or(""),
                r
            );
        }
    }
    if let Some(a) = ambient {
        assert!(a[0] >= -0.6 && a[0] + a[2] <= size.0 + 0.6 && a[1] >= -0.6 && a[1] + a[3] <= size.1 + 0.6, "{label}: ambient {a:?}");
    }
    if let Some(n) = npf {
        assert!((n[2] - size.0).abs() < 0.6 && (n[3] - size.1).abs() < 0.6, "{label}: Now Playing {n:?}");
    }
}

#[test]
fn every_slide_stays_inside_the_stage_and_clear_of_the_panel() {
    for size in [(1280.0, 800.0), (820.0, 640.0)] {
        let mut stepper = slide_stepper(size);
        let stage_widths = |stepper: &mut HeadlessStepper<cadence_ui::Ui>| {
            let mut widths = Vec::new();
            for _ in 0..30 {
                stepper.step_frame().unwrap();
                assert_slide_frame(stepper, "slide", size);
                widths.push(rect_of(stepper, "stage").unwrap()[2]);
            }
            widths
        };

        // Sidebar close and open: the stage's left edge and width move together.
        stepper.update(|ui, _| ui.toggle_sidebar());
        let widths = stage_widths(&mut stepper);
        let distinct: std::collections::BTreeSet<u32> = widths.iter().map(|w| (w * 10.0).round() as u32).collect();
        assert!(distinct.len() >= 5, "sidebar close {size:?} moved in {} distinct widths: {widths:?}", distinct.len());
        stepper.update(|ui, _| ui.toggle_sidebar());
        let widths = stage_widths(&mut stepper);
        let distinct: std::collections::BTreeSet<u32> = widths.iter().map(|w| (w * 10.0).round() as u32).collect();
        assert!(distinct.len() >= 5, "sidebar open {size:?} moved in {} distinct widths", distinct.len());

        // Panel open and close.
        stepper.update(|ui, _| ui.set_panel(Some(cadence_ui::PanelTab::Queue)));
        stage_widths(&mut stepper);
        assert_slide_frame(&stepper, "panel open rest", size);
        stepper.update(|ui, _| ui.set_panel(None));
        stage_widths(&mut stepper);
        assert_slide_frame(&stepper, "panel close rest", size);

        // Now Playing open and close: the ambient field grows to the window and returns.
        stepper.update(|ui, _| ui.set_now_playing_open(true));
        let mut ambient_widths = Vec::new();
        for _ in 0..30 {
            stepper.step_frame().unwrap();
            assert_slide_frame(&stepper, "now playing open", size);
            ambient_widths.push(rect_of(&stepper, "ambient").unwrap()[2]);
        }
        let distinct: std::collections::BTreeSet<u32> = ambient_widths.iter().map(|w| (w * 10.0).round() as u32).collect();
        assert!(distinct.len() >= 5, "now playing open {size:?} moved in {} distinct ambient widths", distinct.len());
        stepper.update(|ui, _| ui.set_now_playing_open(false));
        for _ in 0..30 {
            stepper.step_frame().unwrap();
            assert_slide_frame(&stepper, "now playing close", size);
        }
    }
}
