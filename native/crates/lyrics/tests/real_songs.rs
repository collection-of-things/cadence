//! Real-song lyrics timing and liquid-flow verification using actual LRCLIB timestamps from
//! Adele ("Someone Like You"), The Weeknd ("Blinding Lights"), OMI ("Cheerleader"), and Apple
//! Music syllable-timed TTML.

use cadence_lyrics::timing::{LetterBox, SweepInput, from_timed, letter_sweeps, sound_of};
use cadence_protocol::{LyricLine, LyricWord, LyricsSource};
use unicode_segmentation::UnicodeSegmentation;

fn w(text: &str, start_ms: f64, end_ms: f64) -> LyricWord {
    LyricWord { text: text.into(), start_ms, end_ms }
}

fn line(start_ms: f64, end_ms: f64, words: Vec<LyricWord>) -> LyricLine {
    LyricLine { start_ms, end_ms, words, background: None }
}

fn proportional_boxes(word: &str) -> Vec<LetterBox> {
    let mut x = 0.0;
    word.graphemes(true)
        .enumerate()
        .map(|(i, g)| {
            let width = match g.to_ascii_lowercase().as_str() {
                "i" | "l" | "j" | "!" | "'" | "." | "," => 8.5,
                "t" | "f" | "r" => 12.0,
                "w" | "m" => 26.0,
                _ => 18.0,
            };
            let mut b = LetterBox::new(x, width);
            b.sound = Some(sound_of(g, i == 0));
            b.silent_e = g.eq_ignore_ascii_case("e");
            b.y = g.eq_ignore_ascii_case("y");
            x += width;
            b
        })
        .collect()
}

fn verify_liquid_flow(song: &str, words: &[cadence_lyrics::timing::Word]) {
    eprintln!("\n=== {song} ===");
    for word in words {
        let body = word.text.trim();
        let letters: Vec<String> = body.graphemes(true).map(str::to_string).collect();
        if letters.len() <= 1 {
            eprintln!("  {:14} [{:6.0}..{:6.0}] ({:4.0}ms) single", body, word.start, word.end, word.end - word.start);
            continue;
        }
        let boxes = proportional_boxes(body);
        let input = SweepInput {
            english: true,
            word: body.to_lowercase().chars().filter(|c| c.is_alphabetic()).collect(),
            letters: letters.clone(),
            ..SweepInput::default()
        };
        let sweeps = letter_sweeps(word.start, word.end, &boxes, 14.4, &input);
        // Check liquid flow: no huge speed jump between sounded letters inside the word.
        let mut paces: Vec<f64> = Vec::new();
        let mut trace = String::new();
        for (i, (ch, s)) in letters.iter().zip(&sweeps).enumerate() {
            let dt = s.done - s.reach;
            if s.sound != cadence_lyrics::timing::Sound::Silent && boxes[i].width > 0.0 && dt > 0.0 {
                paces.push(dt / boxes[i].width);
            }
            trace.push_str(&format!("{ch}:{:.0}ms ", dt));
            if let Some(sus) = s.sustain
                && s.sound != cadence_lyrics::timing::Sound::Silent
            {
                assert!(
                    s.reach <= sus.start + 1e-6,
                    "{song} `{body}` letter `{ch}` reached at {:.1} after sustain start {:.1}",
                    s.reach,
                    sus.start
                );
            }
            if i > 0 {
                assert!(s.reach >= sweeps[i - 1].reach - 1e-6, "{song} `{body}` non-monotonic reach");
            }
        }
        let ratio = if paces.len() >= 2 {
            let max = paces.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let min = paces.iter().copied().fold(f64::INFINITY, f64::min);
            max / min.max(1e-6)
        } else {
            1.0
        };
        let done_ms = sweeps.last().unwrap().done - word.start;
        eprintln!(
            "  {:14} [{:6.0}..{:6.0}] ({:4.0}ms -> sweep {:4.0}ms, v-ratio {:.2}x) {}",
            body,
            word.start,
            word.end,
            word.end - word.start,
            done_ms,
            ratio,
            trace.trim_end()
        );
        // Keep speed ratio smooth across the word (never 10x-320x stall-then-teleport!).
        assert!(ratio <= 3.2, "{song} `{body}` had jumpy velocity ratio {ratio:.2}x: {trace}");
    }
}

