#![allow(clippy::needless_range_loop)]
use super::Error;
use super::advanced_geometry::Point2D;
use super::marching_squares::iso_contours;
use super::measure_subpixel::closed_polygon_area;
pub const CPR_WALL_FAT_HU: f64 = -30.0;
pub const CPR_WALL_BANDS_HU: [f64; 3] = [30.0, 130.0, 350.0];
pub const CPR_WALL_MAX_RADIUS_MM: f64 = 4.0;
pub const CPR_WALL_NECK_MM: f64 = 0.3;
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CprWallOptions {
    pub fat: f64,
    pub bands: [f64; 3],
    pub max_radius_mm: f64,
    pub neck_mm: f64,
}
impl Default for CprWallOptions {
    fn default() -> CprWallOptions {
        CprWallOptions {
            fat: CPR_WALL_FAT_HU,
            bands: CPR_WALL_BANDS_HU,
            max_radius_mm: CPR_WALL_MAX_RADIUS_MM,
            neck_mm: CPR_WALL_NECK_MM,
        }
    }
}
impl CprWallOptions {
    pub fn valid(&self) -> bool {
        let [a, b, c] = self.bands;
        [self.fat, a, b, c, self.max_radius_mm, self.neck_mm]
            .iter()
            .all(|v| v.is_finite())
            && self.fat < a
            && a < b
            && b < c
            && self.max_radius_mm > 0.0
            && self.neck_mm >= 0.0
    }
    pub fn band(&self, value: f64) -> usize {
        self.bands
            .iter()
            .position(|limit| value <= *limit)
            .unwrap_or(self.bands.len())
    }
}
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CprSectionWall {
    pub vessel_area_mm2: f64,
    pub plaque_area_mm2: f64,
    pub band_areas_mm2: [f64; 4],
    pub trimmed: bool,
    pub outline: Vec<Point2D>,
}
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CprPlaqueVolume {
    pub vessel_volume_mm3: f64,
    pub lumen_volume_mm3: f64,
    pub plaque_volume_mm3: f64,
    pub band_volumes_mm3: [f64; 4],
    pub section_count: usize,
    pub without_wall_count: usize,
    pub trimmed_count: usize,
    pub from_mm: f64,
    pub to_mm: f64,
}
impl CprPlaqueVolume {
    pub fn burden_percent(&self) -> f64 {
        if self.vessel_volume_mm3 > 0.0 {
            self.plaque_volume_mm3 / self.vessel_volume_mm3 * 100.0
        } else {
            0.0
        }
    }
    pub fn band_shares_percent(&self) -> [f64; 4] {
        self.band_volumes_mm3.map(|v| {
            if self.plaque_volume_mm3 > 0.0 {
                v / self.plaque_volume_mm3 * 100.0
            } else {
                0.0
            }
        })
    }
}
pub fn cpr_plaque_volume(
    arcs: &[f64],
    lumen: &[Option<f64>],
    walls: &[Option<CprSectionWall>],
    step: f64,
) -> Option<CprPlaqueVolume> {
    let n = arcs.len().min(lumen.len()).min(walls.len());
    let mut out = CprPlaqueVolume::default();
    let half = if step.is_finite() && step > 0.0 {
        step / 2.0
    } else {
        0.0
    };
    let mut first = true;
    for i in 0..n {
        let Some(area) = lumen[i] else {
            continue;
        };
        let Some(wall) = &walls[i] else {
            out.without_wall_count += 1;
            continue;
        };
        let from = if i == 0 {
            arcs[i] - half
        } else {
            (arcs[i - 1] + arcs[i]) / 2.0
        };
        let to = if i + 1 == n {
            arcs[i] + half
        } else {
            (arcs[i] + arcs[i + 1]) / 2.0
        };
        let width = (to - from).max(0.0);
        out.vessel_volume_mm3 += wall.vessel_area_mm2 * width;
        out.lumen_volume_mm3 += area * width;
        out.plaque_volume_mm3 += wall.plaque_area_mm2 * width;
        for (sum, band) in out.band_volumes_mm3.iter_mut().zip(wall.band_areas_mm2) {
            *sum += band * width;
        }
        out.section_count += 1;
        out.trimmed_count += usize::from(wall.trimmed);
        if first {
            out.from_mm = arcs[i];
            first = false;
        }
        out.to_mm = arcs[i];
    }
    (out.section_count > 0).then_some(out)
}
pub(crate) fn distance_transform(mask: &[bool], side: usize, border_is_outside: bool) -> Vec<f64> {
    const FAR: i64 = i64::MAX / 4;
    let mut d: Vec<i64> = mask.iter().map(|m| if *m { FAR } else { 0 }).collect();
    let beyond = if border_is_outside { 0 } else { FAR };
    let at = |d: &[i64], x: i64, y: i64| -> i64 {
        if x < 0 || y < 0 || x >= side as i64 || y >= side as i64 {
            beyond
        } else {
            d[y as usize * side + x as usize]
        }
    };
    for y in 0..side as i64 {
        for x in 0..side as i64 {
            let i = y as usize * side + x as usize;
            if d[i] > 0 {
                d[i] = d[i]
                    .min(at(&d, x - 1, y) + 3)
                    .min(at(&d, x, y - 1) + 3)
                    .min(at(&d, x - 1, y - 1) + 4)
                    .min(at(&d, x + 1, y - 1) + 4);
            }
        }
    }
    for y in (0..side as i64).rev() {
        for x in (0..side as i64).rev() {
            let i = y as usize * side + x as usize;
            if d[i] > 0 {
                d[i] = d[i]
                    .min(at(&d, x + 1, y) + 3)
                    .min(at(&d, x, y + 1) + 3)
                    .min(at(&d, x + 1, y + 1) + 4)
                    .min(at(&d, x - 1, y + 1) + 4);
            }
        }
    }
    d.into_iter().map(|v| v as f64 / 3.0).collect()
}
fn reach(seeds: &[bool], mask: &[bool], side: usize) -> Vec<bool> {
    let mut result = seeds.to_vec();
    let mut stack: Vec<usize> = (0..seeds.len()).filter(|&i| seeds[i]).collect();
    while let Some(p) = stack.pop() {
        let (x, y) = (p % side, p / side);
        for ny in y.saturating_sub(1)..=(y + 1).min(side - 1) {
            for nx in x.saturating_sub(1)..=(x + 1).min(side - 1) {
                let n = ny * side + nx;
                if mask[n] && !result[n] {
                    result[n] = true;
                    stack.push(n);
                }
            }
        }
    }
    result
}
pub(crate) fn fill_holes(mask: &mut [bool], side: usize) {
    let mut outside = vec![false; mask.len()];
    let mut stack = Vec::new();
    for i in 0..side {
        for p in [i, (side - 1) * side + i, i * side, i * side + side - 1] {
            if !mask[p] && !outside[p] {
                outside[p] = true;
                stack.push(p);
            }
        }
    }
    while let Some(p) = stack.pop() {
        let (x, y) = (p % side, p / side);
        let mut visit = |n: usize| {
            if !mask[n] && !outside[n] {
                outside[n] = true;
                stack.push(n);
            }
        };
        if x > 0 {
            visit(p - 1);
        }
        if x + 1 < side {
            visit(p + 1);
        }
        if y > 0 {
            visit(p - side);
        }
        if y + 1 < side {
            visit(p + side);
        }
    }
    for (m, o) in mask.iter_mut().zip(outside) {
        if !o {
            *m = true;
        }
    }
}
fn outline(mask: &[bool], side: usize, pixel: f64) -> Result<Vec<Point2D>, Error> {
    let half = (side / 2) as f64;
    let contours = iso_contours(
        side as i64,
        side as i64,
        |x, y| {
            if mask[y as usize * side + x as usize] {
                0.5
            } else {
                -0.5
            }
        },
        0.0,
    )?;
    let mut best: Vec<Point2D> = Vec::new();
    let mut largest = 0.0;
    for contour in contours {
        let physical: Vec<Point2D> = contour
            .points
            .iter()
            .map(|p| Point2D {
                x: (p.x - half) * pixel,
                y: (p.y - half) * pixel,
            })
            .collect();
        let area = closed_polygon_area(&physical);
        if area > largest {
            largest = area;
            best = physical;
        }
    }
    Ok(best)
}
pub(crate) fn section_wall(
    values: &[f64],
    available: &[bool],
    side: usize,
    pixel: f64,
    lumen: &[bool],
    trim: &[bool],
    options: &CprWallOptions,
) -> Result<Option<CprSectionWall>, Error> {
    if !lumen.contains(&true) || pixel.is_nan() || pixel <= 0.0 {
        return Ok(None);
    }
    let c = (side / 2) as f64;
    let reach_px = (options.max_radius_mm / pixel).min(c);
    let mut tissue = vec![false; side * side];
    let mut trimmed = false;
    for y in 0..side {
        for x in 0..side {
            let i = y * side + x;
            let (dx, dy) = (x as f64 - c, y as f64 - c);
            if dx * dx + dy * dy > reach_px * reach_px {
                continue;
            }
            let dense = !available[i] || values[i] > options.fat;
            let cut = trim.get(i).copied().unwrap_or(false) && !lumen[i];
            trimmed |= cut && dense;
            tissue[i] = (dense && !cut) || lumen[i];
        }
    }
    let neck = options.neck_mm / pixel;
    let inside = distance_transform(&tissue, side, true);
    let core: Vec<bool> = inside.iter().map(|d| *d > neck).collect();
    let seeds: Vec<bool> = lumen.iter().zip(&core).map(|(l, c)| *l && *c).collect();
    if !seeds.contains(&true) {
        return Ok(None);
    }
    let kept = reach(&seeds, &core, side);
    let not_kept: Vec<bool> = kept.iter().map(|k| !k).collect();
    let from_kept = distance_transform(&not_kept, side, false);
    let mut vessel: Vec<bool> = (0..tissue.len())
        .map(|i| tissue[i] && (kept[i] || from_kept[i] <= neck) || lumen[i])
        .collect();
    fill_holes(&mut vessel, side);
    let limit = reach_px - 1.5;
    let mut bands = [0.0f64; 4];
    let mut count = 0usize;
    for y in 0..side {
        for x in 0..side {
            let i = y * side + x;
            if !vessel[i] {
                continue;
            }
            let (dx, dy) = (x as f64 - c, y as f64 - c);
            if dx * dx + dy * dy >= limit * limit || !available[i] {
                return Ok(None);
            }
            count += 1;
            if !lumen[i] {
                bands[options.band(values[i])] += 1.0;
            }
        }
    }
    let area = pixel * pixel;
    let bands = bands.map(|b| b * area);
    Ok(Some(CprSectionWall {
        vessel_area_mm2: count as f64 * area,
        plaque_area_mm2: bands.iter().sum(),
        band_areas_mm2: bands,
        trimmed,
        outline: outline(&vessel, side, pixel)?,
    }))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_options_take_rising_bands_above_the_fat() {
        assert!(CprWallOptions::default().valid());
        assert_eq!(CprWallOptions::default().bands, [30.0, 130.0, 350.0]);
        assert_eq!(CprWallOptions::default().fat, -30.0);
        let swapped = CprWallOptions {
            bands: [100.0, 20.0, 400.0],
            ..CprWallOptions::default()
        };
        assert!(!swapped.valid());
        let below_fat = CprWallOptions {
            fat: 40.0,
            ..CprWallOptions::default()
        };
        assert!(!below_fat.valid());
        let o = CprWallOptions::default();
        assert_eq!(
            [
                o.band(-10.0),
                o.band(30.0),
                o.band(31.0),
                o.band(350.0),
                o.band(351.0)
            ],
            [0, 0, 1, 2, 3]
        );
    }
    #[test]
    fn the_chamfer_distance_is_near_the_euclidean_one() {
        let side = 41;
        let mut mask = vec![false; side * side];
        for y in 0..side {
            for x in 0..side {
                let (dx, dy) = (x as f64 - 20.0, y as f64 - 20.0);
                mask[y * side + x] = dx * dx + dy * dy <= 15.0 * 15.0;
            }
        }
        let d = distance_transform(&mask, side, true);
        let centre = d[20 * side + 20];
        assert!((14.5..=16.0).contains(&centre), "{centre}");
        assert_eq!(d[0], 0.0);
    }
    #[test]
    fn holes_are_filled_and_the_outside_is_not() {
        let side = 9;
        let mut mask = vec![false; side * side];
        for y in 2..7 {
            for x in 2..7 {
                mask[y * side + x] = !(x == 4 && y == 4);
            }
        }
        fill_holes(&mut mask, side);
        assert!(mask[4 * side + 4]);
        assert!(!mask[0]);
        assert_eq!(mask.iter().filter(|m| **m).count(), 25);
    }
    #[test]
    fn the_volume_weights_each_section_by_its_stretch() {
        let wall = |plaque: f64| {
            Some(CprSectionWall {
                vessel_area_mm2: 10.0,
                plaque_area_mm2: plaque,
                band_areas_mm2: [plaque, 0.0, 0.0, 0.0],
                ..Default::default()
            })
        };
        let arcs = [0.0, 1.0, 1.5, 2.0];
        let lumen = [Some(6.0), Some(6.0), None, Some(6.0)];
        let walls = [wall(4.0), wall(4.0), None, None];
        let v = cpr_plaque_volume(&arcs, &lumen, &walls, 1.0).unwrap_or_default();
        assert!((v.plaque_volume_mm3 - 4.0 * 1.75).abs() < 1e-12);
        assert!((v.vessel_volume_mm3 - 10.0 * 1.75).abs() < 1e-12);
        assert!((v.burden_percent() - 40.0).abs() < 1e-9);
        assert_eq!((v.section_count, v.without_wall_count), (2, 1));
        assert_eq!(v.band_shares_percent()[0], 100.0);
        assert!(cpr_plaque_volume(&arcs, &lumen, &[None, None, None, None], 1.0).is_none());
    }
}
