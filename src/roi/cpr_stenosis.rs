use super::cpr_lumen::{
    CprLumenOptions, CprLumenProfile, CprLumenReportOptions, ERR_CPR_LUMEN_INPUT,
    ERR_CPR_LUMEN_REFERENCE, measure_cpr_lumen_sections,
};
use super::{Cancellation, Error};
use crate::codes::{sct, ucum};
use crate::deid::uid::name_uid;
use crate::render::cpr::CprPath;
use crate::render::volume::Volume;
use crate::sr::CodedEntry;
use crate::sr::code_value::from_code;
use crate::sr::measurement_report::{
    GRAPHIC_TYPE_POINT_3D, MeasurementGroup, MeasurementReport, Point3D, ReportMeasurement,
    SpatialReference, TrackingIdentifier,
};
use std::sync::Arc;
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CprReferenceRange {
    pub from_mm: f64,
    pub to_mm: f64,
}
impl CprReferenceRange {
    pub const fn new(from_mm: f64, to_mm: f64) -> CprReferenceRange {
        CprReferenceRange { from_mm, to_mm }
    }
    pub fn contains(&self, arc_mm: f64) -> bool {
        arc_mm >= self.from_mm - 1e-9 && arc_mm <= self.to_mm + 1e-9
    }
    pub fn middle(&self) -> f64 {
        (self.from_mm + self.to_mm) / 2.0
    }
    fn checked(&self, length: f64) -> bool {
        self.from_mm.is_finite()
            && self.to_mm.is_finite()
            && self.from_mm >= 0.0
            && self.from_mm <= self.to_mm
            && self.to_mm <= length + 1e-9
    }
}
fn default_width(length: f64) -> f64 {
    (length / 4.0).clamp(2.0, 10.0).min(length).max(0.0)
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CprStenosisReference {
    Section {
        arc_mm: f64,
    },
    Distal {
        distal: CprReferenceRange,
    },
    ProximalDistal {
        proximal: CprReferenceRange,
        distal: CprReferenceRange,
    },
}
impl CprStenosisReference {
    pub fn default_distal(length: f64) -> CprReferenceRange {
        CprReferenceRange::new(length - default_width(length), length)
    }
    pub fn default_proximal(length: f64) -> CprReferenceRange {
        CprReferenceRange::new(0.0, default_width(length))
    }
    pub fn distal_default(length: f64) -> CprStenosisReference {
        CprStenosisReference::Distal {
            distal: Self::default_distal(length),
        }
    }
    pub fn proximal_distal_default(length: f64) -> CprStenosisReference {
        CprStenosisReference::ProximalDistal {
            proximal: Self::default_proximal(length),
            distal: Self::default_distal(length),
        }
    }
    pub fn anchor_arc(&self) -> f64 {
        match self {
            CprStenosisReference::Section { arc_mm } => *arc_mm,
            CprStenosisReference::Distal { distal }
            | CprStenosisReference::ProximalDistal { distal, .. } => distal.middle(),
        }
    }
    pub fn fits(&self, length: f64) -> bool {
        if !length.is_finite() || length <= 0.0 {
            return false;
        }
        match self {
            CprStenosisReference::Section { arc_mm } => {
                arc_mm.is_finite() && *arc_mm >= 0.0 && *arc_mm <= length
            }
            CprStenosisReference::Distal { distal } => distal.checked(length),
            CprStenosisReference::ProximalDistal { proximal, distal } => {
                proximal.checked(length)
                    && distal.checked(length)
                    && proximal.middle() < distal.middle()
            }
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CprReferenceSide {
    pub range: CprReferenceRange,
    pub position_mm: f64,
    pub area_mm2: f64,
    pub min_diameter_mm: f64,
    pub section_count: usize,
}
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CprSectionStenosis {
    pub reference_area_mm2: f64,
    pub reference_diameter_mm: f64,
    pub area_reduction_percent: f64,
    pub diameter_reduction_percent: f64,
}
#[derive(Debug, Clone, PartialEq)]
pub struct CprStenosis {
    pub reference: CprStenosisReference,
    pub proximal: Option<CprReferenceSide>,
    pub distal: CprReferenceSide,
    pub minimum_area_index: usize,
    pub minimum_area_mm2: f64,
    pub minimum_area_arc_mm: f64,
    pub reference_area_mm2: f64,
    pub area_stenosis_percent: f64,
    pub minimum_diameter_index: usize,
    pub minimum_diameter_mm: f64,
    pub minimum_diameter_arc_mm: f64,
    pub reference_diameter_mm: f64,
    pub diameter_stenosis_percent: f64,
    pub equivalent_diameter_mm: f64,
    pub valid_sections: usize,
    pub sections: Vec<Option<CprSectionStenosis>>,
}
fn reference_error(side: &str) -> Error {
    Error::with_message(
        ERR_CPR_LUMEN_REFERENCE,
        format!("{ERR_CPR_LUMEN_REFERENCE}: no measurable section in the {side} reference"),
    )
}
fn side_of(profile: &CprLumenProfile, range: CprReferenceRange) -> Option<CprReferenceSide> {
    let within: Vec<_> = profile
        .sections
        .iter()
        .filter(|s| s.valid && range.contains(s.arc_length_mm))
        .collect();
    if within.is_empty() {
        return None;
    }
    let n = within.len() as f64;
    let side = CprReferenceSide {
        range,
        position_mm: within.iter().map(|s| s.arc_length_mm).sum::<f64>() / n,
        area_mm2: within.iter().map(|s| s.area_mm2).sum::<f64>() / n,
        min_diameter_mm: within.iter().map(|s| s.min_diameter_mm).sum::<f64>() / n,
        section_count: within.len(),
    };
    (side.area_mm2 > 0.0 && side.min_diameter_mm > 0.0).then_some(side)
}
pub fn cpr_stenosis(
    profile: &CprLumenProfile,
    reference: &CprStenosisReference,
) -> Result<CprStenosis, Error> {
    cpr_stenosis_from(profile, reference, f64::NEG_INFINITY)
}
pub fn cpr_stenosis_from(
    profile: &CprLumenProfile,
    reference: &CprStenosisReference,
    from_mm: f64,
) -> Result<CprStenosis, Error> {
    stenosis_within(profile, reference, from_mm, None)
}
pub(crate) fn stenosis_within(
    profile: &CprLumenProfile,
    reference: &CprStenosisReference,
    from_mm: f64,
    interval: Option<CprReferenceRange>,
) -> Result<CprStenosis, Error> {
    if !reference.fits(profile.path_length_mm)
        || from_mm.is_nan()
        || interval.is_some_and(|range| !range.checked(profile.path_length_mm))
    {
        return Err(Error::sentinel(ERR_CPR_LUMEN_INPUT));
    }
    let (proximal, distal) = match *reference {
        CprStenosisReference::Section { arc_mm } => {
            let section = profile
                .sections
                .iter()
                .find(|s| (s.arc_length_mm - arc_mm).abs() <= 1e-9)
                .filter(|s| s.valid && s.area_mm2 > 0.0 && s.min_diameter_mm > 0.0)
                .ok_or_else(|| {
                    Error::with_message(
                        ERR_CPR_LUMEN_REFERENCE,
                        format!("{ERR_CPR_LUMEN_REFERENCE} at {arc_mm:.3} mm"),
                    )
                })?;
            let side = CprReferenceSide {
                range: CprReferenceRange::new(arc_mm, arc_mm),
                position_mm: arc_mm,
                area_mm2: section.area_mm2,
                min_diameter_mm: section.min_diameter_mm,
                section_count: 1,
            };
            (None, side)
        }
        CprStenosisReference::Distal { distal } => (
            None,
            side_of(profile, distal).ok_or_else(|| reference_error("distal"))?,
        ),
        CprStenosisReference::ProximalDistal { proximal, distal } => (
            Some(side_of(profile, proximal).ok_or_else(|| reference_error("proximal"))?),
            side_of(profile, distal).ok_or_else(|| reference_error("distal"))?,
        ),
    };
    let at = |arc: f64| -> (f64, f64) {
        let Some(first) = proximal else {
            return (distal.area_mm2, distal.min_diameter_mm);
        };
        if distal.position_mm <= first.position_mm {
            return (
                (first.area_mm2 + distal.area_mm2) / 2.0,
                (first.min_diameter_mm + distal.min_diameter_mm) / 2.0,
            );
        }
        let share =
            ((arc - first.position_mm) / (distal.position_mm - first.position_mm)).clamp(0.0, 1.0);
        (
            first.area_mm2 + share * (distal.area_mm2 - first.area_mm2),
            first.min_diameter_mm + share * (distal.min_diameter_mm - first.min_diameter_mm),
        )
    };
    let mut sections = Vec::with_capacity(profile.sections.len());
    let mut minimum_area: Option<usize> = None;
    let mut minimum_diameter: Option<usize> = None;
    let mut valid_sections = 0;
    for (i, s) in profile.sections.iter().enumerate() {
        if !s.valid
            || interval.is_some_and(|range| {
                !range.contains(s.arc_length_mm) || s.arc_length_mm < from_mm - 1e-9
            })
        {
            sections.push(None);
            continue;
        }
        valid_sections += 1;
        let (area, diameter) = at(s.arc_length_mm);
        let section = CprSectionStenosis {
            reference_area_mm2: area,
            reference_diameter_mm: diameter,
            area_reduction_percent: 100.0 * (1.0 - s.area_mm2 / area),
            diameter_reduction_percent: 100.0 * (1.0 - s.min_diameter_mm / diameter),
        };
        if !section.area_reduction_percent.is_finite()
            || !section.diameter_reduction_percent.is_finite()
        {
            return Err(Error::sentinel(ERR_CPR_LUMEN_INPUT));
        }
        sections.push(Some(section));
        if s.arc_length_mm < from_mm - 1e-9 {
            continue;
        }
        if minimum_area.is_none_or(|m| s.area_mm2 < profile.sections[m].area_mm2) {
            minimum_area = Some(i);
        }
        if minimum_diameter.is_none_or(|m| s.min_diameter_mm < profile.sections[m].min_diameter_mm)
        {
            minimum_diameter = Some(i);
        }
    }
    let (Some(ai), Some(di)) = (minimum_area, minimum_diameter) else {
        if interval.is_some() {
            return Err(Error::with_message(
                ERR_CPR_LUMEN_INPUT,
                format!("{ERR_CPR_LUMEN_INPUT}: no valid section in selected interval"),
            ));
        }
        if valid_sections > 0 && from_mm.is_finite() {
            return Err(Error::with_message(
                ERR_CPR_LUMEN_INPUT,
                format!("{ERR_CPR_LUMEN_INPUT}: no valid section from {from_mm:.1} mm on"),
            ));
        }
        return Err(reference_error("distal"));
    };
    let (a, d) = (&profile.sections[ai], &profile.sections[di]);
    let reference_area_mm2 = at(a.arc_length_mm).0;
    let reference_diameter_mm = at(d.arc_length_mm).1;
    Ok(CprStenosis {
        reference: *reference,
        proximal,
        distal,
        minimum_area_index: ai,
        minimum_area_mm2: a.area_mm2,
        minimum_area_arc_mm: a.arc_length_mm,
        reference_area_mm2,
        area_stenosis_percent: 100.0 * (1.0 - a.area_mm2 / reference_area_mm2),
        minimum_diameter_index: di,
        minimum_diameter_mm: d.min_diameter_mm,
        minimum_diameter_arc_mm: d.arc_length_mm,
        reference_diameter_mm,
        diameter_stenosis_percent: 100.0 * (1.0 - d.min_diameter_mm / reference_diameter_mm),
        equivalent_diameter_mm: (4.0 * a.area_mm2 / std::f64::consts::PI).sqrt(),
        valid_sections,
        sections,
    })
}
pub fn analyze_cpr_stenosis(
    ctx: Option<&dyn Cancellation>,
    volume: Option<&Arc<Volume>>,
    path: Option<&CprPath>,
    mut opts: CprLumenOptions,
    reference: &CprStenosisReference,
) -> Result<(CprLumenProfile, CprStenosis), Error> {
    let Some(length) = path.map(|p| p.length()) else {
        return Err(Error::sentinel(ERR_CPR_LUMEN_INPUT));
    };
    if !reference.fits(length) {
        return Err(Error::sentinel(ERR_CPR_LUMEN_INPUT));
    }
    opts.reference_arc_mm = reference.anchor_arc();
    let mut profile = measure_cpr_lumen_sections(ctx, volume, path, opts)?;
    let stenosis = cpr_stenosis(&profile, reference)?;
    if !matches!(reference, CprStenosisReference::Section { .. }) {
        let distal = stenosis.distal;
        profile.reference_index = profile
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
    }
    for (section, own) in profile.sections.iter_mut().zip(&stenosis.sections) {
        if let Some(own) = own {
            section.area_reduction_percent = own.area_reduction_percent;
            section.diameter_reduction_percent = own.diameter_reduction_percent;
        }
    }
    Ok((profile, stenosis))
}
fn private_code(value: &str, meaning: &str) -> CodedEntry {
    CodedEntry::new(value, "99DCMRUST", meaning)
}
fn plain(concept: CodedEntry, value: f64, units: CodedEntry) -> ReportMeasurement {
    ReportMeasurement {
        concept_name: concept,
        value,
        units,
        ..Default::default()
    }
}
const SECTION_REFERENCE_CODES: [&str; 3] = ["ReferenceArc", "ReferenceArea", "ReferenceMin"];
pub fn stenosis_measurement_report(
    profile: Option<&CprLumenProfile>,
    stenosis: &CprStenosis,
    opts: &CprLumenReportOptions,
) -> Result<MeasurementReport, Error> {
    let mut report = CprLumenProfile::measurement_report(profile, opts)?;
    let Some(profile) = profile else {
        return Err(Error::sentinel(ERR_CPR_LUMEN_REFERENCE));
    };
    if stenosis.sections.len() != profile.sections.len() || report.groups.is_empty() {
        return Err(Error::sentinel(ERR_CPR_LUMEN_INPUT));
    }
    let mm = from_code(ucum::Mm);
    let mm2 = from_code(ucum::SquareMillimeter);
    let pct = from_code(ucum::Percent);
    let none = from_code(ucum::NoUnits);
    let parameters = &mut report.groups[0].measurements;
    if !matches!(stenosis.reference, CprStenosisReference::Section { .. }) {
        parameters
            .retain(|m| !SECTION_REFERENCE_CODES.contains(&m.concept_name.code_value.as_str()));
    }
    let (kind, kind_meaning) = match stenosis.reference {
        CprStenosisReference::Section { .. } => (0.0, "explicit section"),
        CprStenosisReference::Distal { .. } => (1.0, "distal stretch"),
        CprStenosisReference::ProximalDistal { .. } => (2.0, "proximal and distal stretches"),
    };
    parameters.push(plain(
        private_code(
            "ReferenceKind",
            &format!("Stenosis reference: {kind_meaning}"),
        ),
        kind,
        none.clone(),
    ));
    let sides = stenosis
        .proximal
        .map(|s| ("Proximal", s))
        .into_iter()
        .chain(
            (!matches!(stenosis.reference, CprStenosisReference::Section { .. }))
                .then_some(("Distal", stenosis.distal)),
        );
    for (name, side) in sides {
        let lower = name.to_lowercase();
        for m in [
            plain(
                private_code(
                    &format!("{name}ReferenceStart"),
                    &format!("Start of the {lower} reference along the path"),
                ),
                side.range.from_mm,
                mm.clone(),
            ),
            plain(
                private_code(
                    &format!("{name}ReferenceEnd"),
                    &format!("End of the {lower} reference along the path"),
                ),
                side.range.to_mm,
                mm.clone(),
            ),
            plain(
                private_code(
                    &format!("{name}ReferenceArea"),
                    &format!("Mean {lower} reference lumen area"),
                ),
                side.area_mm2,
                mm2.clone(),
            ),
            plain(
                private_code(
                    &format!("{name}ReferenceMin"),
                    &format!("Mean {lower} reference minimum Feret diameter"),
                ),
                side.min_diameter_mm,
                mm.clone(),
            ),
            plain(
                private_code(
                    &format!("{name}ReferenceSections"),
                    &format!("Sections in the {lower} reference"),
                ),
                side.section_count as f64,
                none.clone(),
            ),
        ] {
            if !m.value.is_finite() {
                return Err(Error::sentinel(ERR_CPR_LUMEN_INPUT));
            }
            parameters.push(m);
        }
    }
    let area_code = from_code(sct::LumenAreaStenosis);
    let diameter_code = from_code(sct::LumenDiameterStenosis);
    for (group, own) in report.groups[1..].iter_mut().zip(&stenosis.sections) {
        let Some(own) = own else { continue };
        for m in &mut group.measurements {
            if m.concept_name == area_code {
                m.value = own.area_reduction_percent;
            } else if m.concept_name == diameter_code {
                m.value = own.diameter_reduction_percent;
            }
        }
    }
    let point = |index: usize| -> SpatialReference {
        let c = profile.sections[index].center;
        SpatialReference {
            frame_of_reference_uid: opts.frame_of_reference_uid.clone(),
            graphic_type: GRAPHIC_TYPE_POINT_3D.into(),
            coordinates: vec![Point3D {
                x: c.x,
                y: c.y,
                z: c.z,
            }],
            ..Default::default()
        }
    };
    let at = |mut m: ReportMeasurement, index: usize| {
        m.spatial = point(index);
        m
    };
    let derived = |mut m: ReportMeasurement, d| {
        m.derivation = from_code(d);
        m
    };
    let (ai, di) = (stenosis.minimum_area_index, stenosis.minimum_diameter_index);
    let summary = MeasurementGroup {
        tracking: TrackingIdentifier {
            uid: name_uid(&["dcm-rust/roi/cpr-stenosis", &opts.sop_instance_uid]),
            identifier: "CPR stenosis".into(),
        },
        finding: private_code("CPRStenosis", "Lumen narrowing along a curved path"),
        measurements: vec![
            at(
                derived(
                    plain(
                        from_code(crate::codes::dcm::VesselLumenCrossSectionalArea),
                        stenosis.minimum_area_mm2,
                        mm2.clone(),
                    ),
                    sct::Minimum,
                ),
                ai,
            ),
            plain(
                private_code("MinimumAreaArc", "Arc length of the smallest lumen area"),
                stenosis.minimum_area_arc_mm,
                mm.clone(),
            ),
            plain(
                private_code(
                    "ReferenceAreaAtMinimum",
                    "Reference lumen area at the smallest area",
                ),
                stenosis.reference_area_mm2,
                mm2.clone(),
            ),
            at(
                plain(area_code, stenosis.area_stenosis_percent, pct.clone()),
                ai,
            ),
            at(
                derived(
                    plain(
                        from_code(sct::VesselLumenDiameter),
                        stenosis.minimum_diameter_mm,
                        mm.clone(),
                    ),
                    sct::Minimum,
                ),
                di,
            ),
            plain(
                private_code(
                    "MinimumDiameterArc",
                    "Arc length of the smallest minimum diameter",
                ),
                stenosis.minimum_diameter_arc_mm,
                mm.clone(),
            ),
            plain(
                private_code(
                    "ReferenceDiameterAtMinimum",
                    "Reference minimum Feret diameter at the smallest diameter",
                ),
                stenosis.reference_diameter_mm,
                mm.clone(),
            ),
            at(
                plain(diameter_code, stenosis.diameter_stenosis_percent, pct),
                di,
            ),
            plain(
                private_code(
                    "EquivalentDiameter",
                    "Diameter of the circle of the smallest lumen area",
                ),
                stenosis.equivalent_diameter_mm,
                mm,
            ),
        ],
        ..Default::default()
    };
    if summary.measurements.iter().any(|m| !m.value.is_finite()) {
        return Err(Error::sentinel(ERR_CPR_LUMEN_INPUT));
    }
    report.groups.push(summary);
    Ok(report)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::roi::cpr_lumen::CprLumenSection;
    fn section(arc: f64, area: f64, diameter: f64) -> CprLumenSection {
        CprLumenSection {
            arc_length_mm: arc,
            valid: area > 0.0,
            area_mm2: area,
            min_diameter_mm: diameter,
            max_diameter_mm: diameter,
            ..Default::default()
        }
    }
    #[test]
    fn a_tapering_vessel_is_read_between_its_two_references() {
        let healthy = |z: f64| 4.0 - 2.0 * z / 20.0;
        let sections: Vec<_> = (0..=20)
            .map(|i| {
                let z = f64::from(i);
                let d = if i == 10 {
                    healthy(z) / 2.0
                } else {
                    healthy(z)
                };
                section(z, std::f64::consts::PI * d * d / 4.0, d)
            })
            .collect();
        let profile = CprLumenProfile {
            path_length_mm: 20.0,
            sections,
            ..Default::default()
        };
        assert_eq!(
            CprStenosisReference::default_proximal(20.0),
            CprReferenceRange::new(0.0, 5.0)
        );
        assert_eq!(
            CprStenosisReference::default_distal(20.0),
            CprReferenceRange::new(15.0, 20.0)
        );
        let both = cpr_stenosis(
            &profile,
            &CprStenosisReference::proximal_distal_default(20.0),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let proximal = both.proximal.unwrap_or_default();
        assert_eq!((proximal.position_mm, both.distal.position_mm), (2.5, 17.5));
        assert_eq!((proximal.section_count, both.distal.section_count), (6, 6));
        assert_eq!(both.minimum_area_index, 10);
        assert!((both.diameter_stenosis_percent - 50.0).abs() < 1e-9);
        assert!((both.area_stenosis_percent - 75.0).abs() < 2.0);
        assert!((both.reference_diameter_mm - 3.0).abs() < 1e-9);
        let distal = cpr_stenosis(&profile, &CprStenosisReference::distal_default(20.0))
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(distal.proximal.is_none());
        assert!(distal.diameter_stenosis_percent < both.diameter_stenosis_percent - 10.0);
        let at = cpr_stenosis(&profile, &CprStenosisReference::Section { arc_mm: 10.0 })
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(at.distal.section_count, 1);
        assert_eq!(at.sections[10].map(|s| s.area_reduction_percent), Some(0.0));
    }
    #[test]
    fn a_reference_without_a_lumen_is_refused() {
        let mut sections: Vec<_> = (0..=10).map(|i| section(f64::from(i), 7.0, 3.0)).collect();
        for s in &mut sections[8..] {
            *s = section(s.arc_length_mm, 0.0, 0.0);
        }
        let profile = CprLumenProfile {
            path_length_mm: 10.0,
            sections,
            ..Default::default()
        };
        let err = cpr_stenosis(&profile, &CprStenosisReference::distal_default(10.0))
            .err()
            .unwrap_or_else(|| Error::sentinel(ERR_CPR_LUMEN_INPUT));
        assert!(err.is(ERR_CPR_LUMEN_REFERENCE), "{err}");
        assert!(err.to_string().contains("distal"), "{err}");
        let crossed = CprStenosisReference::ProximalDistal {
            proximal: CprReferenceRange::new(6.0, 8.0),
            distal: CprReferenceRange::new(0.0, 2.0),
        };
        assert!(!crossed.fits(10.0));
        assert!(!CprStenosisReference::distal_default(12.0).fits(10.0));
        assert!(cpr_stenosis(&profile, &crossed).is_err());
    }
    #[test]
    fn the_narrowest_section_is_looked_for_from_a_position_on() {
        let sections: Vec<_> = (0..=20)
            .map(|i| {
                let d = match i {
                    3 => 1.0,
                    12 => 2.0,
                    _ => 3.0,
                };
                section(f64::from(i), std::f64::consts::PI * d * d / 4.0, d)
            })
            .collect();
        let profile = CprLumenProfile {
            path_length_mm: 20.0,
            sections,
            ..Default::default()
        };
        let reference = CprStenosisReference::distal_default(20.0);
        let whole = cpr_stenosis(&profile, &reference).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(whole.minimum_area_index, 3);
        let own = cpr_stenosis_from(&profile, &reference, 6.0).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            (own.minimum_area_index, own.minimum_diameter_index),
            (12, 12)
        );
        assert_eq!(own.minimum_area_arc_mm, 12.0);
        assert!((own.diameter_stenosis_percent - 100.0 / 3.0).abs() < 1e-9);
        assert_eq!(own.sections[3], whole.sections[3]);
        assert_eq!(own.distal, whole.distal);
        let past = cpr_stenosis_from(&profile, &reference, 21.0)
            .err()
            .unwrap_or_else(|| Error::sentinel(ERR_CPR_LUMEN_REFERENCE));
        assert!(past.is(ERR_CPR_LUMEN_INPUT), "{past}");
    }
}
