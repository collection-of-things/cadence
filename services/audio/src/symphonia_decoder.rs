//! In-process decoding with Symphonia.
//!
//! FFmpeg remains the compatibility fallback for codecs outside the enabled
//! Symphonia set (notably Opus). This module owns Symphonia's container and
//! codec gaps for music files: ISO/MP4 edit-list and iTunSMPB trims are
//! applied here because Symphonia 0.6 does not implement MP4 edit lists.

use crate::decode::{
    tool_bin, AudioInfo, BitDepth, DecodeRequest, DecodeStream, Decoder, FfmpegDecoder, PcmKind,
};
use anyhow::{anyhow, bail, Context, Result};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use symphonia::core::audio::sample::SampleFormat;
use symphonia::core::audio::Channels;
use symphonia::core::audio::{Audio, GenericAudioSlice};
use symphonia::core::codecs::audio::well_known::*;
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, Track, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// Audio decoded and thrown away before a seek target. Covers the priming of
/// Vorbis (one block), MP3 (bit reservoir) and AAC (overlap-add).
const SEEK_PREROLL_FRAMES: u64 = 8192;

/// Decoder implementation used when the `symphonia-decoder` feature is on.
/// Construction is free; probing/opening falls back to FFmpeg for files
/// Symphonia cannot handle, provided an ffmpeg binary is available.
#[derive(Debug, Default)]
pub struct SymphoniaDecoder;

impl Decoder for SymphoniaDecoder {
    fn probe(&self, path: &Path) -> Result<AudioInfo> {
        ensure_present(path)?;
        match probe_symphonia(path) {
            Ok(info) => Ok(info),
            Err(sym_err) => {
                if ffmpeg_available() {
                    FfmpegDecoder.probe(path).with_context(|| {
                        format!("symphonia could not probe it ({sym_err:#}); ffmpeg fallback also failed")
                    })
                } else {
                    Err(sym_err).with_context(|| {
                        "unsupported or unreadable format, and no ffmpeg binary is available for fallback"
                            .to_string()
                    })
                }
            }
        }
    }

    fn open(&self, req: &DecodeRequest) -> Result<DecodeStream> {
        ensure_present(&req.path)?;
        match open_symphonia(req) {
            Ok(stream) => Ok(stream),
            Err(sym_err) => {
                if ffmpeg_available() {
                    FfmpegDecoder.open(req).with_context(|| {
                        format!("symphonia could not decode it ({sym_err:#}); ffmpeg fallback also failed")
                    })
                } else {
                    Err(sym_err).with_context(|| {
                        "unsupported or undecodable format, and no ffmpeg binary is available for fallback"
                            .to_string()
                    })
                }
            }
        }
    }
}

/// A file that is gone gets a plain message, which the app shows as it is, instead of both decoders'
/// reports.
fn ensure_present(path: &Path) -> Result<()> {
    if path.try_exists().is_ok_and(|present| !present) {
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy();
        bail!("{name} is missing. It may have been moved or deleted.");
    }
    Ok(())
}

