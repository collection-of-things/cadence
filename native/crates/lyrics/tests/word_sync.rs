use cadence_lyrics::timing::{
    LetterBox, MaskKeyframe, Sound, SweepInput, Word, hold_weight, is_vowel, letter_sweeps, looks_english, lyric_duration_ms, opens_phrase,
    ordered, pair_kern, silent_e_word, sound_of, sung_groups, swell_poses,
};

fn w(text: &str, start: f64, end: f64) -> Word {
    Word::new(text, start, end)
}

fn input(english: bool, word: &str) -> SweepInput {
    SweepInput { english, word: word.into(), ..SweepInput::default() }
}

fn boxes3() -> Vec<LetterBox> {
    vec![LetterBox::new(0.0, 10.0), LetterBox::new(10.0, 6.0), LetterBox::new(16.0, 12.0)]
}

fn sounding_boxes(text: &str) -> Vec<LetterBox> {
    text.chars()
        .enumerate()
        .map(|(i, ch)| {
            let s = ch.to_string();
            let mut b = LetterBox::new(i as f64 * 10.0, 10.0);
            b.sound = Some(sound_of(&s, i == 0));
            b.silent_e = ch == 'e';
            b.y = ch == 'y';
            b
        })
        .collect()
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} != {b}");
}

#[test]
fn uses_same_glide_and_fade_duration_after_css_minification() {
    assert_eq!(lyric_duration_ms("810ms"), 810.0);
    assert_eq!(lyric_duration_ms(" .81s "), 810.0);
    assert_eq!(lyric_duration_ms("0s"), 0.0);
    assert_eq!(lyric_duration_ms(""), 810.0);
}

#[test]
fn groups_syllables_and_splits_words_into_graphemes() {
    let groups = sung_groups(&[w("Some", 0.0, 200.0), w("thing ", 200.0, 500.0), w("here", 500.0, 900.0)]);
    let bodies: Vec<Vec<_>> = groups.iter().map(|g| g.iter().map(|u| u.body.as_str()).collect()).collect();
    assert_eq!(bodies, vec![vec!["Some", "thing"], vec!["here"]]);
    assert_eq!(groups[0].last().unwrap().space, " ");
    assert_eq!(groups.iter().flatten().map(|u| u.index).collect::<Vec<_>>(), [0, 1, 2]);

    let units = sung_groups(&[w("naïve ", 0.0, 1000.0), w("go", 1000.0, 1300.0)]);
    let flat: Vec<_> = units.iter().flatten().collect();
    assert_eq!(flat[0].letters.as_ref().unwrap(), &vec!["n", "a", "ï", "v", "e"]);
    assert_eq!(flat[1].letters.as_ref().unwrap(), &vec!["g", "o"]);
    assert_eq!(sung_groups(&[w("👋🏽!", 0.0, 2000.0)])[0][0].letters.as_ref().unwrap(), &vec!["👋🏽", "!"]);
    assert_eq!(sung_groups(&[w("Привет", 0.0, 300.0)])[0][0].letters.as_ref().unwrap().len(), 6);
}

#[test]
fn keeps_words_whole_where_splitting_would_change_drawing() {
    for text in ["حبيبي", "नमस्ते", "שלום"] {
        assert!(sung_groups(&[w(text, 0.0, 300.0)])[0][0].letters.is_none());
    }
    assert!(sung_groups(&[w("שלום", 0.0, 300.0)])[0][0].rtl);
    assert!(!sung_groups(&[w("hello", 0.0, 300.0)])[0][0].rtl);
    assert!(sung_groups(&[w("नमस्ते", 0.0, 300.0)])[0][0].joined);
    assert!(!sung_groups(&[w("hello", 0.0, 300.0)])[0][0].joined);
}

#[test]
fn lets_chinese_and_japanese_lines_break_between_units() {
    let groups = sung_groups(&[w("夜", 0.0, 200.0), w("に", 200.0, 400.0), w("駆", 400.0, 600.0), w("ける", 600.0, 900.0)]);
    let bodies: Vec<Vec<_>> = groups.iter().map(|g| g.iter().map(|u| u.body.as_str()).collect()).collect();
    assert_eq!(bodies, vec![vec!["夜"], vec!["に"], vec!["駆"], vec!["ける"]]);
    assert_eq!(sung_groups(&[w("𠮷", 0.0, 200.0), w("a", 200.0, 400.0)]).len(), 2);
    assert_eq!(sung_groups(&[w("a", 0.0, 200.0), w("𠮷", 200.0, 400.0)]).len(), 2);
    assert!(sung_groups(&[w("愛", 0.0, 3000.0)])[0][0].letters.is_none());
}

