use super::SuvNormalization;
use std::fmt;
pub const GLUCOSE_REFERENCE_MG_DL: f64 = 100.0;
pub const GLUCOSE_MIN_MG_DL: f64 = 20.0;
pub const GLUCOSE_MAX_MG_DL: f64 = 800.0;
pub const GLUCOSE_NOTICE_MG_DL: f64 = 150.0;
pub const GLUCOSE_WARNING_MG_DL: f64 = 200.0;
pub const GLUCOSE_MG_DL_PER_MMOL_L: f64 = 18.0156;
pub const GLUCOSE_FORMULA: &str = "SUVglc = SUV × glucose (mg/dL) / 100 mg/dL";
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GlucoseRefused {
    NotFinite,
    OutOfRange(f64),
}
impl fmt::Display for GlucoseRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GlucoseRefused::NotFinite => f.write_str("the glucose is not a number"),
            GlucoseRefused::OutOfRange(v) => write!(
                f,
                "the glucose {v} mg/dL is outside {GLUCOSE_MIN_MG_DL}-{GLUCOSE_MAX_MG_DL} mg/dL"
            ),
        }
    }
}
impl std::error::Error for GlucoseRefused {}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlucoseLevel {
    WithinLimits,
    Elevated,
    AboveLimit,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlucoseCorrection {
    glucose_mg_dl: f64,
}
impl GlucoseCorrection {
    pub fn new(glucose_mg_dl: f64) -> Result<GlucoseCorrection, GlucoseRefused> {
        if !glucose_mg_dl.is_finite() {
            return Err(GlucoseRefused::NotFinite);
        }
        if !(GLUCOSE_MIN_MG_DL..=GLUCOSE_MAX_MG_DL).contains(&glucose_mg_dl) {
            return Err(GlucoseRefused::OutOfRange(glucose_mg_dl));
        }
        Ok(GlucoseCorrection { glucose_mg_dl })
    }
    pub fn from_mmol_l(glucose_mmol_l: f64) -> Result<GlucoseCorrection, GlucoseRefused> {
        GlucoseCorrection::new(glucose_mmol_l * GLUCOSE_MG_DL_PER_MMOL_L)
    }
    pub fn glucose_mg_dl(&self) -> f64 {
        self.glucose_mg_dl
    }
    pub fn factor(&self) -> f64 {
        self.glucose_mg_dl / GLUCOSE_REFERENCE_MG_DL
    }
    pub fn apply(&self, suv: f64) -> Option<f64> {
        if !suv.is_finite() || suv < 0.0 {
            return None;
        }
        let corrected = suv * self.factor();
        corrected.is_finite().then_some(corrected)
    }
    pub fn level(&self) -> GlucoseLevel {
        if self.glucose_mg_dl > GLUCOSE_WARNING_MG_DL {
            GlucoseLevel::AboveLimit
        } else if self.glucose_mg_dl >= GLUCOSE_NOTICE_MG_DL {
            GlucoseLevel::Elevated
        } else {
            GlucoseLevel::WithinLimits
        }
    }
    pub fn quantity(normalization: SuvNormalization) -> String {
        format!("{} glc", normalization.code_meaning())
    }
    pub fn parameters(&self) -> Vec<(&'static str, String)> {
        vec![
            ("glucose_mg_dl", self.glucose_mg_dl.to_string()),
            (
                "glucose_reference_mg_dl",
                GLUCOSE_REFERENCE_MG_DL.to_string(),
            ),
            ("glucose_formula", GLUCOSE_FORMULA.to_string()),
            ("glucose_factor", self.factor().to_string()),
        ]
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn linear_correction_with_a_reference_of_100() {
        let c = GlucoseCorrection::new(150.0).unwrap();
        assert_eq!(c.factor(), 1.5);
        let suv = 5000.0 * 70.0 * 1000.0 / 370e6;
        assert_eq!(c.apply(suv), Some(suv * 1.5));
        assert_eq!(GlucoseCorrection::new(100.0).unwrap().apply(4.0), Some(4.0));
        assert_eq!(c.apply(f64::NAN), None);
        assert_eq!(c.apply(-1.0), None);
        assert_eq!(
            GlucoseCorrection::quantity(SuvNormalization::BodyWeight),
            "SUVbw glc"
        );
        assert_eq!(
            GlucoseCorrection::quantity(SuvNormalization::LeanBodyMassJanmahasatian),
            "SUVlbm(Janma) glc"
        );
        let p = c.parameters();
        assert_eq!(p[0], ("glucose_mg_dl", "150".to_string()));
        assert_eq!(p[1], ("glucose_reference_mg_dl", "100".to_string()));
        assert_eq!(p[3], ("glucose_factor", "1.5".to_string()));
    }
    #[test]
    fn range_and_levels() {
        assert_eq!(
            GlucoseCorrection::new(19.9),
            Err(GlucoseRefused::OutOfRange(19.9))
        );
        assert_eq!(
            GlucoseCorrection::new(800.1),
            Err(GlucoseRefused::OutOfRange(800.1))
        );
        assert_eq!(
            GlucoseCorrection::new(f64::NAN),
            Err(GlucoseRefused::NotFinite)
        );
        assert!(GlucoseCorrection::new(20.0).is_ok());
        assert!(GlucoseCorrection::new(800.0).is_ok());
        let level = |v: f64| GlucoseCorrection::new(v).unwrap().level();
        assert_eq!(level(149.9), GlucoseLevel::WithinLimits);
        assert_eq!(level(150.0), GlucoseLevel::Elevated);
        assert_eq!(level(200.0), GlucoseLevel::Elevated);
        assert_eq!(level(200.1), GlucoseLevel::AboveLimit);
        let c = GlucoseCorrection::from_mmol_l(5.5).unwrap();
        assert!((c.glucose_mg_dl() - 99.0858).abs() < 1e-9);
        assert_eq!(
            GlucoseRefused::OutOfRange(5.5).to_string(),
            "the glucose 5.5 mg/dL is outside 20-800 mg/dL"
        );
    }
}