fn ffmpeg_available() -> bool {
    std::process::Command::new(tool_bin("ffmpeg"))
        .arg("-version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

struct ProbeResult {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: Track,
    params: AudioCodecParameters,
    info: AudioInfo,
}

fn probe_open(path: &Path) -> Result<ProbeResult> {
    let file =
        std::fs::File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .context("unsupported container format")?;
    let track = format
        .default_track(TrackType::Audio)
        .cloned()
        .ok_or_else(|| anyhow!("no audio track"))?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .cloned()
        .ok_or_else(|| anyhow!("audio track has no codec parameters"))?;
    let decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .context("unsupported audio codec")?;
    let info = make_info(
        path,
        format.as_ref(),
        &track,
        &params,
        decoder.codec_info().short_name,
    )?;
    Ok(ProbeResult {
        format,
        decoder,
        track,
        params,
        info,
    })
}

fn make_info(
    path: &Path,
    format: &dyn FormatReader,
    track: &Track,
    params: &AudioCodecParameters,
    decoder_name: &'static str,
) -> Result<AudioInfo> {
    let sample_rate_hz = params
        .sample_rate
        .or_else(|| track.time_base.map(|tb| tb.denom.get()))
        .ok_or_else(|| anyhow!("could not determine sample rate"))?;
    if sample_rate_hz == 0 {
        bail!("could not determine sample rate");
    }
    let channels = params.channels.as_ref().map(Channels::count).unwrap_or(2) as u32;
    let mp4_gapless = if format.format_info().short_name == "isomp4" {
        read_mp4_gapless(path, sample_rate_hz)
    } else {
        None
    };
    let frames = mp4_gapless
        .map(|g| g.valid_frames)
        .or(track.num_frames)
        .or_else(|| {
            track.duration.and_then(|dur| {
                (dur.get() as u128)
                    .checked_mul(sample_rate_hz as u128)
                    .and_then(|n| u64::try_from(n / 1_000_000_000).ok())
            })
        });
    let duration_ms = frames
        .map(|f| ((f as u128 * 1000 + sample_rate_hz as u128 / 2) / sample_rate_hz as u128) as u64)
        .unwrap_or(0);
    let bit_depth = bit_depth(params);
    Ok(AudioInfo {
        codec: codec_name(params.codec, decoder_name),
        duration_ms,
        sample_rate_hz,
        channels,
        channel_layout: channel_layout(params.channels.as_ref(), channels),
        bit_depth,
    })
}

fn bit_depth(params: &AudioCodecParameters) -> BitDepth {
    // RIFF/AIFF demuxers often omit sample_format even though the PCM codec
    // id carries the width exactly. The integer passthrough decision depends
    // on this label, so derive it before falling back to decoder defaults.
    let pcm_depth = match params.codec {
        c if c == CODEC_ID_PCM_S8 || c == CODEC_ID_PCM_U8 => Some(BitDepth::Int(8)),
        c if c == CODEC_ID_PCM_S16LE
            || c == CODEC_ID_PCM_S16BE
            || c == CODEC_ID_PCM_U16LE
            || c == CODEC_ID_PCM_U16BE
            || c == CODEC_ID_PCM_S16LE_PLANAR
            || c == CODEC_ID_PCM_S16BE_PLANAR
            || c == CODEC_ID_PCM_U16LE_PLANAR
            || c == CODEC_ID_PCM_U16BE_PLANAR =>
        {
            Some(BitDepth::Int(16))
        }
        c if c == CODEC_ID_PCM_S24LE
            || c == CODEC_ID_PCM_S24BE
            || c == CODEC_ID_PCM_U24LE
            || c == CODEC_ID_PCM_U24BE
            || c == CODEC_ID_PCM_S24LE_PLANAR
            || c == CODEC_ID_PCM_S24BE_PLANAR
            || c == CODEC_ID_PCM_U24LE_PLANAR
            || c == CODEC_ID_PCM_U24BE_PLANAR =>
        {
            Some(BitDepth::Int(24))
        }
        c if c == CODEC_ID_PCM_S32LE
            || c == CODEC_ID_PCM_S32BE
            || c == CODEC_ID_PCM_U32LE
            || c == CODEC_ID_PCM_U32BE
            || c == CODEC_ID_PCM_S32LE_PLANAR
            || c == CODEC_ID_PCM_S32BE_PLANAR
            || c == CODEC_ID_PCM_U32LE_PLANAR
            || c == CODEC_ID_PCM_U32BE_PLANAR =>
        {
            Some(BitDepth::Int(32))
        }
        c if c == CODEC_ID_PCM_F32LE
            || c == CODEC_ID_PCM_F32BE
            || c == CODEC_ID_PCM_F64LE
            || c == CODEC_ID_PCM_F64BE =>
        {
            Some(BitDepth::Float)
        }
        _ => None,
    };
    if let Some(depth) = pcm_depth {
        return depth;
    }
    match params.sample_format {
        Some(SampleFormat::F32) | Some(SampleFormat::F64) => BitDepth::Float,
        Some(SampleFormat::U8) | Some(SampleFormat::S8) => BitDepth::Int(8),
        Some(SampleFormat::U16) | Some(SampleFormat::S16) => BitDepth::Int(16),
        Some(SampleFormat::U24) | Some(SampleFormat::S24) => BitDepth::Int(24),
        Some(SampleFormat::U32) | Some(SampleFormat::S32) => BitDepth::Int(32),
        None => match params.codec {
            c if c == CODEC_ID_FLAC || c == CODEC_ID_ALAC => params
                .bits_per_sample
                .filter(|b| *b > 0)
                .map(BitDepth::Int)
                .unwrap_or(BitDepth::Int(16)),
            _ => BitDepth::Float,
        },
    }
}

fn codec_name(
    codec: symphonia::core::codecs::audio::AudioCodecId,
    decoder_name: &'static str,
) -> String {
    use symphonia::core::codecs::audio::AudioCodecId as Id;
    let pcm_name = match codec {
        c if c == CODEC_ID_PCM_S32LE => Some("pcm_s32le"),
        c if c == CODEC_ID_PCM_S32LE_PLANAR => Some("pcm_s32le_planar"),
        c if c == CODEC_ID_PCM_S32BE => Some("pcm_s32be"),
        c if c == CODEC_ID_PCM_S32BE_PLANAR => Some("pcm_s32be_planar"),
        c if c == CODEC_ID_PCM_S24LE => Some("pcm_s24le"),
        c if c == CODEC_ID_PCM_S24LE_PLANAR => Some("pcm_s24le_planar"),
        c if c == CODEC_ID_PCM_S24BE => Some("pcm_s24be"),
        c if c == CODEC_ID_PCM_S24BE_PLANAR => Some("pcm_s24be_planar"),
        c if c == CODEC_ID_PCM_S16LE => Some("pcm_s16le"),
        c if c == CODEC_ID_PCM_S16LE_PLANAR => Some("pcm_s16le_planar"),
        c if c == CODEC_ID_PCM_S16BE => Some("pcm_s16be"),
        c if c == CODEC_ID_PCM_S16BE_PLANAR => Some("pcm_s16be_planar"),
        c if c == CODEC_ID_PCM_S8 => Some("pcm_s8"),
        c if c == CODEC_ID_PCM_S8_PLANAR => Some("pcm_s8_planar"),
        c if c == CODEC_ID_PCM_U32LE => Some("pcm_u32le"),
        c if c == CODEC_ID_PCM_U32BE => Some("pcm_u32be"),
        c if c == CODEC_ID_PCM_U24LE => Some("pcm_u24le"),
        c if c == CODEC_ID_PCM_U24BE => Some("pcm_u24be"),
        c if c == CODEC_ID_PCM_U16LE => Some("pcm_u16le"),
        c if c == CODEC_ID_PCM_U16BE => Some("pcm_u16be"),
        c if c == CODEC_ID_PCM_U8 => Some("pcm_u8"),
        c if c == CODEC_ID_PCM_F32LE => Some("pcm_f32le"),
        c if c == CODEC_ID_PCM_F32BE => Some("pcm_f32be"),
        c if c == CODEC_ID_PCM_F64LE => Some("pcm_f64le"),
        c if c == CODEC_ID_PCM_F64BE => Some("pcm_f64be"),
        c if c == CODEC_ID_PCM_ALAW => Some("pcm_alaw"),
        c if c == CODEC_ID_PCM_MULAW => Some("pcm_mulaw"),
        _ => None,
    };
    if let Some(name) = pcm_name {
        return name.to_string();
    }
    let id: Id = codec;
    if id == CODEC_ID_FLAC {
        "flac".into()
    } else if id == CODEC_ID_MP3 {
        "mp3".into()
    } else if id == CODEC_ID_AAC {
        "aac".into()
    } else if id == CODEC_ID_ALAC {
        "alac".into()
    } else if id == CODEC_ID_VORBIS {
        "vorbis".into()
    } else {
        decoder_name.replace('-', "_")
    }
}

fn channel_layout(channels: Option<&Channels>, count: u32) -> Option<String> {
    use symphonia::core::audio::Position;
    if let Some(Channels::Positioned(pos)) = channels {
        let has = |p: Position| pos.contains(p);
        let side = has(Position::SIDE_LEFT) && has(Position::SIDE_RIGHT);
        return Some(match count {
            1 => "mono".into(),
            2 => "stereo".into(),
            3 => "3.0".into(),
            4 => "quad".into(),
            5 if side => "5.0(side)".into(),
            5 => "5.0".into(),
            6 if side => "5.1(side)".into(),
            6 => "5.1".into(),
            7 => "6.1".into(),
            8 => "7.1".into(),
            _ => return None,
        });
    }
    match count {
        1 => Some("mono".into()),
        2 => Some("stereo".into()),
        _ => None,
    }
}

fn probe_symphonia(path: &Path) -> Result<AudioInfo> {
    Ok(probe_open(path)?.info)
}

fn open_symphonia(req: &DecodeRequest) -> Result<DecodeStream> {
    let probed = probe_open(&req.path)?;
    let info = match &req.info {
        Some(info) => info.clone(),
        None => probed.info.clone(),
    };
    let manual = manual_gapless(&req.path, &probed);
    let rate = probed.info.sample_rate_hz;
    let target_frames = ((req.seek_ms as u128 * rate as u128 + 500) / 1000) as u64;
    let frame_timebase = probed
        .track
        .time_base
        .is_some_and(|tb| tb.numer.get() == 1 && tb.denom.get() == rate);
    let mut reader = SymphoniaStream {
        format: probed.format,
        decoder: probed.decoder,
        params: probed.params,
        track_id: probed.track.id,
        kind: req.kind,
        src_channels: probed.info.channels.max(1) as usize,
        out_channels: req.channels.unwrap_or(probed.info.channels).max(1) as usize,
        pending_f32: Vec::new(),
        pending_i32: Vec::new(),
        pending_pos: 0,
        leading_trim: manual.map(|g| g.delay_frames).unwrap_or(0),
        valid_frames_left: manual.map(|g| g.valid_frames),
        seek_skip: target_frames,
        placed: None,
        emitted_frames: 0,
        eof: false,
    };
    if target_frames > 0 && frame_timebase {
        reader.seek_near(target_frames, manual);
    }
    Ok(DecodeStream::new(info, req.kind, Box::new(reader)))
}

#[derive(Clone, Copy, Debug)]
struct Gapless {
    delay_frames: u64,
    valid_frames: u64,
}

fn manual_gapless(path: &Path, probed: &ProbeResult) -> Option<Gapless> {
    // Symphonia's MP3 and Ogg demuxers already expose trim through packets.
    // ISO/MP4 does not (edits are explicitly unsupported in 0.6), so AAC and
    // ALAC in M4A need the edit-list/iTunSMPB handling below.
    if probed.format.format_info().short_name == "isomp4" {
        return read_mp4_gapless(path, probed.info.sample_rate_hz);
    }
    if probed.params.codec == CODEC_ID_MP3 && probed.track.delay.is_none() {
        return read_prefix_itunsmpb(path);
    }
    None
}

struct SymphoniaStream {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    params: AudioCodecParameters,
    track_id: u32,
    kind: PcmKind,
    src_channels: usize,
    out_channels: usize,
    pending_f32: Vec<f32>,
    pending_i32: Vec<i32>,
    pending_pos: usize,
    leading_trim: u64,
    valid_frames_left: Option<u64>,
    seek_skip: u64,
    /// After a demuxer seek, output is placed by packet timestamps instead of
    /// by counting frames: a codec that needs priming (Vorbis, MP3, AAC)
    /// returns nothing for its first packets, which a count would miscount.
    placed: Option<Placement>,
    emitted_frames: u64,
    eof: bool,
}

#[derive(Clone, Copy)]
struct Placement {
    /// First valid frame to emit.
    target: i64,
    /// Timestamp of valid frame 0 (the encoder delay for formats this module
    /// trims itself, 0 where the demuxer already applies it).
    origin: i64,
}

impl crate::decode::PcmReader for SymphoniaStream {
    fn read_f32(&mut self, buf: &mut [f32]) -> std::io::Result<usize> {
        if self.kind != PcmKind::F32 {
            return Err(std::io::Error::other("wrong sample reader for stream"));
        }
        let mut written = 0;
        while written < buf.len() {
            if self.pending_pos == self.pending_f32.len() {
                self.pending_f32.clear();
                self.pending_pos = 0;
                if !self.fill_pending()? {
                    break;
                }
                if self.pending_f32.is_empty() {
                    continue;
                }
            }
            let n = (buf.len() - written).min(self.pending_f32.len() - self.pending_pos);
            buf[written..written + n]
                .copy_from_slice(&self.pending_f32[self.pending_pos..self.pending_pos + n]);
            self.pending_pos += n;
            written += n;
        }
        Ok(written)
    }

    fn read_s32(&mut self, buf: &mut [i32]) -> std::io::Result<usize> {
        if self.kind != PcmKind::S32 {
            return Err(std::io::Error::other("wrong sample reader for stream"));
        }
        let mut written = 0;
        while written < buf.len() {
            if self.pending_pos == self.pending_i32.len() {
                self.pending_i32.clear();
                self.pending_pos = 0;
                if !self.fill_pending()? {
                    break;
                }
                if self.pending_i32.is_empty() {
                    continue;
                }
            }
            let n = (buf.len() - written).min(self.pending_i32.len() - self.pending_pos);
            buf[written..written + n]
                .copy_from_slice(&self.pending_i32[self.pending_pos..self.pending_pos + n]);
            self.pending_pos += n;
            written += n;
        }
        Ok(written)
    }
}

impl SymphoniaStream {
    /// Jump the demuxer to just before `target` valid frames instead of
    /// decoding everything ahead of it. `SEEK_PREROLL_FRAMES` of audio before
    /// the target is decoded and discarded so primed codecs are settled.
    /// On any failure the stream is left untouched and the caller's
    /// decode-and-discard path stays correct.
    ///
    /// Timestamps are valid-frame indices for formats whose demuxer applies
    /// the encoder delay itself; for the ISO/MP4 and prefix-tag paths this
    /// module trims, timestamp 0 is the first decoded frame.
    fn seek_near(&mut self, target: u64, manual: Option<Gapless>) {
        use symphonia::core::formats::{SeekMode, SeekTo};
        use symphonia::core::units::Timestamp;
        if target <= SEEK_PREROLL_FRAMES {
            return;
        }
        let origin = manual.map_or(0, |g| g.delay_frames);
        let (Ok(target_ts), Ok(origin_ts)) = (i64::try_from(target), i64::try_from(origin)) else {
            return;
        };
        let landing = target_ts - SEEK_PREROLL_FRAMES as i64 + origin_ts;
        let seeked = self.format.seek(
            SeekMode::Accurate,
            SeekTo::Timestamp {
                ts: Timestamp::new(landing),
                track_id: self.track_id,
            },
        );
        if !seeked.is_ok_and(|s| s.track_id == self.track_id) {
            return;
        }
        self.decoder.reset();
        self.leading_trim = 0;
        self.seek_skip = 0;
        self.valid_frames_left = manual.map(|g| g.valid_frames.saturating_sub(target));
        self.placed = Some(Placement {
            target: target_ts,
            origin: origin_ts,
        });
    }

    fn fill_pending(&mut self) -> std::io::Result<bool> {
        if self.eof || self.valid_frames_left == Some(0) {
            return Ok(false);
        }
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => {
                    self.eof = true;
                    return Ok(false);
                }
                Err(SymphoniaError::ResetRequired) => {
                    self.decoder = symphonia::default::get_codecs()
                        .make_audio_decoder(&self.params, &AudioDecoderOptions::default())
                        .map_err(|e| std::io::Error::other(format!("decoder reset failed: {e}")))?;
                    continue;
                }
                Err(e) => return Err(std::io::Error::other(format!("demux failed: {e}"))),
            };
            if packet.track_id != self.track_id {
                continue;
            }
            let decoded = match self.decoder.decode(&packet) {
                Ok(buf) => buf,
                Err(SymphoniaError::DecodeError(_)) | Err(SymphoniaError::IoError(_)) => continue,
                Err(e) => return Err(std::io::Error::other(format!("decode failed: {e}"))),
            };
            let frames = decoded.frames();
            if frames == 0 {
                continue;
            }

            let (start, end, lead_take, seek_take, valid_in_packet) = if let Some(at) = self.placed
            {
                // Positioned after a demuxer seek: place this packet by its
                // timestamp and cut everything before the target.
                let first = packet.pts.get() - at.origin;
                let start = (at.target - first).clamp(0, frames as i64) as usize;
                let end = match self.valid_frames_left {
                    Some(left) => start + left.min((frames - start) as u64) as usize,
                    None => frames,
                };
                if end <= start {
                    continue;
                }
                (start, end, 0, 0, end - start)
            } else {
                // Apply the trims this module owns, then the exact seek skip.
                let mut start = 0usize;
                let mut end = frames;
                let lead_take = (self.leading_trim as usize).min(frames);
                start += lead_take;
                if let Some(left) = self.valid_frames_left {
                    let valid_after_lead = frames.saturating_sub(start) as u64;
                    let keep = valid_after_lead.min(left) as usize;
                    end = start + keep;
                }
                if end <= start {
                    self.leading_trim = self.leading_trim.saturating_sub(lead_take as u64);
                    if let Some(left) = self.valid_frames_left {
                        self.valid_frames_left = Some(left.saturating_sub((end - start) as u64));
                    }
                    continue;
                }
                // Every valid frame in this packet is consumed even when the
                // seek skip discards it; otherwise the end-trim window moves
                // forward by exactly the seek length and padding leaks out.
                let valid_in_packet = end - start;
                let seek_take = (self.seek_skip as usize).min(valid_in_packet);
                start += seek_take;
                if end <= start {
                    self.leading_trim = self.leading_trim.saturating_sub(lead_take as u64);
                    self.seek_skip = self.seek_skip.saturating_sub(seek_take as u64);
                    if let Some(left) = self.valid_frames_left {
                        self.valid_frames_left = Some(left.saturating_sub(valid_in_packet as u64));
                    }
                    continue;
                }
                (start, end, lead_take, seek_take, valid_in_packet)
            };

            let frames_out = end - start;
            let slice = decoded.slice(start..end);
            match self.kind {
                PcmKind::F32 | PcmKind::S16 => {
                    let mut samples = Vec::new();
                    slice.copy_to_vec_interleaved::<f32>(&mut samples);
                    let samples = remap_f32(samples, self.src_channels, self.out_channels);
                    self.pending_f32 = samples;
                }
                PcmKind::S32 => {
                    let samples = copy_i32_exact_or_convert(&slice);
                    let samples = remap_i32(samples, self.src_channels, self.out_channels);
                    self.pending_i32 = samples;
                }
            }
            self.pending_pos = 0;
            self.leading_trim = self.leading_trim.saturating_sub(lead_take as u64);
            self.seek_skip = self.seek_skip.saturating_sub(seek_take as u64);
            if let Some(left) = self.valid_frames_left {
                self.valid_frames_left = Some(left.saturating_sub(valid_in_packet as u64));
            }
            self.emitted_frames += frames_out as u64;
            return Ok(true);
        }
    }
}

