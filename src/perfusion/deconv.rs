use super::Error;
use super::signal::trapezoid;
use crate::numeric::fft::{Complex, next_power_of_two, transform};
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Method {
    Standard,
    DelayCorrected,
    Circular,
    #[default]
    Oscillation,
}
impl Method {
    pub const ALL: [Method; 4] = [
        Method::Oscillation,
        Method::Circular,
        Method::Standard,
        Method::DelayCorrected,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Standard => "sSVD",
            Method::DelayCorrected => "dc-sSVD",
            Method::Circular => "cSVD",
            Method::Oscillation => "oSVD",
        }
    }
    pub fn default_threshold(self) -> f64 {
        match self {
            Method::Standard => 0.2,
            Method::DelayCorrected => 0.02,
            _ => 0.1,
        }
    }
}
pub const DEFAULT_OSCILLATION_INDEX: f64 = 0.095;
pub const OSCILLATION_THRESHOLDS: [f64; 27] = [
    0.01, 0.02, 0.03, 0.04, 0.05, 0.06, 0.07, 0.08, 0.09, 0.10, 0.15, 0.20, 0.25, 0.30, 0.35, 0.40,
    0.45, 0.50, 0.55, 0.60, 0.65, 0.70, 0.75, 0.80, 0.85, 0.90, 0.95,
];
pub fn oscillation_index(residue: &[f64]) -> f64 {
    let max = residue.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if max.is_nan() || max <= 0.0 || residue.len() < 3 {
        return 0.0;
    }
    let sum: f64 = residue
        .windows(3)
        .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
        .sum();
    sum / (residue.len() as f64 * max)
}
#[derive(Debug, Clone, Default)]
pub struct Residue {
    pub values: Vec<f64>,
    pub maximum: f64,
    pub tmax: f64,
    pub threshold: f64,
    pub oscillation_met: bool,
    spectrum: Vec<Complex>,
    work: Vec<Complex>,
}
#[derive(Debug, Clone)]
pub struct Deconvolver {
    method: Method,
    dt: f64,
    samples: usize,
    threshold: f64,
    oscillation: f64,
    arterial_area: f64,
    arrival: usize,
    inverse: Vec<f64>,
    arterial: Vec<Complex>,
    largest: f64,
}
fn arrival(curve: &[f64]) -> usize {
    let cutoff = 0.005 * curve.iter().copied().fold(0., f64::max);
    curve
        .windows(2)
        .position(|w| w[0] > cutoff && w[1] > cutoff)
        .unwrap_or(0)
}
impl Deconvolver {
    pub fn new(
        aif: &[f64],
        dt: f64,
        method: Method,
        threshold: f64,
        oscillation: f64,
    ) -> Result<Deconvolver, Error> {
        if aif.len() < 3 {
            return Err(Error::new(
                "the arterial curve has fewer than three samples",
            ));
        }
        if dt.is_nan() || dt <= 0.0 || !dt.is_finite() {
            return Err(Error::new("the sampling interval is not positive"));
        }
        if aif.iter().any(|v| !v.is_finite()) {
            return Err(Error::new("the arterial curve has a sample without value"));
        }
        if !(threshold > 0.0 && threshold < 1.0) && method != Method::Oscillation {
            return Err(Error::new("the truncation is not between 0 and 1"));
        }
        if method == Method::Oscillation && (oscillation.is_nan() || oscillation <= 0.0) {
            return Err(Error::new("the oscillation index is not positive"));
        }
        let arterial_area = trapezoid(aif, dt);
        if arterial_area.is_nan() || arterial_area <= 0.0 {
            return Err(Error::new("the arterial curve has no positive area"));
        }
        let n = aif.len();
        let kernel: Vec<f64> = (0..n)
            .map(|m| dt * (aif[m] + if m > 0 { aif[m - 1] } else { 0.0 }) / 2.0)
            .collect();
        let mut out = Deconvolver {
            method,
            dt,
            samples: n,
            threshold,
            oscillation,
            arterial_area,
            arrival: arrival(aif),
            inverse: Vec::new(),
            arterial: Vec::new(),
            largest: 0.0,
        };
        match method {
            Method::Standard | Method::DelayCorrected => {
                let mut a = vec![0.0; n * n];
                for i in 0..n {
                    for j in 0..=i {
                        a[i * n + j] = kernel[i - j];
                    }
                }
                out.inverse = truncated_pseudo_inverse(&a, n, threshold)?;
            }
            Method::Circular | Method::Oscillation => {
                let l = next_power_of_two(2 * n as i64) as usize;
                let mut spectrum = vec![Complex::default(); l];
                for (s, &v) in spectrum.iter_mut().zip(&kernel) {
                    *s = Complex::new(v, 0.0);
                }
                transform(&mut spectrum, false);
                out.largest = spectrum
                    .iter()
                    .map(|c| c.re.hypot(c.im))
                    .fold(0.0, f64::max);
                if out.largest.is_nan() || out.largest <= 0.0 {
                    return Err(Error::new("the arterial curve has no signal"));
                }
                out.arterial = spectrum;
            }
        }
        Ok(out)
    }
    pub fn method(&self) -> Method {
        self.method
    }
    pub fn dt(&self) -> f64 {
        self.dt
    }
    pub fn samples(&self) -> usize {
        self.samples
    }
    pub fn arterial_area(&self) -> f64 {
        self.arterial_area
    }
    pub fn residue_into(&self, tissue: &[f64], out: &mut Residue) {
        out.oscillation_met = true;
        if tissue.len() != self.samples || tissue.iter().any(|v| !v.is_finite()) {
            out.values.clear();
            out.maximum = f64::NAN;
            out.tmax = f64::NAN;
            out.threshold = f64::NAN;
            return;
        }
        match self.method {
            Method::Standard | Method::DelayCorrected => {
                let n = self.samples;
                let lag = if self.method == Method::DelayCorrected {
                    arrival(tissue).saturating_sub(self.arrival + 1)
                } else {
                    0
                };
                let tissue = &tissue[lag..];
                out.values.clear();
                for i in 0..n {
                    let row = &self.inverse[i * n..(i + 1) * n];
                    out.values
                        .push(row.iter().zip(tissue).map(|(a, b)| a * b).sum());
                }
                out.threshold = self.threshold;
                let (max, at) = argmax(&out.values[..n - lag]);
                out.maximum = max;
                out.tmax = (at + lag) as f64 * self.dt;
                if lag > 0 {
                    out.values.rotate_right(lag);
                    out.values[..lag].fill(0.);
                }
            }
            Method::Circular => {
                self.spectrum_of(tissue, out);
                self.circulant(self.threshold, out);
                out.threshold = self.threshold;
            }
            Method::Oscillation => {
                self.spectrum_of(tissue, out);
                out.oscillation_met = false;
                for &t in &OSCILLATION_THRESHOLDS {
                    self.circulant(t, out);
                    out.threshold = t;
                    if oscillation_index(&out.values) <= self.oscillation {
                        out.oscillation_met = true;
                        break;
                    }
                }
            }
        }
    }
    fn spectrum_of(&self, tissue: &[f64], out: &mut Residue) {
        let l = self.arterial.len();
        out.spectrum.clear();
        out.spectrum.resize(l, Complex::default());
        for (s, &v) in out.spectrum.iter_mut().zip(tissue) {
            *s = Complex::new(v, 0.0);
        }
        transform(&mut out.spectrum, false);
    }
    fn circulant(&self, t: f64, out: &mut Residue) {
        let l = self.arterial.len();
        let limit = t * self.largest;
        out.work.clear();
        out.work
            .extend(out.spectrum.iter().zip(&self.arterial).map(|(c, a)| {
                let m2 = a.re * a.re + a.im * a.im;
                if m2.sqrt() < limit || m2 == 0.0 {
                    Complex::default()
                } else {
                    Complex::new(
                        (c.re * a.re + c.im * a.im) / m2,
                        (c.im * a.re - c.re * a.im) / m2,
                    )
                }
            }));
        transform(&mut out.work, true);
        out.values.clear();
        out.values.extend(out.work.iter().map(|c| c.re / l as f64));
        let (max, at) = argmax(&out.values);
        out.maximum = max;
        out.tmax = if at >= l / 2 {
            (at as f64 - l as f64) * self.dt
        } else {
            at as f64 * self.dt
        };
    }
}
fn argmax(values: &[f64]) -> (f64, usize) {
    let (mut max, mut at) = (f64::NEG_INFINITY, 0usize);
    for (i, &v) in values.iter().enumerate() {
        if v > max {
            (max, at) = (v, i);
        }
    }
    (max, at)
}
fn truncated_pseudo_inverse(a: &[f64], n: usize, threshold: f64) -> Result<Vec<f64>, Error> {
    let mut u = vec![0.0; n * n];
    for i in 0..n {
        for j in 0..n {
            u[j * n + i] = a[i * n + j];
        }
    }
    let mut v = vec![0.0; n * n];
    for j in 0..n {
        v[j * n + j] = 1.0;
    }
    let eps = 1e-13;
    let mut converged = false;
    for _sweep in 0..60 {
        let mut rotated = false;
        for p in 0..n {
            for q in p + 1..n {
                let (mut alpha, mut beta, mut gamma) = (0.0, 0.0, 0.0);
                for i in 0..n {
                    let (x, y) = (u[p * n + i], u[q * n + i]);
                    alpha += x * x;
                    beta += y * y;
                    gamma += x * y;
                }
                if gamma == 0.0 || gamma.abs() <= eps * (alpha * beta).sqrt() {
                    continue;
                }
                rotated = true;
                let zeta = (beta - alpha) / (2.0 * gamma);
                let t = zeta.signum() / (zeta.abs() + (1.0 + zeta * zeta).sqrt());
                let c = 1.0 / (1.0 + t * t).sqrt();
                let s = c * t;
                for m in [&mut u, &mut v] {
                    for i in 0..n {
                        let (x, y) = (m[p * n + i], m[q * n + i]);
                        m[p * n + i] = c * x - s * y;
                        m[q * n + i] = s * x + c * y;
                    }
                }
            }
        }
        if !rotated {
            converged = true;
            break;
        }
    }
    if !converged {
        return Err(Error::new(
            "the singular value decomposition did not converge",
        ));
    }
    let sigma: Vec<f64> = (0..n)
        .map(|j| {
            (0..n)
                .map(|i| u[j * n + i] * u[j * n + i])
                .sum::<f64>()
                .sqrt()
        })
        .collect();
    let largest = sigma.iter().copied().fold(0.0, f64::max);
    if largest.is_nan() || largest <= 0.0 {
        return Err(Error::new("the arterial curve has no signal"));
    }
    let mut inverse = vec![0.0; n * n];
    for (j, &s) in sigma.iter().enumerate() {
        if s < threshold * largest || s == 0.0 {
            continue;
        }
        let scale = 1.0 / (s * s);
        for i in 0..n {
            let vi = v[j * n + i] * scale;
            if vi == 0.0 {
                continue;
            }
            for k in 0..n {
                inverse[i * n + k] += vi * u[j * n + k];
            }
        }
    }
    Ok(inverse)
}
