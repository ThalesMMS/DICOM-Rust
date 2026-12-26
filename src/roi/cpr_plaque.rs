#![allow(clippy::too_many_arguments, clippy::needless_range_loop)]
use super::cpr_lumen::{
    CprLumenOptions, CprLumenProfile, CprLumenSection, ERR_CPR_LUMEN_INPUT, SectionGrid,
    grow_lumen, measure_component, normalize, poll, sample_section,
};
use super::cpr_stenosis::{CprStenosis, CprStenosisReference, cpr_stenosis_from};
use super::cpr_struts::{
    StrutRing, StrutSettings, StrutVerdict, blurred_strut_ring, candidates, holds_stent,
    sharp_strut_ring, verdict,
};
use super::cpr_wall::{
    CprPlaqueVolume, CprSectionWall, CprWallOptions, cpr_plaque_volume, distance_transform,
    fill_holes, section_wall,
};
use super::{Cancellation, Error};
use crate::codes::ucum;
use crate::deid::uid::name_uid;
use crate::render::cpr::CprPath;
use crate::render::vec3::Vec3;
use crate::render::volume::Volume;
use crate::sr::CodedEntry;
use crate::sr::code_value::from_code;
use crate::sr::measurement_report::{MeasurementGroup, ReportMeasurement, TrackingIdentifier};
use std::sync::Arc;
pub const CPR_CALCIUM_FRACTION_LIMITS: (f64, f64) = (1.3, 2.0);
pub const CPR_CALCIUM_FRACTION: f64 = 1.6;
pub const CPR_SMALLEST_CALCIUM_MM2: f64 = 0.5;
pub const CPR_RING_COVERAGE: f64 = 0.75;
pub const CPR_MIN_VOXELS_ACROSS: f64 = 3.0;
pub const CPR_STENT_NECK_MM: f64 = 0.5;
const RING_DIRECTIONS: usize = 72;
const RING_REACH_MM: f64 = 1.0;
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CprPlaqueOptions {
    pub relative_edge_fraction: f64,
    pub calcium_fraction: f64,
    pub calcium_margin_mm: f64,
    pub smallest_calcium_mm2: f64,
    pub ring_coverage: f64,
    pub min_voxels_across: f64,
    pub ignore_calcium: bool,
    pub wall: Option<CprWallOptions>,
    pub lumen_neck_mm: f64,
}
impl CprPlaqueOptions {
    pub fn normalized(mut self) -> Option<CprPlaqueOptions> {
        if self.calcium_fraction == 0.0 {
            self.calcium_fraction = CPR_CALCIUM_FRACTION;
        }
        if self.smallest_calcium_mm2 == 0.0 {
            self.smallest_calcium_mm2 = CPR_SMALLEST_CALCIUM_MM2;
        }
        if self.ring_coverage == 0.0 {
            self.ring_coverage = CPR_RING_COVERAGE;
        }
        if self.min_voxels_across == 0.0 {
            self.min_voxels_across = CPR_MIN_VOXELS_ACROSS;
        }
        let (low, high) = CPR_CALCIUM_FRACTION_LIMITS;
        let ok = (0.0..=1.0).contains(&self.relative_edge_fraction)
            && self.calcium_fraction >= low
            && self.calcium_fraction <= high
            && self.calcium_margin_mm.is_finite()
            && self.calcium_margin_mm >= 0.0
            && self.smallest_calcium_mm2.is_finite()
            && self.smallest_calcium_mm2 > 0.0
            && self.ring_coverage > 0.0
            && self.ring_coverage <= 1.0
            && self.min_voxels_across.is_finite()
            && self.min_voxels_across > 0.0
            && self.lumen_neck_mm.is_finite()
            && self.lumen_neck_mm >= 0.0
            && self.wall.is_none_or(|w| w.valid());
        ok.then_some(self)
    }
}
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CprLumenErasure {
    pub points: Vec<Vec3>,
    pub radius_mm: f64,
}
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CprSectionErasures {
    pub arc_mm: f64,
    pub strokes: Vec<CprLumenErasure>,
    pub wall_strokes: Vec<CprLumenErasure>,
    pub additions: Vec<CprLumenErasure>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CprLumenTaken {
    ByCalcium,
    ByHand,
}
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CprSectionQuality {
    pub center_value: f64,
    pub calcium_beside: bool,
    pub calcium_area_mm2: f64,
    pub ring_share: f64,
    pub bright_ring: bool,
    pub narrow: bool,
    pub corrected: bool,
    pub lumen_taken: Option<CprLumenTaken>,
    pub struts: bool,
    pub strut_ring_missed: bool,
}
impl CprSectionQuality {
    pub fn limited(&self) -> bool {
        self.calcium_beside
            || self.bright_ring
            || self.struts
            || self.strut_ring_missed
            || self.narrow
            || self.lumen_taken.is_some()
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CprLimitedStretch {
    pub from_mm: f64,
    pub to_mm: f64,
    pub sections: usize,
    pub calcium: bool,
    pub ring: bool,
    pub narrow: bool,
    pub taken: bool,
    pub struts: usize,
    pub ring_missed: usize,
}
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CprPlaqueProfile {
    pub profile: CprLumenProfile,
    pub quality: Vec<CprSectionQuality>,
    pub options: CprPlaqueOptions,
    pub contrast_range_mm: (f64, f64),
    pub contrast: Option<f64>,
    pub voxel_mm: f64,
    pub voxel_edges_mm: [Vec3; 3],
    pub walls: Vec<Option<CprSectionWall>>,
    pub holds_stent: bool,
}
impl CprPlaqueProfile {
    pub fn limited_stretches(&self) -> Vec<CprLimitedStretch> {
        let mut out: Vec<CprLimitedStretch> = Vec::new();
        let mut open = false;
        for (section, quality) in self.profile.sections.iter().zip(&self.quality) {
            if !quality.limited() {
                open = false;
                continue;
            }
            if !open {
                out.push(CprLimitedStretch {
                    from_mm: section.arc_length_mm,
                    ..Default::default()
                });
                open = true;
            }
            if let Some(last) = out.last_mut() {
                last.to_mm = section.arc_length_mm;
                last.sections += 1;
                last.calcium |= quality.calcium_beside;
                last.ring |= quality.bright_ring || quality.struts || quality.strut_ring_missed;
                last.narrow |= quality.narrow;
                last.taken |= quality.lumen_taken.is_some();
                last.struts += usize::from(quality.struts);
                last.ring_missed += usize::from(quality.strut_ring_missed);
            }
        }
        out
    }
    pub fn plaque_volume(&self) -> Option<CprPlaqueVolume> {
        self.options.wall?;
        let sections = &self.profile.sections;
        let arcs: Vec<f64> = sections.iter().map(|s| s.arc_length_mm).collect();
        let lumen: Vec<Option<f64>> = sections
            .iter()
            .map(|s| s.valid.then_some(s.area_mm2))
            .collect();
        cpr_plaque_volume(
            &arcs,
            &lumen,
            &self.walls,
            self.profile.options.section_step_mm,
        )
    }
    pub fn strut_sections(&self) -> usize {
        self.quality.iter().filter(|q| q.struts).count()
    }
    pub fn strut_ring_missed_sections(&self) -> usize {
        self.quality.iter().filter(|q| q.strut_ring_missed).count()
    }
    pub fn quantitative_sections(&self) -> usize {
        self.profile
            .sections
            .iter()
            .zip(&self.quality)
            .filter(|(s, q)| s.valid && !q.limited())
            .count()
    }
}
fn input() -> Error {
    Error::sentinel(ERR_CPR_LUMEN_INPUT)
}
fn median(values: &mut [f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    Some(values[values.len() / 2])
}
fn center_value(grid: &SectionGrid) -> Option<f64> {
    median_around(grid, grid.values.len() / 2)
}
fn separate_reference(range: (f64, f64), length: f64) -> bool {
    range.0 > 1e-9 || range.1 < length - 1e-9
}
fn median_around(grid: &SectionGrid, index: usize) -> Option<f64> {
    let side = grid.side as usize;
    let (cx, cy) = (index % side, index / side);
    let mut around = Vec::with_capacity(25);
    for y in cy.saturating_sub(2)..=(cy + 2).min(side - 1) {
        for x in cx.saturating_sub(2)..=(cx + 2).min(side - 1) {
            if grid.available[y * side + x] {
                around.push(grid.values[y * side + x]);
            }
        }
    }
    median(&mut around)
}
fn neighbours8(index: usize, side: usize) -> impl Iterator<Item = usize> {
    let (x, y) = (index % side, index / side);
    (y.saturating_sub(1)..=(y + 1).min(side - 1)).flat_map(move |ny| {
        (x.saturating_sub(1)..=(x + 1).min(side - 1)).map(move |nx| ny * side + nx)
    })
}
fn regions(mask: &[bool], side: usize, minimum: usize) -> Vec<bool> {
    let mut result = vec![false; mask.len()];
    let mut seen = vec![false; mask.len()];
    for start in 0..mask.len() {
        if !mask[start] || seen[start] {
            continue;
        }
        let mut stack = vec![start];
        let mut members = vec![start];
        seen[start] = true;
        while let Some(p) = stack.pop() {
            for n in neighbours8(p, side) {
                if mask[n] && !seen[n] {
                    seen[n] = true;
                    stack.push(n);
                    members.push(n);
                }
            }
        }
        if members.len() >= minimum {
            for m in members {
                result[m] = true;
            }
        }
    }
    result
}
fn reach(seeds: Vec<bool>, mask: &[bool], side: usize) -> Vec<bool> {
    let mut stack: Vec<usize> = (0..seeds.len()).filter(|&i| seeds[i]).collect();
    let mut result = seeds;
    while let Some(p) = stack.pop() {
        for n in neighbours8(p, side) {
            if mask[n] && !result[n] {
                result[n] = true;
                stack.push(n);
            }
        }
    }
    result
}
fn touches(mask: &[bool], other: &[bool], side: usize) -> bool {
    (0..mask.len()).any(|i| mask[i] && neighbours8(i, side).any(|n| other[n]))
}
fn component(mask: &[bool], side: usize, start: usize) -> Vec<bool> {
    let mut result = vec![false; mask.len()];
    if !mask[start] {
        return result;
    }
    let mut stack = vec![start];
    result[start] = true;
    while let Some(p) = stack.pop() {
        let (x, y) = (p % side, p / side);
        let mut visit = |n: usize| {
            if mask[n] && !result[n] {
                result[n] = true;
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
    result
}
fn open_by_neck(lumen: &[bool], side: usize, seed: usize, neck: f64) -> Vec<bool> {
    let eroded: Vec<bool> = distance_transform(lumen, side, true)
        .into_iter()
        .map(|d| d > neck)
        .collect();
    let (sx, sy) = ((seed % side) as f64, (seed / side) as f64);
    let within = neck.floor() + 1.0;
    let core = (0..eroded.len())
        .filter(|&i| eroded[i])
        .map(|i| {
            let (dx, dy) = ((i % side) as f64 - sx, (i / side) as f64 - sy);
            (i, dx * dx + dy * dy)
        })
        .filter(|(_, d)| *d <= within * within)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    let Some((core, _)) = core else {
        return lumen.to_vec();
    };
    let kept = component(&eroded, side, core);
    let outside: Vec<bool> = kept.iter().map(|k| !k).collect();
    let grown: Vec<bool> = distance_transform(&outside, side, true)
        .into_iter()
        .zip(lumen)
        .map(|(d, l)| d <= neck + 0.5 && *l)
        .collect();
    component(&grown, side, seed)
}
pub fn tissue_radius(neck: f64, lower_fraction: f64, ring_missed: bool) -> f64 {
    let nearness = 0.5 / (1.0 - lower_fraction).max(0.05);
    neck * if ring_missed { 0.5 } else { 1.5 } * (nearness * nearness * nearness).max(1.0)
}
fn fill_holes_but_tissue(
    lumen: &mut Vec<bool>,
    side: usize,
    values: &[f64],
    edge: f64,
    tissue_radius: f64,
    seed: usize,
) {
    let mut filled = lumen.clone();
    fill_holes(&mut filled, side);
    let dark: Vec<bool> = (0..filled.len())
        .map(|i| filled[i] && !lumen[i] && values[i] < edge)
        .collect();
    if !dark.contains(&true) {
        *lumen = filled;
        return;
    }
    let deep: Vec<bool> = distance_transform(&dark, side, true)
        .into_iter()
        .map(|d| d > tissue_radius)
        .collect();
    let tissue = reach(deep, &dark, side);
    if !tissue.contains(&true) {
        *lumen = filled;
        return;
    }
    for (f, t) in filled.iter_mut().zip(&tissue) {
        if *t {
            *f = false;
        }
    }
    *lumen = component(&filled, side, seed);
}
fn nearest(mask: &[bool], side: usize, pixel: usize) -> Option<usize> {
    if mask[pixel] {
        return Some(pixel);
    }
    let (px, py) = ((pixel % side) as i64, (pixel / side) as i64);
    (0..mask.len()).filter(|&i| mask[i]).min_by_key(|&i| {
        let (dx, dy) = ((i % side) as i64 - px, (i / side) as i64 - py);
        dx * dx + dy * dy
    })
}
fn calcium(
    grid: &SectionGrid,
    opts: &CprLumenOptions,
    plaque: &CprPlaqueOptions,
    center: f64,
    contrast: Option<f64>,
) -> Option<Vec<bool>> {
    let contrast = contrast?;
    let side = grid.side as usize;
    let c = (side / 2) as f64;
    let radius = opts.radius_mm / opts.pixel_spacing_mm;
    let own = plaque.calcium_fraction * center;
    let limit = plaque.calcium_fraction * center.max(contrast);
    let mut bright = vec![false; side * side];
    let mut above = vec![false; side * side];
    for y in 0..side {
        for x in 0..side {
            let (dx, dy) = (x as f64 - c, y as f64 - c);
            let i = y * side + x;
            if dx * dx + dy * dy > radius * radius || !grid.available[i] {
                continue;
            }
            bright[i] = grid.values[i] > own;
            above[i] = grid.values[i] > limit;
        }
    }
    let smallest =
        (plaque.smallest_calcium_mm2 / (opts.pixel_spacing_mm * opts.pixel_spacing_mm)).round();
    let found = regions(&above, side, (smallest as usize).max(1));
    found.contains(&true).then(|| reach(found, &bright, side))
}
fn erased_mask(
    strokes: &[CprLumenErasure],
    section: &CprLumenSection,
    side: usize,
    pixel: f64,
) -> Vec<bool> {
    let mut mask = vec![false; side * side];
    let c = (side / 2) as f64;
    for stroke in strokes {
        let radius = stroke.radius_mm / pixel;
        if radius <= 0.0 || !radius.is_finite() {
            continue;
        }
        let points: Vec<(f64, f64)> = stroke
            .points
            .iter()
            .filter(|p| p.finite())
            .map(|p| {
                let d = p.sub(section.center);
                (
                    d.dot(section.normal) / pixel + c,
                    d.dot(section.binormal) / pixel + c,
                )
            })
            .collect();
        let Some(&first) = points.first() else {
            continue;
        };
        let starts = std::iter::once(first).chain(points.iter().copied());
        for (a, b) in starts.zip(points.iter().copied()) {
            let x0 = (a.0.min(b.0) - radius).floor().max(0.0) as usize;
            let y0 = (a.1.min(b.1) - radius).floor().max(0.0) as usize;
            let x1 = (a.0.max(b.0) + radius).ceil().min(side as f64 - 1.0);
            let y1 = (a.1.max(b.1) + radius).ceil().min(side as f64 - 1.0);
            if x1 < 0.0 || y1 < 0.0 {
                continue;
            }
            let (x1, y1) = (x1 as usize, y1 as usize);
            let ab = (b.0 - a.0, b.1 - a.1);
            let squared = ab.0 * ab.0 + ab.1 * ab.1;
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let p = (x as f64 - a.0, y as f64 - a.1);
                    let u = if squared > 0.0 {
                        ((p.0 * ab.0 + p.1 * ab.1) / squared).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let (ex, ey) = (p.0 - u * ab.0, p.1 - u * ab.1);
                    if ex * ex + ey * ey <= radius * radius {
                        mask[y * side + x] = true;
                    }
                }
            }
        }
    }
    mask
}
fn ring_share(lumen: &[bool], calcium: &[bool], side: usize, pixel: f64) -> f64 {
    let c = (side / 2) as f64;
    let reach = (RING_REACH_MM / pixel).ceil() as usize + 1;
    let mut hits = 0;
    for k in 0..RING_DIRECTIONS {
        let angle = k as f64 * std::f64::consts::TAU / RING_DIRECTIONS as f64;
        let (dx, dy) = (angle.cos(), angle.sin());
        let at = |step: usize| -> Option<usize> {
            let (x, y) = (
                (c + dx * step as f64).round(),
                (c + dy * step as f64).round(),
            );
            (x >= 0.0 && y >= 0.0 && x < side as f64 && y < side as f64)
                .then(|| y as usize * side + x as usize)
        };
        let mut step = 0;
        while at(step).is_some_and(|i| lumen[i]) {
            step += 1;
        }
        if (step..step + reach).any(|s| at(s).is_some_and(|i| calcium[i])) {
            hits += 1;
        }
    }
    f64::from(hits) / RING_DIRECTIONS as f64
}
struct Measure<'a> {
    opts: CprLumenOptions,
    plaque: CprPlaqueOptions,
    side: i64,
    contrast: Option<f64>,
    voxel: [Vec3; 3],
    sample: &'a dyn Fn(Vec3) -> Option<f64>,
}
fn voxel_across(voxel: &[Vec3; 3], section: &CprLumenSection) -> f64 {
    let tangent = section.normal.cross(section.binormal);
    let length = tangent.length();
    voxel
        .iter()
        .map(|edge| {
            if length > 0.0 {
                let t = tangent.scale(1.0 / length);
                edge.sub(t.scale(edge.dot(t))).length()
            } else {
                edge.length()
            }
        })
        .fold(0.0, f64::max)
}
impl Measure<'_> {
    fn sample(
        &self,
        ctx: Option<&dyn Cancellation>,
        path: &CprPath,
        arc: f64,
    ) -> Result<(CprLumenSection, SectionGrid), Error> {
        sample_section(ctx, self.sample, &path.frame_at(arc), &self.opts, self.side)
    }
    fn struts(&self) -> StrutSettings {
        StrutSettings {
            pixel_mm: self.opts.pixel_spacing_mm,
            max_radius_mm: self.opts.radius_mm,
            minimum_lumen: self.opts.threshold_min,
            edge: self.opts.threshold_min,
            upper_fraction: self.plaque.calcium_fraction,
            step_mm: self.opts.section_step_mm,
        }
    }
    fn sharp_rings(&self, grids: &[&SectionGrid]) -> Vec<StrutRing> {
        let settings = self.struts();
        grids
            .iter()
            .map(|g| {
                if self.plaque.ignore_calcium {
                    StrutRing::default()
                } else {
                    sharp_strut_ring(&g.values, g.side as usize, &settings, self.contrast)
                }
            })
            .collect()
    }
    fn rings(
        &self,
        grids: &[&SectionGrid],
        positions: &[f64],
        stented: Option<bool>,
    ) -> (Vec<Option<Vec<bool>>>, bool) {
        let sharp = self.sharp_rings(grids);
        let settings = self.struts();
        let mut read: Vec<Option<Option<Vec<bool>>>> = vec![None; grids.len()];
        let mut blurred = |i: usize| -> Option<Vec<bool>> {
            if let Some(ring) = &read[i] {
                return ring.clone();
            }
            let g = grids[i];
            let ring = blurred_strut_ring(&g.values, g.side as usize, &settings, self.contrast);
            read[i] = Some(ring.clone());
            ring
        };
        let stented = stented.unwrap_or_else(|| holds_stent(&sharp, positions, &mut blurred));
        (candidates(&sharp, stented, &mut blurred), stented)
    }
    fn reference_value(
        &self,
        ctx: Option<&dyn Cancellation>,
        grid: &SectionGrid,
        separate: bool,
    ) -> Result<Option<f64>, Error> {
        let Some(center) = center_value(grid)
            .filter(|v| *v >= self.opts.threshold_min && *v <= self.opts.threshold_max)
        else {
            return Ok(None);
        };
        if !separate {
            return Ok(Some(center));
        }
        let quality = CprSectionQuality {
            center_value: center,
            ..Default::default()
        };
        let Some(mask) = self.opened_lumen(
            ctx,
            grid,
            &mut CprLumenSection::default(),
            &quality,
            self.opts.threshold_min,
        )?
        else {
            return Ok(None);
        };
        let depth = distance_transform(&mask, self.side as usize, true);
        let mut middle = grid.values.len() / 2;
        for (i, d) in depth.iter().enumerate() {
            if *d > depth[middle] {
                middle = i;
            }
        }
        Ok(Some(
            median_around(grid, middle)
                .filter(|&v| v <= self.opts.threshold_max)
                .unwrap_or(center)
                .max(center),
        ))
    }
    fn opened_lumen(
        &self,
        ctx: Option<&dyn Cancellation>,
        grid: &SectionGrid,
        section: &mut CprLumenSection,
        quality: &CprSectionQuality,
        threshold_min: f64,
    ) -> Result<Option<Vec<bool>>, Error> {
        let Some(found) = grow_lumen(ctx, grid, section)? else {
            return Ok(None);
        };
        let (opts, plaque) = (&self.opts, &self.plaque);
        let side = self.side as usize;
        let seed = (side / 2) * side + side / 2;
        let neck_mm = match plaque.wall.filter(|w| w.neck_mm > 0.0) {
            Some(wall) => wall.neck_mm,
            None if plaque.lumen_neck_mm > 0.0 => plaque.lumen_neck_mm,
            None if quality.struts || quality.strut_ring_missed => CPR_STENT_NECK_MM,
            None => super::cpr_wall::CPR_WALL_NECK_MM,
        };
        let neck = neck_mm * (1.0 / opts.pixel_spacing_mm);
        let mut found = open_by_neck(&found, side, seed, neck);
        let lower = if quality.center_value > 0.0 {
            threshold_min / quality.center_value
        } else {
            0.5
        };
        fill_holes_but_tissue(
            &mut found,
            side,
            &grid.values,
            threshold_min,
            tissue_radius(neck, lower, quality.strut_ring_missed),
            seed,
        );
        Ok(Some(found))
    }
    fn section(
        &self,
        ctx: Option<&dyn Cancellation>,
        sampled: (CprLumenSection, SectionGrid),
        struts: StrutVerdict,
        strokes: &[CprLumenErasure],
        wall_strokes: &[CprLumenErasure],
        additions: &[CprLumenErasure],
    ) -> Result<(CprLumenSection, CprSectionQuality, Option<CprSectionWall>), Error> {
        let (opts, plaque) = (&self.opts, &self.plaque);
        let (mut section, mut grid) = sampled;
        let mut quality = CprSectionQuality {
            center_value: center_value(&grid).unwrap_or(0.0),
            ..Default::default()
        };
        let mut threshold_min = opts.threshold_min;
        if plaque.relative_edge_fraction > 0.0 {
            let seed = grid.values.len() / 2;
            let center = grid.values[seed];
            if !grid.inside[seed] || !center.is_finite() || center <= 0.0 {
                section.reason = "centerline seed outside threshold or source".into();
                return Ok((section, quality, None));
            }
            threshold_min = threshold_min.max(center * plaque.relative_edge_fraction);
            for (i, &value) in grid.values.iter().enumerate() {
                grid.inside[i] &= value >= threshold_min;
                grid.score[i] = grid.score[i].min(value - threshold_min);
            }
        }
        let beyond = match struts {
            StrutVerdict::Told(beyond) if beyond.len() == grid.inside.len() => {
                for (inside, out) in grid.inside.iter_mut().zip(&beyond) {
                    *inside &= !out;
                }
                quality.struts = true;
                Some(beyond)
            }
            StrutVerdict::Missed => {
                quality.strut_ring_missed = true;
                None
            }
            _ => None,
        };
        let Some(found) = self.opened_lumen(ctx, &grid, &mut section, &quality, threshold_min)?
        else {
            return Ok((section, quality, None));
        };
        let side = self.side as usize;
        let seed = (side / 2) * side + side / 2;
        let pixel = opts.pixel_spacing_mm;
        for (i, inside) in found.iter().enumerate() {
            if *inside && grid.available[i] && grid.values[i] < threshold_min {
                grid.score[i] = grid.score[i].abs();
            }
        }
        let mut mask = found.clone();
        let mut cut = false;
        if let Some(calcium) = calcium(&grid, opts, plaque, quality.center_value, self.contrast) {
            let metal = beyond.as_ref().map(|beyond| {
                let seeds: Vec<bool> = calcium.iter().zip(beyond).map(|(c, b)| *c && *b).collect();
                reach(seeds, &calcium, side)
            });
            let own: Vec<bool> = match &metal {
                Some(metal) => calcium.iter().zip(metal).map(|(c, m)| *c && !m).collect(),
                None => calcium.clone(),
            };
            quality.calcium_area_mm2 = own.iter().filter(|c| **c).count() as f64 * pixel * pixel;
            let margin = if plaque.calcium_margin_mm > 0.0 {
                plaque.calcium_margin_mm / pixel + 1e-6
            } else {
                0.0
            };
            let mut near = calcium.clone();
            if margin > 0.0 {
                let r = margin.floor() as i64;
                for i in (0..calcium.len()).filter(|&i| calcium[i]) {
                    let (x, y) = ((i % side) as i64, (i / side) as i64);
                    for ny in (y - r).max(0)..=(y + r).min(side as i64 - 1) {
                        for nx in (x - r).max(0)..=(x + r).min(side as i64 - 1) {
                            let (dx, dy) = ((nx - x) as f64, (ny - y) as f64);
                            if dx * dx + dy * dy <= margin * margin {
                                near[ny as usize * side + nx as usize] = true;
                            }
                        }
                    }
                }
            }
            for i in 0..mask.len() {
                if mask[i] && near[i] {
                    mask[i] = false;
                    cut = true;
                }
            }
            quality.calcium_beside = match &metal {
                Some(_) => touches(&found, &own, side),
                None => cut || touches(&found, &calcium, side),
            };
            quality.ring_share = ring_share(&mask, &calcium, side, pixel);
            quality.bright_ring = quality.ring_share >= plaque.ring_coverage;
        }
        let taken_by_calcium = cut && !mask.contains(&true);
        if !strokes.is_empty() {
            let erased = erased_mask(strokes, &section, side, pixel);
            for i in 0..mask.len() {
                if mask[i] && erased[i] {
                    mask[i] = false;
                    quality.corrected = true;
                }
            }
        }
        let mut added = Vec::new();
        if !additions.is_empty() {
            let c = (side / 2) as f64;
            let radius = opts.radius_mm / pixel;
            added = erased_mask(additions, &section, side, pixel);
            for (i, a) in added.iter_mut().enumerate() {
                let (dx, dy) = ((i % side) as f64 - c, (i / side) as f64 - c);
                *a &= grid.available[i] && dx * dx + dy * dy <= radius * radius && !mask[i];
                if *a {
                    mask[i] = true;
                    quality.corrected = true;
                }
            }
        }
        if (cut || quality.corrected)
            && let Some(kept) = nearest(&mask, side, seed)
        {
            mask = component(&mask, side, kept);
        }
        if !mask.contains(&true) {
            quality.lumen_taken = Some(if taken_by_calcium {
                CprLumenTaken::ByCalcium
            } else {
                CprLumenTaken::ByHand
            });
            section.reason = if taken_by_calcium {
                "lumen taken by calcium".into()
            } else {
                "lumen erased by hand".into()
            };
            return Ok((section, quality, None));
        }
        if added.iter().zip(&mask).any(|(a, m)| *a && *m) {
            let best = (0..found.len())
                .filter(|&i| found[i])
                .map(|i| grid.score[i])
                .fold(1e-6, f64::max);
            let mut score = grid.score.clone();
            for i in (0..score.len()).filter(|&i| added[i] && mask[i]) {
                score[i] = score[i].max(best);
            }
            let boosted = SectionGrid {
                side: grid.side,
                values: Vec::new(),
                available: grid.available.clone(),
                inside: Vec::new(),
                score,
            };
            measure_component(ctx, &boosted, &mask, opts, &mut section)?;
        } else {
            measure_component(ctx, &grid, &mask, opts, &mut section)?;
        }
        quality.narrow = section.valid
            && section.min_diameter_mm
                < plaque.min_voxels_across * voxel_across(&self.voxel, &section);
        let wall = match plaque.wall {
            Some(options) if section.valid => {
                let trim = erased_mask(wall_strokes, &section, side, pixel);
                section_wall(
                    &grid.values,
                    &grid.available,
                    side,
                    pixel,
                    &mask,
                    &trim,
                    &options,
                )?
            }
            _ => None,
        };
        Ok((section, quality, wall))
    }
}
type Strokes<'a> = (
    &'a [CprLumenErasure],
    &'a [CprLumenErasure],
    &'a [CprLumenErasure],
);
fn strokes_at(erasures: &[CprSectionErasures], arc: f64) -> Strokes<'_> {
    erasures
        .iter()
        .find(|e| (e.arc_mm - arc).abs() <= 1e-6)
        .map_or((&[], &[], &[]), |e| {
            (&e.strokes, &e.wall_strokes, &e.additions)
        })
}
pub fn analyze_cpr_plaque_with(
    ctx: Option<&dyn Cancellation>,
    sample: &dyn Fn(Vec3) -> Option<f64>,
    voxel_mm: f64,
    path: Option<&CprPath>,
    opts: CprLumenOptions,
    plaque: CprPlaqueOptions,
    contrast_range_mm: Option<(f64, f64)>,
    erasures: &[CprSectionErasures],
) -> Result<CprPlaqueProfile, Error> {
    if !voxel_mm.is_finite() || voxel_mm < 0.0 {
        return Err(input());
    }
    let voxel = [
        Vec3::new(voxel_mm, 0.0, 0.0),
        Vec3::new(0.0, voxel_mm, 0.0),
        Vec3::new(0.0, 0.0, voxel_mm),
    ];
    analyze_edges(
        ctx,
        sample,
        voxel,
        path,
        opts,
        plaque,
        contrast_range_mm,
        erasures,
    )
}
fn analyze_edges(
    ctx: Option<&dyn Cancellation>,
    sample: &dyn Fn(Vec3) -> Option<f64>,
    voxel: [Vec3; 3],
    path: Option<&CprPath>,
    opts: CprLumenOptions,
    plaque: CprPlaqueOptions,
    contrast_range_mm: Option<(f64, f64)>,
    erasures: &[CprSectionErasures],
) -> Result<CprPlaqueProfile, Error> {
    poll(ctx)?;
    let (opts, side, positions) = normalize(path, opts)?;
    let (Some(path), Some(plaque)) = (path, plaque.normalized()) else {
        return Err(input());
    };
    if !voxel.iter().all(|e| e.length().is_finite()) {
        return Err(input());
    }
    let length = path.length();
    let range = contrast_range_mm.unwrap_or((0.0, length));
    if !(range.0.is_finite() && range.1.is_finite() && range.0 <= range.1) {
        return Err(input());
    }
    let mut measure = Measure {
        opts,
        plaque,
        side,
        contrast: None,
        voxel,
        sample,
    };
    let mut sampled = Vec::with_capacity(positions.len());
    let mut references = Vec::new();
    let separate = separate_reference(range, length);
    for &arc in &positions {
        poll(ctx)?;
        let pair = measure.sample(ctx, path, arc)?;
        if !plaque.ignore_calcium
            && arc >= range.0 - 1e-9
            && arc <= range.1 + 1e-9
            && let Some(value) = measure.reference_value(ctx, &pair.1, separate)?
        {
            references.push(value);
        }
        sampled.push(pair);
    }
    measure.contrast = median(&mut references);
    let mut out = CprPlaqueProfile {
        profile: CprLumenProfile {
            options: opts,
            path_length_mm: length,
            reference_index: -1,
            sections: Vec::with_capacity(positions.len()),
        },
        quality: Vec::with_capacity(positions.len()),
        options: plaque,
        contrast_range_mm: range,
        contrast: measure.contrast,
        voxel_mm: 0.0,
        voxel_edges_mm: voxel,
        walls: Vec::with_capacity(positions.len()),
        holds_stent: false,
    };
    let grids: Vec<&SectionGrid> = sampled.iter().map(|(_, g)| g).collect();
    let (rings, stented) = measure.rings(&grids, &positions, None);
    out.holds_stent = stented;
    let step = opts.section_step_mm;
    let verdicts: Vec<StrutVerdict> = (0..positions.len())
        .map(|i| verdict(i, &positions, &rings, step))
        .collect();
    drop(rings);
    for ((&arc, sampled), struts) in positions.iter().zip(sampled).zip(verdicts) {
        poll(ctx)?;
        let (strokes, wall_strokes, additions) = strokes_at(erasures, arc);
        let (section, quality, wall) =
            measure.section(ctx, sampled, struts, strokes, wall_strokes, additions)?;
        if (arc - opts.reference_arc_mm).abs() <= 1e-9 {
            out.profile.reference_index = out.profile.sections.len() as i64;
        }
        out.voxel_mm = out.voxel_mm.max(voxel_across(&voxel, &section));
        out.profile.sections.push(section);
        out.quality.push(quality);
        out.walls.push(wall);
    }
    Ok(out)
}
fn voxel_edges(volume: &Volume) -> [Vec3; 3] {
    [
        volume.axis_x.scale(volume.col_spacing),
        volume.axis_y.scale(volume.row_spacing),
        volume.normal.scale(volume.slice_spacing),
    ]
}
pub fn analyze_cpr_plaque(
    ctx: Option<&dyn Cancellation>,
    volume: Option<&Arc<Volume>>,
    path: Option<&CprPath>,
    opts: CprLumenOptions,
    plaque: CprPlaqueOptions,
    contrast_range_mm: Option<(f64, f64)>,
    erasures: &[CprSectionErasures],
) -> Result<CprPlaqueProfile, Error> {
    let Some(volume) = volume else {
        return Err(input());
    };
    let _lease = volume.acquire_snapshot_context(ctx).map_err(Error::from)?;
    let reader = volume.acquire_reader().map_err(Error::from)?;
    analyze_edges(
        ctx,
        &|p| reader.sample_patient(p),
        voxel_edges(volume),
        path,
        opts,
        plaque,
        contrast_range_mm,
        erasures,
    )
}
pub fn remeasure_cpr_plaque_section_with(
    ctx: Option<&dyn Cancellation>,
    sample: &dyn Fn(Vec3) -> Option<f64>,
    path: Option<&CprPath>,
    profile: &mut CprPlaqueProfile,
    index: usize,
    strokes: &[CprLumenErasure],
    wall_strokes: &[CprLumenErasure],
    additions: &[CprLumenErasure],
) -> Result<(), Error> {
    let (opts, side, _) = normalize(path, profile.profile.options)?;
    let (Some(path), Some(arc)) = (
        path,
        profile.profile.sections.get(index).map(|s| s.arc_length_mm),
    ) else {
        return Err(input());
    };
    let measure = Measure {
        opts,
        plaque: profile.options,
        side,
        contrast: profile.contrast,
        voxel: profile.voxel_edges_mm,
        sample,
    };
    let reach = super::cpr_struts::reach(opts.section_step_mm);
    let near: Vec<f64> = profile
        .profile
        .sections
        .iter()
        .map(|s| s.arc_length_mm)
        .filter(|a| (a - arc).abs() <= reach)
        .collect();
    let mut grids = Vec::with_capacity(near.len());
    for &at in &near {
        grids.push(measure.sample(ctx, path, at)?);
    }
    let at = near
        .iter()
        .position(|a| (a - arc).abs() <= 1e-9)
        .unwrap_or(0);
    let refs: Vec<&SectionGrid> = grids.iter().map(|(_, g)| g).collect();
    let (rings, _) = measure.rings(&refs, &near, Some(profile.holds_stent));
    let struts = verdict(at, &near, &rings, opts.section_step_mm);
    let sampled = grids.swap_remove(at);
    let (section, quality, wall) =
        measure.section(ctx, sampled, struts, strokes, wall_strokes, additions)?;
    profile.profile.sections[index] = section;
    profile.quality[index] = quality;
    if profile.walls.len() == profile.profile.sections.len() {
        profile.walls[index] = wall;
    }
    Ok(())
}
pub fn remeasure_cpr_plaque_section(
    ctx: Option<&dyn Cancellation>,
    volume: Option<&Arc<Volume>>,
    path: Option<&CprPath>,
    profile: &mut CprPlaqueProfile,
    index: usize,
    strokes: &[CprLumenErasure],
    wall_strokes: &[CprLumenErasure],
    additions: &[CprLumenErasure],
) -> Result<(), Error> {
    let Some(volume) = volume else {
        return Err(input());
    };
    let _lease = volume.acquire_snapshot_context(ctx).map_err(Error::from)?;
    let reader = volume.acquire_reader().map_err(Error::from)?;
    remeasure_cpr_plaque_section_with(
        ctx,
        &|p| reader.sample_patient(p),
        path,
        profile,
        index,
        strokes,
        wall_strokes,
        additions,
    )
}
pub fn plaque_stenosis(
    profile: &mut CprPlaqueProfile,
    reference: &CprStenosisReference,
) -> Result<CprStenosis, Error> {
    plaque_stenosis_from(profile, reference, f64::NEG_INFINITY)
}
pub fn plaque_stenosis_from(
    profile: &mut CprPlaqueProfile,
    reference: &CprStenosisReference,
    from_mm: f64,
) -> Result<CprStenosis, Error> {
    plaque_stenosis_between(profile, reference, from_mm, None)
}
pub fn plaque_stenosis_between(
    profile: &mut CprPlaqueProfile,
    reference: &CprStenosisReference,
    from_mm: f64,
    interval: Option<super::cpr_stenosis::CprReferenceRange>,
) -> Result<CprStenosis, Error> {
    let stenosis = if interval.is_none() {
        cpr_stenosis_from(&profile.profile, reference, from_mm)?
    } else {
        super::cpr_stenosis::stenosis_within(&profile.profile, reference, from_mm, interval)?
    };
    let distal = stenosis.distal;
    let lumen = &mut profile.profile;
    lumen.reference_index = lumen
        .sections
        .iter()
        .enumerate()
        .filter(|(_, s)| s.valid && distal.range.contains(s.arc_length_mm))
        .min_by(|a, b| {
            (a.1.arc_length_mm - distal.position_mm)
                .abs()
                .total_cmp(&(b.1.arc_length_mm - distal.position_mm).abs())
        })
        .map_or(-1, |(i, _)| i as i64);
    for (section, own) in lumen.sections.iter_mut().zip(&stenosis.sections) {
        section.area_reduction_percent = own.map_or(0.0, |o| o.area_reduction_percent);
        section.diameter_reduction_percent = own.map_or(0.0, |o| o.diameter_reduction_percent);
    }
    Ok(stenosis)
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CprStrokeCounts {
    pub lumen: usize,
    pub wall: usize,
    pub added: usize,
}
fn private_code(value: &str, meaning: &str) -> CodedEntry {
    CodedEntry::new(value, "99DCMRUST", meaning)
}
pub fn plaque_measurement_groups(
    plaque: &CprPlaqueProfile,
    strokes: CprStrokeCounts,
    sop_instance_uid: &str,
    contrast_units: &CodedEntry,
) -> Vec<MeasurementGroup> {
    let mm = from_code(ucum::Mm);
    let mm2 = from_code(ucum::SquareMillimeter);
    let pct = from_code(ucum::Percent);
    let none = from_code(ucum::NoUnits);
    let m = |code: &str, meaning: &str, value: f64, units: &CodedEntry| ReportMeasurement {
        concept_name: private_code(code, meaning),
        value,
        units: units.clone(),
        ..Default::default()
    };
    let flag = |b: bool| if b { 1.0 } else { 0.0 };
    let finding = || {
        private_code(
            "CPRLumenQualification",
            "Qualification of the lumen sections",
        )
    };
    let o = &plaque.options;
    let mut first = MeasurementGroup {
        tracking: TrackingIdentifier {
            uid: name_uid(&["dcm-rust/roi/cpr-plaque", sop_instance_uid, "qualification"]),
            identifier: "CPR lumen qualification".into(),
        },
        finding: finding(),
        ..Default::default()
    };
    let told = !o.ignore_calcium;
    let mut list = vec![m(
        "CalciumExcluded",
        "Calcium excluded from the lumen",
        flag(told),
        &none,
    )];
    if told {
        list.extend([
            m(
                "CalciumFraction",
                "Calcium limit, percent of the contrast",
                o.calcium_fraction * 100.0,
                &pct,
            ),
            m(
                "CalciumMargin",
                "Lumen margin taken with calcium",
                o.calcium_margin_mm,
                &mm,
            ),
            m(
                "SmallestCalcium",
                "Smallest calcium region",
                o.smallest_calcium_mm2,
                &mm2,
            ),
            m(
                "RingCoverage",
                "Bright ring coverage of the directions",
                o.ring_coverage * 100.0,
                &pct,
            ),
        ]);
        if let Some(contrast) = plaque.contrast {
            list.extend([
                m(
                    "Contrast",
                    if separate_reference(plaque.contrast_range_mm, plaque.profile.path_length_mm) {
                        "Contrast inside the reference lumen"
                    } else {
                        "Contrast of the reference at the centerline"
                    },
                    contrast,
                    contrast_units,
                ),
                m(
                    "ContrastFrom",
                    "Start of the stretch the contrast was read in",
                    plaque.contrast_range_mm.0,
                    &mm,
                ),
                m(
                    "ContrastTo",
                    "End of the stretch the contrast was read in",
                    plaque.contrast_range_mm.1,
                    &mm,
                ),
            ]);
        }
    }
    let stretches = plaque.limited_stretches();
    list.extend([
        m(
            "MinVoxelsAcross",
            "Source voxels a lumen has to be across",
            o.min_voxels_across,
            &none,
        ),
        m(
            "LumenStrokes",
            "Strokes erased from the lumen by hand",
            strokes.lumen as f64,
            &none,
        ),
        m(
            "WallStrokes",
            "Strokes trimmed from the wall by hand",
            strokes.wall as f64,
            &none,
        ),
        m(
            "AddedStrokes",
            "Strokes added to the lumen by hand",
            strokes.added as f64,
            &none,
        ),
        m(
            "QuantitativeSections",
            "Sections with a quantitative measure",
            plaque.quantitative_sections() as f64,
            &none,
        ),
        m(
            "StrutSections",
            "Sections with the ring of a stent's struts told",
            plaque.strut_sections() as f64,
            &none,
        ),
        m(
            "StrutRingMissedSections",
            "Sections with the ring of a stent's struts missed",
            plaque.strut_ring_missed_sections() as f64,
            &none,
        ),
        m(
            "LimitedStretches",
            "Stretches short of a quantitative measure",
            stretches.len() as f64,
            &none,
        ),
    ]);
    first.measurements = list.into_iter().filter(|x| x.value.is_finite()).collect();
    let mut out = vec![first];
    for (index, stretch) in stretches.iter().enumerate() {
        let measurements = [
            m("LimitedFrom", "Start of the stretch", stretch.from_mm, &mm),
            m("LimitedTo", "End of the stretch", stretch.to_mm, &mm),
            m(
                "LimitedSections",
                "Sections in the stretch",
                stretch.sections as f64,
                &none,
            ),
            m(
                "LimitedByCalcium",
                "Calcium beside the lumen",
                flag(stretch.calcium),
                &none,
            ),
            m(
                "LimitedByRing",
                "Bright ring around the lumen",
                flag(stretch.ring),
                &none,
            ),
            m(
                "LimitedByNarrow",
                "Lumen narrower than the voxels allow",
                flag(stretch.narrow),
                &none,
            ),
            m(
                "LimitedByTaken",
                "Lumen taken whole",
                flag(stretch.taken),
                &none,
            ),
            m(
                "StrutSections",
                "Sections with the ring of a stent's struts told",
                stretch.struts as f64,
                &none,
            ),
            m(
                "StrutRingMissedSections",
                "Sections with the ring of a stent's struts missed",
                stretch.ring_missed as f64,
                &none,
            ),
        ];
        out.push(MeasurementGroup {
            tracking: TrackingIdentifier {
                uid: name_uid(&[
                    "dcm-rust/roi/cpr-plaque",
                    sop_instance_uid,
                    "limited",
                    &index.to_string(),
                ]),
                identifier: format!(
                    "Not a quantitative measure from {:.1} to {:.1} mm",
                    stretch.from_mm, stretch.to_mm
                ),
            },
            finding: finding(),
            measurements: measurements
                .into_iter()
                .filter(|x| x.value.is_finite())
                .collect(),
            ..Default::default()
        });
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::cpr::new_cpr_path_checked;
    use crate::roi::cpr_stenosis::CprReferenceRange;
    use std::f64::consts::PI;
    fn straight(length: f64) -> CprPath {
        new_cpr_path_checked(&[
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, length / 2.0),
            Vec3::new(0.0, 0.0, length),
        ])
        .unwrap_or_else(|e| panic!("{e}"))
    }
    fn options() -> CprLumenOptions {
        CprLumenOptions {
            threshold_min: 150.0,
            threshold_max: 1500.0,
            section_step_mm: 1.0,
            pixel_spacing_mm: 0.1,
            radius_mm: 5.0,
            ..Default::default()
        }
    }
    fn vessel(p: Vec3) -> Option<f64> {
        let r = p.x.hypot(p.y);
        let plaque = (8.0..=12.0).contains(&p.z) && (p.x - 1.6).hypot(p.y) <= 1.0;
        Some(if plaque {
            1200.0
        } else if r <= 2.0 {
            400.0
        } else {
            40.0
        })
    }
    fn analyze(
        sample: &dyn Fn(Vec3) -> Option<f64>,
        plaque: CprPlaqueOptions,
        erasures: &[CprSectionErasures],
    ) -> CprPlaqueProfile {
        analyze_cpr_plaque_with(
            None,
            sample,
            0.4,
            Some(&straight(20.0)),
            options(),
            plaque,
            Some((0.0, 5.0)),
            erasures,
        )
        .unwrap_or_else(|e| panic!("{e}"))
    }
    #[test]
    fn relative_edge_tracks_the_local_connected_tube() {
        let tube = |p: Vec3| {
            let center = if (10.0..11.0).contains(&p.z) {
                80.0
            } else if p.z < 10.0 {
                400.0
            } else {
                700.0
            };
            let radius = p.x.hypot(p.y);
            Some(if radius <= 1.5 {
                center
            } else if radius <= 2.0 {
                0.6 * center
            } else if (p.x - 2.5).hypot(p.y) <= 0.6 {
                2000.0
            } else if (p.x + 3.0).hypot(p.y) <= 0.6 {
                center
            } else {
                40.0
            })
        };
        let measure = |fraction| {
            analyze(
                &tube,
                CprPlaqueOptions {
                    relative_edge_fraction: fraction,
                    ignore_calcium: true,
                    ..Default::default()
                },
                &[],
            )
        };
        let low = measure(0.5);
        let high = measure(0.75);
        for i in [2, 18] {
            assert!((low.profile.sections[i].area_mm2 - 4.0 * std::f64::consts::PI).abs() < 0.8);
            assert!((high.profile.sections[i].area_mm2 - 2.25 * std::f64::consts::PI).abs() < 0.8);
        }
        assert!(!high.profile.sections[10].valid);
        assert!(!low.profile.sections[10].valid);
        assert!(
            CprPlaqueOptions {
                relative_edge_fraction: 1.01,
                ..Default::default()
            }
            .normalized()
            .is_none()
        );
    }
    fn lens(a: f64, b: f64, d: f64) -> f64 {
        let x = (d * d + a * a - b * b) / (2.0 * d);
        let y = (d * d + b * b - a * a) / (2.0 * d);
        a * a * (x / a).acos() + b * b * (y / b).acos()
            - 0.5 * ((a + b - d) * (d + a - b) * (d - a + b) * (d + a + b)).sqrt()
    }
    #[test]
    fn opening_removes_a_thin_bridge_even_without_wall_or_calcium() {
        let sample = |p: Vec3| {
            let inside = p.x.hypot(p.y) <= 2.0
                || (p.x - 3.5).hypot(p.y) <= 0.9
                || ((1.5..=3.5).contains(&p.x) && p.y.abs() < 0.15);
            Some(if inside { 400.0 } else { 40.0 })
        };
        let got = analyze(
            &sample,
            CprPlaqueOptions {
                ignore_calcium: true,
                ..Default::default()
            },
            &[],
        );
        for section in got.profile.sections {
            assert!(
                (section.area_mm2 - PI * 4.0).abs() < 0.3,
                "{}",
                section.area_mm2
            );
        }
    }
    #[test]
    fn an_explicit_whole_path_still_uses_the_centerline_for_contrast() {
        let sample = |p: Vec3| {
            Some(if (p.x - 0.8).hypot(p.y) > 1.6 {
                40.0
            } else if p.x < 0.4 {
                250.0
            } else {
                400.0
            })
        };
        let path = straight(2.0);
        let scan = |reference| {
            analyze_cpr_plaque_with(
                None,
                &sample,
                0.4,
                Some(&path),
                options(),
                CprPlaqueOptions::default(),
                reference,
                &[],
            )
            .unwrap_or_else(|e| panic!("{e}"))
        };
        let whole = scan(None);
        assert_eq!(whole.contrast, Some(250.0));
        assert_eq!(whole, scan(Some((0.0, 2.0))));
        let selected = scan(Some((1.0, 2.0)));
        assert_eq!(selected.contrast, Some(400.0));
        assert!(selected.quality.iter().all(|q| q.center_value == 250.0));
    }
    #[test]
    fn a_large_bright_neighbour_across_a_thin_bridge_is_not_reference_contrast() {
        let sample = |p: Vec3| {
            Some(if (p.x - 3.0).hypot(p.y) <= 1.4 {
                1200.0
            } else if p.x.hypot(p.y) <= 1.0 || ((0.9..=3.0).contains(&p.x) && p.y.abs() < 0.15) {
                400.0
            } else {
                40.0
            })
        };
        let got = analyze(&sample, CprPlaqueOptions::default(), &[]);
        assert_eq!(got.contrast, Some(400.0));
        assert!(got.profile.sections.iter().all(|s| s.valid));
    }
    #[test]
    fn calcium_leaves_the_lumen_and_only_where_it_is() {
        let got = analyze(&vessel, CprPlaqueOptions::default(), &[]);
        assert_eq!(got.contrast, Some(400.0));
        let disc = PI * 4.0;
        let left = disc - lens(2.0, 1.0, 1.6);
        for (s, q) in got.profile.sections.iter().zip(&got.quality) {
            assert!(s.valid, "{} mm: {}", s.arc_length_mm, s.reason);
            let in_plaque = (8.0..=12.0).contains(&s.arc_length_mm);
            let expected = if in_plaque { left } else { disc };
            assert!(
                (s.area_mm2 - expected).abs() / expected < 0.02,
                "{} mm: {} vs {expected}",
                s.arc_length_mm,
                s.area_mm2
            );
            assert_eq!(q.calcium_beside, in_plaque, "{} mm", s.arc_length_mm);
            assert_eq!(q.limited(), in_plaque);
            assert!(!q.bright_ring && !q.narrow && !q.corrected);
        }
        let stretches = got.limited_stretches();
        assert_eq!(stretches.len(), 1);
        assert_eq!((stretches[0].from_mm, stretches[0].to_mm), (8.0, 12.0));
        assert!(stretches[0].calcium && !stretches[0].ring && stretches[0].sections == 5);
        assert_eq!(got.quantitative_sections(), got.profile.sections.len() - 5);
    }
    #[test]
    fn without_a_contrast_no_calcium_is_told() {
        let got = analyze_cpr_plaque_with(
            None,
            &vessel,
            0.4,
            Some(&straight(20.0)),
            options(),
            CprPlaqueOptions::default(),
            Some((0.2, 0.4)),
            &[],
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(got.contrast, None);
        assert!(got.quality.iter().all(|q| !q.limited()));
        let at_plaque = &got.profile.sections[10];
        let union = PI * 4.0 + PI - lens(2.0, 1.0, 1.6);
        assert!(
            (at_plaque.area_mm2 - union).abs() / union < 0.02,
            "{}",
            at_plaque.area_mm2
        );
    }
    #[test]
    fn a_margin_takes_a_rim_and_never_makes_the_lumen_larger() {
        let none = analyze(&vessel, CprPlaqueOptions::default(), &[]);
        let mut last = none.profile.sections[10].area_mm2;
        for margin in [0.2, 0.4, 0.8] {
            let got = analyze(
                &vessel,
                CprPlaqueOptions {
                    calcium_margin_mm: margin,
                    ..Default::default()
                },
                &[],
            );
            let area = got.profile.sections[10].area_mm2;
            assert!(area < last, "margin {margin}: {area} vs {last}");
            last = area;
            assert_eq!(got.profile.sections[2], none.profile.sections[2]);
        }
    }
    #[test]
    fn a_lumen_taken_whole_by_calcium_is_left_out_and_counted() {
        let sample = |p: Vec3| {
            let r = p.x.hypot(p.y);
            Some(if (8.0..=12.0).contains(&p.z) && r <= 2.0 {
                if r <= 0.3 { 700.0 } else { 1400.0 }
            } else if r <= 2.0 {
                400.0
            } else {
                40.0
            })
        };
        let got = analyze(
            &sample,
            CprPlaqueOptions {
                calcium_margin_mm: 0.5,
                ..Default::default()
            },
            &[],
        );
        let (s, q) = (&got.profile.sections[10], &got.quality[10]);
        assert!(!s.valid);
        assert_eq!(s.reason, "lumen taken by calcium");
        assert_eq!(q.lumen_taken, Some(CprLumenTaken::ByCalcium));
        assert!(got.limited_stretches()[0].taken);
    }
    #[test]
    fn a_bright_ring_is_told_around_the_lumen() {
        let sample = |p: Vec3| {
            let r = p.x.hypot(p.y);
            let stent = (5.5..=14.5).contains(&p.z);
            Some(if stent && (1.5..=1.8).contains(&r) {
                1300.0
            } else if r <= 1.5 || (!stent && r <= 1.8) {
                400.0
            } else {
                40.0
            })
        };
        let got = analyze(&sample, CprPlaqueOptions::default(), &[]);
        for (s, q) in got.profile.sections.iter().zip(&got.quality) {
            let stent = (6.0..=14.0).contains(&s.arc_length_mm);
            assert_eq!(q.bright_ring, stent, "{} mm", s.arc_length_mm);
            if stent {
                assert!(q.ring_share > 0.99 && q.struts && q.limited());
                assert!(!q.calcium_beside && q.calcium_area_mm2 == 0.0);
                let inside = PI * 1.5 * 1.5;
                assert!(
                    (s.area_mm2 - inside).abs() / inside < 0.03,
                    "{}",
                    s.area_mm2
                );
            }
        }
        let stretches = got.limited_stretches();
        assert_eq!(stretches.len(), 1);
        assert!(stretches[0].ring);
    }
    #[test]
    fn a_narrow_lumen_is_flagged_by_the_voxels_it_is_across() {
        let sample = |p: Vec3| {
            let r = p.x.hypot(p.y);
            let radius = if (8.0..=12.0).contains(&p.z) {
                0.5
            } else {
                2.0
            };
            Some(if r <= radius { 400.0 } else { 40.0 })
        };
        let got = analyze(&sample, CprPlaqueOptions::default(), &[]);
        for (s, q) in got.profile.sections.iter().zip(&got.quality) {
            assert_eq!(
                q.narrow,
                (8.0..=12.0).contains(&s.arc_length_mm),
                "{} mm",
                s.arc_length_mm
            );
        }
        assert!(got.limited_stretches()[0].narrow);
    }
    #[test]
    fn an_erasure_changes_its_section_only_and_can_be_taken_back() {
        let path = straight(20.0);
        let reference = CprStenosisReference::Distal {
            distal: CprReferenceRange::new(15.0, 20.0),
        };
        let mut got = analyze(&vessel, CprPlaqueOptions::default(), &[]);
        let before = got.clone();
        let first = plaque_stenosis(&mut got, &reference).unwrap_or_else(|e| panic!("{e}"));
        let stroke = CprLumenErasure {
            points: vec![Vec3::new(-3.0, -3.0, 4.0), Vec3::new(-3.0, 3.0, 4.0)],
            radius_mm: 3.0,
        };
        remeasure_cpr_plaque_section_with(
            None,
            &vessel,
            Some(&path),
            &mut got,
            4,
            std::slice::from_ref(&stroke),
            &[],
            &[],
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let half = PI * 2.0;
        let erased = got.profile.sections[4].area_mm2;
        assert!((erased - half).abs() / half < 0.03, "{erased}");
        assert!(got.quality[4].corrected && !got.quality[4].limited());
        for i in (0..got.profile.sections.len()).filter(|i| *i != 4) {
            assert_eq!(
                got.profile.sections[i].contours,
                before.profile.sections[i].contours
            );
            assert_eq!(got.quality[i], before.quality[i]);
        }
        let second = plaque_stenosis(&mut got, &reference).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(second.minimum_area_index, 4);
        assert!(second.area_stenosis_percent > first.area_stenosis_percent + 10.0);
        let whole = analyze(
            &vessel,
            CprPlaqueOptions::default(),
            &[CprSectionErasures {
                arc_mm: 4.0,
                strokes: vec![stroke],
                ..CprSectionErasures::default()
            }],
        );
        assert_eq!(
            whole.profile.sections[4].contours,
            got.profile.sections[4].contours
        );
        remeasure_cpr_plaque_section_with(None, &vessel, Some(&path), &mut got, 4, &[], &[], &[])
            .unwrap_or_else(|e| panic!("{e}"));
        let third = plaque_stenosis(&mut got, &reference).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            got.profile.sections[4].contours,
            before.profile.sections[4].contours
        );
        assert_eq!(got.quality, before.quality);
        assert_eq!(third, first);
        let all = CprLumenErasure {
            points: vec![Vec3::new(0.0, 0.0, 4.0)],
            radius_mm: 4.0,
        };
        remeasure_cpr_plaque_section_with(
            None,
            &vessel,
            Some(&path),
            &mut got,
            4,
            &[all],
            &[],
            &[],
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(got.quality[4].lumen_taken, Some(CprLumenTaken::ByHand));
        assert_eq!(got.profile.sections[4].reason, "lumen erased by hand");
    }
    #[test]
    fn an_addition_changes_its_section_only_and_can_be_taken_back() {
        let narrowed = |p: Vec3| -> Option<f64> {
            let r = p.x.hypot(p.y);
            let plaque = (3.5..=4.5).contains(&p.z) && p.x > 0.0;
            Some(if r <= 2.0 && !plaque { 400.0 } else { 40.0 })
        };
        let path = straight(20.0);
        let mut got = analyze(&narrowed, CprPlaqueOptions::default(), &[]);
        let before = got.clone();
        let disc = PI * 4.0;
        let narrow = before.profile.sections[4].area_mm2;
        assert!((narrow - disc / 2.0).abs() / disc < 0.05, "{narrow}");
        let stroke = CprLumenErasure {
            points: vec![Vec3::new(1.0, -1.0, 4.0), Vec3::new(1.0, 1.0, 4.0)],
            radius_mm: 1.0,
        };
        remeasure_cpr_plaque_section_with(
            None,
            &narrowed,
            Some(&path),
            &mut got,
            4,
            &[],
            &[],
            std::slice::from_ref(&stroke),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let added = got.profile.sections[4].area_mm2;
        assert!(added > narrow + 0.3 * disc, "{narrow} -> {added}");
        assert!(added < disc * 1.15, "{added}");
        assert!(got.quality[4].corrected);
        for i in (0..got.profile.sections.len()).filter(|i| *i != 4) {
            assert_eq!(got.profile.sections[i], before.profile.sections[i]);
            assert_eq!(got.quality[i], before.quality[i]);
        }
        let whole = analyze(
            &narrowed,
            CprPlaqueOptions::default(),
            &[CprSectionErasures {
                arc_mm: 4.0,
                additions: vec![stroke],
                ..CprSectionErasures::default()
            }],
        );
        assert_eq!(whole.profile.sections[4], got.profile.sections[4]);
        let apart = CprLumenErasure {
            points: vec![Vec3::new(4.0, 4.0, 4.0)],
            radius_mm: 0.5,
        };
        let mut away = before.clone();
        remeasure_cpr_plaque_section_with(
            None,
            &narrowed,
            Some(&path),
            &mut away,
            4,
            &[],
            &[],
            std::slice::from_ref(&apart),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            away.profile.sections[4].area_mm2,
            before.profile.sections[4].area_mm2
        );
        remeasure_cpr_plaque_section_with(None, &narrowed, Some(&path), &mut got, 4, &[], &[], &[])
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(got.profile.sections[4], before.profile.sections[4]);
        assert_eq!(got.quality[4], before.quality[4]);
    }
    #[test]
    fn options_out_of_range_are_refused() {
        for plaque in [
            CprPlaqueOptions {
                calcium_fraction: 1.1,
                ..Default::default()
            },
            CprPlaqueOptions {
                calcium_margin_mm: -1.0,
                ..Default::default()
            },
            CprPlaqueOptions {
                ring_coverage: 1.5,
                ..Default::default()
            },
        ] {
            let got = analyze_cpr_plaque_with(
                None,
                &vessel,
                0.4,
                Some(&straight(20.0)),
                options(),
                plaque,
                None,
                &[],
            );
            assert!(got.is_err_and(|e| e.is(ERR_CPR_LUMEN_INPUT)));
        }
    }
    #[test]
    fn the_tissue_radius_grows_with_a_higher_edge_and_shrinks_where_a_ring_is_missed() {
        assert!((tissue_radius(5.0, 0.5, false) - 7.5).abs() < 1e-12);
        assert!((tissue_radius(5.0, 0.3, false) - 7.5).abs() < 1e-12);
        let nearness: f64 = 0.5 / 0.3;
        assert!((tissue_radius(5.0, 0.7, false) - 7.5 * nearness.powi(3)).abs() < 1e-9);
        assert!((tissue_radius(5.0, 0.5, true) - 2.5).abs() < 1e-12);
        assert!((tissue_radius(1.0, 1.0, false) - 1.5 * 1000.0).abs() < 1e-6);
    }
    #[test]
    fn wide_dark_tissue_stays_out_and_specks_and_calcium_go_back_in() {
        let side = 81usize;
        let c = 40.0;
        let pixel = 0.1;
        let at = |i: usize| ((i % side) as f64 - c, (i / side) as f64 - c);
        let plaque = |i: usize| {
            let (x, y) = at(i);
            (x * pixel - 1.2).hypot(y * pixel) <= 1.0
        };
        let speck = |i: usize| {
            let (x, y) = at(i);
            (x * pixel + 2.0).hypot(y * pixel) <= 0.15
        };
        let nodule = |i: usize| {
            let (x, y) = at(i);
            (x * pixel).hypot(y * pixel + 2.0) <= 0.3
        };
        let values: Vec<f64> = (0..side * side)
            .map(|i| {
                let (x, y) = at(i);
                if plaque(i) {
                    40.0
                } else if speck(i) {
                    150.0
                } else if nodule(i) {
                    900.0
                } else if (x * pixel).hypot(y * pixel) <= 3.0 {
                    400.0
                } else {
                    50.0
                }
            })
            .collect();
        let threshold: Vec<bool> = values.iter().map(|v| (200.0..=640.0).contains(v)).collect();
        let seed = 40 * side + 40;
        assert!(threshold[seed]);
        let mut lumen = component(&threshold, side, seed);
        fill_holes_but_tissue(
            &mut lumen,
            side,
            &values,
            200.0,
            tissue_radius(5.0, 0.5, false),
            seed,
        );
        for i in 0..side * side {
            if plaque(i) {
                assert!(!lumen[i], "the plaque stays out");
            } else if speck(i) || nodule(i) {
                assert!(lumen[i], "specks and calcium go back in");
            } else {
                assert_eq!(lumen[i], threshold[i], "nothing else changes");
            }
        }
        let disc: Vec<bool> = (0..side * side)
            .map(|i| {
                let (x, y) = at(i);
                x.hypot(y) <= 20.0
            })
            .collect();
        let mut same = disc.clone();
        fill_holes_but_tissue(&mut same, side, &values, 200.0, 7.5, seed);
        assert_eq!(same, disc);
    }
}