#[test]
fn voice_is_on_first_and_last_letter_at_word_bounds() {
    let win = letter_sweeps(1000.0, 1600.0, &boxes3(), 8.0, &SweepInput::default());
    assert_eq!(win[0].reach, 1000.0);
    close(win.last().unwrap().done, 1600.0);
    assert!(win[0].from < 1000.0);
    assert!(win[0].from >= 920.0);
    assert!(win.last().unwrap().to <= 1680.0);
}

#[test]
fn reaches_each_letter_at_even_speed_across_consonants() {
    let win = letter_sweeps(0.0, 280.0, &boxes3(), 8.0, &SweepInput::default());
    let pairs: Vec<_> = win.iter().map(|x| [x.reach, x.done]).collect();
    assert_eq!(pairs, vec![[0.0, 100.0], [100.0, 160.0], [160.0, 280.0]]);
    for i in 1..win.len() {
        assert!(win[i].from < win[i - 1].to);
    }
}

#[test]
fn gives_held_single_letter_whole_note_from_first_moment() {
    let win = letter_sweeps(0.0, 2000.0, &[LetterBox::new(0.0, 10.0)], 18.0, &SweepInput { bleed: 4.0, ..SweepInput::default() });
    assert_eq!(win[0].reach, 0.0);
    close(win[0].done, 2000.0);
}

#[test]
fn keeps_one_edge_across_letter_boundaries() {
    let win = letter_sweeps(0.0, 360.0, &boxes3(), 8.0, &SweepInput::default());
    for sweep in &win {
        close(sweep.frames.first().unwrap().mask_position, 100.0);
        close(sweep.frames.last().unwrap().mask_position, 0.0);
        for i in 1..sweep.frames.len() {
            assert!(sweep.frames[i].mask_position < sweep.frames[i - 1].mask_position);
        }
    }
    let boxes = boxes3();
    let centre = |i: usize, t: f64| {
        let s = &win[i];
        let p = (t - s.from) / (s.to - s.from);
        let k = s.frames.iter().position(|f| f.offset.unwrap_or(0.0) >= p).unwrap_or(s.frames.len() - 1);
        let f0 = s.frames[k.saturating_sub(1)];
        let f1 = s.frames[k];
        let o0 = f0.offset.unwrap_or(0.0);
        let o1 = f1.offset.unwrap_or(0.0);
        let m = if o1 > o0 { f0.mask_position + (f1.mask_position - f0.mask_position) * (p - o0) / (o1 - o0) } else { f1.mask_position };
        let lo = boxes[i].x - 4.0;
        lo + (1.0 - m / 100.0) * (boxes[i].width + 8.0)
    };
    for i in 1..win.len() {
        let mut t = win[i].from;
        while t <= win[i - 1].to {
            assert!((centre(i, t) - centre(i - 1, t)).abs() < 0.0015, "centre mismatch at {t}");
            t += 5.0;
        }
    }
}

#[test]
fn holds_long_note_on_vowel_and_crosses_consonants_quickly() {
    let night = sounding_boxes("night");
    let win = letter_sweeps(0.0, 2000.0, &night, 4.0, &input(true, "night"));
    assert!(win[0].own <= 65.0, "onset n should be crisp: {}", win[0].own);
    // Stressed vowel 'i' carries the vast majority of the acoustic own time (not 88ms!).
    assert!(win[1].own > 1650.0, "vowel i should hold the note: {}", win[1].own);
    // Silent 'g' and 'h' own time stays minimal.
    assert!(win[2].own + win[3].own < 45.0, "silent gh own should stay crisp: {}", win[2].own + win[3].own);
    assert!(win[2].reach > win[1].reach);
    // Visual sweep glides gracefully across ~50% of a 2000ms single-syllable hold (~950-1200ms)
    // instead of snapping shut in 550ms or freezing dead for 1.7s, while sustain carries the bloom.
    assert!(win.last().unwrap().done > 900.0 && win.last().unwrap().done < 1250.0, "done={}", win.last().unwrap().done);
    assert!(win.iter().all(|s| s.sustain.is_some_and(|x| x.end == 2000.0)));
    // Sustain must NEVER start before every sounded letter in the sustained span is reached.
    for s in &win {
        if s.sound != Sound::Silent {
            assert!(s.reach <= s.sustain.unwrap().start + 1e-6);
        }
    }
    let unheld = letter_sweeps(0.0, 600.0, &night, 4.0, &input(true, "night"));
    close(unheld.last().unwrap().done, 600.0);
    assert!(unheld.iter().all(|s| s.sustain.is_none()));
    assert!(win[2].from >= win[2].reach - 90.0 - 1e-9);
    assert!(win[1].to <= win[1].done + 90.0 + 1e-9);
    let quick = letter_sweeps(0.0, 200.0, &night, 4.0, &input(true, "night"));
    assert!(quick.iter().all(|x| x.own <= 120.0));
    assert!(quick[1].own > quick[0].own && quick[1].own > quick[2].own);
}

