//! Symphonia-vs-FFmpeg decoder conformance. Fixtures are generated into a
//! temporary directory because the codecs under test are the decoders, not
//! the container bytes checked into the repository.
#![cfg(feature = "symphonia-decoder")]

use anyhow::Result;
use cadence_audio::decode::{DecodeRequest, Decoder, FfmpegDecoder, PcmKind};
use cadence_audio::symphonia_decoder::SymphoniaDecoder;
use std::path::{Path, PathBuf};
use std::process::Command;

fn ffmpeg_ok() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn fixture_dir() -> Option<PathBuf> {
    if !ffmpeg_ok() {
        eprintln!("ffmpeg not found; skipping Symphonia comparison fixtures");
        return None;
    }
    let dir =
        std::env::temp_dir().join(format!("cadence-symphonia-fixtures-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    Some(dir)
}

fn gen(dir: &Path, name: &str, args: &[&str]) -> PathBuf {
    let out = dir.join(name);
    if out.exists() {
        return out;
    }
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i"])
        .arg("sine=frequency=523.25:duration=2.400:sample_rate=44100")
        .args(args)
        .arg(&out);
    let status = cmd.status().unwrap();
    assert!(
        status.success(),
        "ffmpeg fixture generation failed for {name}"
    );
    out
}

fn decode_all_s32<D: Decoder>(decoder: &D, path: &Path, seek_ms: u64) -> Result<Vec<i32>> {
    let mut stream = decoder.open(&DecodeRequest {
        path: path.to_path_buf(),
        seek_ms,
        kind: PcmKind::S32,
        channels: None,
        info: None,
    })?;
    let mut out = Vec::new();
    let mut buf = vec![0i32; 8192];
    loop {
        let n = stream.read_s32(&mut buf)?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

fn decode_all<D: Decoder>(decoder: &D, path: &Path, seek_ms: u64) -> Result<(Vec<f32>, u64)> {
    let mut stream = decoder.open(&DecodeRequest {
        path: path.to_path_buf(),
        seek_ms,
        kind: PcmKind::F32,
        channels: None,
        info: None,
    })?;
    let mut out = Vec::new();
    let mut buf = vec![0f32; 8192];
    loop {
        let n = stream.read_f32(&mut buf)?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok((out, stream.info.duration_ms))
}

fn compare_lossless(name: &str, args: &[&str]) {
    let Some(dir) = fixture_dir() else { return };
    let path = gen(&dir, name, args);
    let ff = decode_all(&FfmpegDecoder, &path, 0).unwrap();
    let sy = decode_all(&SymphoniaDecoder, &path, 0).unwrap();
    assert_eq!(sy.1, ff.1, "{name}: duration metadata {} vs {}", sy.1, ff.1);
    assert_eq!(sy.0.len(), ff.0.len(), "{name}: decoded sample count");
    let diff_at =
        sy.0.iter()
            .zip(ff.0.iter())
            .position(|(a, b)| a.to_bits() != b.to_bits());
    if let Some(i) = diff_at {
        panic!(
            "{name}: first lossless mismatch at sample {i}: symphonia={:?} ffmpeg={:?}",
            sy.0[i], ff.0[i]
        );
    }
}

#[test]
fn flac_matches_ffmpeg_sample_exactly() {
    compare_lossless("tone.flac", &["-c:a", "flac", "-sample_fmt", "s16"]);
}

#[test]
fn wav_matches_ffmpeg_sample_exactly() {
    compare_lossless("tone.wav", &["-c:a", "pcm_s16le"]);
}

#[test]
fn alac_matches_ffmpeg_sample_exactly() {
    compare_lossless("tone-alac.m4a", &["-c:a", "alac"]);
}

/// Integer path: the 24- and 32-bit transparency tests depend on these being
/// bit-identical to FFmpeg's s32 output, including after a seek.
fn compare_lossless_s32(name: &str, args: &[&str]) {
    let Some(dir) = fixture_dir() else { return };
    let path = gen(&dir, name, args);
    for seek_ms in [0u64, 1000, 2399] {
        let ff = decode_all_s32(&FfmpegDecoder, &path, seek_ms).unwrap();
        let sy = decode_all_s32(&SymphoniaDecoder, &path, seek_ms).unwrap();
        assert_eq!(sy.len(), ff.len(), "{name} @{seek_ms}ms: sample count");
        if let Some(i) = sy.iter().zip(ff.iter()).position(|(a, b)| a != b) {
            panic!(
                "{name} @{seek_ms}ms: first mismatch at {i}: symphonia={} ffmpeg={}",
                sy[i], ff[i]
            );
        }
    }
}

#[test]
fn flac_24_bit_integer_path_matches_ffmpeg() {
    compare_lossless_s32(
        "tone24.flac",
        &[
            "-c:a",
            "flac",
            "-sample_fmt",
            "s32",
            "-bits_per_raw_sample",
            "24",
        ],
    );
}

#[test]
fn wav_24_bit_integer_path_matches_ffmpeg() {
    compare_lossless_s32("tone24.wav", &["-c:a", "pcm_s24le"]);
}

#[test]
fn wav_32_bit_integer_path_matches_ffmpeg() {
    compare_lossless_s32("tone32.wav", &["-c:a", "pcm_s32le"]);
}

#[test]
fn flac_16_bit_integer_path_matches_ffmpeg() {
    compare_lossless_s32("tone16.flac", &["-c:a", "flac", "-sample_fmt", "s16"]);
}

#[test]
fn lossless_seek_is_sample_exact() {
    let Some(dir) = fixture_dir() else { return };
    for (name, args) in [
        ("seek.flac", vec!["-c:a", "flac", "-sample_fmt", "s16"]),
        ("seek.wav", vec!["-c:a", "pcm_s16le"]),
        ("seek-alac.m4a", vec!["-c:a", "alac"]),
        ("seek.aiff", vec!["-c:a", "pcm_s16be"]),
    ] {
        let path = gen(&dir, name, &args);
        let (full, _) = decode_all(&SymphoniaDecoder, &path, 0).unwrap();
        let channels = (full.len() as f64 / (2.4 * 44_100.0)).round() as usize;
        for seek_ms in [1u64, 733, 1500, 2300] {
            let (tail, _) = decode_all(&SymphoniaDecoder, &path, seek_ms).unwrap();
            // The request is rounded to the nearest frame, as FFmpeg's -ss is.
            let start = ((seek_ms * 44_100 + 500) / 1000) as usize * channels;
            assert_eq!(
                tail.len(),
                full.len() - start,
                "{name} @{seek_ms}ms: remaining length"
            );
            assert!(
                tail.iter()
                    .zip(&full[start..])
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "{name} @{seek_ms}ms: samples differ from the tail of a full decode"
            );
        }
    }
}

fn compare_lossy(name: &str, args: &[&str]) {
    let Some(dir) = fixture_dir() else { return };
    let path = gen(&dir, name, args);
    let ff = decode_all(&FfmpegDecoder, &path, 0).unwrap();
    let sy = decode_all(&SymphoniaDecoder, &path, 0).unwrap();
    let diff = sy.0.len() as i64 - ff.0.len() as i64;
    assert!(
        diff.abs() <= 2,
        "{name}: decoded length symphonia={} ffmpeg={} delta={diff}",
        sy.0.len(),
        ff.0.len()
    );
    let ff_seek = decode_all(&FfmpegDecoder, &path, 1000).unwrap();
    let sy_seek = decode_all(&SymphoniaDecoder, &path, 1000).unwrap();
    let seek_diff = sy_seek.0.len() as i64 - ff_seek.0.len() as i64;
    assert!(
        seek_diff.abs() <= 4410,
        "{name}: 1s-seek length symphonia={} ffmpeg={} delta={seek_diff}",
        sy_seek.0.len(),
        ff_seek.0.len()
    );
    // A 1s seek in a 2.4s fixture must leave about 1.4s of audio at the
    // fixture's channel count (the native Vorbis encoder is stereo-only).
    let channels = (ff.0.len() as f64 / (2.4 * 44100.0)).round().max(1.0);
    let expected = (1.4 * 44100.0 * channels) as i64;
    assert!(
        (sy_seek.0.len() as i64 - expected).abs() < 300,
        "{name}: seek position wrong: {} samples after a 1s seek",
        sy_seek.0.len()
    );
}

#[test]
fn mp3_length_and_seek_match_ffmpeg() {
    compare_lossy("tone.mp3", &["-c:a", "libmp3lame", "-q:a", "3"]);
}

#[test]
fn aac_length_and_seek_match_ffmpeg() {
    compare_lossy("tone.aac.m4a", &["-c:a", "aac", "-b:a", "128k"]);
}

#[test]
fn vorbis_length_and_seek_match_ffmpeg() {
    compare_lossy(
        "tone.ogg",
        &["-ac", "2", "-c:a", "vorbis", "-strict", "-2", "-q:a", "4"],
    );
}

#[test]
fn aiff_matches_ffmpeg_sample_exactly() {
    compare_lossless("tone.aiff", &["-c:a", "pcm_s16be"]);
}

#[test]
fn opus_falls_back_to_ffmpeg() {
    let Some(dir) = fixture_dir() else { return };
    let path = gen(
        &dir,
        "tone.opus.ogg",
        &["-c:a", "opus", "-strict", "-2", "-b:a", "64k"],
    );
    let info = SymphoniaDecoder.probe(&path).unwrap();
    assert_eq!(info.codec, "opus");
    let (pcm, _) = decode_all(&SymphoniaDecoder, &path, 0).unwrap();
    assert!(pcm.len() > 80_000);
}
