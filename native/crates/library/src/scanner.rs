use std::error::Error;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{PixelType, Resizer};
use image::ImageEncoder;
use image::codecs::jpeg::JpegEncoder;
use lofty::aac::AacFile;
use lofty::ape::ApeFile;
use lofty::config::ParseOptions;
use lofty::dsf::DsfFile;
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::flac::FlacFile;
use lofty::iff::aiff::AiffFile;
use lofty::iff::dff::DffFile;
use lofty::iff::wav::{WavFile, WavFormat};
use lofty::mp4::{Mp4Codec, Mp4File};
use lofty::mpeg::{Layer, MpegFile, MpegVersion};
use lofty::musepack::MpcFile;
use lofty::ogg::{OpusFile, SpeexFile, VorbisFile};
use lofty::picture::Picture;
use lofty::probe::Probe;
use lofty::tag::{ItemKey, Tag, TagType};
use lofty::wavpack::WavPackFile;
use sha1::{Digest, Sha1};

use crate::db::TrackRecord;

pub(crate) const AUDIO_EXTENSIONS: [&str; 8] = [".flac", ".wav", ".mp3", ".m4a", ".alac", ".aac", ".ogg", ".opus"];
const MAX_LYRICS_BYTES: u64 = 1024 * 1024;
const SCAN_ART_WIDTH: u32 = 512;
const SCAN_ART_JPEG_QUALITY: u8 = 85;

pub(crate) struct Scanner {
    thumbnail_dir: PathBuf,
}

impl Scanner {
    pub fn new(thumbnail_dir: PathBuf) -> Self {
        Self { thumbnail_dir }
    }

    pub fn walk_audio_files(&self, root: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        walk_audio_files_inner(root, &mut out);
        out
    }

    pub fn scan_file(&self, path: &Path) -> Option<TrackRecord> {
        let st = fs::metadata(path).ok()?;
        if !st.is_file() {
            return None;
        }
        let path_string = path_to_string(path);
        let mtime_ms = mtime_ms(&st);
        let size = st.len() as i64;
        match scan_tagged_file(path, &path_string, mtime_ms, size, self) {
            Ok(mut rec) => {
                rec.lyrics = read_lyrics_file(&sidecar_lyrics_path(path)).or(rec.lyrics);
                Some(rec)
            }
            Err(()) => Some(TrackRecord {
                id: track_id_for_path(&path_string),
                path: path_string,
                title: file_stem_string(path),
                artists: Vec::new(),
                artists_text: String::new(),
                primary_artist: "Unknown Artist".to_string(),
                album: None,
                album_artist: None,
                duration_ms: 0,
                track_number: None,
                disc_number: None,
                year: None,
                genre: Vec::new(),
                artwork_path: None,
                format: extension_lower(path).strip_prefix('.').map(str::to_string),
                sample_rate_hz: None,
                bit_depth: None,
                channels: None,
                replay_gain_db: None,
                mtime_ms,
                size,
                availability: "unavailable",
                lyrics: None,
            }),
        }
    }

    fn cache_artwork(&self, path_string: &str, picture: &Picture) -> Option<PathBuf> {
        let data = picture.data();
        if data.is_empty() {
            return None;
        }
        let mime = picture
            .mime_type()
            .map(|m| m.as_str().to_ascii_lowercase())
            .and_then(|m| (m != "image/jpg").then_some(m).or(Some("image/jpeg".to_string())))
            .or_else(|| infer_image_mime(data).map(str::to_string))?;
        let resized = resize_artwork(data);
        let ext = if resized.is_some() {
            ".jpg"
        } else {
            match mime.as_str() {
                "image/png" => ".png",
                "image/jpeg" | "image/jpg" => ".jpg",
                "image/webp" => ".webp",
                _ => ".img",
            }
        };
        let out = self.thumbnail_dir.join(format!("{}{}", sha1_hex(path_string), ext));
        if fs::metadata(&out).is_ok() {
            return Some(out);
        }
        fs::create_dir_all(&self.thumbnail_dir).ok()?;
        let bytes = resized.as_deref().unwrap_or(data);
        let _ = fs::write(&out, bytes);
        Some(out)
    }
}

