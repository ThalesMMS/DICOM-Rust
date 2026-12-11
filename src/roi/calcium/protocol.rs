#![allow(clippy::neg_cmp_op_on_partial_ord)]
use super::calcium::{
    Analysis, DEFAULT_MIN_LESION_AREA_MM2, DEFAULT_REFERENCE_THICKNESS_MM, DEFAULT_THRESHOLD_HU,
};
use crate::object::{Object, Tag};
pub const STANDARD_KVP: f64 = 120.0;
pub const MIN_STANDARD_THICKNESS_MM: f64 = 2.5;
pub const MAX_STANDARD_THICKNESS_MM: f64 = 3.0;
const KVP_TOLERANCE: f64 = 0.5;
const THICKNESS_TOLERANCE_MM: f64 = 0.05;
const PARAMETER_TOLERANCE: f64 = 1e-6;
const TAG_KVP: Tag = Tag::new(0x0018, 0x0060);
pub fn acquisition_kvp(obj: Option<&Object>) -> Option<f64> {
    let text = obj?.get_string(TAG_KVP)?;
    let value: f64 = text.trim().split('\\').next()?.trim().parse().ok()?;
    (value.is_finite() && value > 0.0).then_some(value)
}
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Protocol {
    pub kvp: Option<f64>,
    pub kvp_mixed: bool,
    pub threshold_hu: f64,
    pub min_lesion_area_mm2: f64,
    pub reference_thickness_mm: f64,
    pub four_connected: bool,
    pub slice_thickness_mm: f64,
    pub increment_mm: f64,
    pub mass_calibration: f64,
}
impl Protocol {
    pub fn of(analysis: &Analysis, kvp: Option<f64>, kvp_mixed: bool) -> Protocol {
        Protocol {
            kvp,
            kvp_mixed,
            threshold_hu: analysis.options.threshold_hu,
            min_lesion_area_mm2: analysis.options.min_lesion_area_mm2,
            reference_thickness_mm: analysis.options.reference_thickness_mm,
            four_connected: analysis.options.four_connected,
            slice_thickness_mm: analysis.geometry.slice_thickness_mm,
            increment_mm: analysis.increment_mm,
            mass_calibration: analysis.options.mass_calibration,
        }
    }
    pub fn mass_calibrated(&self) -> bool {
        self.mass_calibration > 0.0 && self.mass_calibration.is_finite()
    }
    pub fn limitations(&self) -> Vec<Limitation> {
        let mut out = Vec::new();
        match self.kvp {
            None => out.push(Limitation::KvpNotRecorded),
            Some(kvp) => {
                if self.kvp_mixed {
                    out.push(Limitation::KvpMixed);
                }
                if !((kvp - STANDARD_KVP).abs() <= KVP_TOLERANCE) {
                    out.push(Limitation::KvpNotStandard(kvp));
                }
            }
        }
        if !((self.threshold_hu - DEFAULT_THRESHOLD_HU).abs() <= PARAMETER_TOLERANCE) {
            out.push(Limitation::ThresholdNotStandard(self.threshold_hu));
        }
        if !((self.min_lesion_area_mm2 - DEFAULT_MIN_LESION_AREA_MM2).abs() <= PARAMETER_TOLERANCE)
        {
            out.push(Limitation::MinAreaNotStandard(self.min_lesion_area_mm2));
        }
        if !((self.reference_thickness_mm - DEFAULT_REFERENCE_THICKNESS_MM).abs()
            <= PARAMETER_TOLERANCE)
        {
            out.push(Limitation::ReferenceThicknessNotStandard(
                self.reference_thickness_mm,
            ));
        }
        let thickness = self.slice_thickness_mm;
        if !(thickness > 0.0) || !thickness.is_finite() {
            out.push(Limitation::ThicknessNotRecorded);
            return out;
        }
        if thickness < MIN_STANDARD_THICKNESS_MM - THICKNESS_TOLERANCE_MM
            || thickness > MAX_STANDARD_THICKNESS_MM + THICKNESS_TOLERANCE_MM
        {
            out.push(Limitation::ThicknessNotStandard(thickness));
        }
        let tolerance = THICKNESS_TOLERANCE_MM.max(0.05 * thickness);
        if self.increment_mm > thickness + tolerance {
            out.push(Limitation::Gaps {
                increment_mm: self.increment_mm,
                thickness_mm: thickness,
            });
        } else if self.increment_mm < thickness - tolerance {
            out.push(Limitation::Overlap {
                increment_mm: self.increment_mm,
                thickness_mm: thickness,
            });
        }
        out
    }
    pub fn comparable(&self) -> bool {
        self.limitations().is_empty()
    }
    pub fn differences(&self, other: &Protocol) -> Vec<Parameter> {
        let mut out = Vec::new();
        let kvp_differs = match (self.kvp, other.kvp) {
            (Some(a), Some(b)) => (a - b).abs() > KVP_TOLERANCE,
            (None, None) => false,
            _ => true,
        };
        if kvp_differs || self.kvp_mixed || other.kvp_mixed {
            out.push(Parameter::Kvp);
        }
        let differs = |a: f64, b: f64, tolerance: f64| !((a - b).abs() <= tolerance);
        if differs(self.threshold_hu, other.threshold_hu, PARAMETER_TOLERANCE) {
            out.push(Parameter::Threshold);
        }
        if differs(
            self.min_lesion_area_mm2,
            other.min_lesion_area_mm2,
            PARAMETER_TOLERANCE,
        ) {
            out.push(Parameter::MinLesionArea);
        }
        if differs(
            self.reference_thickness_mm,
            other.reference_thickness_mm,
            PARAMETER_TOLERANCE,
        ) {
            out.push(Parameter::ReferenceThickness);
        }
        if self.four_connected != other.four_connected {
            out.push(Parameter::Connectivity);
        }
        if differs(
            self.slice_thickness_mm,
            other.slice_thickness_mm,
            THICKNESS_TOLERANCE_MM,
        ) {
            out.push(Parameter::SliceThickness);
        }
        if differs(
            self.increment_mm,
            other.increment_mm,
            THICKNESS_TOLERANCE_MM,
        ) {
            out.push(Parameter::Increment);
        }
        if self.mass_calibrated() != other.mass_calibrated()
            || (self.mass_calibrated()
                && differs(
                    self.mass_calibration,
                    other.mass_calibration,
                    PARAMETER_TOLERANCE,
                ))
        {
            out.push(Parameter::MassCalibration);
        }
        out
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Limitation {
    KvpNotRecorded,
    KvpMixed,
    KvpNotStandard(f64),
    ThresholdNotStandard(f64),
    MinAreaNotStandard(f64),
    ReferenceThicknessNotStandard(f64),
    ThicknessNotRecorded,
    ThicknessNotStandard(f64),
    Gaps {
        increment_mm: f64,
        thickness_mm: f64,
    },
    Overlap {
        increment_mm: f64,
        thickness_mm: f64,
    },
}
impl Limitation {
    pub fn text(&self) -> String {
        match *self {
            Limitation::KvpNotRecorded => {
                "the images do not record the tube voltage (kVp); the method is defined at 120 kVp"
                    .to_string()
            }
            Limitation::KvpMixed => "the images record different tube voltages".to_string(),
            Limitation::KvpNotStandard(kvp) => format!(
                "tube voltage {} kVp; the 130 HU threshold and the density weights are defined at 120 kVp",
                short(kvp)
            ),
            Limitation::ThresholdNotStandard(hu) => {
                format!("threshold {} HU instead of 130 HU", short(hu))
            }
            Limitation::MinAreaNotStandard(area) => {
                format!("smallest lesion area {} mm² instead of 1 mm²", short(area))
            }
            Limitation::ReferenceThicknessNotStandard(mm) => {
                format!("normalized to {} mm instead of 3 mm", short(mm))
            }
            Limitation::ThicknessNotRecorded => {
                "the images do not record the slice thickness".to_string()
            }
            Limitation::ThicknessNotStandard(mm) => {
                format!("slice thickness {} mm, outside 2.5–3 mm", short(mm))
            }
            Limitation::Gaps {
                increment_mm,
                thickness_mm,
            } => format!(
                "gaps between slices: increment {} mm, thickness {} mm",
                short(increment_mm),
                short(thickness_mm)
            ),
            Limitation::Overlap {
                increment_mm,
                thickness_mm,
            } => format!(
                "overlapping slices: increment {} mm, thickness {} mm",
                short(increment_mm),
                short(thickness_mm)
            ),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parameter {
    Kvp,
    Threshold,
    MinLesionArea,
    ReferenceThickness,
    Connectivity,
    SliceThickness,
    Increment,
    MassCalibration,
}
impl Parameter {
    pub fn name(&self) -> &'static str {
        match self {
            Parameter::Kvp => "Tube voltage (kVp)",
            Parameter::Threshold => "Threshold (HU)",
            Parameter::MinLesionArea => "Minimum lesion area (mm²)",
            Parameter::ReferenceThickness => "Reference thickness (mm)",
            Parameter::Connectivity => "Connectivity",
            Parameter::SliceThickness => "Slice thickness (mm)",
            Parameter::Increment => "Slice increment (mm)",
            Parameter::MassCalibration => "Mass calibration (mg/cm³ per HU)",
        }
    }
}
fn short(value: f64) -> String {
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".to_string()
    } else {
        text.to_string()
    }
}
