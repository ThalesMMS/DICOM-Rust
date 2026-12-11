#[derive(Debug, Clone, Default, PartialEq)]
pub struct LeakageFit {
    pub k1: f64,
    pub k2: f64,
    pub corrected: Vec<f64>,
}
pub fn cumulative(values: &[f64], dt: f64, out: &mut Vec<f64>) {
    out.clear();
    let mut sum = 0.0;
    for (i, &v) in values.iter().enumerate() {
        if i > 0 {
            sum += dt * (values[i - 1] + v) / 2.0;
        }
        out.push(sum);
    }
}
pub fn boxerman(tissue: &[f64], reference: &[f64], integral: &[f64]) -> Option<LeakageFit> {
    let n = tissue.len();
    if n < 3 || reference.len() != n || integral.len() != n {
        return None;
    }
    let (mut aa, mut bb, mut ab, mut ay, mut by) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for i in 0..n {
        let (a, b, y) = (reference[i], integral[i], tissue[i]);
        if !(a.is_finite() && b.is_finite() && y.is_finite()) {
            return None;
        }
        aa += a * a;
        bb += b * b;
        ab += a * b;
        ay += a * y;
        by += b * y;
    }
    let det = aa * bb - ab * ab;
    if det.is_nan() || det.abs() <= 1e-12 * aa * bb || det == 0.0 {
        return None;
    }
    let k1 = (ay * bb - by * ab) / det;
    let k2 = -(aa * by - ab * ay) / det;
    let corrected = (0..n).map(|i| tissue[i] + k2 * integral[i]).collect();
    Some(LeakageFit { k1, k2, corrected })
}
