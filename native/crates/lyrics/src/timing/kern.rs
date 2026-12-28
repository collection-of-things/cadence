//! Kerning measurement for words split into independently moving letters.

/// The kerning between `a` and `b`, in pixels: how much closer they sit together than apart.
/// Negative means they overlap/tighten, as in a usual kerned pair.
pub fn pair_kern(mut measure: impl FnMut(&str) -> f64, a: &str, b: &str) -> f64 {
    measure(&format!("{a}{b}")) - measure(a) - measure(b)
}