/// Copy native signed-32 planes without passing through Symphonia's generic
/// conversion path. The FLAC decoder emits all integer depths left-aligned in
/// i32, and PCM/WAV 32-bit input is already i32; both must retain low bits
/// exactly for transparent integer playback. Other formats use Symphonia's
/// documented conversion.
fn copy_i32_exact_or_convert(slice: &GenericAudioSlice<'_>) -> Vec<i32> {
    if let GenericAudioSlice::S32(native) = slice {
        return native.iter_interleaved().collect();
    }
    let mut samples = Vec::new();
    slice.copy_to_vec_interleaved::<i32>(&mut samples);
    samples
}

fn remap_f32(input: Vec<f32>, src_ch: usize, dst_ch: usize) -> Vec<f32> {
    if src_ch == dst_ch || src_ch == 0 {
        return input;
    }
    let frames = input.len() / src_ch;
    let mut out = Vec::with_capacity(frames * dst_ch);
    for f in 0..frames {
        let frame = &input[f * src_ch..(f + 1) * src_ch];
        if dst_ch == 1 {
            out.push(frame.iter().sum::<f32>() / src_ch as f32);
        } else if src_ch == 1 {
            out.extend(std::iter::repeat_n(frame[0], dst_ch));
        } else {
            for c in 0..dst_ch {
                out.push(frame.get(c).copied().unwrap_or(0.0));
            }
        }
    }
    out
}

