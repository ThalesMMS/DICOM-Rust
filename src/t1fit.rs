#![forbid(unsafe_code)]
use crate::object::{Object, Tag};
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Acquisition {
    pub ti_ms: Option<f64>,
    pub angle_deg: Option<f64>,
    pub tr_ms: Option<f64>,
}
pub fn acquisition(ds: &Object, frame: i64) -> Acquisition {
    let tag = |e| Tag::new(0x0018, e);
    let timing = ds.functional_group_item(frame, tag(0x9112)).0;
    let modifier = ds.functional_group_item(frame, tag(0x9115)).0;
    let read = |item: Option<&Object>, field, top| {
        item.and_then(|o| o.get_float(tag(field)).ok())
            .or_else(|| ds.get_float(tag(top)).ok())
            .filter(|x| x.is_finite())
    };
    Acquisition {
        ti_ms: read(modifier.as_ref(), 0x9079, 0x82),
        angle_deg: read(timing.as_ref(), 0x1314, 0x1314),
        tr_ms: read(timing.as_ref(), 0x80, 0x80),
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Method {
    InversionRecovery,
    VariableFlipAngle { tr_ms: f64 },
}
#[derive(Debug, Clone, Copy)]
pub struct Fit {
    pub ms: f64,
    pub amplitude: f64,
    pub inversion: f64,
    pub residual: f64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Signal,
    OutOfRange,
    Degenerate,
}
pub fn method(a: &[Acquisition]) -> Option<Method> {
    let distinct = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.dedup_by(|x, y| (*x - *y).abs() < 1e-6);
        v.len()
    };
    if a.iter()
        .all(|p| p.ti_ms.is_some_and(|t| t.is_finite() && t >= 0.))
        && distinct(a.iter().filter_map(|p| p.ti_ms).collect()) >= 3
    {
        return Some(Method::InversionRecovery);
    }
    let tr = a.first()?.tr_ms?;
    (tr > 0.
        && tr.is_finite()
        && a.iter().all(|p| {
            p.angle_deg.is_some_and(|x| x > 0. && x < 180.)
                && p.tr_ms.is_some_and(|v| (v - tr).abs() <= 0.001 * tr)
        })
        && distinct(a.iter().filter_map(|p| p.angle_deg).collect()) >= 2)
        .then_some(Method::VariableFlipAngle { tr_ms: tr })
}
pub struct Plan {
    pub method: Method,
    order: Vec<usize>,
    basis: Vec<(f64, f64)>,
}
impl Plan {
    pub fn new(a: &[Acquisition]) -> Option<Self> {
        let method = method(a)?;
        let mut order: Vec<_> = (0..a.len()).collect();
        if method == Method::InversionRecovery {
            order.sort_by(|&i, &j| a[i].ti_ms.unwrap().total_cmp(&a[j].ti_ms.unwrap()));
        }
        let basis = order
            .iter()
            .map(|&i| match method {
                Method::InversionRecovery => (a[i].ti_ms.unwrap(), 0.),
                Method::VariableFlipAngle { .. } => a[i].angle_deg.unwrap().to_radians().sin_cos(),
            })
            .collect();
        Some(Self {
            method,
            order,
            basis,
        })
    }
    pub fn fit(&self, signal: &[f64]) -> Result<Fit, Failure> {
        if signal.len() != self.order.len()
            || signal.iter().any(|x| !x.is_finite() || *x < 0.)
            || signal.iter().all(|&x| x == signal[0])
        {
            return Err(Failure::Signal);
        }
        let ir = self.method == Method::InversionRecovery;
        let low = self
            .order
            .iter()
            .enumerate()
            .min_by(|(_, i), (_, j)| signal[**i].total_cmp(&signal[**j]))
            .unwrap()
            .0;
        let mut best = None;
        for split in if ir { low..=low + 1 } else { 0..=0 } {
            let y = |i: usize| {
                if i < split {
                    -signal[self.order[i]]
                } else {
                    signal[self.order[i]]
                }
            };
            let evaluate = |log: f64| -> Option<Fit> {
                let ms = log.exp();
                let e = match self.method {
                    Method::InversionRecovery => 0.,
                    Method::VariableFlipAngle { tr_ms } => (-tr_ms / ms).exp(),
                };
                let x = |i: usize| {
                    let (a, b) = self.basis[i];
                    if ir {
                        (-a / ms).exp()
                    } else {
                        a * (1. - e) / (1. - b * e)
                    }
                };
                let (mut sx, mut sy, mut xx, mut xy) = (0., 0., 0., 0.);
                for i in 0..signal.len() {
                    let v = x(i);
                    sx += v;
                    sy += y(i);
                    xx += v * v;
                    xy += v * y(i);
                }
                let n = signal.len() as f64;
                let (a, b) = if ir {
                    let det = n * xx - sx * sx;
                    if det <= 1e-16 {
                        return None;
                    }
                    ((sy * xx - sx * xy) / det, (sy * sx - n * xy) / det)
                } else {
                    (xy / xx, 0.)
                };
                if a <= 0. || (ir && b <= 0.) {
                    return None;
                }
                let residual = (0..signal.len())
                    .map(|i| {
                        let calculated = if ir { a - b * x(i) } else { a * x(i) };
                        (y(i) - calculated).powi(2)
                    })
                    .sum::<f64>();
                residual.is_finite().then_some(Fit {
                    ms,
                    amplitude: a,
                    inversion: b,
                    residual,
                })
            };
            let cost = |log| evaluate(log).map_or(f64::INFINITY, |f| f.residual);
            let step = 10_f64.ln() / 10.;
            let Some((i, _)) = (-4..=45)
                .map(|i| (i, cost(f64::from(i) * step)))
                .filter(|(_, c)| c.is_finite())
                .min_by(|a, b| a.1.total_cmp(&b.1))
            else {
                continue;
            };
            let mut l = f64::from(i - 1) * step;
            let mut r = f64::from(i + 1) * step;
            let g = 0.6180339887498949;
            let (mut u, mut v) = (r - g * (r - l), l + g * (r - l));
            let (mut cu, mut cv) = (cost(u), cost(v));
            for _ in 0..44 {
                if cu < cv {
                    r = v;
                    v = u;
                    cv = cu;
                    u = r - g * (r - l);
                    cu = cost(u);
                } else {
                    l = u;
                    u = v;
                    cu = cv;
                    v = l + g * (r - l);
                    cv = cost(v);
                }
            }
            if let Some(fit) = evaluate((l + r) * 0.5)
                && best.is_none_or(|prior: Fit| fit.residual < prior.residual)
            {
                best = Some(fit);
            }
        }
        let fit = best.ok_or(Failure::Degenerate)?;
        if !(1. - 1e-8..=10000.0001).contains(&fit.ms) {
            return Err(Failure::OutOfRange);
        }
        Ok(Fit {
            ms: fit.ms.clamp(1., 10000.),
            ..fit
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const TI: [f64; 7] = [50., 100., 200., 400., 800., 1600., 3200.];
    const FA: [f64; 5] = [2., 5., 10., 15., 20.];
    fn noise(seed: &mut u64, sigma: f64) -> f64 {
        let mut sum = 0.;
        for _ in 0..12 {
            *seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            sum += (*seed >> 11) as f64 / (1u64 << 53) as f64;
        }
        (sum - 6.) * sigma
    }
    fn ir(t: &[f64]) -> Plan {
        Plan::new(
            &t.iter()
                .map(|x| Acquisition {
                    ti_ms: Some(*x),
                    ..Default::default()
                })
                .collect::<Vec<_>>(),
        )
        .unwrap()
    }
    fn fa(t: &[f64], tr: f64) -> Plan {
        Plan::new(
            &t.iter()
                .map(|x| Acquisition {
                    angle_deg: Some(*x),
                    tr_ms: Some(tr),
                    ..Default::default()
                })
                .collect::<Vec<_>>(),
        )
        .unwrap()
    }
    #[test]
    fn inversion_and_imperfect_null() {
        let mut seed = 1;
        for (b, t) in [
            (2000., 100.),
            (2000., 300.),
            (2000., 800.),
            (2000., 1500.),
            (2000., 3000.),
            (1700., 600.),
            (2000., 400. / 2f64.ln()),
        ] {
            let y = TI.map(|x| (1000. - b * (-x / t).exp()).abs());
            let fit = ir(&TI).fit(&y).unwrap();
            assert!(
                (fit.ms / t - 1.).abs() < 1e-4
                    && (fit.amplitude / 1000. - 1.).abs() < 1e-4
                    && (fit.inversion / b - 1.).abs() < 1e-4
            );
            if [300., 800., 1500.].contains(&t) {
                let noisy = y.map(|v| (v + noise(&mut seed, 10.)).abs());
                assert!((ir(&TI).fit(&noisy).unwrap().ms / t - 1.).abs() < 0.05);
            }
        }
        let times = [50., 100., 200., 400., 800., 1600., 3200., 12000., 30000.];
        let y = times.map(|x: f64| (1000. - 2000. * (-x / 20000.).exp()).abs());
        assert_eq!(ir(&times).fit(&y).unwrap_err(), Failure::OutOfRange);
        assert!(ir(&TI).fit(&[f64::NAN; 7]).is_err());
        assert!(ir(&TI).fit(&[1., 2.]).is_err());
    }
    #[test]
    fn spoiled_gradient_echo_and_noise() {
        let mut seed = 7;
        for t in [300., 800., 1500., 3000., 1200., 500., 1000., 2000.] {
            let (angles, tr): (&[f64], f64) = if t == 1200. {
                (&[3., 17.], 10.)
            } else {
                (&FA, 15.)
            };
            let e = (-tr / t).exp();
            let y: Vec<_> = angles
                .iter()
                .map(|a| {
                    let (s, c) = a.to_radians().sin_cos();
                    1000. * s * (1. - e) / (1. - c * e)
                })
                .collect();
            let model = fa(angles, tr);
            let fit = model.fit(&y).unwrap();
            assert!((fit.ms / t - 1.).abs() < 1e-6 && (fit.amplitude / 1000. - 1.).abs() < 1e-6);
            if [500., 1000., 2000.].contains(&t) {
                let noisy: Vec<_> = y.iter().map(|v| v + noise(&mut seed, 0.2)).collect();
                let fit = model.fit(&noisy).unwrap();
                assert!((fit.ms / t - 1.).abs() < 0.05);
                let points: Vec<_> = angles
                    .iter()
                    .zip(&noisy)
                    .map(|(a, y)| (y / a.to_radians().tan(), y / a.to_radians().sin()))
                    .collect();
                let n = points.len() as f64;
                let mx = points.iter().map(|p| p.0).sum::<f64>() / n;
                let my = points.iter().map(|p| p.1).sum::<f64>() / n;
                let slope = points.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum::<f64>()
                    / points.iter().map(|p| (p.0 - mx).powi(2)).sum::<f64>();
                let linear = angles
                    .iter()
                    .zip(&noisy)
                    .map(|(a, y)| {
                        (y - (my - slope * mx) * a.to_radians().sin()
                            / (1. - slope * a.to_radians().cos()))
                        .powi(2)
                    })
                    .sum::<f64>();
                assert!(fit.residual <= linear * (1. + 1e-9));
            }
        }
        let growing = FA.map(|a| 1000. * a.to_radians().sin().powi(2));
        assert!(!matches!(fa(&FA, 15.).fit(&growing), Err(Failure::Signal)));
    }
    #[test]
    fn classic_and_enhanced_timing() {
        let tag = |e| Tag::new(0x18, e);
        let mut ds = Object::new();
        assert_eq!(acquisition(&ds, 0), Acquisition::default());
        ds.set_ds(tag(0x82), &[900., 1200.]).unwrap();
        ds.set_ds(tag(0x80), &[12.]).unwrap();
        ds.set_ds(tag(0x1314), &[4.]).unwrap();
        assert_eq!(
            acquisition(&ds, 0),
            Acquisition {
                ti_ms: Some(900.),
                tr_ms: Some(12.),
                angle_deg: Some(4.)
            }
        );
        let mut enhanced = Object::new();
        let mut timing = Object::new();
        timing.set_ds(tag(0x80), &[15.]).unwrap();
        timing.set_ds(tag(0x1314), &[7.]).unwrap();
        let mut shared = Object::new();
        shared.set_sequence(tag(0x9112), &[Some(&timing)]);
        enhanced.set_sequence(Tag::new(0x5200, 0x9229), &[Some(&shared)]);
        let frames = [150., 450.].map(|ti| {
            let mut m = Object::new();
            m.set_fd(tag(0x9079), &[ti]);
            let mut group = Object::new();
            group.set_sequence(tag(0x9115), &[Some(&m)]);
            group
        });
        enhanced.set_sequence(
            Tag::new(0x5200, 0x9230),
            &[Some(&frames[0]), Some(&frames[1])],
        );
        assert_eq!(acquisition(&enhanced, 0).ti_ms, Some(150.));
        assert_eq!(
            acquisition(&enhanced, 1),
            Acquisition {
                ti_ms: Some(450.),
                tr_ms: Some(15.),
                angle_deg: Some(7.)
            }
        );
        assert_eq!(acquisition(&enhanced, 5).ti_ms, None);
        let mut vfa = [3., 17.].map(|v| Acquisition {
            angle_deg: Some(v),
            tr_ms: Some(15.),
            ti_ms: None,
        });
        assert!(method(&vfa).is_some());
        vfa[1].tr_ms = Some(15.1);
        assert!(method(&vfa).is_none());
        assert!(method(&[]).is_none());
        assert!(
            method(
                &[Acquisition {
                    ti_ms: Some(20.),
                    ..Default::default()
                }; 3]
            )
            .is_none()
        );
    }
    #[test]
    fn quadrants_and_background() {
        for inverse in [true, false] {
            let m = if inverse { ir(&TI) } else { fa(&FA, 15.) };
            let mut fitted = 0;
            for y in 0..9 {
                for x in 0..8 {
                    let t =
                        [400., 800., 1500., 2800.][usize::from(x >= 4) + 2 * usize::from(y >= 4)];
                    let curve: Vec<_> = if inverse {
                        TI.iter()
                            .map(|v| (1000. - 2000. * (-v / t).exp()).abs())
                            .collect()
                    } else {
                        let e = (-15. / t).exp();
                        FA.iter()
                            .map(|a| {
                                1000. * a.to_radians().sin() * (1. - e)
                                    / (1. - a.to_radians().cos() * e)
                            })
                            .collect()
                    };
                    let signal: Vec<_> = curve
                        .iter()
                        .map(|&v| if y == 8 { 0. } else { f64::from(v as f32) })
                        .collect();
                    let result = m.fit(&signal);
                    if y == 8 {
                        assert!(result.is_err());
                    } else {
                        assert!(
                            (result.unwrap().ms / t - 1.).abs() < if inverse { 1e-4 } else { 1e-5 }
                        );
                        fitted += 1;
                    }
                }
            }
            assert_eq!(fitted, 64);
        }
    }
}
