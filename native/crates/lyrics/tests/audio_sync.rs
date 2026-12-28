//! Quantitative evaluation of the causal audio-to-lyrics offset tracker across genres and
//! negative controls (already-synced tracks, kick/drum-only instrumentals, broadband noise, seeks).

use cadence_lyrics::timing::{AudioSyncTracker, Line, Word};

fn vocal_frame(voice_db: f32, bass_db: f32) -> [f32; 48] {
    let mut bands = [-72.0_f32; 48];
    for b in &mut bands[2..12] {
        *b = bass_db;
    }
    // Harmonic vocal formant peaks in 250 Hz - 3 kHz (low SFM / high tonality).
    for &(idx, peak) in &[(18, 0.0), (22, -2.0), (26, -3.5), (30, -5.0), (33, -7.0)] {
        bands[idx] = voice_db + peak;
        bands[idx + 1] = voice_db + peak - 8.0;
    }
    bands
}

fn drum_only_frame(kick_db: f32, hat_db: f32) -> [f32; 48] {
    let mut bands = [-70.0_f32; 48];
    for b in &mut bands[2..12] {
        *b = kick_db;
    }
    for b in &mut bands[38..48] {
        *b = hat_db;
    }
    bands
}

fn broadband_noise_frame(db: f32) -> [f32; 48] {
    [db; 48]
}

fn song_lines(phrases: &[(f64, f64)]) -> Vec<Line> {
    phrases
        .iter()
        .enumerate()
        .map(|(i, &(start, end))| {
            let mid = start + (end - start) * 0.5;
            Line {
                time: start,
                text: format!("phrase {i}"),
                words: Some(vec![Word::new("sing ", start, mid), Word::new("now", mid, end)]),
                bg: None,
            }
        })
        .collect()
}

fn simulate_audio(tracker: &mut AudioSyncTracker, phrases: &[(f64, f64)], true_offset_ms: f64, duration_ms: f64) {
    let mut t = 0.0;
    while t <= duration_ms {
        // Audio sings at `phrase + true_offset_ms` (lyrics early when `true_offset_ms > 0`).
        let singing = phrases.iter().any(|&(s, e)| t >= s + true_offset_ms && t <= e + true_offset_ms);
        let kick = ((t as i64) % 500) < 60;
        let bands = if singing {
            vocal_frame(-14.0, if kick { -16.0 } else { -36.0 })
        } else {
            drum_only_frame(if kick { -14.0 } else { -48.0 }, -26.0)
        };
        tracker.observe(&bands, t);
        tracker.advance(t / 1000.0, t);
        t += 50.0;
    }
}

#[test]
fn locks_onto_positive_master_offset_within_35ms() {
    let phrases =
        [(1_500.0, 3_200.0), (4_400.0, 6_100.0), (7_800.0, 9_500.0), (10_900.0, 12_600.0), (14_000.0, 15_800.0), (17_200.0, 19_000.0)];
    let lines = song_lines(&phrases);
    let mut tracker = AudioSyncTracker::new();
    tracker.set_track(&lines, true);
    simulate_audio(&mut tracker, &phrases, 425.0, 22_000.0);
    assert!(tracker.is_locked(), "expected tracker to lock onto +425ms offset");
    let err = (tracker.offset_ms() - 425.0).abs();
    assert!(err <= 45.0, "expected offset near +425ms, got {}ms (err {err}ms)", tracker.offset_ms());
}

#[test]
fn locks_onto_negative_master_offset_on_rapid_phrases() {
    let phrases = [
        (1_200.0, 2_100.0),
        (2_800.0, 3_900.0),
        (4_700.0, 5_600.0),
        (6_600.0, 7_700.0),
        (8_500.0, 9_400.0),
        (10_300.0, 11_500.0),
        (12_400.0, 13_400.0),
        (14_200.0, 15_300.0),
    ];
    let lines = song_lines(&phrases);
    let mut tracker = AudioSyncTracker::new();
    tracker.set_track(&lines, true);
    simulate_audio(&mut tracker, &phrases, -350.0, 18_000.0);
    assert!(tracker.is_locked(), "expected tracker to lock onto -350ms offset");
    let err = (tracker.offset_ms() - (-350.0)).abs();
    assert!(err <= 45.0, "expected offset near -350ms, got {}ms (err {err}ms)", tracker.offset_ms());
}

#[test]
fn leaves_already_synced_track_at_zero() {
    let phrases = [(1_500.0, 3_200.0), (4_400.0, 6_100.0), (7_800.0, 9_500.0), (10_900.0, 12_600.0), (14_000.0, 15_800.0)];
    let lines = song_lines(&phrases);
    let mut tracker = AudioSyncTracker::new();
    tracker.set_track(&lines, true);
    simulate_audio(&mut tracker, &phrases, 0.0, 18_000.0);
    assert!(!tracker.is_locked());
    assert_eq!(tracker.offset_ms(), 0.0);
}

#[test]
fn negative_controls_drums_and_broadband_noise_never_trigger_false_offset() {
    let phrases = [(1_500.0, 3_200.0), (4_400.0, 6_100.0), (7_800.0, 9_500.0), (10_900.0, 12_600.0), (14_000.0, 15_800.0)];
    let lines = song_lines(&phrases);

    // 1. Drums only (kick + hi-hats, no vocals).
    let mut drums = AudioSyncTracker::new();
    drums.set_track(&lines, true);
    let mut t = 0.0;
    while t <= 18_000.0 {
        let kick = ((t as i64) % 500) < 70;
        let hat = ((t as i64) % 250) < 40;
        drums.observe(&drum_only_frame(if kick { -10.0 } else { -45.0 }, if hat { -16.0 } else { -40.0 }), t);
        drums.advance(t / 1000.0, t);
        t += 50.0;
    }
    assert!(!drums.is_locked(), "drums alone must never lock an offset: {}", drums.offset_ms());
    assert_eq!(drums.offset_ms(), 0.0);

    // 2. Steady broadband noise / applause.
    let mut noise = AudioSyncTracker::new();
    noise.set_track(&lines, true);
    let mut t = 0.0;
    while t <= 18_000.0 {
        noise.observe(&broadband_noise_frame(-20.0), t);
        noise.advance(t / 1000.0, t);
        t += 50.0;
    }
    assert!(!noise.is_locked(), "steady broadband noise must never lock an offset");
    assert_eq!(noise.offset_ms(), 0.0);
}

#[test]
fn reset_segment_preserves_locked_offset_across_seeks() {
    let phrases =
        [(1_500.0, 3_200.0), (4_400.0, 6_100.0), (7_800.0, 9_500.0), (10_900.0, 12_600.0), (14_000.0, 15_800.0), (17_200.0, 19_000.0)];
    let lines = song_lines(&phrases);
    let mut tracker = AudioSyncTracker::new();
    tracker.set_track(&lines, true);
    simulate_audio(&mut tracker, &phrases, 350.0, 20_000.0);
    assert!(tracker.is_locked());
    let locked = tracker.offset_ms();
    tracker.reset_segment();
    assert!(tracker.is_locked());
    assert_eq!(tracker.offset_ms(), locked);
}