fn remap_i32(input: Vec<i32>, src_ch: usize, dst_ch: usize) -> Vec<i32> {
    if src_ch == dst_ch || src_ch == 0 {
        return input;
    }
    let frames = input.len() / src_ch;
    let mut out = Vec::with_capacity(frames * dst_ch);
    for f in 0..frames {
        let frame = &input[f * src_ch..(f + 1) * src_ch];
        if dst_ch == 1 {
            let acc = frame.iter().fold(0f64, |a, s| a + *s as f64 / 2147483648.0) / src_ch as f64;
            out.push(
                (acc * 2147483648.0)
                    .round()
                    .clamp(i32::MIN as f64, i32::MAX as f64) as i32,
            );
        } else if src_ch == 1 {
            out.extend(std::iter::repeat_n(frame[0], dst_ch));
        } else {
            for c in 0..dst_ch {
                out.push(frame.get(c).copied().unwrap_or(0));
            }
        }
    }
    out
}

// --------------------------- ISO/MP4 gapless data --------------------------

fn read_mp4_gapless(path: &Path, sample_rate: u32) -> Option<Gapless> {
    let moov = read_moov(path)?;
    if let Some(g) = parse_itunsmpb(&moov) {
        return Some(g);
    }
    parse_elst_gapless(&moov, sample_rate)
}

