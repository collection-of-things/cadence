use cadence_lyrics::timing::{PlaybackClock, advance_lyrics_clock, step_line};

fn report(time: f64, error: f64, playing: bool, seek_revision: i64) -> PlaybackClock {
    PlaybackClock { position_ms: 10_000.0 + time + error, playing, at_ms: time, duration_ms: 60_000.0, seek_revision }
}

fn start() -> cadence_lyrics::timing::LyricsClock {
    advance_lyrics_clock(None, report(0.0, 0.0, true, 1), 0.0, 0.0)
}

#[test]
fn keeps_original_pace_through_isolated_late_or_early_reports() {
    for hz in [60.0, 120.0] {
        let mut clock = start();
        let mut sample = report(0.0, 0.0, true, 1);
        let frames = (hz * 4.0) as i32;
        for f in 1..=frames {
            let time = f as f64 * 1000.0 / hz;
            if f % (hz / 2.0) as i32 == 0 {
                let error = [0.0, -240.0, 0.0, 210.0][((time / 500.0).floor() as usize) % 4];
                sample = report(time, error, true, 1);
            }
            clock = advance_lyrics_clock(Some(clock), sample, time, time);
            assert!((clock.position - (10_000.0 + time)).abs() < 1e-6, "hz {hz} time {time}: {}", clock.position);
            assert!(!clock.jumped);
        }
    }
}

#[test]
fn never_runs_backwards_when_reports_step_back_and_forth() {
    let mut clock = start();
    for f in 1..=600 {
        let time = f as f64 * 1000.0 / 120.0;
        let error = if (time / 1000.0).floor() as i32 % 2 == 0 { 0.0 } else { -900.0 };
        let next = advance_lyrics_clock(Some(clock), report(time, error, true, 1), time, time);
        assert!(next.position > clock.position);
        assert!(next.position - clock.position <= 1.04 * 1000.0 / 120.0 + 1e-8);
        clock = next;
    }
}

#[test]
fn tracks_sustained_drift_within_four_percent_and_ignores_millisecond_noise() {
    for delta in [-50.0, 50.0] {
        let mut clock = start();
        let mut time = 10.0;
        while time <= 3000.0 {
            let next = advance_lyrics_clock(Some(clock), report(time, delta, true, 1), time, time);
            assert!((next.position - clock.position - 10.0).abs() <= 0.400001);
            clock = next;
            time += 10.0;
        }
        assert!((clock.position - (13_000.0 + delta)).abs() <= 3.0, "delta {delta}, position {}", clock.position);
    }
}

#[test]
fn counts_provider_samples_once_then_lands_confirmed_forward_skip_without_racing() {
    let mut clock = start();
    let mut time = 16.0;
    while time <= 160.0 {
        clock = advance_lyrics_clock(Some(clock), report(16.0, 300.0, true, 1), time, time);
        assert_eq!(clock.position, 10_000.0 + time);
        time += 16.0;
    }
    clock = advance_lyrics_clock(Some(clock), report(176.0, 300.0, true, 1), 176.0, 176.0);
    assert!(clock.jumped);
    assert_eq!(clock.position, 10_476.0);
}

#[test]
fn projects_delayed_ipc_samples_onto_frame_and_caps_at_duration() {
    let late = advance_lyrics_clock(None, report(200.0, 0.0, true, 1), 350.0, 350.0);
    assert_eq!(late.position, 10_350.0);
    assert_eq!(advance_lyrics_clock(Some(late), report(200.0, 0.0, true, 1), 366.0, 390.0).position, 10_366.0);
    assert_eq!(advance_lyrics_clock(None, report(49_900.0, 0.0, true, 1), 50_020.0, 50_020.0).position, 60_000.0);
}

#[test]
fn skips_missed_lines_immediately_after_seeks_stalls_and_large_jumps() {
    for (time, sample) in
        [(8.0, report(8.0, -40.0, true, 2)), (16.0, report(16.0, 30_000.0, true, 1)), (1000.0, report(1000.0, 0.0, true, 1))]
    {
        let clock = advance_lyrics_clock(Some(start()), sample, time, time);
        assert_eq!(clock.position, sample.position_ms);
        assert_eq!(step_line(12, 2, true, clock.jumped), 12);
    }
    assert_eq!(step_line(4, 2, true, advance_lyrics_clock(Some(start()), report(16.0, 0.0, true, 1), 16.0, 16.0).jumped), 3);
}

#[test]
fn holds_on_pause_accepts_paused_seeks_and_starts_cleanly_after_pause() {
    let paused = advance_lyrics_clock(Some(start()), report(8.0, -208.0, false, 1), 8.0, 8.0);
    assert_eq!(paused.position, 10_000.0);
    assert_eq!(advance_lyrics_clock(Some(paused), report(20.0, -50.0, false, 2), 20.0, 20.0).position, 9970.0);
    assert_eq!(advance_lyrics_clock(Some(paused), report(20.0, -5020.0, false, 1), 20.0, 20.0).position, 5000.0);
    assert_eq!(advance_lyrics_clock(Some(paused), report(90.0, -90.0, true, 1), 90.0, 90.0).position, 10_000.0);
}