#[test]
fn does_not_stall_on_vowel_then_rush_wide_ending() {
    // Liquid flow guarantee: across every duration, visual sweep velocity (ms/px) stays within
    // a 2x smooth band so the light never freezes on a narrow vowel then snaps across wide letters.
    let widths = [10.0, 6.0, 12.0, 10.0, 8.0];
    let boxes: Vec<_> = "night"
        .chars()
        .enumerate()
        .map(|(i, ch)| {
            let x = widths[..i].iter().sum();
            let mut b = LetterBox::new(x, widths[i]);
            b.sound = Some(sound_of(&ch.to_string(), i == 0));
            b
        })
        .collect();
    for duration in [450.0, 600.0, 700.0, 820.0, 1100.0, 2000.0] {
        let sweeps = letter_sweeps(0.0, duration, &boxes, 4.0, &input(true, "night"));
        let pace: Vec<_> = sweeps.iter().enumerate().map(|(i, s)| (s.done - s.reach) / widths[i]).collect();
        let max = pace.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let min = pace.iter().copied().fold(f64::INFINITY, f64::min);
        assert!(max <= 2.1 * min + 1e-6, "duration {duration}: max {max} min {min}");
        if duration <= 700.0 {
            close(sweeps.last().unwrap().done, duration);
        }
    }
}

#[test]
fn holds_held_word_on_stressed_syllable() {
    // 'forever' stresses '-ev-' (syl 2), NOT unstressed '-er'.
    let forever = letter_sweeps(0.0, 1500.0, &sounding_boxes("forever"), 4.0, &input(true, "forever"));
    assert!(forever[3].own > forever[5].own * 2.0, "for-EV-er: ev={} er={}", forever[3].own, forever[5].own);
    // 'beautiful' stresses 'beau-' (syl 1), NOT unstressed '-ful'.
    let beautiful = letter_sweeps(0.0, 1200.0, &sounding_boxes("beautiful"), 4.0, &input(true, "beautiful"));
    let beau = beautiful[1].own + beautiful[2].own + beautiful[3].own;
    assert!(beau > beautiful[7].own * 2.0, "BEAU-ti-ful: beau={beau} ful={}", beautiful[7].own);
    // 'somebody' crosses silent medial 'e' quickly (< 25ms) instead of giving it a full vowel slot.
    let somebody = letter_sweeps(0.0, 1000.0, &sounding_boxes("somebody"), 4.0, &input(true, "somebody"));
    assert!(somebody[3].own <= 25.0, "silent medial e in somebody: {}", somebody[3].own);
    // 'you', 'love', 'time' hold on their single voiced nucleus.
    let you = letter_sweeps(0.0, 1500.0, &sounding_boxes("you"), 4.0, &input(true, "you"));
    assert!(you[1].own + you[2].own > 1350.0);
    let love = letter_sweeps(0.0, 1500.0, &sounding_boxes("love"), 4.0, &input(true, "love"));
    assert!(love[1].own / 1500.0 >= 0.75);
    assert!(love[3].own <= 25.0, "silent final e in love: {}", love[3].own);
    let time = letter_sweeps(0.0, 1500.0, &sounding_boxes("time"), 4.0, &input(true, "time"));
    assert!(time[1].own / 1500.0 >= 0.75);
    // Spanish 'música' puts stress on accented 'ú'; 'siempre' balances 'siem-' and '-pre'.
    let musica = letter_sweeps(0.0, 1100.0, &sounding_boxes("música"), 4.0, &input(false, "música"));
    assert!(musica[1].own > musica[5].own * 2.0, "mú-si-ca: u={} a={}", musica[1].own, musica[5].own);
    let siempre = letter_sweeps(0.0, 1200.0, &sounding_boxes("siempre"), 4.0, &input(false, "siempre"));
    let siem = siempre[1].own + siempre[2].own;
    assert!(siem > 350.0 && siempre[6].own > 250.0, "siempre: siem={siem} e={}", siempre[6].own);
    // French 'rêve' holds accented 'ê' and keeps silent final 'e' crisp!
    let reve = letter_sweeps(0.0, 1400.0, &sounding_boxes("rêve"), 4.0, &input(false, "rêve"));
    assert!(reve[1].own > 1000.0, "French rêve ê={}", reve[1].own);
    assert!(reve[3].own <= 25.0, "French silent final e={}", reve[3].own);
}