fn read_prefix_itunsmpb(path: &Path) -> Option<Gapless> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut buf = vec![0u8; 512 * 1024];
    let n = file.read(&mut buf).ok()?;
    parse_itunsmpb(&buf[..n])
}

fn parse_itunsmpb(buf: &[u8]) -> Option<Gapless> {
    let needle = b"iTunSMPB";
    let at = buf.windows(needle.len()).position(|w| w == needle)?;
    // Apple/Chrome's de-facto layout: after the 8-byte name and 26 bytes of
    // freeform-atom wrapper come hex fields: unused, delay, padding, valid.
    let base = at.checked_add(34)?;
    let hex = |start: usize, len: usize| -> Option<u64> {
        let bytes = buf.get(base + start..base + start + len)?;
        if bytes.iter().any(|b| !b.is_ascii_hexdigit()) {
            return None;
        }
        u64::from_str_radix(std::str::from_utf8(bytes).ok()?, 16).ok()
    };
    let delay = hex(0, 8)?;
    let valid = hex(19, 16)?;
    if valid == 0 {
        return None;
    }
    Some(Gapless {
        delay_frames: delay,
        valid_frames: valid,
    })
}

fn read_moov(path: &Path) -> Option<Vec<u8>> {
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut pos = 0u64;
    while pos + 8 <= len {
        file.seek(SeekFrom::Start(pos)).ok()?;
        let mut head = [0u8; 16];
        file.read_exact(&mut head[..8]).ok()?;
        let mut size = u32::from_be_bytes(head[..4].try_into().ok()?) as u64;
        let kind = <[u8; 4]>::try_from(&head[4..8]).ok()?;
        let mut header = 8u64;
        if size == 1 {
            file.read_exact(&mut head[8..16]).ok()?;
            size = u64::from_be_bytes(head[8..16].try_into().ok()?);
            header = 16;
        } else if size == 0 {
            size = len - pos;
        }
        if size < header || pos.checked_add(size)? > len {
            return None;
        }
        if &kind == b"moov" {
            let payload_len = size - header;
            if payload_len > 128 * 1024 * 1024 {
                return None;
            }
            let mut buf = vec![0u8; payload_len as usize];
            file.read_exact(&mut buf).ok()?;
            return Some(buf);
        }
        pos += size;
    }
    None
}

