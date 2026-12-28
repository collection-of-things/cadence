use std::collections::HashSet;
use std::fmt::Write as _;
use std::io;

use cadence_protocol::{PlaybackCommand, RemoteActiveOutput, RemotePhoneCommand};
use qrcode::render::Renderer;
use qrcode::render::svg;
use qrcode::{EcLevel, QrCode};

pub(crate) fn secure_bytes<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(bytes)
}

pub(crate) fn random_uuid() -> io::Result<String> {
    let mut b = secure_bytes::<16>()?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    Ok(format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    ))
}

pub(crate) fn random_pairing_code() -> io::Result<String> {
    // Rejection sampling keeps every six-digit code equally likely.
    const VALUES: u64 = u32::MAX as u64 + 1;
    const LIMIT: u64 = VALUES - VALUES % 1_000_000;
    loop {
        let n = u64::from(u32::from_be_bytes(secure_bytes::<4>()?));
        if n < LIMIT {
            return Ok(format!("{:06}", n % 1_000_000));
        }
    }
}

pub(crate) fn random_token() -> io::Result<String> {
    Ok(base64url(&secure_bytes::<32>()?))
}

fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(n >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[n as usize & 63] as char);
        }
    }
    out
}

pub(crate) fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        write!(out, "{b:02x}").expect("writing to a String cannot fail");
    }
    out
}

pub(crate) fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    for pair in text.as_bytes().as_chunks::<2>().0 {
        let hi = hex_digit(pair[0])?;
        let lo = hex_digit(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_encode_with(text: &str, safe: fn(u8) -> bool, space_plus: bool) -> String {
    let mut out = String::new();
    for &b in text.as_bytes() {
        if safe(b) {
            out.push(b as char);
        } else if b == b' ' && space_plus {
            out.push('+');
        } else {
            write!(out, "%{b:02X}").expect("writing to a String cannot fail");
        }
    }
    out
}

/// JavaScript's `encodeURIComponent` byte set.
pub(crate) fn encode_uri_component(text: &str) -> String {
    percent_encode_with(
        text,
        |b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'),
        false,
    )
}

/// `URLSearchParams.toString()` uses the form-url-encoded byte set.
fn form_encode(text: &str) -> String {
    percent_encode_with(text, |b| b.is_ascii_alphanumeric() || matches!(b, b'*' | b'-' | b'.' | b'_'), true)
}

pub(crate) fn remote_artwork_path(track_id: &str) -> String {
    format!("/v1/artwork/{}", encode_uri_component(track_id))
}

pub(crate) fn build_pair_link(hosts: &[String], port: u16, code: &str, name: &str) -> String {
    format!(
        "cadence://pair?h={}&p={}&c={}&n={}",
        form_encode(&hosts.join(",")),
        form_encode(&port.to_string()),
        form_encode(code),
        form_encode(name)
    )
}

pub(crate) fn qr_svg(text: &str) -> Result<String, String> {
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M).map_err(|e| e.to_string())?;
    let colors = code.to_colors();
    Ok(Renderer::<svg::Color>::new(&colors, code.width(), 1).build())
}

pub(crate) fn clean_device_name(raw: &str) -> String {
    let name: String = raw
        .chars()
        .filter(|&ch| {
            let c = ch as u32;
            c >= 0x20 && c != 0x7f
        })
        .collect::<String>()
        .trim()
        .chars()
        .take(60)
        .collect();
    if name.is_empty() { "Phone".into() } else { name }
}

/// Private, non-loopback IPv4 addresses, most likely home-network first.
pub(crate) fn lan_addresses() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(interfaces) = if_addrs::get_if_addrs() {
        for interface in interfaces {
            let if_addrs::IfAddr::V4(addr) = interface.addr else { continue };
            let ip = addr.ip;
            if ip.is_loopback() || ip.octets()[0] == 169 && ip.octets()[1] == 254 {
                continue;
            }
            out.push(ip.to_string());
        }
    }
    let rank = |ip: &str| {
        if ip.starts_with("192.168.") {
            0
        } else if ip.starts_with("10.") {
            1
        } else if ip
            .split('.')
            .take(2)
            .map(str::parse::<u8>)
            .collect::<Result<Vec<_>, _>>()
            .is_ok_and(|p| p[0] == 172 && (16..=31).contains(&p[1]))
        {
            2
        } else {
            3
        }
    };
    let mut seen = HashSet::new();
    out.retain(|ip| seen.insert(ip.clone()));
    out.sort_by_key(|ip| rank(ip));
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteRange {
    pub start: u64,
    pub end: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeParse {
    /// No usable single range was present; serve the whole file. This includes multi-range
    /// requests, which the Electron server deliberately treats as no range.
    None,
    Range(ByteRange),
    Unsatisfiable,
}

/// Digits only, as the TypeScript regex `\d*` accepts; a number too large for u64 saturates, which
/// every caller treats the same as "past the end of the file".
fn parse_digits(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(text.bytes().fold(0u64, |n, b| n.saturating_mul(10).saturating_add(u64::from(b - b'0'))))
}

/// Parse a single-range `Range` header against a file size.
pub fn parse_range(header: Option<&str>, size: u64) -> RangeParse {
    let Some(header) = header else { return RangeParse::None };
    let Some(rest) = header.trim().strip_prefix("bytes=") else { return RangeParse::None };
    let Some((a, b)) = rest.split_once('-') else { return RangeParse::None };
    if (a.is_empty() && b.is_empty()) || !a.bytes().chain(b.bytes()).all(|c| c.is_ascii_digit()) {
        return RangeParse::None;
    }
    if a.is_empty() {
        let suffix = parse_digits(b).unwrap_or(0);
        if suffix == 0 || size == 0 {
            return RangeParse::Unsatisfiable;
        }
        return RangeParse::Range(ByteRange { start: size.saturating_sub(suffix), end: size - 1 });
    }
    let start = parse_digits(a).unwrap_or(0);
    if size == 0 || start >= size {
        return RangeParse::Unsatisfiable;
    }
    let end = parse_digits(b).map_or(size - 1, |end| end.min(size - 1));
    if end < start {
        return RangeParse::Unsatisfiable;
    }
    RangeParse::Range(ByteRange { start, end })
}

pub(crate) fn project_output_position(o: &RemoteActiveOutput, now: f64) -> f64 {
    let pos = o.report.position_ms + if o.report.playing { (now - o.reported_at_ms).max(0.0) } else { 0.0 };
    if o.report.duration_ms > 0.0 { pos.min(o.report.duration_ms) } else { pos }
}

pub(crate) fn to_phone_command(cmd: &PlaybackCommand) -> Option<RemotePhoneCommand> {
    match cmd {
        PlaybackCommand::Play { queue_id } => {
            Some(queue_id.as_ref().map_or(RemotePhoneCommand::Resume, |queue_id| RemotePhoneCommand::Play { queue_id: queue_id.clone() }))
        }
        PlaybackCommand::Pause => Some(RemotePhoneCommand::Pause),
        PlaybackCommand::Resume => Some(RemotePhoneCommand::Resume),
        PlaybackCommand::Stop => Some(RemotePhoneCommand::Stop),
        PlaybackCommand::Next => Some(RemotePhoneCommand::Next),
        PlaybackCommand::Previous => Some(RemotePhoneCommand::Previous),
        PlaybackCommand::Seek { position_ms } => Some(RemotePhoneCommand::Seek { position_ms: *position_ms }),
        PlaybackCommand::SetVolume { volume } => Some(RemotePhoneCommand::SetVolume { volume: volume.clamp(0.0, 1.0) }),
        _ => None,
    }
}