fn scan_tagged_file(path: &Path, path_string: &str, mtime_ms: i64, size: i64, scanner: &Scanner) -> Result<TrackRecord, ()> {
    let (tagged, codec) = read_audio_file(path).map_err(|_| ())?;
    let common = CommonTags::from_tags(tagged.tags());
    let picture = select_picture(tagged.tags());
    let artwork_path = picture.and_then(|p| scanner.cache_artwork(path_string, p)).map(|p| path_to_string(&p));
    let properties = AudioFile::properties(&tagged);
    let artists = common.artists;
    let artists_text = artists.join("; ");
    let lyrics = common.lyrics.map(|raw| parse_embedded_lyrics(&raw)).filter(|v| !v.is_empty());
    Ok(TrackRecord {
        id: track_id_for_path(path_string),
        path: path_string.to_string(),
        title: common.title.unwrap_or_else(|| file_stem_string(path)),
        primary_artist: common.album_artist.clone().or_else(|| artists.first().cloned()).unwrap_or_else(|| "Unknown Artist".to_string()),
        artists,
        artists_text,
        album: common.album,
        album_artist: common.album_artist,
        duration_ms: (properties.duration().as_secs_f64() * 1000.0).round() as i64,
        track_number: common.track_number,
        disc_number: common.disc_number,
        year: common.year,
        genre: common.genre,
        artwork_path,
        format: Some(codec),
        sample_rate_hz: properties.sample_rate().map(i64::from),
        bit_depth: properties.bit_depth().map(i64::from),
        channels: properties.channels().map(i64::from),
        replay_gain_db: common.replay_gain_db,
        mtime_ms,
        size,
        availability: "available",
        lyrics,
    })
}

fn read_audio_file(path: &Path) -> Result<(TaggedFile, String), Box<dyn Error + Send + Sync>> {
    let probe = Probe::open(path)?.guess_file_type()?;
    let file_type = probe.file_type().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "unknown audio format"))?;
    drop(probe);
    let mut reader = BufReader::new(File::open(path)?);
    let options = ParseOptions::default();
    match file_type {
        FileType::Flac => {
            let parsed = FlacFile::read_from(&mut reader, options)?;
            Ok((parsed.into(), "FLAC".to_string()))
        }
        FileType::Mpeg => {
            let parsed = MpegFile::read_from(&mut reader, options)?;
            let version = match parsed.properties().version() {
                MpegVersion::V1 => "1",
                MpegVersion::V2 => "2",
                MpegVersion::V2_5 => "2.5",
                MpegVersion::V4 => "4",
            };
            let layer = match parsed.properties().layer() {
                Layer::Layer1 => 1,
                Layer::Layer2 => 2,
                Layer::Layer3 => 3,
            };
            let codec = format!("MPEG {version} Layer {layer}");
            Ok((parsed.into(), codec))
        }
        FileType::Mp4 => {
            let parsed = Mp4File::read_from(&mut reader, options)?;
            let codec = match parsed.properties().codec() {
                Some(Mp4Codec::AAC) => "MPEG-4/AAC".to_string(),
                Some(Mp4Codec::ALAC) => "ALAC".to_string(),
                Some(Mp4Codec::MP3) => "MPEG-1 layer 3".to_string(),
                Some(Mp4Codec::FLAC) => "FLAC".to_string(),
                _ => extension_lower(path).strip_prefix('.').unwrap_or("m4a").to_string(),
            };
            Ok((parsed.into(), codec))
        }
        FileType::Wav => {
            let parsed = WavFile::read_from(&mut reader, options)?;
            let codec = match parsed.properties().format() {
                WavFormat::PCM => "PCM".to_string(),
                WavFormat::IEEE_FLOAT => "IEEE_FLOAT".to_string(),
                WavFormat::Other(tag) => format!("non-PCM ({tag})"),
            };
            Ok((parsed.into(), codec))
        }
        FileType::Vorbis => {
            let parsed = VorbisFile::read_from(&mut reader, options)?;
            Ok((parsed.into(), "Vorbis I".to_string()))
        }
        FileType::Opus => {
            let parsed = OpusFile::read_from(&mut reader, options)?;
            Ok((parsed.into(), "Opus".to_string()))
        }
        FileType::Aac => {
            let parsed = AacFile::read_from(&mut reader, options)?;
            Ok((parsed.into(), "AAC".to_string()))
        }
        FileType::Aiff => {
            let parsed = AiffFile::read_from(&mut reader, options)?;
            Ok((parsed.into(), "AIFF".to_string()))
        }
        FileType::Ape => {
            let parsed = ApeFile::read_from(&mut reader, options)?;
            Ok((parsed.into(), "APE".to_string()))
        }
        FileType::Dff => {
            let parsed = DffFile::read_from(&mut reader, options)?;
            Ok((parsed.into(), "DSD".to_string()))
        }
        FileType::Dsf => {
            let parsed = DsfFile::read_from(&mut reader, options)?;
            Ok((parsed.into(), "DSD".to_string()))
        }
        FileType::Mpc => {
            let parsed = MpcFile::read_from(&mut reader, options)?;
            Ok((parsed.into(), "Musepack".to_string()))
        }
        FileType::Speex => {
            let parsed = SpeexFile::read_from(&mut reader, options)?;
            Ok((parsed.into(), "Speex".to_string()))
        }
        FileType::WavPack => {
            let parsed = WavPackFile::read_from(&mut reader, options)?;
            Ok((parsed.into(), "WavPack".to_string()))
        }
        _ => Err(Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData, "unsupported audio format"))),
    }
}