fn each_atom<'a>(mut buf: &'a [u8], mut f: impl FnMut(&'a [u8], &'a [u8])) {
    while buf.len() >= 8 {
        let mut size = u32::from_be_bytes(buf[..4].try_into().unwrap()) as usize;
        let kind = &buf[4..8];
        let mut header = 8usize;
        if size == 1 {
            if buf.len() < 16 {
                return;
            }
            size = u64::from_be_bytes(buf[8..16].try_into().unwrap()) as usize;
            header = 16;
        } else if size == 0 {
            size = buf.len();
        }
        if size < header || size > buf.len() {
            return;
        }
        f(kind, &buf[header..size]);
        buf = &buf[size..];
    }
}

fn child<'a>(buf: &'a [u8], wanted: &[u8; 4]) -> Option<&'a [u8]> {
    let mut found = None;
    each_atom(buf, |kind, payload| {
        if found.is_none() && kind == wanted {
            found = Some(payload);
        }
    });
    found
}

fn parse_elst_gapless(moov: &[u8], sample_rate: u32) -> Option<Gapless> {
    let movie_timescale = child(moov, b"mvhd").and_then(parse_mvhd_timescale)?;
    let mut result = None;
    each_atom(moov, |kind, trak| {
        if result.is_some() || kind != b"trak" {
            return;
        }
        let Some(mdia) = child(trak, b"mdia") else {
            return;
        };
        let audio = child(mdia, b"hdlr")
            .and_then(|p| p.get(8..12))
            .is_some_and(|h| h == b"soun");
        if !audio {
            return;
        }
        let Some(mdhd) = child(mdia, b"mdhd").and_then(parse_mdhd) else {
            return;
        };
        let Some((segment, media_time)) = child(trak, b"edts")
            .and_then(|edts| child(edts, b"elst"))
            .and_then(parse_elst)
        else {
            return;
        };
        if media_time < 0 {
            return;
        }
        let valid = (segment as u128 * mdhd.timescale as u128 / movie_timescale as u128) as u64;
        let delay = media_time as u64;
        if valid > 0
            && valid
                .checked_add(delay)
                .is_some_and(|sum| sum <= mdhd.duration)
        {
            result = Some(Gapless {
                delay_frames: delay,
                valid_frames: valid,
            });
        }
    });
    // The rate parameter is part of the caller's contract: reject nonsense
    // rather than rescale an already media-timescale value by accident.
    if sample_rate == 0 {
        None
    } else {
        result
    }
}

