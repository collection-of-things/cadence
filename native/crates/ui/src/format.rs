/// `m:ss`, or `h:mm:ss` from an hour up.
pub fn time(ms: f64) -> String {
    let total = if ms.is_finite() && ms > 0.0 { (ms / 1000.0) as u64 } else { 0 };
    let (h, m, s) = (total / 3600, total % 3600 / 60, total % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

#[cfg(test)]
mod tests {
    use super::time;

    #[test]
    fn times() {
        assert_eq!(time(-5.0), "0:00");
        assert_eq!(time(f64::NAN), "0:00");
        assert_eq!(time(254_999.0), "4:14");
        assert_eq!(time(3_605_000.0), "1:00:05");
    }
}
