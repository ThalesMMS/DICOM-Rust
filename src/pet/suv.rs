use super::{
    Metadata, PET_CORRECTED_IMAGE_ATTENUATION, PET_CORRECTED_IMAGE_DECAY,
    PET_DECAY_CORRECTION_ADMIN, PET_DECAY_CORRECTION_START, PET_SUV_TYPE_BW, PET_UNITS_BQML,
    PET_UNITS_GML, contains_pet_term, duration_seconds, finite_non_negative, finite_positive,
    normalize_pet_term,
};
use crate::dcmtime::ZonedTime;
use crate::fmath;
use std::fmt;
const WEIGHT_MIN_KG: f64 = 0.5;
const WEIGHT_MAX_KG: f64 = 500.0;
const HEIGHT_MIN_M: f64 = 0.3;
const HEIGHT_MAX_M: f64 = 2.75;
const DOSE_MIN_BQ: f64 = 1.0e6;
const DOSE_MAX_BQ: f64 = 1.0e11;
pub const TIME_ONLY_MAX_HALF_LIFE_SECONDS: f64 = 6.0 * 3600.0;
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum SuvNormalization {
    #[default]
    BodyWeight,
    LeanBodyMassJanmahasatian,
    LeanBodyMassJames128,
    BodySurfaceAreaDuBois,
}
impl SuvNormalization {
    pub const ALL: [SuvNormalization; 4] = [
        SuvNormalization::BodyWeight,
        SuvNormalization::LeanBodyMassJanmahasatian,
        SuvNormalization::LeanBodyMassJames128,
        SuvNormalization::BodySurfaceAreaDuBois,
    ];
    pub fn key(self) -> &'static str {
        match self {
            SuvNormalization::BodyWeight => "bw",
            SuvNormalization::LeanBodyMassJanmahasatian => "lbm-janmahasatian",
            SuvNormalization::LeanBodyMassJames128 => "lbm-james128",
            SuvNormalization::BodySurfaceAreaDuBois => "bsa-dubois",
        }
    }
    pub fn from_key(key: &str) -> Option<SuvNormalization> {
        SuvNormalization::ALL
            .into_iter()
            .find(|n| n.key() == key.trim())
    }
    pub fn code_value(self) -> &'static str {
        match self {
            SuvNormalization::BodyWeight => "126401",
            SuvNormalization::LeanBodyMassJanmahasatian => "126405",
            SuvNormalization::LeanBodyMassJames128 => "126406",
            SuvNormalization::BodySurfaceAreaDuBois => "126403",
        }
    }
    pub fn code_meaning(self) -> &'static str {
        match self {
            SuvNormalization::BodyWeight => "SUVbw",
            SuvNormalization::LeanBodyMassJanmahasatian => "SUVlbm(Janma)",
            SuvNormalization::LeanBodyMassJames128 => "SUVlbm(James128)",
            SuvNormalization::BodySurfaceAreaDuBois => "SUVbsa",
        }
    }
    pub fn unit(self) -> &'static str {
        match self {
            SuvNormalization::BodySurfaceAreaDuBois => "cm²/mL",
            _ => "g/mL",
        }
    }
    pub fn ucum(self) -> &'static str {
        match self {
            SuvNormalization::BodyWeight => "g/ml{SUVbw}",
            SuvNormalization::LeanBodyMassJanmahasatian => "g/ml{SUVlbm(Janma)}",
            SuvNormalization::LeanBodyMassJames128 => "g/ml{SUVlbm(James128)}",
            SuvNormalization::BodySurfaceAreaDuBois => "cm2/ml{SUVbsa}",
        }
    }
    pub fn formula(self) -> &'static str {
        match self {
            SuvNormalization::BodyWeight => "SUVbw = C[Bq/mL] * W[kg] * 1000 / D[Bq]",
            SuvNormalization::LeanBodyMassJanmahasatian => {
                "SUVlbm = C[Bq/mL] * LBM[kg] * 1000 / D[Bq]; LBM = 9270*W/(6680 + 216*BMI) male, 9270*W/(8780 + 244*BMI) female; BMI = W[kg]/H[m]^2"
            }
            SuvNormalization::LeanBodyMassJames128 => {
                "SUVlbm = C[Bq/mL] * LBM[kg] * 1000 / D[Bq]; LBM = 1.10*W - 128*(W/H)^2 male, 1.07*W - 148*(W/H)^2 female; W[kg], H[cm]"
            }
            SuvNormalization::BodySurfaceAreaDuBois => {
                "SUVbsa = C[Bq/mL] * BSA[m2] * 10000 / D[Bq]; BSA = 0.007184*W[kg]^0.425*H[cm]^0.725"
            }
        }
    }
    pub fn equation_code(self) -> Option<(&'static str, &'static str)> {
        match self {
            SuvNormalization::BodySurfaceAreaDuBois => {
                Some(("122241", "BSA = 0.007184*WT^0.425*HT^0.725"))
            }
            _ => None,
        }
    }
    pub fn comparable_with(self, other: SuvNormalization) -> Result<(), SuvMismatch> {
        if self == other {
            Ok(())
        } else {
            Err(SuvMismatch {
                first: self,
                second: other,
            })
        }
    }
    pub fn needs_height(self) -> bool {
        self != SuvNormalization::BodyWeight
    }
    pub fn needs_sex(self) -> bool {
        matches!(
            self,
            SuvNormalization::LeanBodyMassJanmahasatian | SuvNormalization::LeanBodyMassJames128
        )
    }
    fn suv_type(self) -> &'static str {
        match self {
            SuvNormalization::BodyWeight => "BW",
            SuvNormalization::LeanBodyMassJanmahasatian
            | SuvNormalization::LeanBodyMassJames128 => "LBM",
            SuvNormalization::BodySurfaceAreaDuBois => "BSA",
        }
    }
}
impl fmt::Display for SuvNormalization {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code_meaning())
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PatientSex {
    Male,
    Female,
}
impl PatientSex {
    pub fn code(self) -> &'static str {
        match self {
            PatientSex::Male => "M",
            PatientSex::Female => "F",
        }
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum AdministrationDate {
    #[default]
    Unknown,
    Recorded,
    SameDay,
    PreviousDay,
}
impl AdministrationDate {
    pub fn inferred(self) -> bool {
        matches!(
            self,
            AdministrationDate::SameDay | AdministrationDate::PreviousDay
        )
    }
}
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum SuvUnavailable {
    UnitsUnsupported(String),
    StoredNormalization(String),
    NotDecayCorrected,
    NotAttenuationCorrected,
    DecayCorrectionUnsupported(String),
    WeightMissing,
    WeightOutOfRange(f64),
    HeightMissing,
    HeightOutOfRange(f64),
    SexMissing,
    SexUnsupported(String),
    RadiopharmaceuticalItems(usize),
    DoseMissing,
    DoseOutOfRange(f64),
    HalfLifeMissing,
    AdministrationTimeMissing,
    ReferenceTimeMissing,
    AdministrationDateAmbiguous,
    AdministrationAfterReference,
    SeriesTimeAfterAcquisition,
    JamesOutOfRange,
    InconsistentInstances(Vec<String>),
    NotFinite,
}
impl fmt::Display for SuvUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SuvUnavailable::UnitsUnsupported(u) if u.is_empty() => {
                f.write_str("the PET Units are not recorded")
            }
            SuvUnavailable::UnitsUnsupported(u) => {
                write!(f, "the PET Units {u} are not BQML or GML")
            }
            SuvUnavailable::StoredNormalization(t) => {
                write!(f, "the stored values are SUV of type {t}")
            }
            SuvUnavailable::NotDecayCorrected => f.write_str("the images are not decay corrected"),
            SuvUnavailable::NotAttenuationCorrected => {
                f.write_str("the images are not attenuation corrected")
            }
            SuvUnavailable::DecayCorrectionUnsupported(d) if d.is_empty() => {
                f.write_str("the Decay Correction is not recorded")
            }
            SuvUnavailable::DecayCorrectionUnsupported(d) => {
                write!(f, "the Decay Correction {d} is not START or ADMIN")
            }
            SuvUnavailable::WeightMissing => f.write_str("the patient's weight is not recorded"),
            SuvUnavailable::WeightOutOfRange(w) => {
                write!(f, "the patient's weight {w} kg is outside 0.5-500 kg")
            }
            SuvUnavailable::HeightMissing => f.write_str("the patient's height is not recorded"),
            SuvUnavailable::HeightOutOfRange(h) => {
                write!(
                    f,
                    "the patient's height {h} m is outside 0.3-2.75 m (Patient's Size is in metres)"
                )
            }
            SuvUnavailable::SexMissing => f.write_str("the patient's sex is not recorded"),
            SuvUnavailable::SexUnsupported(s) => {
                write!(f, "the patient's sex {s} is not M or F")
            }
            SuvUnavailable::RadiopharmaceuticalItems(0) => {
                f.write_str("no radiopharmaceutical information is recorded")
            }
            SuvUnavailable::RadiopharmaceuticalItems(n) => {
                write!(f, "{n} radiopharmaceuticals are recorded, one is needed")
            }
            SuvUnavailable::DoseMissing => f.write_str("the injected dose is not recorded"),
            SuvUnavailable::DoseOutOfRange(d) => {
                write!(
                    f,
                    "the injected dose {d} Bq is outside 1 MBq-100 GBq (the dose is in Bq)"
                )
            }
            SuvUnavailable::HalfLifeMissing => {
                f.write_str("the radionuclide half-life is not recorded")
            }
            SuvUnavailable::AdministrationTimeMissing => {
                f.write_str("the injection time is not recorded")
            }
            SuvUnavailable::ReferenceTimeMissing => {
                f.write_str("the series date and time are not recorded")
            }
            SuvUnavailable::AdministrationDateAmbiguous => f.write_str(
                "the injection date is not recorded and the half-life is longer than 6 hours",
            ),
            SuvUnavailable::AdministrationAfterReference => {
                f.write_str("the injection time is after the series time")
            }
            SuvUnavailable::SeriesTimeAfterAcquisition => {
                f.write_str("the series time is after the acquisition time")
            }
            SuvUnavailable::JamesOutOfRange => f.write_str(
                "the James formula is outside its valid range for this weight and height",
            ),
            SuvUnavailable::InconsistentInstances(names) => {
                write!(f, "the images of the series differ in {}", names.join(", "))
            }
            SuvUnavailable::NotFinite => f.write_str("the calculation gives no finite value"),
        }
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct SuvFactor {
    pub normalization: SuvNormalization,
    pub factor: f64,
    pub stored_normalized: bool,
    pub weight_kg: f64,
    pub height_m: Option<f64>,
    pub sex: Option<PatientSex>,
    pub body_measure: f64,
    pub injected_dose_bq: f64,
    pub half_life_seconds: Option<f64>,
    pub decay_correction: String,
    pub administration_time: Option<ZonedTime>,
    pub administration_date: AdministrationDate,
    pub reference_time: Option<ZonedTime>,
    pub elapsed_seconds: Option<f64>,
    pub decay_factor: f64,
    pub dose_at_reference_bq: f64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuvMismatch {
    pub first: SuvNormalization,
    pub second: SuvNormalization,
}
impl fmt::Display for SuvMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} and {} are different normalizations and are not comparable",
            self.first, self.second
        )
    }
}
impl SuvFactor {
    pub fn apply(&self, rescaled_value: f64) -> Option<f64> {
        if !finite_non_negative(rescaled_value) {
            return None;
        }
        let suv = rescaled_value * self.factor;
        finite_non_negative(suv).then_some(suv)
    }
    pub fn comparable_with(&self, other: &SuvFactor) -> Result<(), SuvMismatch> {
        self.normalization.comparable_with(other.normalization)
    }
    pub fn parameters(&self) -> Vec<(&'static str, String)> {
        let n = self.normalization;
        let mut out = vec![
            ("normalization", n.key().to_string()),
            ("quantity", n.code_meaning().to_string()),
            ("code", format!("DCM {}", n.code_value())),
            ("unit", n.ucum().to_string()),
            ("formula", n.formula().to_string()),
        ];
        if let Some((value, meaning)) = n.equation_code() {
            out.push(("equation_code", format!("DCM {value} {meaning}")));
        }
        out.push(("factor_per_bq_ml", self.factor.to_string()));
        if self.stored_normalized {
            out.push(("stored_values", "already in this normalization".into()));
            return out;
        }
        out.push(("weight_kg", self.weight_kg.to_string()));
        if let Some(h) = self.height_m {
            out.push(("height_m", h.to_string()));
        }
        if let Some(s) = self.sex {
            out.push(("sex", s.code().to_string()));
        }
        let measure = match n {
            SuvNormalization::BodyWeight => "body_weight_kg",
            SuvNormalization::BodySurfaceAreaDuBois => "body_surface_area_m2",
            _ => "lean_body_mass_kg",
        };
        out.push((measure, self.body_measure.to_string()));
        out.push(("injected_dose_bq", self.injected_dose_bq.to_string()));
        out.push(("decay_correction", self.decay_correction.clone()));
        if let Some(t) = self.half_life_seconds {
            out.push(("half_life_s", t.to_string()));
        }
        if let Some(t) = self.administration_time {
            out.push(("injection_time", date_time_text(&t)));
            let source = match self.administration_date {
                AdministrationDate::Recorded => "recorded",
                AdministrationDate::SameDay => "time only, series date",
                AdministrationDate::PreviousDay => "time only, day before the series",
                AdministrationDate::Unknown => "unknown",
            };
            out.push(("injection_date", source.into()));
        }
        if let Some(t) = self.reference_time {
            out.push(("decay_reference_time", date_time_text(&t)));
        }
        if let Some(e) = self.elapsed_seconds {
            out.push(("elapsed_s", e.to_string()));
        }
        out.push(("decay_factor", self.decay_factor.to_string()));
        out.push((
            "dose_at_reference_bq",
            self.dose_at_reference_bq.to_string(),
        ));
        out
    }
}
fn date_time_text(t: &ZonedTime) -> String {
    let offset = t.offset();
    let sign = if offset < 0 { '-' } else { '+' };
    let offset = offset.abs() / 60;
    format!(
        "{:04}{:02}{:02}{:02}{:02}{:02}.{:06}{sign}{:02}{:02}",
        t.year(),
        t.month(),
        t.day(),
        t.hour(),
        t.minute(),
        t.second(),
        t.nanosecond() / 1000,
        offset / 60,
        offset % 60
    )
}
fn lbm_janmahasatian(sex: PatientSex, weight_kg: f64, height_m: f64) -> f64 {
    let bmi = weight_kg / (height_m * height_m);
    match sex {
        PatientSex::Male => 9270.0 * weight_kg / (6680.0 + 216.0 * bmi),
        PatientSex::Female => 9270.0 * weight_kg / (8780.0 + 244.0 * bmi),
    }
}
fn lbm_james(sex: PatientSex, weight_kg: f64, height_m: f64) -> Option<f64> {
    let height_cm = height_m * 100.0;
    let (a, b) = match sex {
        PatientSex::Male => (1.10, 128.0),
        PatientSex::Female => (1.07, 148.0),
    };
    if weight_kg > a * height_cm * height_cm / (2.0 * b) {
        return None;
    }
    let ratio = weight_kg / height_cm;
    Some(a * weight_kg - b * ratio * ratio)
}
fn bsa_du_bois(weight_kg: f64, height_m: f64) -> f64 {
    0.007184 * fmath::pow(weight_kg, 0.425) * fmath::pow(height_m * 100.0, 0.725)
}
impl Metadata {
    pub fn suv_factor(&self, normalization: SuvNormalization) -> Result<SuvFactor, SuvUnavailable> {
        if !self.inconsistent_attributes.is_empty() {
            return Err(SuvUnavailable::InconsistentInstances(
                self.inconsistent_attributes.clone(),
            ));
        }
        let units = normalize_pet_term(&self.units);
        let mut result = SuvFactor {
            normalization,
            factor: 1.0,
            stored_normalized: false,
            weight_kg: 0.0,
            height_m: None,
            sex: None,
            body_measure: 0.0,
            injected_dose_bq: 0.0,
            half_life_seconds: None,
            decay_correction: normalize_pet_term(&self.decay_correction),
            administration_time: None,
            administration_date: AdministrationDate::Unknown,
            reference_time: None,
            elapsed_seconds: None,
            decay_factor: 1.0,
            dose_at_reference_bq: 0.0,
        };
        if units == PET_UNITS_GML {
            let mut suv_type = normalize_pet_term(&self.suv_type);
            if suv_type.is_empty() {
                suv_type = PET_SUV_TYPE_BW.to_string();
            }
            if normalization == SuvNormalization::BodyWeight && suv_type == normalization.suv_type()
            {
                result.stored_normalized = true;
                return Ok(result);
            }
            return Err(SuvUnavailable::StoredNormalization(suv_type));
        }
        if units != PET_UNITS_BQML {
            return Err(SuvUnavailable::UnitsUnsupported(units));
        }
        if !contains_pet_term(&self.corrected_image, PET_CORRECTED_IMAGE_ATTENUATION) {
            return Err(SuvUnavailable::NotAttenuationCorrected);
        }
        if !contains_pet_term(&self.corrected_image, PET_CORRECTED_IMAGE_DECAY) {
            return Err(SuvUnavailable::NotDecayCorrected);
        }
        let start = match result.decay_correction.as_str() {
            PET_DECAY_CORRECTION_ADMIN => false,
            PET_DECAY_CORRECTION_START => true,
            other => return Err(SuvUnavailable::DecayCorrectionUnsupported(other.into())),
        };
        let weight = self.patient_weight_kg;
        if weight == 0.0 || !weight.is_finite() {
            return Err(SuvUnavailable::WeightMissing);
        }
        if !(WEIGHT_MIN_KG..=WEIGHT_MAX_KG).contains(&weight) {
            return Err(SuvUnavailable::WeightOutOfRange(weight));
        }
        result.weight_kg = weight;
        let height = if normalization.needs_height() {
            let h = self.patient_height_m;
            if h == 0.0 || !h.is_finite() {
                return Err(SuvUnavailable::HeightMissing);
            }
            if !(HEIGHT_MIN_M..=HEIGHT_MAX_M).contains(&h) {
                return Err(SuvUnavailable::HeightOutOfRange(h));
            }
            result.height_m = Some(h);
            h
        } else {
            0.0
        };
        let sex = if normalization.needs_sex() {
            let sex = match normalize_pet_term(&self.patient_sex).as_str() {
                "" => return Err(SuvUnavailable::SexMissing),
                "M" => PatientSex::Male,
                "F" => PatientSex::Female,
                other => return Err(SuvUnavailable::SexUnsupported(other.into())),
            };
            result.sex = Some(sex);
            Some(sex)
        } else {
            None
        };
        result.body_measure = match (normalization, sex) {
            (SuvNormalization::BodyWeight, _) => weight,
            (SuvNormalization::LeanBodyMassJanmahasatian, Some(sex)) => {
                lbm_janmahasatian(sex, weight, height)
            }
            (SuvNormalization::LeanBodyMassJames128, Some(sex)) => {
                lbm_james(sex, weight, height).ok_or(SuvUnavailable::JamesOutOfRange)?
            }
            (SuvNormalization::BodySurfaceAreaDuBois, _) => bsa_du_bois(weight, height),
            _ => return Err(SuvUnavailable::SexMissing),
        };
        if !finite_positive(result.body_measure) {
            return Err(SuvUnavailable::NotFinite);
        }
        if self.radiopharmaceutical_items != 1 {
            return Err(SuvUnavailable::RadiopharmaceuticalItems(
                self.radiopharmaceutical_items,
            ));
        }
        let dose = self.total_dose_bq;
        if dose == 0.0 || !dose.is_finite() {
            return Err(SuvUnavailable::DoseMissing);
        }
        if !(DOSE_MIN_BQ..=DOSE_MAX_BQ).contains(&dose) {
            return Err(SuvUnavailable::DoseOutOfRange(dose));
        }
        result.injected_dose_bq = dose;
        if start {
            if !finite_positive(self.half_life_seconds) {
                return Err(SuvUnavailable::HalfLifeMissing);
            }
            if !self.administration_time_ok {
                return Err(SuvUnavailable::AdministrationTimeMissing);
            }
            if !self.series_time_ok {
                return Err(SuvUnavailable::ReferenceTimeMissing);
            }
            if self.administration_date.inferred()
                && self.half_life_seconds > TIME_ONLY_MAX_HALF_LIFE_SECONDS
            {
                return Err(SuvUnavailable::AdministrationDateAmbiguous);
            }
            if self.acquisition_time_ok
                && self.acquisition_time.sub_nanoseconds(&self.series_time) < 0
            {
                return Err(SuvUnavailable::SeriesTimeAfterAcquisition);
            }
            let elapsed =
                duration_seconds(self.series_time.sub_nanoseconds(&self.administration_time));
            if !elapsed.is_finite() {
                return Err(SuvUnavailable::NotFinite);
            }
            if elapsed < 0.0 {
                return Err(SuvUnavailable::AdministrationAfterReference);
            }
            result.half_life_seconds = Some(self.half_life_seconds);
            result.administration_time = Some(self.administration_time);
            result.administration_date = self.administration_date;
            result.reference_time = Some(self.series_time);
            result.elapsed_seconds = Some(elapsed);
            result.decay_factor =
                fmath::exp(-std::f64::consts::LN_2 * elapsed / self.half_life_seconds);
        }
        result.dose_at_reference_bq = dose * result.decay_factor;
        if !finite_positive(result.dose_at_reference_bq) {
            return Err(SuvUnavailable::NotFinite);
        }
        let scale = match normalization {
            SuvNormalization::BodySurfaceAreaDuBois => 10_000.0,
            _ => 1000.0,
        };
        result.factor = result.body_measure * scale / result.dose_at_reference_bq;
        if !finite_positive(result.factor) {
            return Err(SuvUnavailable::NotFinite);
        }
        Ok(result)
    }
}
