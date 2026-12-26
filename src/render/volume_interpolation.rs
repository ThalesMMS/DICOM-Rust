#![forbid(unsafe_code)]
use super::grid::{clamp_continuous_index, nearest_index};
use super::vec3::Vec3;
use super::view_state::Interpolation;
use super::volume::Sampler;
use super::volume_sampler::VolumeReader;
use crate::fmath;
const VOXEL_BORDER_TOLERANCE: f64 = 1e-3;
fn clamp_to_grid(s: &Sampler, p: Vec3) -> Option<Vec3> {
    Some(Vec3::new(
        clamp_continuous_index(p.x, s.cols, VOXEL_BORDER_TOLERANCE)?,
        clamp_continuous_index(p.y, s.rows, VOXEL_BORDER_TOLERANCE)?,
        clamp_continuous_index(p.z, s.depth, VOXEL_BORDER_TOLERANCE)?,
    ))
}
pub(crate) fn sample_at(s: &Sampler, p: Vec3, mode: Interpolation) -> Option<f64> {
    match mode {
        Interpolation::NEAREST => nearest_at(s, p),
        Interpolation::CUBIC => cubic_at(s, p),
        _ => s.trilinear_at(p),
    }
}
fn nearest_at(s: &Sampler, p: Vec3) -> Option<f64> {
    let p = clamp_to_grid(s, p)?;
    let nearest = |v: f64, n: i64| nearest_index(v).min(n - 1);
    s.value_at(
        nearest(p.x, s.cols),
        nearest(p.y, s.rows),
        nearest(p.z, s.depth),
    )
}
pub(crate) fn cubic_taps(v: f64, n: i64) -> ([i64; 4], [f64; 4], usize) {
    let base = fmath::f64_to_i64(v.floor());
    let f = v - base as f64;
    let mut index = [0i64; 4];
    let mut weight = [0f64; 4];
    if f == 0.0 {
        index[0] = base;
        weight[0] = 1.0;
        return (index, weight, 1);
    }
    let (f2, f3) = (f * f, f * f * f);
    weight = [
        (-f3 + 2.0 * f2 - f) / 2.0,
        (3.0 * f3 - 5.0 * f2 + 2.0) / 2.0,
        (-3.0 * f3 + 4.0 * f2 + f) / 2.0,
        (f3 - f2) / 2.0,
    ];
    for (i, slot) in index.iter_mut().enumerate() {
        *slot = (base - 1 + i as i64).min(n - 1).max(0);
    }
    (index, weight, 4)
}
const CUBIC_RANGE_RAMP: f64 = 0.25;
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CubicInner {
    lower: i64,
    upper: i64,
    lower_pull: f64,
    upper_pull: f64,
}
impl CubicInner {
    pub(crate) fn new(v: f64, n: i64) -> Self {
        let lower = fmath::f64_to_i64(v.floor());
        let f = v - lower as f64;
        let pull = |distance: f64| (1.0 - distance / CUBIC_RANGE_RAMP).max(0.0);
        Self {
            lower,
            upper: if f == 0.0 {
                lower
            } else {
                (lower + 1).min(n - 1)
            },
            lower_pull: pull(1.0 - f),
            upper_pull: pull(f),
        }
    }
    fn ends(&self, lower: f64, upper: f64) -> [f64; 2] {
        [
            lower + (upper - lower) * self.lower_pull,
            upper + (lower - upper) * self.upper_pull,
        ]
    }
    pub(crate) fn bounded(&self, sum: f64, value: impl Fn(i64) -> f64) -> Option<f64> {
        limited(sum, &self.ends(value(self.lower), value(self.upper)))
    }
}
pub(crate) fn cubic_bounded(
    sum: f64,
    [x, y, z]: [&CubicInner; 3],
    value: impl Fn(i64, i64, i64) -> f64,
) -> Option<f64> {
    let plane = |k: i64| {
        let row = |j: i64| x.ends(value(x.lower, j, k), value(x.upper, j, k));
        let (a, b) = (row(y.lower), row(y.upper));
        let (first, second) = (y.ends(a[0], b[0]), y.ends(a[1], b[1]));
        [first[0], first[1], second[0], second[1]]
    };
    let (a, b) = (plane(z.lower), plane(z.upper));
    let mut corners = [0.0; 8];
    for i in 0..4 {
        corners[2 * i..2 * i + 2].copy_from_slice(&z.ends(a[i], b[i]));
    }
    limited(sum, &corners)
}
fn limited(sum: f64, values: &[f64]) -> Option<f64> {
    let lowest = values.iter().copied().fold(f64::INFINITY, f64::min);
    let highest = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (sum.is_finite() && lowest <= highest).then(|| sum.clamp(lowest, highest))
}
fn cubic_at(s: &Sampler, p: Vec3) -> Option<f64> {
    let p = clamp_to_grid(s, p)?;
    let (xi, xw, xn) = cubic_taps(p.x, s.cols);
    let (yi, yw, yn) = cubic_taps(p.y, s.rows);
    let (zi, zw, zn) = cubic_taps(p.z, s.depth);
    let mut sum = 0.0;
    for k in 0..zn {
        let mut plane = 0.0;
        for j in 0..yn {
            let mut row = 0.0;
            for i in 0..xn {
                row += xw[i] * s.value_at(xi[i], yi[j], zi[k]).unwrap_or(0.0);
            }
            plane += yw[j] * row;
        }
        sum += zw[k] * plane;
    }
    let inner = [
        &CubicInner::new(p.x, s.cols),
        &CubicInner::new(p.y, s.rows),
        &CubicInner::new(p.z, s.depth),
    ];
    cubic_bounded(sum, inner, |i, j, k| s.value_at(i, j, k).unwrap_or(0.0))
}
impl VolumeReader {
    pub fn sample_at(&self, p: Vec3, mode: Interpolation) -> Option<f64> {
        sample_at(&self.sampler, self.to_sampled(p), mode)
    }
    pub fn sample_patient_at(&self, patient: Vec3, mode: Interpolation) -> Option<f64> {
        sample_at(
            &self.sampler,
            self.sampler.vol.patient_to_voxel(patient),
            mode,
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn noise(x: i64, y: i64, z: i64) -> f64 {
        ((x * 7919 + y * 104_729 + z * 1_299_709).rem_euclid(4096)) as f64
    }
    fn cubic(x: f64, y: f64, z: f64) -> f64 {
        let taps = [x, y, z].map(|v| cubic_taps(v, 12));
        let mut sum = 0.0;
        for k in 0..taps[2].2 {
            for j in 0..taps[1].2 {
                for i in 0..taps[0].2 {
                    sum += taps[0].1[i]
                        * taps[1].1[j]
                        * taps[2].1[k]
                        * noise(taps[0].0[i], taps[1].0[j], taps[2].0[k]);
                }
            }
        }
        let inner = [x, y, z].map(|v| CubicInner::new(v, 12));
        cubic_bounded(sum, [&inner[0], &inner[1], &inner[2]], noise).unwrap()
    }
    #[test]
    fn a_cubic_sample_is_continuous_across_voxels_and_inside_its_neighbours() {
        let shift = 1e-6;
        for i in 0..2000i64 {
            let (x, y) = (2.0 + (i % 53) as f64 * 0.131, 2.0 + (i % 47) as f64 * 0.149);
            let z = (2 + i % 7) as f64;
            let on = cubic(x, y, z);
            for beside in [cubic(x, y, z - shift), cubic(x, y, z + shift)] {
                assert!((on - beside).abs() < 0.1, "({x},{y},{z}) {on} {beside}");
            }
            let z = z + 0.4;
            let value = cubic(x, y, z);
            let near = |v: f64| [v.floor() as i64, v.ceil() as i64];
            let corners = near(x).into_iter().flat_map(|a| {
                near(y)
                    .into_iter()
                    .flat_map(move |b| near(z).into_iter().map(move |c| noise(a, b, c)))
            });
            let (low, high) = corners.fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(v), h.max(v)));
            assert!((low..=high).contains(&value), "({x},{y},{z}) {value}");
        }
    }
}