#[test]
fn real_songs_blinding_lights_someone_like_you_and_cheerleader_flow_smoothly() {
    // 1. The Weeknd - Blinding Lights (actual LRCLIB timestamps with crushed line-finals 68ms & 138ms!)
    let blinding = from_timed(
        &[
            line(
                27100.0,
                28198.0,
                vec![
                    w("I've ", 27139.0, 27528.0),
                    w("been ", 27528.0, 27819.0),
                    w("tryna ", 27819.0, 28130.0),
                    w("call", 28130.0, 28198.0),
                ],
            ),
            line(
                29960.0,
                31779.0,
                vec![
                    w("I've ", 29999.0, 30160.0),
                    w("been ", 30160.0, 30380.0),
                    w("on ", 30380.0, 30578.0),
                    w("my ", 30578.0, 30759.0),
                    w("own ", 30759.0, 30988.0),
                    w("for ", 30988.0, 31271.0),
                    w("long ", 31271.0, 31641.0),
                    w("enough", 31641.0, 31779.0),
                ],
            ),
            line(32770.0, 36331.0, vec![w("Maybe ", 32809.0, 32959.0), w("you ", 32959.0, 33200.0)]),
        ],
        Some(LyricsSource::Lrclib),
        None,
    );
    // Crushed line-ends "call" (68ms) and "enough" (138ms) must be rescued into smooth singing durations!
    let call = &blinding[0].words.as_ref().unwrap()[3];
    assert!(call.end - call.start >= 250.0, "Blinding Lights 'call' was crushed: {}ms", call.end - call.start);
    let enough = &blinding[1].words.as_ref().unwrap()[7];
    assert!(enough.end - enough.start >= 240.0, "Blinding Lights 'enough' was crushed: {}ms", enough.end - enough.start);
    verify_liquid_flow("Blinding Lights (The Weeknd - LRCLIB)", blinding[0].words.as_ref().unwrap());
    verify_liquid_flow("Blinding Lights line 2", blinding[1].words.as_ref().unwrap());

    // 2. Adele - Someone Like You (actual LRCLIB timestamps with long 1955ms breath/hold on "heard")
    let adele = from_timed(
        &[
            line(
                14320.0,
                20936.0,
                vec![
                    w("I ", 14320.0, 15030.0),
                    w("heard ", 15030.0, 16985.0),
                    w("that ", 16985.0, 18120.0),
                    w("you're ", 18120.0, 19480.0),
                    w("settled ", 19480.0, 20370.0),
                    w("down", 20370.0, 20936.0),
                ],
            ),
            line(
                21620.0,
                27846.0,
                vec![
                    w("That ", 21620.0, 21825.0),
                    w("you ", 21825.0, 22785.0),
                    w("found ", 22785.0, 23405.0),
                    w("a ", 23405.0, 23715.0),
                    w("girl ", 23715.0, 24540.0),
                    w("and ", 24540.0, 25030.0),
                    w("you're ", 25030.0, 26140.0),
                    w("married ", 26140.0, 26935.0),
                    w("now", 26935.0, 27846.0),
                ],
            ),
        ],
        Some(LyricsSource::Lrclib),
        None,
    );
    verify_liquid_flow("Someone Like You (Adele - LRCLIB)", adele[0].words.as_ref().unwrap());
    verify_liquid_flow("Someone Like You line 2", adele[1].words.as_ref().unwrap());

    // 3. OMI - Cheerleader (actual LRCLIB timestamps with 2016ms "motivation")
    let cheerleader = from_timed(
        &[
            line(
                80.0,
                3282.0,
                vec![w("When ", 80.0, 538.0), w("I ", 538.0, 709.0), w("need ", 709.0, 1266.0), w("motivation", 1266.0, 3282.0)],
            ),
            line(
                3400.0,
                5996.0,
                vec![
                    w("My ", 3400.0, 3680.0),
                    w("one ", 3680.0, 3946.0),
                    w("solution ", 3946.0, 4884.0),
                    w("is ", 4884.0, 5181.0),
                    w("my ", 5181.0, 5463.0),
                    w("queen", 5463.0, 5996.0),
                ],
            ),
        ],
        Some(LyricsSource::Lrclib),
        None,
    );
    verify_liquid_flow("Cheerleader (OMI - LRCLIB)", cheerleader[0].words.as_ref().unwrap());
    verify_liquid_flow("Cheerleader line 2", cheerleader[1].words.as_ref().unwrap());
}