struct CommonTags {
    title: Option<String>,
    artists: Vec<String>,
    album_artist: Option<String>,
    album: Option<String>,
    track_number: Option<i64>,
    disc_number: Option<i64>,
    year: Option<i64>,
    genre: Vec<String>,
    replay_gain_db: Option<f64>,
    lyrics: Option<String>,
}

impl CommonTags {
    fn from_tags(tags: &[Tag]) -> Self {
        let explicit_artists = values_for(tags, ItemKey::TrackArtists);
        let track_artists = values_for(tags, ItemKey::TrackArtist);
        let album_artists = values_for(tags, ItemKey::AlbumArtist);
        let artists = if !explicit_artists.is_empty() {
            split_tag_values(explicit_artists)
        } else if !track_artists.is_empty() {
            split_tag_values(track_artists)
        } else if let Some(album_artist) = album_artists.iter().find(|v| !v.is_empty()) {
            vec![album_artist.clone()]
        } else {
            Vec::new()
        };
        let year = first_for(tags, ItemKey::Year)
            .and_then(|v| parse_int_prefix(&v).filter(|v| *v != 0))
            .or_else(|| first_for(tags, ItemKey::RecordingDate).and_then(|v| parse_year(&v)));
        Self {
            title: first_for(tags, ItemKey::TrackTitle),
            artists,
            album_artist: first_for(tags, ItemKey::AlbumArtist),
            album: first_for(tags, ItemKey::AlbumTitle),
            track_number: first_for(tags, ItemKey::TrackNumber).and_then(|v| parse_number_part(&v)),
            disc_number: first_for(tags, ItemKey::DiscNumber).and_then(|v| parse_number_part(&v)),
            year,
            genre: split_tag_values(values_for(tags, ItemKey::Genre)),
            replay_gain_db: first_for(tags, ItemKey::ReplayGainTrackGain).and_then(|v| replay_gain_db(&v)),
            lyrics: first_for(tags, ItemKey::Lyrics).or_else(|| first_for(tags, ItemKey::UnsyncLyrics)),
        }
    }
}

fn tag_priority(tag_type: TagType) -> u8 {
    match tag_type {
        TagType::Ape => 2,
        TagType::VorbisComments => 3,
        TagType::Id3v2 => 4,
        TagType::RiffInfo => 7,
        TagType::Mp4Ilst => 9,
        TagType::AiffText => 10,
        TagType::Id3v1 => 12,
        _ => 100,
    }
}

fn values_for(tags: &[Tag], key: ItemKey) -> Vec<String> {
    let best = tags.iter().filter(|tag| tag.get(key).is_some()).map(|tag| tag_priority(tag.tag_type())).min();
    let Some(best) = best else { return Vec::new() };
    tags.iter()
        .filter(|tag| tag_priority(tag.tag_type()) == best)
        .flat_map(|tag| tag.get_strings(key).map(str::to_string).collect::<Vec<_>>())
        .collect()
}

fn first_for(tags: &[Tag], key: ItemKey) -> Option<String> {
    values_for(tags, key).into_iter().next()
}

fn split_tag_values(values: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for value in values {
        if value.contains('\0') {
            out.extend(value.split('\0').filter(|part| !part.is_empty()).map(str::to_string));
        } else {
            out.push(value);
        }
    }
    out
}

fn select_picture(tags: &[Tag]) -> Option<&Picture> {
    let mut best = u8::MAX;
    let mut selected = None;
    for tag in tags {
        let priority = tag_priority(tag.tag_type());
        if priority < best && !tag.pictures().is_empty() {
            best = priority;
            selected = tag.pictures().first();
        }
    }
    selected
}

