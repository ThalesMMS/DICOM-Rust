use super::*;
const DT: f64 = 1.0;
const SAMPLES: usize = 60;
const FINE: f64 = 0.01;
fn aif_at(t: f64) -> f64 {
    let peak = gamma_variate(9.5, 5.0, 3.0, 1.5);
    300.0 * gamma_variate(t, 5.0, 3.0, 1.5) / peak
}
fn aif() -> Vec<f64> {
    (0..SAMPLES).map(|i| aif_at(i as f64 * DT)).collect()
}
fn tissue(f: f64, mtt: f64, delay: f64) -> Vec<f64> {
    let steps = (SAMPLES as f64 * DT / FINE) as usize;
    let a: Vec<f64> = (0..steps).map(|k| aif_at(k as f64 * FINE)).collect();
    (0..SAMPLES)
        .map(|i| {
            let t = i as f64 * DT;
            let n = (t / FINE).round() as usize;
            let mut sum = 0.0;
            for (k, &ak) in a.iter().enumerate().take(n.min(steps - 1) + 1) {
                let s = t - k as f64 * FINE;
                if s >= delay {
                    let w = if k == 0 || k == n { 0.5 } else { 1.0 };
                    sum += w * ak * (-(s - delay) / mtt).exp();
                }
            }
            f * sum * FINE
        })
        .collect()
}
struct Case {
    flow: f64,
    mtt: f64,
    delay: f64,
}
fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    for flow in [20.0, 50.0, 80.0] {
        for mtt in [3.0, 6.0, 10.0] {
            for delay in [0.0, 1.5, 3.0] {
                out.push(Case { flow, mtt, delay });
            }
        }
    }
    out
}
fn within(got: f64, want: f64, rel: f64, what: &str) {
    assert!(
        (got - want).abs() <= rel * want.abs(),
        "{what}: {got} vs {want} (tolerance {}%)",
        rel * 100.0
    );
}
fn check_method(method: Method, threshold: f64, delays: bool) {
    let k = TissueConstants::default();
    let d = Deconvolver::new(&aif(), DT, method, threshold, DEFAULT_OSCILLATION_INDEX)
        .expect("deconvolver");
    let mut scratch = Residue::default();
    for c in cases() {
        if !delays && c.delay > 0.0 {
            continue;
        }
        let f = k.residue_max(c.flow);
        let curve = tissue(f, c.mtt, c.delay);
        let h = haemodynamics(&d, &curve, &mut scratch);
        let what = format!(
            "{} flow {} mtt {} delay {}",
            method.as_str(),
            c.flow,
            c.mtt,
            c.delay
        );
        within(
            k.volume(h.volume),
            c.flow * c.mtt / 60.0,
            0.02,
            &format!("{what} CBV"),
        );
        let flow = k.flow(h.flow);
        if c.mtt >= 6.0 {
            within(flow, c.flow, 0.20, &format!("{what} CBF"));
            within(h.mtt, c.mtt, 0.20, &format!("{what} MTT"));
        } else {
            assert!(flow >= 0.65 * c.flow && flow <= c.flow, "{what} CBF {flow}");
            assert!(
                h.mtt >= c.mtt && h.mtt <= 1.45 * c.mtt,
                "{what} MTT {}",
                h.mtt
            );
        }
        let late = h.tmax - c.delay;
        assert!(
            (-DT..=1.5 * DT).contains(&late),
            "{what} Tmax {} vs {}",
            h.tmax,
            c.delay
        );
        let (mut peak, mut at) = (f64::NEG_INFINITY, 0);
        for (i, &v) in curve.iter().enumerate() {
            if v > peak {
                (peak, at) = (v, i);
            }
        }
        assert_eq!(h.ttp, at as f64 * DT, "{what} TTP");
    }
}
#[test]
fn osvd_recovers_the_phantom_with_delays() {
    check_method(Method::Oscillation, 0.1, true);
}
#[test]
fn csvd_recovers_the_phantom_with_delays() {
    check_method(Method::Circular, 0.02, true);
}
#[test]
fn corrected_ssvd_recovers_delayed_tissues() {
    check_method(
        Method::DelayCorrected,
        Method::DelayCorrected.default_threshold(),
        true,
    );
}
#[test]
fn ssvd_recovers_the_phantom_without_delay() {
    check_method(Method::Standard, 0.02, false);
}
#[test]
fn ssvd_at_twenty_percent_keeps_the_volume_and_lowers_the_flow() {
    let k = TissueConstants::default();
    let d = Deconvolver::new(&aif(), DT, Method::Standard, 0.2, 0.0).expect("deconvolver");
    let mut scratch = Residue::default();
    let curve = tissue(k.residue_max(50.0), 4.0, 0.0);
    let h = haemodynamics(&d, &curve, &mut scratch);
    within(k.volume(h.volume), 50.0 * 4.0 / 60.0, 0.02, "CBV");
    let flow = k.flow(h.flow);
    assert!(flow < 50.0 && flow > 25.0, "CBF {flow}");
}
#[test]
fn standard_svd_is_delay_sensitive_and_circular_is_not() {
    let k = TissueConstants::default();
    let curve = tissue(k.residue_max(50.0), 4.0, 3.0);
    let mut scratch = Residue::default();
    let s = Deconvolver::new(&aif(), DT, Method::Standard, 0.2, 0.0).expect("sSVD");
    let o = Deconvolver::new(
        &aif(),
        DT,
        Method::Oscillation,
        0.1,
        DEFAULT_OSCILLATION_INDEX,
    )
    .expect("oSVD");
    let flow_s = k.flow(haemodynamics(&s, &curve, &mut scratch).flow);
    let flow_o = k.flow(haemodynamics(&o, &curve, &mut scratch).flow);
    assert!(flow_o > flow_s, "oSVD {flow_o} sSVD {flow_s}");
    within(flow_o, 50.0, 0.20, "oSVD CBF with delay");
}
#[test]
fn osvd_chooses_a_larger_truncation_for_noisy_curves() {
    let k = TissueConstants::default();
    let d = Deconvolver::new(
        &aif(),
        DT,
        Method::Oscillation,
        0.1,
        DEFAULT_OSCILLATION_INDEX,
    )
    .expect("oSVD");
    let clean = tissue(k.residue_max(50.0), 4.0, 0.0);
    let peak = clean.iter().copied().fold(0.0, f64::max);
    let mut state: u64 = 12345;
    let noisy: Vec<f64> = clean
        .iter()
        .map(|&v| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let u = (state >> 11) as f64 / (1u64 << 53) as f64;
            v + (u - 0.5) * 0.1 * peak
        })
        .collect();
    let mut scratch = Residue::default();
    let a = haemodynamics(&d, &clean, &mut scratch);
    let b = haemodynamics(&d, &noisy, &mut scratch);
    assert!(
        b.threshold > a.threshold,
        "{} vs {}",
        b.threshold,
        a.threshold
    );
    assert!(oscillation_index(&scratch.values) <= DEFAULT_OSCILLATION_INDEX || !b.oscillation_met);
}
#[test]
fn a_curve_without_value_has_no_quantities() {
    let d = Deconvolver::new(
        &aif(),
        DT,
        Method::Oscillation,
        0.1,
        DEFAULT_OSCILLATION_INDEX,
    )
    .expect("oSVD");
    let mut curve = tissue(0.01, 4.0, 0.0);
    curve[7] = f64::NAN;
    let mut scratch = Residue::default();
    let h = haemodynamics(&d, &curve, &mut scratch);
    assert!(h.flow.is_nan() && h.tmax.is_nan());
    let zero = vec![0.0; SAMPLES];
    let h = haemodynamics(&d, &zero, &mut scratch);
    assert_eq!(h.volume, 0.0);
    assert!(h.mtt.is_nan(), "MTT of a curve without flow");
}
#[test]
fn refusals() {
    assert!(Deconvolver::new(&[1.0, 2.0], DT, Method::Oscillation, 0.1, 0.1).is_err());
    assert!(Deconvolver::new(&aif(), 0.0, Method::Oscillation, 0.1, 0.1).is_err());
    assert!(Deconvolver::new(&[0.0; 10], DT, Method::Circular, 0.1, 0.1).is_err());
    assert!(Deconvolver::new(&aif(), DT, Method::Standard, 1.5, 0.1).is_err());
    let text = Deconvolver::new(&[1.0, f64::NAN, 1.0], DT, Method::Standard, 0.2, 0.1)
        .expect_err("NaN")
        .to_string();
    assert!(text.starts_with(ERR_PERFUSION), "{text}");
}
#[test]
fn dsc_conversion_inverts_the_signal_model() {
    let te = 0.03;
    let truth: Vec<f64> = (0..SAMPLES)
        .map(|i| 20.0 * aif_at(i as f64) / 300.0)
        .collect();
    let signal: Vec<f64> = truth.iter().map(|r| 800.0 * (-te * r).exp()).collect();
    let mut out = Vec::new();
    dsc_concentration(&signal, 800.0, te, &mut out);
    for (g, w) in out.iter().zip(&truth) {
        assert!((g - w).abs() <= 1e-9, "{g} vs {w}");
    }
    dsc_concentration(&[0.0, 100.0], 800.0, te, &mut out);
    assert!(out[0].is_nan() && out[1] > 0.0);
    ct_concentration(&[40.0, 140.0], 40.0, &mut out);
    assert_eq!(out, vec![0.0, 100.0]);
}
#[test]
fn irregular_sampling_is_resampled_on_the_median_interval() {
    let times = [0.0, 1.0, 2.0, 3.0, 5.0, 7.0, 8.0];
    let grid = UniformGrid::of(&times).expect("grid");
    assert_eq!(grid.dt, 1.0);
    assert_eq!(grid.count, 9);
    assert_eq!(grid.max_interval, 2.0);
    assert!(grid.irregular);
    let values: Vec<f64> = times.iter().map(|t| 2.0 * t + 1.0).collect();
    let mut out = Vec::new();
    resample(&times, &values, &grid, &mut out);
    for (i, v) in out.iter().enumerate() {
        assert!((v - (2.0 * i as f64 + 1.0)).abs() < 1e-12, "{i}: {v}");
    }
    assert!(UniformGrid::of(&[0.0, 1.0, 1.0]).is_err());
    assert!(UniformGrid::of(&[0.0]).is_err());
}
#[test]
fn bolus_arrival_and_baseline() {
    let mean: Vec<f64> = (0..SAMPLES).map(|i| 40.0 + aif_at(i as f64)).collect();
    let arrival = bolus_arrival(&mean, 0, 0.1, true).expect("arrival");
    assert_eq!(arrival, 6);
    assert!((baseline(&mean, 0, arrival) - 40.0).abs() < 1.0);
    let falling: Vec<f64> = mean.iter().map(|v| 1000.0 - v).collect();
    assert_eq!(bolus_arrival(&falling, 0, 0.1, false), Some(6));
    assert_eq!(bolus_arrival(&[1.0; 10], 0, 0.1, true), None);
    assert_eq!(
        bolus_arrival(&[0.0, 100.0, 100.0, 100.0], 0, 0.1, true),
        None
    );
    assert_eq!(
        bolus_arrival(&[0.0, 0.0, 100.0, 100.0], 0, 0.1, true),
        Some(2)
    );
}
#[test]
fn curve_features() {
    let curve = aif();
    let f = features(&curve, DT);
    assert_eq!(f.peak_index, 10);
    assert!(f.returns);
    assert!(f.fwhm > 4.0 && f.fwhm < 8.0, "{}", f.fwhm);
    let truncated: Vec<f64> = curve[..10].to_vec();
    assert!(!features(&truncated, DT).returns);
    assert_eq!(features(&[0.0, -1.0], DT).peak, 0.0);
}
#[test]
fn leakage_correction_recovers_the_volume() {
    let reference = tissue(0.01, 4.0, 0.0);
    let mut integral = Vec::new();
    cumulative(&reference, DT, &mut integral);
    for (k1, k2) in [(1.3, 0.004), (0.8, -0.002), (1.0, 0.0)] {
        let leaky: Vec<f64> = (0..SAMPLES)
            .map(|i| k1 * reference[i] - k2 * integral[i])
            .collect();
        let fit = boxerman(&leaky, &reference, &integral).expect("fit");
        assert!(
            (fit.k1 - k1).abs() < 1e-9 && (fit.k2 - k2).abs() < 1e-9,
            "{fit:?}"
        );
        let want = k1 * trapezoid(&reference, DT);
        assert!((trapezoid(&fit.corrected, DT) - want).abs() <= 1e-9 * want.abs());
    }
    assert!(boxerman(&[1.0, f64::NAN, 1.0], &reference[..3], &integral[..3]).is_none());
}
#[test]
fn tissue_constants() {
    let k = TissueConstants::default();
    assert!((k.hematocrit_factor() - 0.55 / 0.75).abs() < 1e-12);
    assert!((k.flow(k.residue_max(37.0)) - 37.0).abs() < 1e-9);
    assert!((k.volume(k.area_ratio(4.2)) - 4.2).abs() < 1e-9);
}
