use super::{Error, Kind};
use crate::fmath;
use crate::textfmt::float_v;
fn err(detail: impl AsRef<str>) -> Error {
    Error::new(Kind::Adc, detail)
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SyntheticDwi {
    pub values: Vec<f32>,
    pub computed: i64,
    pub unfitted: i64,
    pub clamped: i64,
}
fn check(b_values: &[f64], signals: &[Vec<f32>]) -> Result<usize, Error> {
    if b_values.len() != signals.len() {
        return Err(err(format!(
            "{} b-values for {} images",
            b_values.len(),
            signals.len()
        )));
    }
    if signals.is_empty() || signals[0].is_empty() {
        return Err(err("no images"));
    }
    let voxels = signals[0].len();
    for (i, &b) in b_values.iter().enumerate() {
        if !b.is_finite() || b < 0.0 {
            return Err(err(format!("b-value {}", float_v(b))));
        }
        if signals[i].len() != voxels {
            return Err(err(format!(
                "image {i} has {} voxels, want {voxels}",
                signals[i].len()
            )));
        }
    }
    Ok(voxels)
}
pub fn synthesize_dwi(
    b_values: &[f64],
    signals: &[Vec<f32>],
    target: f64,
) -> Result<SyntheticDwi, Error> {
    let voxels = check(b_values, signals)?;
    if !target.is_finite() || target < 0.0 {
        return Err(err(format!("b-value {}", float_v(target))));
    }
    if !b_values.iter().any(|&b| b != b_values[0]) {
        return Err(err("the b-values are not distinct"));
    }
    let mut out = SyntheticDwi {
        values: vec![0.0; voxels],
        ..SyntheticDwi::default()
    };
    let usable = |s: f32| s > 0.0 && s.is_finite();
    for v in 0..voxels {
        let (mut count, mut sum_b, mut sum_log) = (0.0f64, 0.0f64, 0.0f64);
        let (mut lowest, mut highest) = (f64::INFINITY, f64::NEG_INFINITY);
        for (i, image) in signals.iter().enumerate() {
            if !usable(image[v]) {
                continue;
            }
            count += 1.0;
            sum_b += b_values[i];
            sum_log += fmath::log(f64::from(image[v]));
            lowest = lowest.min(b_values[i]);
            highest = highest.max(b_values[i]);
        }
        if count < 2.0 || highest <= lowest {
            out.unfitted += 1;
            continue;
        }
        let (mean_b, mean_log) = (sum_b / count, sum_log / count);
        let (mut covariance, mut variance) = (0.0f64, 0.0f64);
        for (i, image) in signals.iter().enumerate() {
            if !usable(image[v]) {
                continue;
            }
            let distance = b_values[i] - mean_b;
            covariance += distance * (fmath::log(f64::from(image[v])) - mean_log);
            variance += distance * distance;
        }
        let mut coefficient = -covariance / variance;
        if coefficient < 0.0 {
            coefficient = 0.0;
            out.clamped += 1;
        }
        let value = fmath::exp(mean_log - coefficient * (target - mean_b));
        out.values[v] = if value.is_finite() { value as f32 } else { 0.0 };
        out.computed += 1;
    }
    Ok(out)
}
pub fn exponential_adc(adc_um2_per_s: &[f64], b: f64) -> Result<Vec<f64>, Error> {
    if !b.is_finite() || b <= 0.0 {
        return Err(err(format!("b-value {}", float_v(b))));
    }
    Ok(adc_um2_per_s
        .iter()
        .map(|&adc| {
            if adc.is_finite() {
                fmath::exp(-b * adc * 1e-6)
            } else {
                f64::NAN
            }
        })
        .collect())
}
pub fn isotropic_signal(signals: &[Vec<f32>]) -> Result<Vec<f64>, Error> {
    let b_values = vec![0.0; signals.len()];
    let voxels = check(&b_values, signals)?;
    let mut out = vec![f64::NAN; voxels];
    'voxel: for (v, value) in out.iter_mut().enumerate() {
        let mut sum_log = 0.0f64;
        for image in signals {
            let s = image[v];
            if !(s > 0.0 && s.is_finite()) {
                continue 'voxel;
            }
            sum_log += fmath::log(f64::from(s));
        }
        *value = fmath::exp(sum_log / signals.len() as f64);
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn signal(s0: f64, adc: f64, b: f64) -> f32 {
        (s0 * (-b * adc).exp()) as f32
    }
    const VOXELS: [(f64, f64); 3] = [(1200.0, 0.0016), (900.0, 0.0006), (2000.0, 0.0030)];
    fn acquired(b_values: &[f64]) -> Vec<Vec<f32>> {
        b_values
            .iter()
            .map(|&b| VOXELS.iter().map(|&(s0, adc)| signal(s0, adc, b)).collect())
            .collect()
    }
    #[test]
    fn a_mono_exponential_decay_is_recovered_at_the_b_value_asked_for() {
        for b_values in [
            vec![0.0, 800.0],
            vec![50.0, 800.0],
            vec![0.0, 50.0, 800.0],
            vec![0.0, 50.0, 400.0, 800.0, 1000.0],
        ] {
            let image = synthesize_dwi(&b_values, &acquired(&b_values), 1600.0).unwrap();
            assert_eq!((image.computed, image.unfitted, image.clamped), (3, 0, 0));
            for (i, &(s0, adc)) in VOXELS.iter().enumerate() {
                let expected = signal(s0, adc, 1600.0);
                assert!(
                    (image.values[i] - expected).abs() <= (expected * 1e-3).max(0.01),
                    "{b_values:?} voxel {i}"
                );
            }
        }
    }
    #[test]
    fn two_b_values_give_the_two_point_formula() {
        let (low, high) = (1000.0f32, 400.0f32);
        let image = synthesize_dwi(&[0.0, 800.0], &[vec![low], vec![high]], 1600.0).unwrap();
        assert!((image.values[0] - high * high / low).abs() < 1e-2);
    }
    #[test]
    fn an_acquired_or_lower_b_value_is_read_from_the_same_line() {
        let b_values = [0.0, 50.0, 800.0];
        let images = acquired(&b_values);
        let at_800 = synthesize_dwi(&b_values, &images, 800.0).unwrap();
        for (i, &expected) in images[2][..VOXELS.len()].iter().enumerate() {
            assert!((at_800.values[i] - expected).abs() < 0.05);
        }
        let at_0 = synthesize_dwi(&[50.0, 800.0], &acquired(&[50.0, 800.0]), 0.0).unwrap();
        for (i, &(s0, _)) in VOXELS.iter().enumerate() {
            assert!((f64::from(at_0.values[i]) - s0).abs() < s0 * 1e-3);
        }
    }
    #[test]
    fn the_order_of_the_images_does_not_matter() {
        let ordered = acquired(&[0.0, 50.0, 800.0]);
        let shuffled = vec![ordered[2].clone(), ordered[0].clone(), ordered[1].clone()];
        let first = synthesize_dwi(&[0.0, 50.0, 800.0], &ordered, 1400.0).unwrap();
        let second = synthesize_dwi(&[800.0, 0.0, 50.0], &shuffled, 1400.0).unwrap();
        for i in 0..VOXELS.len() {
            assert!((first.values[i] - second.values[i]).abs() < 1e-3);
        }
    }
    #[test]
    fn a_signal_that_rises_with_the_b_value_does_not_grow_beyond_what_was_measured() {
        let image = synthesize_dwi(&[0.0, 800.0], &[vec![4.0], vec![9.0]], 1600.0).unwrap();
        assert!((image.values[0] - 6.0).abs() < 1e-3);
        assert_eq!((image.computed, image.clamped), (1, 1));
    }
    #[test]
    fn a_voxel_without_two_positive_signals_at_different_b_values_is_zero() {
        let image = synthesize_dwi(
            &[0.0, 800.0, 800.0],
            &[
                vec![0.0, 500.0, 300.0, -3.0, f32::NAN, 200.0],
                vec![0.0, 0.0, 0.0, 100.0, 100.0, 80.0],
                vec![0.0, 0.0, 120.0, 90.0, 100.0, 90.0],
            ],
            1600.0,
        )
        .unwrap();
        let v = &image.values;
        assert!(v[0] == 0.0 && v[1] == 0.0);
        assert!(v[2] > 0.0);
        assert!(v[3] == 0.0 && v[4] == 0.0);
        assert!(v[5] > 0.0 && v[5] < 90.0);
        assert_eq!((image.computed, image.unfitted), (2, 4));
    }
    #[test]
    fn repeated_b_values_are_averaged_by_the_fit() {
        let image = synthesize_dwi(
            &[0.0, 800.0, 800.0, 800.0],
            &[vec![1000.0], vec![380.0], vec![400.0], vec![421.0]],
            1600.0,
        )
        .unwrap();
        assert!((image.values[0] - 160.0).abs() < 0.5);
    }
    #[test]
    fn inputs_that_cannot_be_fitted_are_refused() {
        assert!(synthesize_dwi(&[], &[], 1600.0).is_err());
        assert!(synthesize_dwi(&[0.0, 800.0], &[vec![1.0, 2.0], vec![1.0]], 1600.0).is_err());
        assert!(synthesize_dwi(&[800.0, 800.0], &[vec![1.0], vec![1.0]], 1600.0).is_err());
        assert!(synthesize_dwi(&[800.0], &[vec![1.0]], 1600.0).is_err());
        assert!(synthesize_dwi(&[0.0, 800.0], &[vec![1.0], vec![1.0]], -1.0).is_err());
        assert!(synthesize_dwi(&[0.0, f64::NAN], &[vec![1.0], vec![1.0]], 100.0).is_err());
    }
    #[test]
    fn the_exponential_adc_is_the_fraction_of_signal_left() {
        let e = exponential_adc(&[1000.0, 0.0, f64::NAN, 3000.0], 1000.0).unwrap();
        assert!((e[0] - (-1.0f64).exp()).abs() < 1e-12);
        assert_eq!(e[1], 1.0);
        assert!(e[2].is_nan());
        assert!((e[3] - (-3.0f64).exp()).abs() < 1e-12);
        assert!(exponential_adc(&[1.0], 0.0).is_err());
        assert!(exponential_adc(&[1.0], f64::INFINITY).is_err());
    }
    #[test]
    fn the_isotropic_signal_is_the_geometric_mean_of_the_directions() {
        let iso = isotropic_signal(&[
            vec![380.0, 100.0, 5.0],
            vec![400.0, 0.0, 5.0],
            vec![421.0, 100.0, f32::NAN],
        ])
        .unwrap();
        let want = (380.0f64 * 400.0 * 421.0).cbrt();
        assert!((iso[0] - want).abs() < 1e-9);
        assert!(iso[1].is_nan() && iso[2].is_nan());
        assert!(isotropic_signal(&[]).is_err());
        assert!(isotropic_signal(&[vec![1.0], vec![1.0, 2.0]]).is_err());
    }
}
