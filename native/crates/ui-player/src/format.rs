//! Formatting shared by the player and its tests, matching `apps/ui/src/format.ts`.

use cadence_protocol::ArtistRef;

/// `m:ss`, or `h:mm:ss` past an hour. Invalid and negative input is zero, as in React.
pub fn format_time(ms: f64) -> String {
    let ms = if ms.is_finite() && ms >= 0.0 { ms } else { 0.0 };
    let total = (ms / 1000.0).floor() as u64;
    let h = total / 3600;
    let m = total % 3600 / 60;
    let s = total % 60;
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

pub fn artists_line(artists: &[ArtistRef]) -> String {
    let line = artists.iter().map(|artist| artist.name.as_str()).collect::<Vec<_>>().join(", ");
    if line.is_empty() { "Unknown Artist".into() } else { line }
}

/// The seek readout's Unicode minus (U+2212), as in React.
pub fn remaining_text(duration_ms: f64, position_ms: f64) -> String {
    format!("\u{2212}{}", format_time((duration_ms - position_ms).max(0.0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn time_format_matches_react() {
        assert_eq!(format_time(0.0), "0:00");
        assert_eq!(format_time(61_000.0), "1:01");
        assert_eq!(format_time(3_600_000.0 + 62_000.0), "1:01:02");
        assert_eq!(format_time(-1.0), "0:00");
        assert_eq!(remaining_text(61_000.0, 1_000.0), "−1:00");
    }
}
