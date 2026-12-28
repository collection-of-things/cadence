use cadence_lyrics::timing::LyricEnergy;

fn frame(db: f64, low: f32, high: f32) -> Vec<f32> {
    (0..48)
        .map(|i| {
            if i < 16 {
                low
            } else if i < 36 {
                db as f32
            } else {
                high
            }
        })
        .collect()
}

#[test]
fn ignores_bass_and_high_frequency_transients_alone() {
    let mut energy = LyricEnergy::new();
    energy.sample(&frame(-100.0, -1.0, -2.0), 0.0);
    assert_eq!(energy.read(0.0), 0.0);
}

#[test]
fn follows_phrase_across_mastering_levels_and_decays_gently_through_silence() {
    for level in [-63.0, -40.0, -25.0] {
        let mut energy = LyricEnergy::new();
        let mut t = 0.0;
        while t < 1000.0 {
            energy.sample(&frame(level, -100.0, -100.0), t);
            t += 50.0;
        }
        let calm = energy.read(950.0);
        energy.sample(&frame(level + 17.0, -100.0, -100.0), 1000.0);
        assert!(energy.read(1000.0) > calm, "level {level}");
        assert!(energy.read(1000.0) < 0.7);
        energy.sample(&frame(level + 17.0, -100.0, -100.0), 1050.0);
        let crest = energy.read(1050.0);
        assert!(crest > 0.7, "level {level}, crest {crest}");
        energy.sample(&frame(-100.0, -100.0, -100.0), 1100.0);
        assert!(energy.read(1100.0) < crest);
        assert!(energy.read(1100.0) > crest * 0.8);
        assert_eq!(energy.read(1500.0), 0.0);
    }
}

#[test]
fn lets_stale_frames_expire_and_starts_quietly_when_route_comes_back() {
    let mut energy = LyricEnergy::new();
    energy.sample(&frame(-65.0, -100.0, -100.0), 0.0);
    energy.sample(&frame(-10.0, -100.0, -100.0), 50.0);
    energy.sample(&frame(f64::NAN, -100.0, -100.0), 380.0);
    assert_eq!(energy.read(450.0), 0.0);
    energy.sample(&frame(-10.0, -100.0, -100.0), 1000.0);
    assert!(energy.read(1000.0) < 0.2);
}

#[test]
fn reset_forgets_the_mix_after_a_seek_or_pause() {
    let frame = |db: f32| [db; 48];
    let mut energy = cadence_lyrics::timing::LyricEnergy::new();
    for t in (0..1000).step_by(50) {
        energy.sample(&frame(-30.0), f64::from(t));
    }
    energy.sample(&frame(-10.0), 1000.0);
    assert!(energy.read(1000.0) > 0.2);
    energy.reset();
    assert_eq!(energy.read(1000.0), 0.0, "a reset starts from silence");
}
