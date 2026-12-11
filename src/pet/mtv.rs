use super::SuvNormalization;
use std::collections::{HashSet, VecDeque};
use std::fmt;
pub const MTV_DEFINITION_VERSION: u32 = 1;
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MtvThreshold {
    Absolute(f64),
    PercentOfMaximum(f64),
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MtvDefinition {
    pub version: u32,
    pub threshold: MtvThreshold,
    pub connected_to_maximum: bool,
}
impl MtvDefinition {
    pub const PERCENT_41: MtvDefinition = MtvDefinition {
        version: MTV_DEFINITION_VERSION,
        threshold: MtvThreshold::PercentOfMaximum(41.0),
        connected_to_maximum: true,
    };
    pub const ABSOLUTE_2_5: MtvDefinition = MtvDefinition {
        version: MTV_DEFINITION_VERSION,
        threshold: MtvThreshold::Absolute(2.5),
        connected_to_maximum: true,
    };
    pub fn validate(&self) -> Result<(), MtvError> {
        if self.version != MTV_DEFINITION_VERSION {
            return Err(MtvError::UnknownVersion(self.version));
        }
        match self.threshold {
            MtvThreshold::Absolute(v) if v.is_finite() && v > 0.0 => Ok(()),
            MtvThreshold::PercentOfMaximum(p) if p.is_finite() && p > 0.0 && p <= 100.0 => Ok(()),
            MtvThreshold::Absolute(v) => Err(MtvError::InvalidThreshold(v)),
            MtvThreshold::PercentOfMaximum(p) => Err(MtvError::InvalidThreshold(p)),
        }
    }
    pub fn key(&self) -> String {
        let (kind, value) = match self.threshold {
            MtvThreshold::Absolute(v) => ("abs", v),
            MtvThreshold::PercentOfMaximum(p) => ("pct", p),
        };
        let reach = if self.connected_to_maximum {
            "connected"
        } else {
            "all"
        };
        format!("v{}:{kind}:{value}:{reach}", self.version)
    }
}
pub fn tlg_unit(normalization: SuvNormalization) -> &'static str {
    match normalization {
        SuvNormalization::BodySurfaceAreaDuBois => "cm²",
        _ => "g",
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MtvError {
    UnknownVersion(u32),
    InvalidThreshold(f64),
    InvalidFactor,
    InvalidVoxelVolume,
    NoValue,
    NothingAtThreshold { maximum: f64, threshold: f64 },
}
impl fmt::Display for MtvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MtvError::UnknownVersion(v) => write!(f, "definition version {v} is not known"),
            MtvError::InvalidThreshold(v) => write!(f, "the threshold {v} is not usable"),
            MtvError::InvalidFactor => f.write_str("the SUV factor is not positive and finite"),
            MtvError::InvalidVoxelVolume => {
                f.write_str("the voxel volume is not positive and finite")
            }
            MtvError::NoValue => f.write_str("the region has no voxel with a value"),
            MtvError::NothingAtThreshold { maximum, threshold } => write!(
                f,
                "no voxel reaches the threshold {threshold} (the maximum is {maximum})"
            ),
        }
    }
}
impl std::error::Error for MtvError {}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VoxelMask {
    voxels: Vec<[i64; 3]>,
}
fn order(v: &[i64; 3]) -> (i64, i64, i64) {
    (v[2], v[1], v[0])
}
impl VoxelMask {
    pub fn from_voxels(voxels: impl IntoIterator<Item = [i64; 3]>) -> VoxelMask {
        let mut voxels: Vec<[i64; 3]> = voxels.into_iter().collect();
        voxels.sort_unstable_by_key(order);
        voxels.dedup();
        VoxelMask { voxels }
    }
    pub fn from_runs(runs: &[[i64; 4]]) -> VoxelMask {
        VoxelMask::from_voxels(runs.iter().flat_map(|r| {
            let (slice, row, first, length) = (r[0], r[1], r[2], r[3].max(0));
            (0..length).map(move |d| [first + d, row, slice])
        }))
    }
    pub fn runs(&self) -> Vec<[i64; 4]> {
        let mut out: Vec<[i64; 4]> = Vec::new();
        for v in &self.voxels {
            if let Some(last) = out.last_mut()
                && last[0] == v[2]
                && last[1] == v[1]
                && last[2] + last[3] == v[0]
            {
                last[3] += 1;
                continue;
            }
            out.push([v[2], v[1], v[0], 1]);
        }
        out
    }
    pub fn voxels(&self) -> &[[i64; 3]] {
        &self.voxels
    }
    pub fn len(&self) -> usize {
        self.voxels.len()
    }
    pub fn is_empty(&self) -> bool {
        self.voxels.is_empty()
    }
    pub fn contains(&self, voxel: [i64; 3]) -> bool {
        self.voxels
            .binary_search_by_key(&order(&voxel), order)
            .is_ok()
    }
    pub fn union(&self, other: &VoxelMask) -> VoxelMask {
        VoxelMask::from_voxels(self.voxels.iter().chain(&other.voxels).copied())
    }
    pub fn without(&self, other: &VoxelMask) -> VoxelMask {
        VoxelMask {
            voxels: self
                .voxels
                .iter()
                .filter(|v| !other.contains(**v))
                .copied()
                .collect(),
        }
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MtvMeasurement {
    pub voxels: i64,
    pub missing_voxels: i64,
    pub volume_ml: f64,
    pub mean: f64,
    pub maximum: f64,
    pub maximum_voxel: [i64; 3],
    pub tlg: f64,
}
#[derive(Debug, Clone, PartialEq)]
pub struct MtvSegmentation {
    pub mask: VoxelMask,
    pub threshold: f64,
    pub search_maximum: f64,
    pub search_maximum_voxel: [i64; 3],
    pub reaches_search_edge: bool,
    pub measurement: MtvMeasurement,
}
pub type ValueAt<'a> = dyn FnMut(i64, i64, i64) -> Option<f64> + 'a;
fn check_scale(factor: f64, voxel_volume_mm3: f64) -> Result<(), MtvError> {
    if !(factor.is_finite() && factor > 0.0) {
        return Err(MtvError::InvalidFactor);
    }
    if !(voxel_volume_mm3.is_finite() && voxel_volume_mm3 > 0.0) {
        return Err(MtvError::InvalidVoxelVolume);
    }
    Ok(())
}
fn scaled(value_at: &mut ValueAt<'_>, v: [i64; 3], factor: f64) -> Option<f64> {
    let raw = value_at(v[0], v[1], v[2])?;
    let value = raw * factor;
    (raw.is_finite() && value.is_finite() && value >= 0.0).then_some(value)
}
pub fn measure(
    mask: &VoxelMask,
    value_at: &mut ValueAt<'_>,
    factor: f64,
    voxel_volume_mm3: f64,
) -> Result<MtvMeasurement, MtvError> {
    check_scale(factor, voxel_volume_mm3)?;
    let mut out = MtvMeasurement::default();
    let mut sum = 0.0f64;
    for v in mask.voxels() {
        match scaled(value_at, *v, factor) {
            None => out.missing_voxels += 1,
            Some(value) => {
                if out.voxels == 0 || value > out.maximum {
                    out.maximum = value;
                    out.maximum_voxel = *v;
                }
                out.voxels += 1;
                sum += value;
            }
        }
    }
    if out.voxels == 0 {
        return Err(MtvError::NoValue);
    }
    out.volume_ml = out.voxels as f64 * voxel_volume_mm3 / 1000.0;
    out.mean = sum / out.voxels as f64;
    out.tlg = out.mean * out.volume_ml;
    Ok(out)
}
pub fn segment(
    search: &VoxelMask,
    value_at: &mut ValueAt<'_>,
    factor: f64,
    voxel_volume_mm3: f64,
    definition: &MtvDefinition,
) -> Result<MtvSegmentation, MtvError> {
    definition.validate()?;
    check_scale(factor, voxel_volume_mm3)?;
    let mut values: Vec<([i64; 3], f64)> = Vec::with_capacity(search.len());
    let mut maximum: Option<([i64; 3], f64)> = None;
    for v in search.voxels() {
        if let Some(value) = scaled(value_at, *v, factor) {
            if maximum.is_none_or(|(_, m)| value > m) {
                maximum = Some((*v, value));
            }
            values.push((*v, value));
        }
    }
    let Some((maximum_voxel, maximum)) = maximum else {
        return Err(MtvError::NoValue);
    };
    let threshold = match definition.threshold {
        MtvThreshold::Absolute(v) => v,
        MtvThreshold::PercentOfMaximum(p) => maximum * p / 100.0,
    };
    if maximum < threshold || threshold <= 0.0 {
        return Err(MtvError::NothingAtThreshold { maximum, threshold });
    }
    let mut selected: HashSet<[i64; 3]> = values
        .iter()
        .filter(|(_, value)| *value >= threshold)
        .map(|(v, _)| *v)
        .collect();
    if definition.connected_to_maximum {
        let mut kept: HashSet<[i64; 3]> = HashSet::new();
        let mut queue = VecDeque::from([maximum_voxel]);
        kept.insert(maximum_voxel);
        while let Some(v) = queue.pop_front() {
            for dz in -1..=1 {
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let n = [v[0] + dx, v[1] + dy, v[2] + dz];
                        if selected.contains(&n) && kept.insert(n) {
                            queue.push_back(n);
                        }
                    }
                }
            }
        }
        selected = kept;
    }
    let mask = VoxelMask::from_voxels(selected);
    let reaches_search_edge = mask.voxels().iter().any(|v| {
        [
            [1, 0, 0],
            [-1, 0, 0],
            [0, 1, 0],
            [0, -1, 0],
            [0, 0, 1],
            [0, 0, -1],
        ]
        .iter()
        .any(|d| !search.contains([v[0] + d[0], v[1] + d[1], v[2] + d[2]]))
    });
    let measurement = measure(&mask, value_at, factor, voxel_volume_mm3)?;
    Ok(MtvSegmentation {
        mask,
        threshold,
        search_maximum: maximum,
        search_maximum_voxel: maximum_voxel,
        reaches_search_edge,
        measurement,
    })
}
#[derive(Debug, Clone, Copy)]
pub struct AggregatePart<'a> {
    pub mask: &'a VoxelMask,
    pub included: bool,
    pub physiological: bool,
}
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MtvAggregate {
    pub included_parts: usize,
    pub excluded_parts: usize,
    pub physiological_parts: usize,
    pub total: MtvMeasurement,
    pub sum_of_parts_volume_ml: f64,
    pub sum_of_parts_tlg: f64,
    pub overlap_voxels: i64,
    pub overlap_volume_ml: f64,
    pub physiological_voxels_removed: i64,
    pub physiological_volume_removed_ml: f64,
}
pub fn aggregate(
    parts: &[AggregatePart<'_>],
    value_at: &mut ValueAt<'_>,
    factor: f64,
    voxel_volume_mm3: f64,
) -> Result<MtvAggregate, MtvError> {
    check_scale(factor, voxel_volume_mm3)?;
    let mut out = MtvAggregate::default();
    let mut union = VoxelMask::default();
    let mut physiological = VoxelMask::default();
    let mut part_voxels = 0i64;
    for part in parts {
        if part.physiological {
            out.physiological_parts += 1;
            physiological = physiological.union(part.mask);
        } else if part.included {
            out.included_parts += 1;
            if let Ok(m) = measure(part.mask, value_at, factor, voxel_volume_mm3) {
                out.sum_of_parts_volume_ml += m.volume_ml;
                out.sum_of_parts_tlg += m.tlg;
                part_voxels += m.voxels + m.missing_voxels;
            }
            union = union.union(part.mask);
        } else {
            out.excluded_parts += 1;
        }
    }
    let per_voxel_ml = voxel_volume_mm3 / 1000.0;
    out.overlap_voxels = part_voxels - union.len() as i64;
    out.overlap_volume_ml = out.overlap_voxels as f64 * per_voxel_ml;
    let kept = union.without(&physiological);
    out.physiological_voxels_removed = (union.len() - kept.len()) as i64;
    out.physiological_volume_removed_ml = out.physiological_voxels_removed as f64 * per_voxel_ml;
    if let Ok(total) = measure(&kept, value_at, factor, voxel_volume_mm3) {
        out.total = total;
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    const FACTOR: f64 = 1e-3;
    const VOXEL_MM3: f64 = 16.0;
    fn phantom(c: i64, r: i64, s: i64) -> Option<f64> {
        if !(0..12).contains(&c) || !(0..12).contains(&r) || !(0..6).contains(&s) {
            return None;
        }
        if (c, r, s) == (3, 3, 1) {
            return Some(10000.0);
        }
        if (2..=4).contains(&c) && (2..=4).contains(&r) && (1..=2).contains(&s) {
            return Some(8000.0);
        }
        if (8..=9).contains(&c) && (8..=9).contains(&r) && s == 4 {
            return Some(6000.0);
        }
        Some(500.0)
    }
    fn block(c: (i64, i64), r: (i64, i64), s: (i64, i64)) -> VoxelMask {
        let mut v = Vec::new();
        for k in s.0..=s.1 {
            for j in r.0..=r.1 {
                for i in c.0..=c.1 {
                    v.push([i, j, k]);
                }
            }
        }
        VoxelMask::from_voxels(v)
    }
    fn close(a: f64, b: f64) {
        assert!((a - b).abs() <= 1e-12 * b.abs().max(1.0), "{a} != {b}");
    }
    #[test]
    fn a_known_mask_gives_its_volume_and_product() {
        let mask = block((2, 4), (2, 4), (1, 2));
        let m = measure(&mask, &mut phantom, FACTOR, VOXEL_MM3).unwrap();
        assert_eq!(m.voxels, 18);
        assert_eq!(m.missing_voxels, 0);
        close(m.volume_ml, 0.288);
        close(m.mean, 146.0 / 18.0);
        close(m.maximum, 10.0);
        assert_eq!(m.maximum_voxel, [3, 3, 1]);
        close(m.tlg, 2.336);
        close(m.tlg, m.mean * m.volume_ml);
        let lbm = measure(&mask, &mut phantom, FACTOR * 0.8, VOXEL_MM3).unwrap();
        close(lbm.volume_ml, 0.288);
        close(lbm.tlg, 2.336 * 0.8);
        let over = block((10, 13), (0, 0), (0, 0));
        let m = measure(&over, &mut phantom, FACTOR, VOXEL_MM3).unwrap();
        assert_eq!((m.voxels, m.missing_voxels), (2, 2));
    }
    #[test]
    fn thresholds_absolute_and_percent() {
        let search = block((0, 6), (0, 6), (0, 3));
        let seg = segment(
            &search,
            &mut phantom,
            FACTOR,
            VOXEL_MM3,
            &MtvDefinition::PERCENT_41,
        )
        .unwrap();
        close(seg.threshold, 4.1);
        close(seg.search_maximum, 10.0);
        assert_eq!(seg.search_maximum_voxel, [3, 3, 1]);
        assert_eq!(seg.mask, block((2, 4), (2, 4), (1, 2)));
        assert!(!seg.reaches_search_edge);
        close(seg.measurement.tlg, 2.336);
        let def = MtvDefinition {
            threshold: MtvThreshold::PercentOfMaximum(90.0),
            ..MtvDefinition::PERCENT_41
        };
        let seg = segment(&search, &mut phantom, FACTOR, VOXEL_MM3, &def).unwrap();
        assert_eq!(seg.mask.voxels(), &[[3, 3, 1]]);
        close(seg.measurement.volume_ml, 0.016);
        close(seg.measurement.tlg, 0.16);
        let def = MtvDefinition {
            threshold: MtvThreshold::Absolute(8.0),
            ..MtvDefinition::PERCENT_41
        };
        let seg = segment(&search, &mut phantom, FACTOR, VOXEL_MM3, &def).unwrap();
        assert_eq!(seg.mask.len(), 18);
        let all = block((0, 11), (0, 11), (0, 5));
        let seg = segment(
            &all,
            &mut phantom,
            FACTOR,
            VOXEL_MM3,
            &MtvDefinition::ABSOLUTE_2_5,
        )
        .unwrap();
        assert_eq!(seg.mask.len(), 18);
        let def = MtvDefinition {
            connected_to_maximum: false,
            ..MtvDefinition::ABSOLUTE_2_5
        };
        let seg = segment(&all, &mut phantom, FACTOR, VOXEL_MM3, &def).unwrap();
        assert_eq!(seg.mask.len(), 22);
        let cut = block((0, 3), (0, 6), (0, 3));
        let seg = segment(
            &cut,
            &mut phantom,
            FACTOR,
            VOXEL_MM3,
            &MtvDefinition::PERCENT_41,
        )
        .unwrap();
        assert_eq!(seg.mask.len(), 12);
        assert!(seg.reaches_search_edge);
    }
    #[test]
    fn refusals() {
        let search = block((0, 6), (0, 6), (0, 3));
        let run = |def: MtvDefinition, factor: f64, volume: f64| {
            segment(&search, &mut phantom, factor, volume, &def)
        };
        let abs = |v: f64| MtvDefinition {
            threshold: MtvThreshold::Absolute(v),
            ..MtvDefinition::PERCENT_41
        };
        assert_eq!(
            run(abs(12.0), FACTOR, VOXEL_MM3),
            Err(MtvError::NothingAtThreshold {
                maximum: 10.0,
                threshold: 12.0
            })
        );
        assert_eq!(
            run(abs(0.0), FACTOR, VOXEL_MM3),
            Err(MtvError::InvalidThreshold(0.0))
        );
        let pct = MtvDefinition {
            threshold: MtvThreshold::PercentOfMaximum(101.0),
            ..MtvDefinition::PERCENT_41
        };
        assert_eq!(
            run(pct, FACTOR, VOXEL_MM3),
            Err(MtvError::InvalidThreshold(101.0))
        );
        let old = MtvDefinition {
            version: 7,
            ..MtvDefinition::PERCENT_41
        };
        assert_eq!(
            run(old, FACTOR, VOXEL_MM3),
            Err(MtvError::UnknownVersion(7))
        );
        assert_eq!(
            run(MtvDefinition::PERCENT_41, 0.0, VOXEL_MM3),
            Err(MtvError::InvalidFactor)
        );
        assert_eq!(
            run(MtvDefinition::PERCENT_41, FACTOR, f64::NAN),
            Err(MtvError::InvalidVoxelVolume)
        );
        let outside = block((20, 21), (0, 0), (0, 0));
        assert_eq!(
            segment(
                &outside,
                &mut phantom,
                FACTOR,
                VOXEL_MM3,
                &MtvDefinition::PERCENT_41
            ),
            Err(MtvError::NoValue)
        );
        assert_eq!(MtvDefinition::PERCENT_41.key(), "v1:pct:41:connected");
        assert_eq!(
            MtvDefinition {
                connected_to_maximum: false,
                ..MtvDefinition::ABSOLUTE_2_5
            }
            .key(),
            "v1:abs:2.5:all"
        );
        assert_eq!(tlg_unit(SuvNormalization::BodyWeight), "g");
        assert_eq!(tlg_unit(SuvNormalization::BodySurfaceAreaDuBois), "cm²");
    }
    #[test]
    fn runs_round_trip() {
        let mask = block((2, 4), (2, 4), (1, 2)).union(&block((8, 9), (8, 9), (4, 4)));
        let runs = mask.runs();
        assert_eq!(runs.len(), 8);
        assert_eq!(runs[0], [1, 2, 2, 3]);
        assert_eq!(runs[7], [4, 9, 8, 2]);
        assert_eq!(VoxelMask::from_runs(&runs), mask);
        assert!(mask.contains([9, 9, 4]));
        assert!(!mask.contains([9, 9, 3]));
    }
    #[test]
    fn the_aggregate_counts_each_voxel_once() {
        let a = block((2, 4), (2, 4), (1, 2));
        let a2 = block((2, 4), (2, 4), (2, 3));
        let b = block((8, 9), (8, 9), (4, 4));
        let part = |mask, included, physiological| AggregatePart {
            mask,
            included,
            physiological,
        };
        let all = aggregate(
            &[
                part(&a, true, false),
                part(&a2, true, false),
                part(&b, true, false),
            ],
            &mut phantom,
            FACTOR,
            VOXEL_MM3,
        )
        .unwrap();
        assert_eq!(all.included_parts, 3);
        close(all.sum_of_parts_volume_ml, 0.288 + 0.288 + 0.064);
        close(all.sum_of_parts_tlg, 2.336 + 1.224 + 0.384);
        assert_eq!(all.overlap_voxels, 9);
        close(all.overlap_volume_ml, 0.144);
        assert_eq!(all.total.voxels, 31);
        close(all.total.volume_ml, 0.496);
        close(all.total.tlg, 2.792);
        close(all.total.maximum, 10.0);
        let without_b = aggregate(
            &[
                part(&a, true, false),
                part(&a2, true, false),
                part(&b, false, false),
            ],
            &mut phantom,
            FACTOR,
            VOXEL_MM3,
        )
        .unwrap();
        assert_eq!((without_b.included_parts, without_b.excluded_parts), (2, 1));
        assert_eq!(without_b.total.voxels, 27);
        close(without_b.total.tlg, 150.5 / 27.0 * 0.432);
        let phys = block((0, 6), (0, 6), (2, 2));
        let with_phys = aggregate(
            &[
                part(&a, true, false),
                part(&b, true, false),
                part(&phys, true, true),
            ],
            &mut phantom,
            FACTOR,
            VOXEL_MM3,
        )
        .unwrap();
        assert_eq!(with_phys.physiological_parts, 1);
        assert_eq!(with_phys.included_parts, 2);
        assert_eq!(with_phys.physiological_voxels_removed, 9);
        close(with_phys.physiological_volume_removed_ml, 0.144);
        assert_eq!(with_phys.total.voxels, 13);
        close(with_phys.total.volume_ml, 0.208);
        close(with_phys.total.tlg, 98.0 / 13.0 * 0.208);
        close(with_phys.sum_of_parts_volume_ml, 0.288 + 0.064);
        let none = aggregate(&[part(&a, false, false)], &mut phantom, FACTOR, VOXEL_MM3).unwrap();
        assert_eq!(none.total, MtvMeasurement::default());
        assert_eq!(none.excluded_parts, 1);
    }
}
