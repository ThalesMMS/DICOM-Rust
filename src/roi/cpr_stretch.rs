use super::cpr_lumen::{
    CprLumenOptions, CprLumenSection, ERR_CPR_LUMEN_INPUT, MAX_CPR_LUMEN_SECTIONS, grow_lumen,
    measure_component, normalize, poll, sample_section,
};
use super::{Cancellation, Error};
use crate::render::cpr::CprPath;
use crate::render::vec3::Vec3;
use crate::render::volume::Volume;
use std::sync::Arc;
fn input() -> Error {
    Error::sentinel(ERR_CPR_LUMEN_INPUT)
}
pub fn measure_cpr_sections_at_with(
    ctx: Option<&dyn Cancellation>,
    sample: &dyn Fn(Vec3) -> Option<f64>,
    path: Option<&CprPath>,
    opts: CprLumenOptions,
    arcs: &[f64],
) -> Result<Vec<CprLumenSection>, Error> {
    poll(ctx)?;
    let Some(path) = path else {
        return Err(input());
    };
    let length = path.length();
    if arcs.len() as i64 > MAX_CPR_LUMEN_SECTIONS
        || arcs
            .iter()
            .any(|a| !a.is_finite() || *a < -1e-9 || *a > length + 1e-9)
    {
        return Err(input());
    }
    let checked = CprLumenOptions {
        reference_arc_mm: 0.0,
        section_step_mm: length,
        ..opts
    };
    let (opts, side, _) = normalize(Some(path), checked)?;
    let mut out = Vec::with_capacity(arcs.len());
    for &arc in arcs {
        poll(ctx)?;
        let frame = path.frame_at(arc.clamp(0.0, length));
        let (mut section, grid) = sample_section(ctx, sample, &frame, &opts, side)?;
        if let Some(component) = grow_lumen(ctx, &grid, &mut section)? {
            measure_component(ctx, &grid, &component, &opts, &mut section)?;
        }
        out.push(section);
    }
    Ok(out)
}
pub fn measure_cpr_sections_at(
    ctx: Option<&dyn Cancellation>,
    volume: Option<&Arc<Volume>>,
    path: Option<&CprPath>,
    opts: CprLumenOptions,
    arcs: &[f64],
) -> Result<Vec<CprLumenSection>, Error> {
    let Some(volume) = volume else {
        return Err(input());
    };
    let _lease = volume.acquire_snapshot_context(ctx).map_err(Error::from)?;
    let reader = volume.acquire_reader().map_err(Error::from)?;
    measure_cpr_sections_at_with(ctx, &|p| reader.sample_patient(p), path, opts, arcs)
}
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CprStretchSummary {
    pub from_mm: f64,
    pub to_mm: f64,
    pub length_mm: f64,
    pub sections: usize,
    pub valid_sections: usize,
    pub min_diameter_mm: f64,
    pub min_diameter_arc_mm: f64,
    pub max_diameter_mm: f64,
    pub max_diameter_arc_mm: f64,
    pub min_area_mm2: f64,
    pub max_area_mm2: f64,
}
pub fn cpr_stretch_summary(
    sections: &[CprLumenSection],
    from_mm: f64,
    to_mm: f64,
) -> Option<CprStretchSummary> {
    if !from_mm.is_finite() || !to_mm.is_finite() {
        return None;
    }
    let (from, to) = (from_mm.min(to_mm), from_mm.max(to_mm));
    let inside: Vec<&CprLumenSection> = sections
        .iter()
        .filter(|s| s.arc_length_mm >= from - 1e-9 && s.arc_length_mm <= to + 1e-9)
        .collect();
    let valid: Vec<&&CprLumenSection> = inside.iter().filter(|s| s.valid).collect();
    let narrow = valid
        .iter()
        .min_by(|a, b| a.min_diameter_mm.total_cmp(&b.min_diameter_mm))?;
    let wide = valid
        .iter()
        .max_by(|a, b| a.max_diameter_mm.total_cmp(&b.max_diameter_mm))?;
    Some(CprStretchSummary {
        from_mm: from,
        to_mm: to,
        length_mm: to - from,
        sections: inside.len(),
        valid_sections: valid.len(),
        min_diameter_mm: narrow.min_diameter_mm,
        min_diameter_arc_mm: narrow.arc_length_mm,
        max_diameter_mm: wide.max_diameter_mm,
        max_diameter_arc_mm: wide.arc_length_mm,
        min_area_mm2: valid
            .iter()
            .map(|s| s.area_mm2)
            .fold(f64::INFINITY, f64::min),
        max_area_mm2: valid.iter().map(|s| s.area_mm2).fold(0.0, f64::max),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::cpr::new_cpr_path_checked;
    use std::f64::consts::PI;
    #[test]
    fn sections_at_chosen_positions_and_their_stretch() {
        let sample = |p: Vec3| {
            let r = if (10.0..=14.0).contains(&p.z) {
                3.0
            } else {
                2.0
            };
            Some(if p.x.hypot(p.y) <= r { 400.0 } else { 40.0 })
        };
        let path = new_cpr_path_checked(&[Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 20.0)])
            .unwrap_or_else(|e| panic!("{e}"));
        let opts = CprLumenOptions {
            threshold_min: 200.0,
            threshold_max: 1000.0,
            pixel_spacing_mm: 0.1,
            radius_mm: 6.0,
            ..Default::default()
        };
        let arcs = [2.0, 12.0, 18.0];
        let sections = measure_cpr_sections_at_with(None, &sample, Some(&path), opts, &arcs)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(sections.len(), 3);
        for (s, r) in sections.iter().zip([2.0, 3.0, 2.0]) {
            assert!(s.valid, "{}", s.reason);
            assert!((s.area_mm2 - PI * r * r).abs() / (PI * r * r) < 0.02);
            assert!((s.min_diameter_mm - 2.0 * r).abs() < 0.1);
        }
        let stretch = cpr_stretch_summary(&sections, 18.0, 2.0).unwrap_or_default();
        assert_eq!(
            (stretch.from_mm, stretch.to_mm, stretch.length_mm),
            (2.0, 18.0, 16.0)
        );
        assert_eq!(stretch.max_diameter_arc_mm, 12.0);
        assert!(cpr_stretch_summary(&sections, 3.0, 4.0).is_none());
        assert!(measure_cpr_sections_at_with(None, &sample, Some(&path), opts, &[21.0]).is_err());
    }
}
