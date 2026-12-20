use std::f64::consts::TAU;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Signal {
    pub t10_ms: f64,
    pub r1: f64,
    pub tr_ms: Option<f64>,
    pub flip_deg: Option<f64>,
}
impl Default for Signal {
    fn default() -> Self {
        Self {
            t10_ms: 1000.,
            r1: 4.5,
            tr_ms: None,
            flip_deg: None,
        }
    }
}
impl Signal {
    pub fn relative(self) -> bool {
        self.tr_ms.is_none() || self.flip_deg.is_none()
    }
    pub fn valid(self) -> bool {
        (1.0..=10000.).contains(&self.t10_ms)
            && (0.01..=100.).contains(&self.r1)
            && self.tr_ms.is_none_or(|tr| (0.01..=1000.).contains(&tr))
            && self.flip_deg.is_none_or(|a| (0.1..=90.).contains(&a))
    }
    pub fn convert(self, samples: &mut [f64]) -> Option<()> {
        let s0 = *samples.first()?;
        if !self.valid() || !s0.is_finite() || s0 <= 0. {
            return None;
        }
        let t10 = self.t10_ms / 1000.;
        let terms = self.tr_ms.zip(self.flip_deg).map(|(tr, a)| {
            let c = a.to_radians().cos();
            let e = (-tr / self.t10_ms).exp();
            (tr / 1000., c, (1. - e) / (1. - c * e))
        });
        for s in samples.iter_mut() {
            if !s.is_finite() || *s <= 0. {
                return None;
            }
            let ratio = *s / s0;
            *s = if let Some((tr, c, base)) = terms {
                let q = ratio * base;
                if q >= 1. {
                    return None;
                }
                let e = (1. - q) / (1. - q * c);
                (-e.ln() / tr - 1. / t10) / self.r1
            } else {
                (ratio - 1.) / (t10 * self.r1)
            };
            if !s.is_finite() {
                return None;
            }
        }
        samples[0] = 0.;
        Some(())
    }
}
pub fn parker(t: f64) -> f64 {
    if t <= 0. {
        return 0.;
    }
    let pulse = |area: f64, center: f64, width: f64| {
        area / (TAU.sqrt() * width) * (-0.5 * ((t - center) / width).powi(2)).exp()
    };
    pulse(0.809, 0.17046, 0.0563)
        + pulse(0.330, 0.365, 0.132)
        + 1.050 * (-0.1685 * t).exp() / (1. + (-38.078 * (t - 0.483)).exp())
}
#[derive(Debug, Clone, Copy)]
pub struct Fit {
    pub ktrans: f64,
    pub ve: f64,
    pub kep: f64,
    pub vp: f64,
}
struct Basis {
    kep: f64,
    kernel: Vec<f64>,
    aa: f64,
    ab: f64,
}
pub struct Model {
    aif: Vec<f64>,
    bb: f64,
    extended: bool,
    bases: Vec<Basis>,
}
fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
impl Model {
    pub fn new(minutes: &[f64], aif: &[f64], extended: bool) -> Option<Self> {
        if minutes.len() != aif.len()
            || !(6..=256).contains(&minutes.len())
            || minutes[0] != 0.
            || aif[0] != 0.
            || minutes
                .windows(2)
                .any(|w| !(1e-6..=10.).contains(&(w[1] - w[0])))
            || aif.iter().any(|x| !x.is_finite() || *x < 0.)
        {
            return None;
        }
        let bb = dot(aif, aif);
        if !bb.is_finite() || bb < 1e-12 {
            return None;
        }
        let mut bases = Vec::new();
        for i in 0..=160 {
            let kep = 0.01 * 1000f64.powf(i as f64 / 160.);
            let mut kernel = vec![0.; aif.len()];
            for j in 1..aif.len() {
                let dt = minutes[j] - minutes[j - 1];
                let x = kep * dt;
                let e = (-x).exp();
                let area = -(-x).exp_m1() / kep;
                let ramp = if x < 1e-4 {
                    dt * (0.5 - x / 6. + x * x / 24.)
                } else {
                    (dt - area) / x
                };
                kernel[j] = kernel[j - 1] * e + area * aif[j - 1] + ramp * (aif[j] - aif[j - 1]);
            }
            let aa = dot(&kernel, &kernel);
            let ab = dot(&kernel, aif);
            if aa > 1e-15 && (!extended || aa * bb - ab * ab > 1e-10 * aa * bb) {
                bases.push(Basis {
                    kep,
                    kernel,
                    aa,
                    ab,
                });
            }
        }
        if bases.is_empty() {
            return None;
        }
        Some(Self {
            aif: aif.to_vec(),
            bb,
            extended,
            bases,
        })
    }
    pub fn fit(&self, tissue: &[f64]) -> Option<Fit> {
        if tissue.len() != self.aif.len() || tissue.iter().any(|x| !x.is_finite()) {
            return None;
        }
        let by = dot(&self.aif, tissue);
        let yy = dot(tissue, tissue);
        if yy < 1e-12 || !yy.is_finite() {
            return None;
        }
        let mut best = None;
        let mut loss = yy;
        for b in &self.bases {
            let ay = dot(&b.kernel, tissue);
            let mut vp = 0.;
            if self.extended {
                vp = ((b.aa * by - b.ab * ay) / (b.aa * self.bb - b.ab * b.ab)).max(0.);
            }
            let ktrans = (ay - b.ab * vp) / b.aa;
            let ve = ktrans / b.kep;
            if ve <= 0. || ve + vp > 1. {
                continue;
            }
            let rss = yy - ktrans * ay - vp * by;
            if rss < loss {
                loss = rss;
                best = Some(Fit {
                    ktrans,
                    ve,
                    kep: b.kep,
                    vp,
                });
            }
        }
        best
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_spgr_phantom() {
        let t: Vec<_> = (0..=90).map(|i| i as f64 / 30.).collect();
        let plasma = |t: f64| 3. * t * (-2. * t).exp();
        let aif: Vec<_> = t.iter().copied().map(plasma).collect();
        for vp in [0., 0.06] {
            let cos = 15f64.to_radians().cos();
            let mut signals: Vec<_> = t
                .iter()
                .map(|&time| {
                    let step = time / 1000.;
                    let ct = vp * plasma(time)
                        + 0.2
                            * step
                            * (0..1000)
                                .map(|k| {
                                    let s = (k as f64 + 0.5) * step;
                                    plasma(s) * (-0.5 * (time - s)).exp()
                                })
                                .sum::<f64>();
                    let e = (-0.004 * (1. + 4.5 * ct)).exp();
                    10000. * (1. - e) / (1. - e * cos)
                })
                .collect();
            let signal = Signal {
                tr_ms: Some(4.),
                flip_deg: Some(15.),
                ..Signal::default()
            };
            signal.convert(&mut signals).unwrap();
            let model = Model::new(&t, &aif, vp > 0.).unwrap();
            let fit = model.fit(&signals).unwrap();
            println!("{fit:?}");
            assert!(
                (fit.ktrans - 0.2).abs() < 0.01
                    && (fit.kep - 0.5).abs() < 0.03
                    && (fit.ve - 0.4).abs() < 0.02
                    && (fit.vp - vp).abs() < 0.02
            );
            assert!(model.fit(&vec![0.; t.len()]).is_none());
        }
    }
    #[test]
    fn invalid_input_and_saturation() {
        assert!(Model::new(&[0.; 8], &[0.; 8], false).is_none());
        assert!(Signal::default().relative());
        assert!(Signal::default().convert(&mut [0., 1.]).is_none());
        assert!(
            Signal {
                tr_ms: Some(4.),
                flip_deg: Some(15.),
                ..Default::default()
            }
            .convert(&mut [1., 10000.])
            .is_none()
        );
        assert_eq!(parker(0.), 0.);
        assert!((parker(0.17046) - 5.99).abs() < 0.1);
    }
}
