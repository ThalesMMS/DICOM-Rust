use super::{Cancellation, Error};
use crate::render::vec3::Vec3;
use crate::render::volume::Volume;
use std::sync::Arc;
pub const VESSEL_TUBE_DEFAULT_RADIUS_MM: f64 = 4.0;
pub const VESSEL_TUBE_RADII_MM: (f64, f64) = (2.0, 10.0);
pub const ERR_VESSEL_TUBE: &str = "roi: invalid vessel tube";
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VesselTubeGrid {
    pub width: usize,
    pub height: usize,
    pub depth: usize,
    pub origin: Vec3,
    pub column: Vec3,
    pub row: Vec3,
    pub slice: Vec3,
}
impl VesselTubeGrid {
    pub fn count(&self) -> usize {
        self.width * self.height * self.depth
    }
    pub fn voxel_mm3(&self) -> f64 {
        self.column.cross(self.row).dot(self.slice).abs()
    }
    pub fn of(volume: &Volume) -> Option<VesselTubeGrid> {
        let (w, h, d) = (volume.cols, volume.rows, volume.depth);
        if w < 1 || h < 1 || d < 1 || volume.geometry().requires_resampling {
            return None;
        }
        let at = |x: i64, y: i64, z: i64| {
            volume.voxel_to_patient(Vec3::new(x as f64, y as f64, z as f64))
        };
        let origin = at(0, 0, 0);
        let step = |n: i64, far: Vec3, unit: Vec3, spacing: f64| {
            if n > 1 {
                far.sub(origin).scale(1.0 / (n - 1) as f64)
            } else {
                unit.scale(spacing)
            }
        };
        let grid = VesselTubeGrid {
            width: w as usize,
            height: h as usize,
            depth: d as usize,
            origin,
            column: step(w, at(w - 1, 0, 0), volume.axis_x, volume.col_spacing),
            row: step(h, at(0, h - 1, 0), volume.axis_y, volume.row_spacing),
            slice: step(d, at(0, 0, d - 1), volume.normal, volume.slice_spacing),
        };
        let near = |a: Vec3, b: Vec3| a.sub(b).length() <= 1e-3;
        let regular = (0..d).all(|z| near(at(0, 0, z), origin.add(grid.slice.scale(z as f64))))
            && near(
                at(w - 1, h - 1, d - 1),
                origin
                    .add(grid.column.scale((w - 1) as f64))
                    .add(grid.row.scale((h - 1) as f64))
                    .add(grid.slice.scale((d - 1) as f64)),
            );
        regular.then_some(grid)
    }
}
fn inverse(a: Vec3, b: Vec3, c: Vec3) -> Option<[Vec3; 3]> {
    let det = a.dot(b.cross(c));
    if !det.is_finite() || det.abs() <= 1e-12 {
        return None;
    }
    Some([
        b.cross(c).scale(1.0 / det),
        c.cross(a).scale(1.0 / det),
        a.cross(b).scale(1.0 / det),
    ])
}
pub fn vessel_tube_labels(
    grid: &VesselTubeGrid,
    paths: &[&[Vec3]],
    radius_mm: f64,
) -> Option<Vec<u16>> {
    let to_voxel = inverse(grid.column, grid.row, grid.slice)?;
    if grid.count() == 0 || radius_mm <= 0.0 || !radius_mm.is_finite() || paths.len() > 65534 {
        return None;
    }
    let voxel = |p: Vec3| {
        let d = p.sub(grid.origin);
        [to_voxel[0].dot(d), to_voxel[1].dot(d), to_voxel[2].dot(d)]
    };
    let reach = [
        to_voxel[0].length() * radius_mm,
        to_voxel[1].length() * radius_mm,
        to_voxel[2].length() * radius_mm,
    ];
    let limit = [
        (grid.width - 1) as f64,
        (grid.height - 1) as f64,
        (grid.depth - 1) as f64,
    ];
    let mut labels = vec![0u16; grid.count()];
    for (index, path) in paths.iter().enumerate() {
        let label = index as u16 + 1;
        let Some(first) = path.first() else {
            continue;
        };
        let starts = if path.len() == 1 {
            std::slice::from_ref(first)
        } else {
            &path[..path.len() - 1]
        };
        for (k, &a) in starts.iter().enumerate() {
            let b = if path.len() == 1 { a } else { path[k + 1] };
            if !a.finite() || !b.finite() {
                continue;
            }
            let (va, vb) = (voxel(a), voxel(b));
            let mut low = [0usize; 3];
            let mut high = [0usize; 3];
            let mut empty = false;
            for axis in 0..3 {
                let l = (va[axis].min(vb[axis]) - reach[axis])
                    .floor()
                    .clamp(0.0, limit[axis]);
                let h = (va[axis].max(vb[axis]) + reach[axis])
                    .ceil()
                    .clamp(0.0, limit[axis]);
                empty |= l > h;
                low[axis] = l as usize;
                high[axis] = h as usize;
            }
            if empty {
                continue;
            }
            let along = b.sub(a);
            let squared = along.dot(along);
            for z in low[2]..=high[2] {
                for y in low[1]..=high[1] {
                    let start = grid
                        .origin
                        .add(grid.row.scale(y as f64))
                        .add(grid.slice.scale(z as f64));
                    let base = (z * grid.height + y) * grid.width;
                    for x in low[0]..=high[0] {
                        if labels[base + x] != 0 {
                            continue;
                        }
                        let p = start.add(grid.column.scale(x as f64));
                        let t = if squared > 0.0 {
                            (p.sub(a).dot(along) / squared).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let d = p.sub(a.add(along.scale(t)));
                        if d.dot(d) <= radius_mm * radius_mm {
                            labels[base + x] = label;
                        }
                    }
                }
            }
        }
    }
    Some(labels)
}
pub fn vessel_tube_mask(
    grid: &VesselTubeGrid,
    paths: &[&[Vec3]],
    radius_mm: f64,
) -> Option<Vec<u8>> {
    vessel_tube_labels(grid, paths, radius_mm)
        .map(|labels| labels.iter().map(|l| u8::from(*l != 0)).collect())
}
pub fn vessel_tube_keep(mask: &[u8], volume: &mut [f32], value: f32) {
    for (voxel, keep) in volume.iter_mut().zip(mask) {
        if *keep == 0 {
            *voxel = value;
        }
    }
}
#[derive(Debug, Clone, PartialEq, Default)]
pub struct VesselTubeCoverage {
    pub total_voxels: usize,
    pub voxels: usize,
    pub volume_mm3: f64,
    pub per_path: Vec<usize>,
}
impl VesselTubeCoverage {
    pub fn of(grid: &VesselTubeGrid, labels: &[u16], paths: usize) -> VesselTubeCoverage {
        let mut per_path = vec![0usize; paths];
        for label in labels.iter().filter(|l| **l != 0) {
            if let Some(count) = per_path.get_mut(usize::from(*label) - 1) {
                *count += 1;
            }
        }
        let voxels = per_path.iter().sum();
        VesselTubeCoverage {
            total_voxels: labels.len(),
            voxels,
            volume_mm3: voxels as f64 * grid.voxel_mm3(),
            per_path,
        }
    }
    pub fn share(&self) -> f64 {
        if self.total_voxels == 0 {
            0.0
        } else {
            self.voxels as f64 / self.total_voxels as f64
        }
    }
}
#[derive(Debug, Clone)]
pub struct VesselTubeVolume {
    pub volume: Arc<Volume>,
    pub coverage: VesselTubeCoverage,
    pub radius_mm: f64,
    pub elsewhere: f64,
}
pub fn isolate_vessel_tubes(
    ctx: Option<&dyn Cancellation>,
    volume: &Arc<Volume>,
    paths: &[&[Vec3]],
    radius_mm: f64,
    elsewhere: f64,
) -> Result<VesselTubeVolume, Error> {
    let grid = VesselTubeGrid::of(volume).ok_or_else(|| {
        Error::with_message(
            ERR_VESSEL_TUBE,
            format!("{ERR_VESSEL_TUBE}: the slices of the volume are not on a regular grid"),
        )
    })?;
    let labels = vessel_tube_labels(&grid, paths, radius_mm)
        .ok_or_else(|| Error::sentinel(ERR_VESSEL_TUBE))?;
    let coverage = VesselTubeCoverage::of(&grid, &labels, paths.len());
    let mask: Vec<u8> = labels.iter().map(|l| u8::from(*l != 0)).collect();
    let copy = volume
        .masked_copy(ctx, &mask, elsewhere)
        .map_err(Error::from)?;
    Ok(VesselTubeVolume {
        volume: copy,
        coverage,
        radius_mm,
        elsewhere,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    fn grid() -> VesselTubeGrid {
        VesselTubeGrid {
            width: 40,
            height: 40,
            depth: 30,
            origin: Vec3::new(10.0, -5.0, 2.0),
            column: Vec3::new(0.0, 0.5, 0.0),
            row: Vec3::new(-0.5, 0.0, 0.0),
            slice: Vec3::new(0.0, 0.0, 0.5),
        }
    }
    fn place(grid: &VesselTubeGrid, x: usize, y: usize, z: usize) -> Vec3 {
        grid.origin
            .add(grid.column.scale(x as f64))
            .add(grid.row.scale(y as f64))
            .add(grid.slice.scale(z as f64))
    }
    fn distance(p: Vec3, a: Vec3, b: Vec3) -> f64 {
        let along = b.sub(a);
        let t = (p.sub(a).dot(along) / along.dot(along)).clamp(0.0, 1.0);
        p.sub(a.add(along.scale(t))).length()
    }
    #[test]
    fn the_tube_keeps_the_voxels_near_the_paths_and_no_others() {
        let grid = grid();
        let bent = [
            place(&grid, 10, 20, 2),
            place(&grid, 10, 20, 15),
            place(&grid, 25, 20, 27),
        ];
        let point = [place(&grid, 34, 5, 5)];
        let radius = 2.0;
        let paths: [&[Vec3]; 2] = [&bent, &point];
        let mask = vessel_tube_mask(&grid, &paths, radius).unwrap_or_else(|| panic!("mask"));
        let labels = vessel_tube_labels(&grid, &paths, radius).unwrap_or_else(|| panic!("labels"));
        assert_eq!(mask.len(), 40 * 40 * 30);
        let (mut inside, mut wrong, mut ball) = (0, 0, 0);
        for z in 0..30 {
            for y in 0..40 {
                for x in 0..40 {
                    let p = place(&grid, x, y, z);
                    let on_bent =
                        distance(p, bent[0], bent[1]).min(distance(p, bent[1], bent[2])) <= radius;
                    let on_point = p.sub(point[0]).length() <= radius;
                    let i = (z * 40 + y) * 40 + x;
                    inside += usize::from(on_bent || on_point);
                    ball += usize::from(on_point && !on_bent);
                    wrong += usize::from((mask[i] == 1) != (on_bent || on_point));
                    let label = if on_bent { 1 } else { 2 * u16::from(on_point) };
                    wrong += usize::from(labels[i] != label);
                }
            }
        }
        assert_eq!(wrong, 0);
        assert!(
            inside > 1500 && inside < 40 * 40 * 30 / 4,
            "{inside} inside"
        );
        let coverage = VesselTubeCoverage::of(&grid, &labels, 2);
        assert_eq!(coverage.voxels, inside);
        assert_eq!(coverage.per_path, [inside - ball, ball]);
        assert!((coverage.volume_mm3 - inside as f64 * 0.125).abs() < 1e-9);
        assert!((coverage.share() - inside as f64 / 48000.0).abs() < 1e-12);
        let mut volume = vec![40.0f32; mask.len()];
        for z in 0..30 {
            for y in 0..12 {
                for x in 0..30 {
                    volume[(z * 40 + y) * 40 + x] = 500.0;
                }
            }
        }
        volume[(10 * 40 + 20) * 40 + 10] = 400.0;
        vessel_tube_keep(&mask, &mut volume, -1024.0);
        assert_eq!(volume[(10 * 40 + 20) * 40 + 10], 400.0);
        assert_eq!(volume[(10 * 40 + 3) * 40 + 3], -1024.0);
        assert!(!volume.contains(&500.0));
        assert_eq!(volume.iter().filter(|v| **v > -1024.0).count(), inside);
        assert!(vessel_tube_mask(&grid, &paths[..1], 0.0).is_none());
        let mut flat = grid;
        flat.slice = flat.column;
        assert!(vessel_tube_mask(&flat, &paths[..1], 2.0).is_none());
        let none = vessel_tube_mask(&grid, &[], 2.0).unwrap_or_else(|| panic!("mask"));
        assert!(!none.contains(&1));
    }
}