#[test]
fn offsets_never_leave_unit_interval_or_go_back() {
    for ms in [1.0, 7.0, 33.0, 101.0, 137.0, 260.0] {
        for sweep in letter_sweeps(0.0, ms, &sounding_boxes("hey!"), 18.0, &SweepInput { bleed: 4.0, ..SweepInput::default() }) {
            let mut last = 0.0;
            for k in sweep.frames {
                if let Some(offset) = k.offset {
                    assert!(offset >= last);
                    assert!(offset <= 1.0);
                    last = offset;
                }
            }
        }
    }
    let mut frames = vec![
        MaskKeyframe { offset: Some(0.0), mask_position: 0.0 },
        MaskKeyframe { offset: Some(1.0000000000000002), mask_position: 0.0 },
        MaskKeyframe { offset: Some(1.0), mask_position: 0.0 },
    ];
    ordered(&mut frames);
    assert_eq!(frames.iter().map(|k| k.offset).collect::<Vec<_>>(), vec![Some(0.0), Some(1.0), Some(1.0)]);
}

#[test]
fn sings_e_in_maybe_and_in_non_english_lines() {
    let maybe = letter_sweeps(0.0, 500.0, &sounding_boxes("maybe"), 4.0, &SweepInput::default());
    assert!(maybe[3].from <= 300.0);
    assert!(maybe[4].own > 70.0);
    let gente = letter_sweeps(0.0, 500.0, &sounding_boxes("gente"), 4.0, &input(false, ""));
    assert!(gente[4].own > 70.0);
    assert_eq!(looks_english(&[w("I ", 0.0, 1.0), w("need ", 1.0, 2.0), w("you", 2.0, 3.0)]), Some(true));
    assert_ne!(looks_english(&[w("toda ", 0.0, 1.0), w("la ", 1.0, 2.0), w("gente", 2.0, 3.0)]), Some(true));
    assert_eq!(looks_english(&[w("Don’t ", 0.0, 1.0), w("leave", 1.0, 2.0)]), Some(true));
    assert_eq!(looks_english(&[w("Time ", 0.0, 1.0), w("after ", 1.0, 2.0), w("time", 2.0, 3.0)]), None);
    assert!(silent_e_word("time"));
    assert!(!silent_e_word("gente"));
    let mut hook: Vec<_> = (0..12).map(|i| w("la ", i as f64, i as f64 + 1.0)).collect();
    hook.extend([w("you ", 20.0, 21.0), w("the ", 21.0, 22.0), w("die", 22.0, 23.0)]);
    assert_eq!(looks_english(&hook), Some(true));
    assert_ne!(looks_english(&[w("Me ", 0.0, 1.0), w("gusta ", 1.0, 2.0), w("la ", 2.0, 3.0), w("gente", 3.0, 4.0)]), Some(true));
    assert_eq!(
        looks_english(&[
            w("Ich ", 0.0, 1.0),
            w("liebe ", 1.0, 2.0),
            w("dich ", 2.0, 3.0),
            w("in ", 3.0, 4.0),
            w("der ", 4.0, 5.0),
            w("Nacht", 5.0, 6.0)
        ]),
        Some(false)
    );
}

#[test]
fn glides_across_mark_inside_word() {
    for word in ["don't", "co-op"] {
        let win = letter_sweeps(0.0, 600.0, &sounding_boxes(word), 4.0, &SweepInput::default());
        for sweep in &win {
            for i in 1..sweep.frames.len() {
                let step = (sweep.frames[i].mask_position - sweep.frames[i - 1].mask_position).abs();
                if sweep.frames[i].offset == sweep.frames[i - 1].offset {
                    assert!(step < 1e-6);
                }
            }
        }
        let mark_index = word.chars().position(|ch| ch == '\'' || ch == '-').unwrap();
        let mark = &win[mark_index];
        assert!(mark.own > 0.0);
        assert!(mark.own <= 30.0);
    }
}