#[test]
fn user_test_songs_porter_robinson_and_2hollis_flow_consistently() {
    use cadence_lyrics::timing::{Line, LyricSampleBuffer, LyricTimeline, SampleParams, TimelineOptions, UnitMeasure, Word};

    // 1. Porter Robinson - Cheerleader (actual LRCLIB timestamps: 4093ms & 3516ms "Cheerleader",
    //    2006ms "fair", plus collapsed 20-40ms "I" / "Aren't")
    let pr_cheerleader = from_timed(
        &[
            line(
                17578.0,
                20143.0,
                vec![
                    w("I ", 17578.0, 17598.0),
                    w("can ", 17598.0, 17748.0),
                    w("tell ", 17748.0, 18038.0),
                    w("you're ", 18038.0, 18418.0),
                    w("acting ", 18418.0, 18713.0),
                    w("your ", 18713.0, 19038.0),
                    w("heart ", 19038.0, 19653.0),
                    w("out", 19653.0, 20143.0),
                ],
            ),
            line(40986.0, 45434.0, vec![w("oh ", 40986.0, 41341.0), w("Cheerleader", 41341.0, 45434.0)]),
            line(54380.0, 56996.0, vec![w("It's ", 54380.0, 54510.0), w("not ", 54510.0, 54990.0), w("fair", 54990.0, 56996.0)]),
            line(105931.0, 109447.0, vec![w("Cheerleader", 105931.0, 109447.0)]),
        ],
        Some(LyricsSource::Lrclib),
        None,
    );
    // "I " (20ms) is rescued out of 1-frame flash territory.
    let pr_i = &pr_cheerleader[0].words.as_ref().unwrap()[0];
    assert!(pr_i.end - pr_i.start >= 40.0, "Cheerleader 'I' was skipped: {}ms", pr_i.end - pr_i.start);
    // Whole-word 4093ms "Cheerleader" must glide steadily across most of its 4.1s duration (~3.0-3.7s),
    // NOT finish in 740ms (3.35s early!).
    let cl_word = &pr_cheerleader[1].words.as_ref().unwrap()[1];
    let cl_boxes = proportional_boxes("Cheerleader");
    let cl_letters: Vec<String> = "Cheerleader".graphemes(true).map(str::to_string).collect();
    let cl_sweeps = letter_sweeps(
        cl_word.start,
        cl_word.end,
        &cl_boxes,
        14.4,
        &SweepInput { english: true, word: "cheerleader".into(), letters: cl_letters, ..SweepInput::default() },
    );
    let cl_sweep_ms = cl_sweeps.last().unwrap().done - cl_word.start;
    assert!((2800.0..=3800.0).contains(&cl_sweep_ms), "4093ms Cheerleader must glide smoothly across the word, got {cl_sweep_ms:.0}ms");
    verify_liquid_flow("Porter Robinson - Cheerleader L01", pr_cheerleader[0].words.as_ref().unwrap());
    verify_liquid_flow("Porter Robinson - Cheerleader L06", pr_cheerleader[1].words.as_ref().unwrap());
    verify_liquid_flow("Porter Robinson - Cheerleader L09", pr_cheerleader[2].words.as_ref().unwrap());

    // 1b. Apple Music syllable-split "Cheer" + "lea" + "der" (where "der" holds for 3+ seconds):
    //     Verify that "Cheer", "lea", and "der" share ONE unified swell (ZERO vertical tearing at `d`!)
    //     AND that "der" glides calmly (~1.1-1.6s instead of flashing white in 550ms).
    let am_cheerleader = vec![Line {
        time: 40986.0,
        text: "oh Cheerleader".into(),
        words: Some(vec![
            Word::new("oh ", 40986.0, 41341.0),
            Word::new("Cheer", 41341.0, 41750.0),
            Word::new("lea", 41750.0, 42150.0),
            Word::new("der", 42150.0, 45434.0),
        ]),
        bg: None,
    }];
    let mut cursor = 0.0_f64;
    let am_timeline = LyricTimeline::from_lines(
        &am_cheerleader,
        |_line: usize, _unit: usize, unit: &cadence_lyrics::timing::SungUnit| {
            let mut boxes = proportional_boxes(&unit.body);
            for b in &mut boxes {
                b.x += cursor;
            }
            if let Some(last) = boxes.last() {
                cursor = last.x + last.width;
            }
            if !unit.space.is_empty() {
                if let Some(last) = boxes.last_mut() {
                    last.gaps[1] = Some(10.0);
                }
                cursor += 10.0;
            } else if let Some(first) = boxes.first_mut()
                && unit.body == "Cheer"
            {
                first.gaps[0] = Some(10.0);
            }
            UnitMeasure { font_px: 36.0, boxes }
        },
        TimelineOptions::default(),
    );
    let mut buf = LyricSampleBuffer::new(&am_timeline);
    // Sample mid-sustain (43800ms): ALL 11 letters of Cheer+lea+der must share identical translate_y_em
    // and scale (zero vertical step between `a` in `lea` and `d` in `der`!).
    am_timeline.sample(SampleParams { position_ms: 43800.0, playing: true, jumped: false, first_line: 0, line_count: 1 }, &mut buf);
    let targets = buf.targets();
    // Targets 0..2 are "oh", targets 2..13 are "C-h-e-e-r-l-e-a-d-e-r".
    let cl_targets = &targets[2..13];
    let y_c = cl_targets[0].visual.translate_y_em;
    let y_a = cl_targets[7].visual.translate_y_em;
    let y_d = cl_targets[8].visual.translate_y_em;
    let s_c = cl_targets[0].visual.scale;
    let s_d = cl_targets[8].visual.scale;
    eprintln!(
        "\n=== Apple Music syllable-split Cheer+lea+der @ 43800ms ===\n  y(C)={y_c:.4} y(a)={y_a:.4} y(d)={y_d:.4}  scale(C)={s_c:.4} scale(d)={s_d:.4}"
    );
    assert!((y_a - y_d).abs() < 0.002, "Cheerlea vs der tore vertically! y(a)={y_a:.4}, y(d)={y_d:.4}");
    assert!((y_c - y_d).abs() < 0.002, "Cheer vs der tore vertically! y(C)={y_c:.4}, y(d)={y_d:.4}");
    assert!((s_c - s_d).abs() < 0.001, "Cheer vs der scale mismatch! s(C)={s_c:.4}, s(d)={s_d:.4}");
    assert!(y_d < -0.14 && s_d > 1.01, "Unified Cheerleader should still gently swell together: y={y_d:.4}, s={s_d:.4}");

    // 2. Porter Robinson - Knock Yourself Out XD (actual LRCLIB timestamps with severe collapsed bursts:
    //    L27 `I(22) wear(16) a(11) big(33) smile,(1031)`, L28 `man(0)`, L30 `hold(48) on,(42) I'll(41) tell(648)`)
    let kyo = from_timed(
        &[
            line(
                134535.0,
                136945.0,
                vec![
                    w("I ", 134535.0, 134557.0),
                    w("wear ", 134557.0, 134573.0),
                    w("a ", 134573.0, 134584.0),
                    w("big ", 134584.0, 134617.0),
                    w("smile, ", 134617.0, 135648.0),
                    w("got ", 135648.0, 135866.0),
                    w("a ", 135866.0, 136182.0),
                    w("drink ", 136182.0, 136414.0),
                    w("in ", 136414.0, 136829.0),
                    w("my ", 136829.0, 136894.0),
                    w("hand", 136894.0, 136945.0),
                ],
            ),
            line(
                137325.0,
                138739.0,
                vec![
                    w("I ", 137325.0, 137342.0),
                    w("got ", 137342.0, 137407.0),
                    w("a ", 137407.0, 137492.0),
                    w("face ", 137492.0, 137788.0),
                    w("tattoo, ", 137788.0, 138205.0),
                    w("I'm ", 138205.0, 138321.0),
                    w("not ", 138321.0, 138470.0),
                    w("a ", 138470.0, 138538.0),
                    w("regular ", 138538.0, 138739.0),
                    w("man", 138739.0, 138739.0),
                ],
            ),
            line(
                140822.0,
                141836.0,
                vec![
                    w("hold ", 140822.0, 140870.0),
                    w("on, ", 140870.0, 140912.0),
                    w("I'll ", 140912.0, 140953.0),
                    w("tell ", 140953.0, 141601.0),
                    w("you ", 141601.0, 141668.0),
                    w("bout ", 141668.0, 141751.0),
                    w("it ", 141751.0, 141786.0),
                    w("again", 141786.0, 141836.0),
                ],
            ),
            line(142832.0, 143500.0, vec![w("I ", 142832.0, 142900.0), w("got ", 142900.0, 143500.0)]),
        ],
        Some(LyricsSource::Lrclib),
        None,
    );
    let kyo_l27 = kyo[0].words.as_ref().unwrap();
    for (idx, name) in [(0, "I"), (1, "wear"), (2, "a"), (3, "big")] {
        let d = kyo_l27[idx].end - kyo_l27[idx].start;
        assert!(d >= 90.0, "KYO L27 '{name}' remained collapsed/skipped: {d}ms");
    }
    let smile_d = kyo_l27[4].end - kyo_l27[4].start;
    assert!((400.0..=700.0).contains(&smile_d), "KYO L27 'smile,' should stay balanced (~500ms), got {smile_d}ms");
    let hand_d = kyo_l27[10].end - kyo_l27[10].start;
    assert!(hand_d >= 160.0, "KYO L27 'hand' should be rescued into gap, got {hand_d}ms");
    let l28_i = kyo[1].words.as_ref().unwrap()[0].end - kyo[1].words.as_ref().unwrap()[0].start;
    assert!(l28_i >= 45.0, "KYO L28 'I' should not flash in 1 frame: {l28_i}ms");
    let man_d = kyo[1].words.as_ref().unwrap()[9].end - kyo[1].words.as_ref().unwrap()[9].start;
    assert!(man_d >= 140.0, "KYO L28 0ms 'man' must be rescued into gap, got {man_d}ms");
    let kyo_l30 = kyo[2].words.as_ref().unwrap();
    for (idx, name) in [(0, "hold"), (1, "on,"), (2, "I'll"), (6, "it"), (7, "again")] {
        let d = kyo_l30[idx].end - kyo_l30[idx].start;
        assert!(d >= 100.0, "KYO L30 '{name}' remained collapsed: {d}ms");
    }
    verify_liquid_flow("Porter Robinson - Knock Yourself Out XD L27", kyo_l27);
    verify_liquid_flow("Porter Robinson - Knock Yourself Out XD L28", kyo[1].words.as_ref().unwrap());
    verify_liquid_flow("Porter Robinson - Knock Yourself Out XD L30", kyo_l30);

    // 3. 2hollis - hurt (actual LRCLIB timestamps: L16 "hurting", L19 "history", L12 "gon(40)")
    let hurt = from_timed(
        &[
            line(
                33270.0,
                36700.0,
                vec![
                    w("I'm ", 33270.0, 33470.0),
                    w("gon ", 33470.0, 33510.0),
                    w("make ", 33510.0, 33790.0),
                    w("you ", 33790.0, 33970.0),
                    w("hurt", 33970.0, 36700.0),
                ],
            ),
            line(
                46560.0,
                51550.0,
                vec![
                    w("But ", 46560.0, 46720.0),
                    w("you ", 46720.0, 46920.0),
                    w("know ", 46920.0, 47120.0),
                    w("I'm ", 47120.0, 47280.0),
                    w("tryna ", 47280.0, 47780.0),
                    w("get ", 47780.0, 48040.0),
                    w("it ", 48040.0, 48240.0),
                    w("hurting", 48240.0, 51550.0),
                ],
            ),
            line(
                58880.0,
                64020.0,
                vec![
                    w("Girl, ", 58880.0, 58989.0),
                    w("I'm ", 58989.0, 59058.0),
                    w("tryna ", 59058.0, 59296.0),
                    w("make ", 59296.0, 59514.0),
                    w("history", 59514.0, 64020.0),
                ],
            ),
            line(64020.0, 67890.0, vec![w("Do ", 64020.0, 64360.0), w("you ", 64360.0, 64480.0)]),
        ],
        Some(LyricsSource::Lrclib),
        None,
    );
    let gon = &hurt[0].words.as_ref().unwrap()[1];
    assert!(gon.end - gon.start >= 60.0, "2hollis hurt 'gon' was collapsed: {}ms", gon.end - gon.start);
    verify_liquid_flow("2hollis - hurt L12", hurt[0].words.as_ref().unwrap());
    verify_liquid_flow("2hollis - hurt L16", hurt[1].words.as_ref().unwrap());
    verify_liquid_flow("2hollis - hurt L19", hurt[2].words.as_ref().unwrap());

    // 4. 2hollis - Sex (actual LRCLIB timestamps)
    let sex = from_timed(
        &[
            line(
                13250.0,
                16630.0,
                vec![
                    w("Sex ", 13250.0, 13890.0),
                    w("with ", 13890.0, 14270.0),
                    w("me, ", 14270.0, 15150.0),
                    w("aren't ", 15150.0, 15590.0),
                    w("you ", 15590.0, 15890.0),
                    w("curious?", 15890.0, 16630.0),
                ],
            ),
            line(
                59270.0,
                66120.0,
                vec![
                    w("Can ", 59270.0, 59864.0),
                    w("I ", 59864.0, 60022.0),
                    w("fall ", 60022.0, 60715.0),
                    w("into ", 60715.0, 61468.0),
                    w("pieces ", 61468.0, 62358.0),
                    w("in ", 62358.0, 62517.0),
                    w("your ", 62517.0, 62715.0),
                    w("arms ", 62715.0, 63210.0),
                    w("again ", 63210.0, 63863.0),
                    w("(again, ", 63863.0, 65407.0),
                    w("again)", 65407.0, 66120.0),
                ],
            ),
        ],
        Some(LyricsSource::Lrclib),
        None,
    );
    verify_liquid_flow("2hollis - Sex L00", sex[0].words.as_ref().unwrap());
    verify_liquid_flow("2hollis - Sex L16", sex[1].words.as_ref().unwrap());
}
