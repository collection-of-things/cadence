//! What one frame costs, on the real GPU and off screen. Run it with:
//! `cargo test --release -p cadence-native -- --ignored --nocapture frame_cost`.
//! `SCENE=songs,home` picks scenes. `SCROLL=1` scrolls them at 60 frames a second instead of
//! leaving them still, over a library long enough to scroll. `STAGES=1` says where the CPU time goes.
//! `WINDOW=1920x1200` measures another window, `PAUSED=1` a song that stands still, and `OPEN=key`
//! a menu that opens and closes the whole time. `CADENCE_MOCK_PROFILE` starts from a folder's choices.

use rune::tooling::HeadlessStepperConfig;

use crate::{app, install, scenes};

const SIZE: (f32, f32) = (1280.0, 800.0);

#[test]
#[ignore = "a measurement, not a check"]
fn frame_cost() {
    let only = std::env::var("SCENE").ok();
    let scroll = std::env::var_os("SCROLL").is_some();
    let open = std::env::var("OPEN").ok();
    let paused = std::env::var_os("PAUSED").is_some();
    let window = std::env::var("WINDOW").ok();
    let size = window.map_or(SIZE, |size| size.split_once('x').map(|(w, h)| (w.parse().unwrap(), h.parse().unwrap())).expect("WINDOW=WxH"));
    let moving = scroll || open.is_some();
    let frame = std::time::Duration::from_secs_f64(if moving { 1.0 / 60.0 } else { 1.0 / 30.0 });
    println!("{:16}{:>9}{:>9}{:>9}{:>9}", "scene, playing", "gpu ms", "cpu ms", "shapes", "layers");
    for (name, scene) in scenes::SCENES.iter().filter(|(name, _)| only.as_deref().is_none_or(|only| only.split(',').any(|o| o == *name))) {
        let mut options = cadence_mock::MockOptions::default();
        if scroll {
            options.tracks = Some(5_000);
        }
        let mut ui = cadence_ui::Ui::new(cadence_mock::MockBackend::new(options), storage());
        install(&mut ui, std::env::temp_dir().join("cadence-cost-artwork"));
        let config = HeadlessStepperConfig::default().size(size.0, size.1).scale(2.0).fps(1.0 / frame.as_secs_f64()).gpu_timestamps(false);
        let mut stepper = app().with_state(ui).headless_stepper(config).expect("a GPU");
        stepper.runtime_mut().window_focus(true);
        stepper.update(|ui, _| scene(ui));
        if !paused {
            stepper.update(|ui, tx| ui.toggle_play(tx, true));
        }
        // Real time too: artwork and pages arrive from workers.
        for _ in 0..150 {
            stepper.step_frame().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // Paced like playback, because a GPU with little to do runs slower and takes longer.
        let before = gpu_ms();
        let mut due = std::time::Instant::now();
        let timings: Vec<_> = (0..150)
            .map(|n| {
                due += frame;
                if scroll {
                    let dy = if n / 50 % 2 == 0 { 14.0 } else { -14.0 };
                    stepper.runtime_mut().wheel(700.0, 400.0, dy);
                }
                if let Some(key) = &open
                    && n % 24 == 0
                {
                    let rt = stepper.runtime_mut();
                    if n / 24 % 2 == 0 {
                        let found = rt.elements().into_iter().find(|e| e.key.as_deref().is_some_and(|k| k.contains(key.as_str())));
                        let [x, y, w, h] = found.expect("the key in OPEN").rect;
                        rt.pointer_move(x + w / 2.0, y + h / 2.0);
                        rt.pointer_down(x + w / 2.0, y + h / 2.0);
                        rt.pointer_up(x + w / 2.0, y + h / 2.0);
                    } else {
                        rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: Default::default() });
                    }
                }
                std::thread::sleep(due.saturating_duration_since(std::time::Instant::now()));
                stepper.step_frame().unwrap()
            })
            .collect();
        let gpu = (gpu_ms() - before) / timings.len() as f64;
        let median = |mut all: Vec<f64>| {
            all.sort_by(f64::total_cmp);
            all[all.len() / 2]
        };
        let of = |pick: &dyn Fn(&rune::tooling::PassTimings) -> f64| median(timings.iter().map(pick).collect());
        println!(
            "{name:16}{:>9.3}{:>9.3}{:>9}{:>9}",
            gpu,
            of(&|t| t.update_ms + t.encode_ms),
            of(&|t| f64::from(t.instance_count)),
            of(&|t| f64::from(t.extra_passes)),
        );
        if std::env::var_os("STAGES").is_some() {
            let (update, layout, paint, encode) = (of(&|t| t.update_ms), of(&|t| t.layout_ms), of(&|t| t.paint_ms), of(&|t| t.encode_ms));
            println!(
                "{:16}update {update:.3}, of it layout {layout:.3} and paint {paint:.3}; encode {encode:.3}; passes {:.0}",
                "",
                1.0 + of(&|t| f64::from(t.settle_passes))
            );
        }
    }
}