#[test]
fn treats_final_e_in_english_as_silent_and_sung_exceptions() {
    for word in ["dance", "once", "chance"] {
        let win = letter_sweeps(0.0, 1500.0, &sounding_boxes(word), 4.0, &SweepInput::default());
        assert!(win.last().unwrap().own <= 70.0);
    }
    assert!(letter_sweeps(0.0, 1500.0, &sounding_boxes("siempre"), 4.0, &input(false, ""))[6].own > 900.0);
    let karaoke = letter_sweeps(0.0, 2000.0, &sounding_boxes("karaoke"), 4.0, &input(true, "karaoke"));
    assert!(karaoke.last().unwrap().own > 1000.0);
}

#[test]
fn grows_swell_with_how_held_note_is() {
    let peak_lift = |ms: f64| swell_poses(0.0, ms, true, hold_weight(ms), 0.0, 0.0).frames[1].translate_y_em;
    assert_eq!(hold_weight(700.0), 0.0);
    assert_eq!(hold_weight(1300.0), 1.0);
    let mut ms = 705.0;
    while ms <= 1500.0 {
        assert!((peak_lift(ms) - peak_lift(ms - 5.0)).abs() < 0.003);
        ms += 5.0;
    }
    assert!(peak_lift(705.0) > -0.005);
    close(peak_lift(700.0), 0.0);
}

#[test]
fn paces_word_continuously_as_it_gets_longer() {
    let mut last: Option<f64> = None;
    let mut ms = 600.0;
    while ms <= 1500.0 {
        let onset = letter_sweeps(0.0, ms, &sounding_boxes("hello"), 4.0, &SweepInput::default())[4].reach;
        if let Some(last) = last {
            assert!((onset - last).abs() < 10.0, "ms {ms}: onset {onset}, last {last}");
        }
        last = Some(onset);
        ms += 5.0;
    }
}

#[test]
fn ends_kerned_consonant_where_own_stretch_ends() {
    let mut first = LetterBox::new(0.0, 14.0);
    first.sound = Some(Sound::Consonant);
    let mut second = LetterBox::new(10.0, 10.0);
    second.sound = Some(Sound::Vowel);
    let win = letter_sweeps(0.0, 1500.0, &[first, second], 4.0, &SweepInput::default());
    close(win[0].done - win[0].reach, 70.0);
}

#[test]
fn crosses_silent_final_e_quickly_but_keeps_lone_e_vowel() {
    let make = letter_sweeps(0.0, 600.0, &sounding_boxes("make"), 4.0, &SweepInput::default());
    assert!(make[3].own <= 70.0);
    assert!(make[1].own > 350.0);
    let be = letter_sweeps(0.0, 600.0, &sounding_boxes("be"), 4.0, &SweepInput::default());
    assert!(be[1].own > 450.0);
}

#[test]
fn rises_letter_when_middle_of_edge_meets_it() {
    let win = letter_sweeps(0.0, 360.0, &boxes3(), 8.0, &SweepInput { bleed: 2.0, ..SweepInput::default() });
    let second = &win[1];
    assert!(second.reach > second.from);
    assert!(second.reach < second.to);
}

#[test]
fn gives_punctuation_none_of_sung_time() {
    let go = sounding_boxes("“go!”");
    let win = letter_sweeps(0.0, 400.0, &go, 4.0, &SweepInput::default());
    assert_eq!(win[0].own, 0.0);
    assert_eq!(win[3].own, 0.0);
    assert_eq!(win[1].reach, 0.0);
    assert!(win[0].reach <= 0.0);
    close(win[1].own + win[2].own, 400.0);
    assert_eq!(sound_of("—", false), Sound::Silent);
    let what = letter_sweeps(0.0, 400.0, &sounding_boxes("what?!"), 4.0, &SweepInput::default());
    for sweep in &what {
        assert_eq!(sweep.frames.last().unwrap().mask_position, 0.0);
    }
}