fn resize_artwork(data: &[u8]) -> Option<Vec<u8>> {
    let decoded = image::load_from_memory(data).ok()?;
    let rgb = decoded.to_rgb8();
    let width = rgb.width();
    let height = rgb.height();
    if width == 0 || height == 0 {
        return None;
    }
    let out_width = SCAN_ART_WIDTH;
    let out_height = ((u64::from(height) * u64::from(SCAN_ART_WIDTH) + u64::from(width) / 2) / u64::from(width)).max(1) as u32;
    let src = ImageRef::new(width, height, rgb.as_raw(), PixelType::U8x3).ok()?;
    let mut dst = Image::new(out_width, out_height, PixelType::U8x3);
    Resizer::new().resize(&src, &mut dst, None).ok()?;
    let mut encoded = Vec::new();
    JpegEncoder::new_with_quality(&mut encoded, SCAN_ART_JPEG_QUALITY)
        .write_image(dst.buffer(), out_width, out_height, image::ExtendedColorType::Rgb8)
        .ok()?;
    Some(encoded)
}

fn infer_image_mime(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if data.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if data.len() >= 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" {
        Some("image/webp")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if data.starts_with(b"BM") {
        Some("image/bmp")
    } else {
        None
    }
}

fn replay_gain_db(value: &str) -> Option<f64> {
    let trimmed = value.trim();
    let lower = trimmed.to_ascii_lowercase();
    let numeric = lower.strip_suffix("db").map(str::trim_end).unwrap_or(trimmed);
    let number = parse_float_prefix(numeric)?;
    if !number.is_finite() {
        return None;
    }
    if lower.ends_with("db") {
        if 10f64.powf(number / 20.0) >= 0.0 { Some(number) } else { None }
    } else if number >= 0.0 {
        Some(20.0 * number.log10())
    } else {
        None
    }
}

fn parse_float_prefix(value: &str) -> Option<f64> {
    let mut end = 0;
    let mut chars = value.trim_start().char_indices().peekable();
    let mut seen_digit = false;
    if matches!(chars.peek(), Some((_, '+' | '-'))) {
        let (i, c) = chars.next()?;
        end = i + c.len_utf8();
    }
    while let Some((i, c)) = chars.peek().copied() {
        if c.is_ascii_digit() {
            seen_digit = true;
            end = i + c.len_utf8();
            chars.next();
        } else {
            break;
        }
    }
    if matches!(chars.peek(), Some((_, '.'))) {
        let (i, c) = chars.next()?;
        let mut fraction_end = i + c.len_utf8();
        let mut fraction_digit = false;
        while let Some((j, c)) = chars.peek().copied() {
            if c.is_ascii_digit() {
                fraction_digit = true;
                fraction_end = j + c.len_utf8();
                chars.next();
            } else {
                break;
            }
        }
        if seen_digit || fraction_digit {
            end = fraction_end;
            seen_digit = true;
        }
    }
    if !seen_digit {
        return None;
    }
    let prefix = &value.trim_start()[..end];
    prefix.parse().ok()
}

fn parse_number_part(value: &str) -> Option<i64> {
    parse_int_prefix(value.split('/').next().unwrap_or(value)).filter(|v| *v != 0)
}

fn parse_year(value: &str) -> Option<i64> {
    let first = value.chars().take(4).collect::<String>();
    parse_int_prefix(&first)
}

fn parse_int_prefix(value: &str) -> Option<i64> {
    let trimmed = value.trim_start();
    let (sign, rest) = match trimmed.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    rest[..digits].parse::<i64>().ok().map(|number| sign * number)
}

fn parse_embedded_lyrics(input: &str) -> String {
    let mut synced = Vec::new();
    for line in input.split('\n') {
        if let Some(end) = first_lrc_timestamp_end(line) {
            synced.push(line[end..].trim().to_string());
        }
    }
    if synced.is_empty() { input.trim().to_string() } else { synced.join("\n") }
}

fn first_lrc_timestamp_end(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    for start in 0..bytes.len().saturating_sub(8) {
        if bytes[start] != b'[' {
            continue;
        }
        let valid = bytes.get(start + 1).is_some_and(u8::is_ascii_digit)
            && bytes.get(start + 2).is_some_and(u8::is_ascii_digit)
            && bytes.get(start + 3) == Some(&b':')
            && bytes.get(start + 4).is_some_and(u8::is_ascii_digit)
            && bytes.get(start + 5).is_some_and(u8::is_ascii_digit)
            && bytes.get(start + 6) == Some(&b'.')
            && bytes.get(start + 7).is_some_and(u8::is_ascii_digit)
            && bytes.get(start + 8).is_some_and(u8::is_ascii_digit);
        if !valid {
            continue;
        }
        let mut end = start + 9;
        if bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        if bytes.get(end) == Some(&b']') {
            return Some(end + 1);
        }
    }
    None
}

