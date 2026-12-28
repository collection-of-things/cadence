//! Now Playing with a real song's spectrum, at an exact sixty frames a second.
//!
//! `cargo run -p cadence-engine --example spectrum` writes down what the engine hears in a file, with
//! song time as its clock. Played back here in window time, the film matches the file's sound.

use std::path::PathBuf;
use std::sync::Arc;

use cadence_protocol::{ArtistRef, ArtworkRef, FftFrame, PlaybackLease, PlaybackStatus, QueueItem, QueueState, TrackRef};
use cadence_ui::Ui;
use cadence_ui::prefs::NowPlayingStyle;
use rune::tooling::HeadlessStepperConfig;

use crate::pixel_tests::{FPS, SIZE, film, film_scale, finish, movie, png};

/// Set SONG to a spectrum file: on each line the moment a frame is heard and its bands. A recording of a
/// provider's page has the moment it arrived before that, and comes in as it did then. Set BEHIND to
/// have the window not in front. COVER is a picture, TITLE a name, LYRICS an .lrc file, STYLE a style of
/// Now Playing. FROM and TO are seconds of the song for SIDEGLOW_MOVIE, AT is a list of them for
/// pictures in CADENCE_PIXEL_DIR. SILENCE leaves the spectrum out. It prints every push of the beat.
#[test]
#[ignore = "a visual capture helper; set SONG"]
fn film_a_song() {
    let var = |name: &str| std::env::var(name).ok();
    let number = |name: &str, or: f64| var(name).map_or(or, |text| text.parse().expect("a number"));
    let frames: Vec<(f64, FftFrame)> = std::fs::read_to_string(var("SONG").expect("SONG"))
        .expect("a spectrum file")
        .lines()
        .map(|line| {
            let numbers: Vec<f64> = line.split(' ').map(|text| text.parse().expect("a number")).collect();
            let (times, bands) = numbers.split_at(numbers.len() - 48);
            let at_ms = *times.last().expect("a time");
            // The engine stages this much sound before the device takes it.
            let came_ms = if times.len() > 1 { times[0] } else { at_ms - 95.0 };
            (came_ms, FftFrame { at_ms, bands: bands.iter().map(|band| *band as f32).collect(), peak: 0.5, generation_id: 7 })
        })
        .collect();
    let (from, to) = (number("FROM", 0.0), number("TO", 20.0));
    let stills: Vec<f64> = var("AT").map(|list| list.split(',').map(|at| at.parse().expect("seconds")).collect()).unwrap_or_default();
    let dir = var("CADENCE_PIXEL_DIR").map_or_else(std::env::temp_dir, PathBuf::from);

    let mut ui = Ui::new(cadence_mock::MockBackend::from_query_value(Some("demo")), cadence_ui::Storage::in_memory());
    crate::install(&mut ui, std::env::temp_dir().join("cadence-pixel-artwork"));
    // The seek bar reads the computer's clock, so the song runs at its own speed.
    let base = cadence_protocol::now_ms();
    ui.wall_clock_base = Some(base);
    let size = var("SIZE").map_or(SIZE, |text| {
        let (w, h) = text.split_once('x').expect("WIDTHxHEIGHT");
        (w.parse().expect("a width"), h.parse().expect("a height"))
    });
    let config = HeadlessStepperConfig::default().size(size.0, size.1).scale(film_scale()).fps(FPS).gpu_timestamps(false);
    let mut player = crate::app().with_state(ui).headless_stepper(config).expect("a GPU");
    player.runtime_mut().window_focus(var("BEHIND").is_none());

    player.update(|ui, _| {
        let old = ui.player.track().cloned().expect("the demo has a song");
        let track = Arc::new(TrackRef {
            id: "film".into(),
            title: var("TITLE").unwrap_or_else(|| old.title.clone()),
            artists: vec![ArtistRef { name: var("ARTIST").unwrap_or_else(|| "The Band".into()), provider_id: None }],
            album: var("TITLE"),
            artwork: var("COVER").map(|path| ArtworkRef { url: format!("file://{path}"), ..old.artwork.clone().expect("a cover") }),
            lyrics: var("LYRICS").map(|path| std::fs::read_to_string(path).expect("lyrics")).or_else(|| old.lyrics.clone()),
            duration_ms: 200_000.0,
            ..(*old).clone()
        });
        let item = QueueItem { queue_id: "film".into(), track: track.clone(), origin: None };
        let clock = &mut ui.player.clock;
        (clock.position_ms, clock.at_ms, clock.playing, clock.duration_ms) = (0.0, base, true, track.duration_ms);
        let mut snapshot = ui.player.snapshot.clone();
        snapshot.status = PlaybackStatus::Playing;
        snapshot.lease = Some(PlaybackLease { generation_id: 7, route: track.route, queue_id: item.queue_id.clone(), issued_at_ms: base });
        (snapshot.position_ms, snapshot.position_at_ms, snapshot.duration_ms) = (0.0, base, track.duration_ms);
        snapshot.current = Some(item.clone());
        ui.player.snapshot = snapshot.clone();
        ui.player.local_snapshot = snapshot;
        let mut items = ui.player.queue.items.clone();
        items.insert(0, item);
        ui.player.queue = Arc::new(QueueState { items, current_index: 0, ..(*ui.player.queue).clone() });
        ui.prefs.now_playing_style = match var("STYLE").as_deref() {
            Some("verse") => NowPlayingStyle::Verse,
            Some("deck") => NowPlayingStyle::Deck,
            Some("shore") => NowPlayingStyle::Shore,
            Some("atrium") => NowPlayingStyle::Atrium,
            _ => NowPlayingStyle::Gallery,
        };
        ui.set_now_playing_open(true);
        if var("ALONE").is_some() {
            ui.toggle_now_playing_lyrics();
        }
    });

    let ear = player.runtime().state.ear();
    let mut frames = frames.into_iter().filter(|_| var("SILENCE").is_none()).peekable();
    let mut film_to = std::env::var_os("SIDEGLOW_MOVIE").map(movie);
    let (mut pushes, mut spent) = (0, std::time::Duration::ZERO);
    let last = stills.iter().copied().fold(if film_to.is_some() { to } else { 0.0 }, f64::max).max(number("TO", 0.0));
    for i in 0..(last * FPS) as usize + 2 {
        let now = i as f64 / FPS;
        std::thread::sleep(std::time::Duration::from_secs_f64((now - (cadence_protocol::now_ms() - base) / 1000.0).max(0.0)));
        while let Some((_, frame)) = frames.next_if(|(came_ms, _)| *came_ms <= now * 1000.0) {
            ear.hear(FftFrame { at_ms: base + frame.at_ms, ..frame });
        }
        let start = std::time::Instant::now();
        player.step_frame().expect("a frame");
        spent += start.elapsed();
        let rhythm = cadence_ambient::rhythm(&player.runtime().state);
        if rhythm.pushes != pushes {
            pushes = rhythm.pushes;
            let tempo = rhythm.tempo.unwrap_or(0.0);
            println!("push {:.1} {:.1} {:.2} {tempo:.1} {:.2}", rhythm.beat_ms - base, now * 1000.0, rhythm.strength, rhythm.pace);
        }
        println!("flow {:.1} {:.3} {:.4}", now * 1000.0, rhythm.surge, rhythm.flown);
        if let Some(film_to) = film_to.as_mut().filter(|_| now >= from && now < to) {
            film(film_to, &mut player);
        }
        if stills.iter().any(|at| (at * FPS).round() as usize == i) {
            let frame = player.read_rgba_buffer().expect("a picture");
            let name = format!("{}-{:06.2}.png", var("NAME").unwrap_or_else(|| "song".into()), now);
            std::fs::write(dir.join(name), png(frame.width, frame.height, &frame.bytes)).expect("a picture");
        }
    }
    println!("{spent:?} for {last} s");
    if let Some(film_to) = film_to {
        finish(film_to);
    }
}