#[test]
fn treats_vowels_accented_or_not_and_leading_y() {
    assert!(is_vowel("a", false));
    assert!(is_vowel("é", false));
    assert!(is_vowel("о", false));
    assert!(!is_vowel("t", false));
    assert!(!is_vowel("y", true));
    assert!(is_vowel("y", false));
}

#[test]
fn falls_back_to_even_slices_and_rtl_fill() {
    let empty_boxes = vec![LetterBox::new(0.0, 0.0), LetterBox::new(0.0, 0.0), LetterBox::new(0.0, 0.0)];
    let empty = letter_sweeps(0.0, 300.0, &empty_boxes, 8.0, &SweepInput::default());
    let pairs: Vec<_> = empty.iter().map(|s| [s.reach, s.done]).collect();
    assert_eq!(pairs, vec![[0.0, 100.0], [100.0, 200.0], [200.0, 300.0]]);
    let spans: Vec<_> = empty.iter().map(|s| [s.from, s.to]).collect();
    assert_eq!(spans, pairs);
    let rtl = letter_sweeps(0.0, 300.0, &[LetterBox::new(0.0, 40.0)], 8.0, &SweepInput { rtl: true, ..SweepInput::default() });
    assert_eq!(rtl[0].frames.first().unwrap().mask_position, 0.0);
    assert_eq!(rtl[0].frames.last().unwrap().mask_position, 100.0);
}

#[test]
fn pair_kern_is_how_much_closer_pair_sits() {
    let widths = |text: &str| match text {
        "T" => 10.0,
        "o" => 8.0,
        "To" => 16.5,
        _ => 0.0,
    };
    close(pair_kern(widths, "T", "o"), -1.5);
}

#[test]
fn opens_phrase_after_breath_start_or_other_voice() {
    assert!(opens_phrase(&w("go", 1000.0, 1300.0), None));
    assert!(!opens_phrase(&w("go", 1000.0, 1300.0), Some(1000.0)));
    assert!(!opens_phrase(&w("go", 1000.0, 1300.0), Some(900.0)));
    assert!(opens_phrase(&w("go", 1000.0, 1300.0), Some(700.0)));
    assert!(opens_phrase(&w("go", 10000.0, 10300.0), Some(10600.0)));
    assert!(!opens_phrase(&w("go", 1000.0, 1300.0), Some(1030.0)));
}

#[test]
fn swell_poses_never_duplicate_moments_or_stretch() {
    let mut held = 160.0;
    while held <= 2000.0 {
        let poses = swell_poses(1000.0, 1000.0 + held, true, 1.0, 0.0, 1000.0);
        for i in 1..poses.frames.len() {
            assert!(poses.frames[i].at > poses.frames[i - 1].at, "held {held}");
        }
        assert!(poses.peak - 1000.0 >= (220.0_f64).min(held * 0.45));
        for k in &poses.frames {
            assert!(k.scale >= 1.0);
        }
        for k in &swell_poses(1000.0, 1000.0 + held, false, 1.0, 0.0, 1000.0).frames {
            assert_eq!(k.scale, 1.0);
        }
        let last = poses.frames.last().unwrap();
        assert_eq!(last.translate_y_em, 0.0);
        assert_eq!(last.scale, 1.0);
        if held >= 480.0 {
            assert!(last.at <= 1000.0 + held + 200.0);
        }
        held += 5.0;
    }
    let shifted = swell_poses(1000.0, 2000.0, true, 1.0, 0.5, 860.0);
    assert_eq!(shifted.begin, 860.0);
    assert_eq!(shifted.frames[0].at, 860.0);
    close(shifted.frames[1].scale, 1.045);
    assert!(shifted.frames[1].translate_x_em > 0.0);
    let last = shifted.frames.last().unwrap();
    assert_eq!((last.translate_y_em, last.translate_x_em, last.scale), (0.0, 0.0, 1.0));
}

fn phrase(text: &str, duration: f64, english: bool) -> Vec<cadence_lyrics::timing::LetterSweep> {
    letter_sweeps(0.0, duration, &sounding_boxes(text), 4.0, &input(english, text))
}

