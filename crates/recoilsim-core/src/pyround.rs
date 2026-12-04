//! Python's `round(x, n)` exactly: the decimal nearest the double's exact value (ties to even),
//! read back as a double. Rust's fixed-precision formatting rounds the same way.

pub fn round(x: f64, ndigits: usize) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let s = format!("{x:.ndigits$}");
    let r: f64 = s.parse().unwrap_or(x);
    if r == 0.0 { 0.0f64.copysign(x) } else { r }
}

/// numpy's `ndarray.round(n)` / `np.round`: x * 10^n, rounded half to even, / 10^n (not exact
/// decimal rounding; what the engine's array outputs went through).
pub fn np_round(x: f64, ndigits: i32) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let f = 10f64.powi(ndigits);
    let y = x * f;
    let r = y.round_ties_even();
    r / f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_python() {
        assert_eq!(round(2.5, 0), 2.0);
        assert_eq!(round(3.5, 0), 4.0);
        assert_eq!(round(0.125, 2), 0.12);
        assert_eq!(round(0.1 + 0.2, 12), 0.3);
        assert_eq!(round(1.0 / 60.0, 12), 0.016666666667);
        assert_eq!(round(2.675, 2), 2.67); // 2.675 is just below in binary
    }
}
