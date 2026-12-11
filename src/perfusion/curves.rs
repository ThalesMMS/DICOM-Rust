use super::signal::trapezoid;
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CurveFeatures {
    pub peak: f64,
    pub peak_index: usize,
    pub ttp: f64,
    pub fwhm: f64,
    pub area: f64,
    pub returns: bool,
}
pub fn features(curve: &[f64], dt: f64) -> CurveFeatures {
    if curve.is_empty() || curve.iter().any(|v| !v.is_finite()) {
        return CurveFeatures::default();
    }
    let (mut peak, mut at) = (f64::NEG_INFINITY, 0usize);
    for (i, &v) in curve.iter().enumerate() {
        if v > peak {
            (peak, at) = (v, i);
        }
    }
    if peak.is_nan() || peak <= 0.0 {
        return CurveFeatures::default();
    }
    let half = peak / 2.0;
    let mut first = at;
    while first > 0 && curve[first - 1] >= half {
        first -= 1;
    }
    let mut last = at;
    while last + 1 < curve.len() && curve[last + 1] >= half {
        last += 1;
    }
    let left = if first > 0 {
        let (a, b) = (curve[first - 1], curve[first]);
        (first - 1) as f64 + if b > a { (half - a) / (b - a) } else { 0.0 }
    } else {
        0.0
    };
    let right = if last + 1 < curve.len() {
        let (a, b) = (curve[last], curve[last + 1]);
        last as f64 + if a > b { (a - half) / (a - b) } else { 0.0 }
    } else {
        last as f64
    };
    CurveFeatures {
        peak,
        peak_index: at,
        ttp: at as f64 * dt,
        fwhm: (right - left) * dt,
        area: trapezoid(curve, dt),
        returns: last + 1 < curve.len(),
    }
}