/// The choices in the cadence-ui.json of `CADENCE_MOCK_PROFILE`, such as the player's style.
fn storage() -> cadence_ui::Storage {
    std::env::var_os("CADENCE_MOCK_PROFILE")
        .map_or_else(cadence_ui::Storage::in_memory, |dir| cadence_ui::Storage::in_dir(std::path::Path::new(&dir)))
}

/// GPU time this process has used, as macOS accounts for it. Zero elsewhere.
fn gpu_ms() -> f64 {
    let Ok(out) = std::process::Command::new("ioreg").args(["-r", "-c", "AGXDeviceUserClient", "-l", "-w0"]).output() else { return 0.0 };
    let (mine, mut used, mut total) = (format!("\"pid {},", std::process::id()), 0.0, 0.0);
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if line.contains("\"AppUsage\"") {
            used = line
                .split("\"accumulatedGPUTime\"=")
                .skip(1)
                .filter_map(|rest| rest.split(|c: char| !c.is_ascii_digit()).next()?.parse::<f64>().ok())
                .sum();
        } else if line.contains("\"IOUserClientCreator\"") && line.contains(&mine) {
            total += used;
        }
    }
    total / 1e6
}

#[test]
#[ignore = "a measurement, not a check"]
fn resize_frame_cost() {
    let mut ui =
        cadence_ui::Ui::new(cadence_mock::MockBackend::new(cadence_mock::MockOptions::default()), cadence_ui::Storage::in_memory());
    install(&mut ui, std::env::temp_dir().join("cadence-cost-artwork"));
    let config = HeadlessStepperConfig::default().size(SIZE.0, SIZE.1).scale(2.0).fps(60.0).gpu_timestamps(false);
    let mut stepper = app().with_state(ui).headless_stepper(config).expect("a GPU");
    stepper.runtime_mut().window_focus(true);
    let songs = scenes::SCENES.iter().find(|(name, _)| *name == "songs").expect("songs").1;
    stepper.update(|ui, _| songs(ui));
    stepper.update(|ui, tx| ui.toggle_play(tx, true));
    for _ in 0..60 {
        stepper.step_frame().unwrap();
    }
    let mut timings = Vec::new();
    for n in 0..120 {
        let t = n as f32 / 119.0;
        let w = SIZE.0 - (SIZE.0 - 820.0) * t;
        let h = SIZE.1 - (SIZE.1 - 640.0) * t;
        stepper.resize((w, h), 1.0).unwrap();
        timings.push(stepper.step_frame().unwrap());
    }
    let mut cpu: Vec<f64> = timings.iter().map(|t| t.update_ms + t.encode_ms).collect();
    cpu.sort_by(f64::total_cmp);
    let mut inst: Vec<f64> = timings.iter().map(|t| f64::from(t.instance_count)).collect();
    inst.sort_by(f64::total_cmp);
    println!(
        "resize: median cpu {:.3} ms, p95 {:.3} ms, median instances {:.0}",
        cpu[cpu.len() / 2],
        cpu[cpu.len() * 95 / 100],
        inst[inst.len() / 2]
    );
}