#[test]
fn sustained_endings_keep_whole_word_cohesive_without_splitting() {
    for text in ["sustained", "forever", "tonight", "cheerleader", "yourself", "you", "loved", "times", "fair!"] {
        let sweeps = phrase(text, 1800.0, true);
        let first = sweeps[0].sustain.expect("held sustain");
        assert!(first.amount > 0.0, "{text}");
        // Every letter of a held word shares the exact same sustain so the word blooms
        // cohesively as one typographic unit instead of tearing vertically mid-word.
        assert!(sweeps.iter().all(|s| s.sustain == Some(first)), "{text}");
        assert_eq!(first.end, 1800.0);
        for s in &sweeps {
            if s.sound != Sound::Silent {
                assert!(s.reach <= s.sustain.unwrap().start + 1e-6, "{text}: letter reached after sustain start");
            }
        }
    }
}

#[test]
fn keeps_silky_wave_across_mildly_held_hearts() {
    let sweeps = phrase("hearts", 870.0, true);
    assert!(sweeps.last().unwrap().done > 720.0);
    assert!(sweeps[3].reach > 450.0);
}

#[test]
fn shares_stress_across_vowel_pairs_and_preserves_inflections() {
    let need_amt = phrase("need", 960.0, true)[1].sustain.unwrap().amount;
    let but_amt = phrase("but", 960.0, true)[1].sustain.unwrap().amount;
    assert!((need_amt - but_amt).abs() < 0.06 && need_amt > 0.35, "need={need_amt}, but={but_amt}");
    assert_eq!(phrase("kisses", 1500.0, true)[4].sound, Sound::Vowel);
    assert_eq!(phrase("times", 1500.0, false)[3].sound, Sound::Vowel);
    assert_eq!(phrase("loved", 1500.0, true)[3].sound, Sound::Consonant);
    assert!(!is_vowel("й", false));
    assert!(is_vowel("и", false));
}

#[test]
fn never_guesses_stress_for_punctuation_or_short_calls_and_swells_cjk_korean() {
    for text in ["…", "!!!"] {
        assert!(phrase(text, 1500.0, true).iter().all(|s| s.sustain.is_none()));
    }
    // Korean & Japanese multi-character held words now recognize voiced syllables and swell cleanly!
    for text in ["愛してる", "사랑해", "ありがとう"] {
        let sweeps = phrase(text, 1500.0, false);
        assert!(sweeps.last().unwrap().sustain.is_some(), "{text} should swell when held");
        assert!(sweeps.iter().all(|s| s.sound == Sound::Vowel), "{text} should recognize voiced syllables");
    }
    assert!(phrase("night", 350.0, true).iter().all(|s| s.sustain.is_none()));
    assert!(sung_groups(&[w("明日も晴れるかな", 0.0, 3000.0)])[0][0].wrap);
}

#[test]
fn syllable_joined_seams_suppress_double_edge_overlap() {
    let beau = letter_sweeps(
        0.0,
        500.0,
        &sounding_boxes("beau"),
        14.0,
        &SweepInput { english: true, word: "beau".into(), joined_right: true, ..SweepInput::default() },
    );
    let ti = letter_sweeps(
        500.0,
        750.0,
        &sounding_boxes("ti"),
        14.0,
        &SweepInput { english: true, word: "ti".into(), joined_left: true, joined_right: true, ..SweepInput::default() },
    );
    let overlap = beau.last().unwrap().to - ti.first().unwrap().from;
    assert!(overlap <= 85.0, "internal syllable seam overlap should be softened (<=85ms), got {overlap}ms");
}

#[test]
fn leading_space_words_never_merge_or_score_space_as_consonant() {
    let groups = sung_groups(&[w("Hello", 0.0, 400.0), w(" world", 400.0, 900.0)]);
    assert_eq!(groups.len(), 2, "leading space must separate words into 2 groups");
    assert_eq!(groups[0][0].body, "Hello");
    assert_eq!(groups[0][0].space, " ");
    assert_eq!(groups[1][0].body, "world");
    assert_eq!(sound_of(" ", false), Sound::Silent);
}

#[test]
fn keeps_visual_sweep_order_across_transition_into_hold() {
    for text in ["night", "two", "forever", "time", "“echo!”", "sky"] {
        for duration in [0.0, 7.0, 310.0, 699.0, 701.0, 950.0, 1400.0, 4093.0] {
            let sweeps = phrase(text, duration, true);
            for (i, s) in sweeps.iter().enumerate() {
                if i > 0 {
                    assert!(s.reach >= sweeps[i - 1].reach, "{text} {duration} letter {i}");
                }
                assert!(s.to >= s.from);
                assert!(s.frames.iter().all(|k| k.offset.unwrap_or(0.0).is_finite()));
            }
        }
    }
}