fn walk_audio_files_inner(path: &Path, out: &mut Vec<PathBuf>) {
    let Ok(st) = fs::metadata(path) else { return };
    if st.is_file() {
        if is_audio_path(path) {
            out.push(path.to_path_buf());
        }
        return;
    }
    if !st.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(path) else { return };
    let mut entries = entries.flatten().collect::<Vec<_>>();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let full = entry.path();
        let Ok(file_type) = entry.file_type() else { continue };
        if file_type.is_dir() {
            walk_audio_files_inner(&full, out);
        } else if file_type.is_file() && is_audio_path(&full) {
            out.push(full);
        }
    }
}

pub(crate) fn is_audio_path(path: &Path) -> bool {
    AUDIO_EXTENSIONS.contains(&extension_lower(path).as_str())
}

pub(crate) fn sidecar_lyrics_path(path: &Path) -> PathBuf {
    path.with_extension("lrc")
}

pub(crate) fn read_lyrics_file(path: &Path) -> Option<String> {
    let st = fs::metadata(path).ok()?;
    if !st.is_file() || st.len() > MAX_LYRICS_BYTES {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let clean = text.strip_prefix('\u{feff}').unwrap_or(&text);
    (clean.trim() != "").then(|| clean.to_string())
}

pub(crate) fn track_id_for_path(path: &str) -> String {
    format!("local:{}", &sha1_hex(path)[..24])
}

fn sha1_hex(text: &str) -> String {
    let digest = Sha1::digest(text.as_bytes());
    let mut out = String::with_capacity(40);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub(crate) fn path_to_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn file_stem_string(path: &Path) -> String {
    path.file_stem().map(|v| v.to_string_lossy().into_owned()).unwrap_or_default()
}

fn extension_lower(path: &Path) -> String {
    path.extension().map(|ext| format!(".{}", ext.to_string_lossy().to_ascii_lowercase())).unwrap_or_default()
}

pub(crate) fn mtime_ms(metadata: &fs::Metadata) -> i64 {
    let Ok(modified) = metadata.modified() else { return 0 };
    match modified.duration_since(UNIX_EPOCH) {
        Ok(duration) => (duration.as_secs_f64() * 1000.0).round() as i64,
        Err(error) => -(error.duration().as_secs_f64() * 1000.0).round() as i64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_match_node_sha1_output() {
        assert_eq!(track_id_for_path("/music/song.flac"), "local:015da69db7e8611fc1a8386f");
        assert_eq!(sha1_hex("/music/song.flac"), "015da69db7e8611fc1a8386fdbffe879440b1ef4");
    }

    #[test]
    fn artwork_cache_file_name_and_resize_are_pinned() {
        let dir = tempfile::tempdir().expect("temp dir");
        let scanner = Scanner::new(dir.path().join("thumbs"));
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&[20u8, 40, 200, 20, 40, 200, 20, 40, 200, 20, 40, 200], 2, 2, image::ExtendedColorType::Rgb8)
            .expect("encode png");
        let picture = Picture::unchecked(png).mime_type(lofty::picture::MimeType::Png).build();
        let out = scanner.cache_artwork("/music/song.flac", &picture).expect("cached artwork");
        assert_eq!(out.file_name().and_then(|n| n.to_str()), Some("015da69db7e8611fc1a8386fdbffe879440b1ef4.jpg"));
        let resized = image::open(&out).expect("resized jpeg");
        assert_eq!((resized.width(), resized.height()), (512, 512));
    }

    #[test]
    fn embedded_lrc_becomes_music_metadata_text() {
        assert_eq!(parse_embedded_lyrics("[00:01.00]One\nplain\n[01:02.500]Two"), "One\nTwo");
        assert_eq!(parse_embedded_lyrics("  plain words  "), "plain words");
    }

    #[test]
    fn numbers_use_the_javascript_parseint_rule() {
        assert_eq!(parse_number_part("3/9"), Some(3));
        assert_eq!(parse_number_part("0/9"), None);
        assert_eq!(parse_number_part(" 12abc"), Some(12));
    }
}