fn parse_mvhd_timescale(p: &[u8]) -> Option<u32> {
    let version = *p.first()?;
    let timescale = match version {
        0 => u32::from_be_bytes(p.get(12..16)?.try_into().ok()?),
        1 => u32::from_be_bytes(p.get(20..24)?.try_into().ok()?),
        _ => return None,
    };
    (timescale > 0).then_some(timescale)
}

fn parse_mdhd(p: &[u8]) -> Option<Mdhd> {
    let version = *p.first()?;
    let (timescale, duration) = match version {
        0 => (
            u32::from_be_bytes(p.get(12..16)?.try_into().ok()?),
            u32::from_be_bytes(p.get(16..20)?.try_into().ok()?) as u64,
        ),
        1 => (
            u32::from_be_bytes(p.get(20..24)?.try_into().ok()?),
            u64::from_be_bytes(p.get(24..32)?.try_into().ok()?),
        ),
        _ => return None,
    };
    (timescale > 0).then_some(Mdhd {
        timescale,
        duration,
    })
}

struct Mdhd {
    timescale: u32,
    duration: u64,
}

fn parse_elst(p: &[u8]) -> Option<(u64, i64)> {
    let version = *p.first()?;
    let count = u32::from_be_bytes(p.get(4..8)?.try_into().ok()?) as usize;
    let mut at = 8usize;
    for _ in 0..count {
        let (segment, media_time, width) = match version {
            0 => (
                u32::from_be_bytes(p.get(at..at + 4)?.try_into().ok()?) as u64,
                i32::from_be_bytes(p.get(at + 4..at + 8)?.try_into().ok()?) as i64,
                12,
            ),
            1 => (
                u64::from_be_bytes(p.get(at..at + 8)?.try_into().ok()?),
                i64::from_be_bytes(p.get(at + 8..at + 16)?.try_into().ok()?),
                20,
            ),
            _ => return None,
        };
        if media_time >= 0 && segment > 0 {
            return Some((segment, media_time));
        }
        at += width;
    }
    None
}
