#![allow(clippy::neg_cmp_op_on_partial_ord)]
use super::Error;
pub const ERR_MINERAL_CALIBRATION: &str = "roi: invalid mineral density calibration";
pub const ACR_SPINE_TRABECULAR_NORMAL_MG_CM3: f64 = 120.0;
pub const ACR_SPINE_TRABECULAR_LOW_MG_CM3: f64 = 80.0;
pub const L1_ATTENUATION_SPECIFIC_HU: f64 = 110.0;
pub const L1_ATTENUATION_SENSITIVE_HU: f64 = 160.0;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReferenceMaterial {
    DipotassiumPhosphate,
    CalciumHydroxyapatite,
}
impl ReferenceMaterial {
    pub fn short_name(self) -> &'static str {
        match self {
            ReferenceMaterial::DipotassiumPhosphate => "K2HPO4",
            ReferenceMaterial::CalciumHydroxyapatite => "CaHA",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Method {
    SimultaneousPhantom,
    DeclaredCalibration,
    AttenuationOnly,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Quantity {
    pub method: Method,
    pub material: Option<ReferenceMaterial>,
}
impl Quantity {
    pub const ATTENUATION: Quantity = Quantity {
        method: Method::AttenuationOnly,
        material: None,
    };
    pub fn density(method: Method, material: ReferenceMaterial) -> Quantity {
        if method == Method::AttenuationOnly {
            return Quantity::ATTENUATION;
        }
        Quantity {
            method,
            material: Some(material),
        }
    }
    pub fn unit(&self) -> String {
        match self.material {
            Some(material) => format!("mg/cm³ {}", material.short_name()),
            None => "HU".to_string(),
        }
    }
    pub fn same_as(&self, other: &Quantity) -> bool {
        self == other
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CalibrationPoint {
    pub density_mg_cm3: f64,
    pub mean_hu: f64,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Calibration {
    pub slope_hu_per_mg_cm3: f64,
    pub intercept_hu: f64,
    pub points: usize,
    pub r_squared: Option<f64>,
    pub standard_error_mg_cm3: Option<f64>,
    pub density_range_mg_cm3: Option<(f64, f64)>,
}
impl Calibration {
    pub fn fit(points: &[CalibrationPoint]) -> Result<Calibration, Error> {
        if points.len() < 2 {
            return Err(Error::wrap(
                ERR_MINERAL_CALIBRATION,
                "at least two inserts are needed",
            ));
        }
        if points
            .iter()
            .any(|p| !p.density_mg_cm3.is_finite() || !p.mean_hu.is_finite())
        {
            return Err(Error::wrap(
                ERR_MINERAL_CALIBRATION,
                "an insert value is not finite",
            ));
        }
        let n = points.len() as f64;
        let mean_x = points.iter().map(|p| p.density_mg_cm3).sum::<f64>() / n;
        let mean_y = points.iter().map(|p| p.mean_hu).sum::<f64>() / n;
        let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
        for p in points {
            let (dx, dy) = (p.density_mg_cm3 - mean_x, p.mean_hu - mean_y);
            sxx += dx * dx;
            sxy += dx * dy;
            syy += dy * dy;
        }
        if !(sxx > 0.0) {
            return Err(Error::wrap(
                ERR_MINERAL_CALIBRATION,
                "the inserts have one concentration only",
            ));
        }
        let slope = sxy / sxx;
        if !(slope > 0.0) || !slope.is_finite() {
            return Err(Error::wrap(
                ERR_MINERAL_CALIBRATION,
                "the attenuation does not grow with the concentration",
            ));
        }
        let intercept = mean_y - slope * mean_x;
        let residual: f64 = points
            .iter()
            .map(|p| {
                let r = p.mean_hu - (intercept + slope * p.density_mg_cm3);
                r * r
            })
            .sum();
        let r_squared = if syy > 0.0 {
            Some((1.0 - residual / syy).clamp(0.0, 1.0))
        } else {
            None
        };
        let standard_error = (points.len() > 2).then(|| (residual / (n - 2.0)).sqrt() / slope);
        let low = points
            .iter()
            .map(|p| p.density_mg_cm3)
            .fold(f64::INFINITY, f64::min);
        let high = points
            .iter()
            .map(|p| p.density_mg_cm3)
            .fold(f64::NEG_INFINITY, f64::max);
        Ok(Calibration {
            slope_hu_per_mg_cm3: slope,
            intercept_hu: intercept,
            points: points.len(),
            r_squared,
            standard_error_mg_cm3: standard_error,
            density_range_mg_cm3: Some((low, high)),
        })
    }
    pub fn declared(slope_hu_per_mg_cm3: f64, intercept_hu: f64) -> Result<Calibration, Error> {
        if !(slope_hu_per_mg_cm3 > 0.0) || !slope_hu_per_mg_cm3.is_finite() {
            return Err(Error::wrap(
                ERR_MINERAL_CALIBRATION,
                "the slope must be positive",
            ));
        }
        if !intercept_hu.is_finite() {
            return Err(Error::wrap(
                ERR_MINERAL_CALIBRATION,
                "the intercept is not finite",
            ));
        }
        Ok(Calibration {
            slope_hu_per_mg_cm3,
            intercept_hu,
            points: 0,
            r_squared: None,
            standard_error_mg_cm3: None,
            density_range_mg_cm3: None,
        })
    }
    pub fn density(&self, mean_hu: f64) -> f64 {
        (mean_hu - self.intercept_hu) / self.slope_hu_per_mg_cm3
    }
    pub fn interpolated(&self, density_mg_cm3: f64) -> Option<bool> {
        self.density_range_mg_cm3
            .map(|(low, high)| density_mg_cm3 >= low && density_mg_cm3 <= high)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn point(density: f64, hu: f64) -> CalibrationPoint {
        CalibrationPoint {
            density_mg_cm3: density,
            mean_hu: hu,
        }
    }
    #[test]
    fn an_exact_phantom_gives_its_line() {
        let inserts: Vec<_> = [0.0, 50.0, 100.0, 200.0, 400.0]
            .iter()
            .map(|&d| point(d, 4.0 + 1.25 * d))
            .collect();
        let c = Calibration::fit(&inserts).unwrap();
        assert!((c.slope_hu_per_mg_cm3 - 1.25).abs() < 1e-12);
        assert!((c.intercept_hu - 4.0).abs() < 1e-9);
        assert!((c.density(160.25) - 125.0).abs() < 1e-9);
        assert_eq!(c.points, 5);
        assert!((c.r_squared.unwrap() - 1.0).abs() < 1e-12);
        assert!(c.standard_error_mg_cm3.unwrap() < 1e-9);
        assert_eq!(c.density_range_mg_cm3, Some((0.0, 400.0)));
        assert_eq!(c.interpolated(125.0), Some(true));
        assert_eq!(c.interpolated(450.0), Some(false));
    }
    #[test]
    fn noise_is_reported_as_a_standard_error() {
        let inserts = [
            point(0.0, 2.0),
            point(100.0, 98.0),
            point(200.0, 198.0),
            point(300.0, 302.0),
        ];
        let c = Calibration::fit(&inserts).unwrap();
        assert!((c.slope_hu_per_mg_cm3 - 1.0).abs() < 1e-12);
        assert!(c.intercept_hu.abs() < 1e-9);
        assert!((c.standard_error_mg_cm3.unwrap() - 8f64.sqrt()).abs() < 1e-9);
        let r2 = c.r_squared.unwrap();
        assert!(r2 > 0.999 && r2 < 1.0, "{r2}");
    }
    #[test]
    fn unusable_calibrations_are_refused() {
        for bad in [
            vec![point(0.0, 0.0)],
            vec![point(100.0, 90.0), point(100.0, 110.0)],
            vec![point(0.0, 100.0), point(100.0, 0.0)],
            vec![point(0.0, f64::NAN), point(100.0, 100.0)],
        ] {
            let err = Calibration::fit(&bad).unwrap_err();
            assert!(err.is(ERR_MINERAL_CALIBRATION), "{err}");
        }
        assert!(Calibration::declared(0.0, 0.0).is_err());
        assert!(Calibration::declared(f64::NAN, 0.0).is_err());
        assert!(Calibration::declared(1.0, f64::INFINITY).is_err());
        let declared = Calibration::declared(0.8, -3.0).unwrap();
        assert!((declared.density(77.0) - 100.0).abs() < 1e-12);
        assert_eq!(declared.interpolated(100.0), None);
        assert_eq!(declared.r_squared, None);
    }
    #[test]
    fn different_quantities_are_not_the_same() {
        let k = Quantity::density(
            Method::SimultaneousPhantom,
            ReferenceMaterial::DipotassiumPhosphate,
        );
        let ha = Quantity::density(
            Method::SimultaneousPhantom,
            ReferenceMaterial::CalciumHydroxyapatite,
        );
        let declared = Quantity::density(
            Method::DeclaredCalibration,
            ReferenceMaterial::DipotassiumPhosphate,
        );
        assert_eq!(k.unit(), "mg/cm³ K2HPO4");
        assert_eq!(ha.unit(), "mg/cm³ CaHA");
        assert_eq!(Quantity::ATTENUATION.unit(), "HU");
        assert!(k.same_as(&k));
        assert!(!k.same_as(&ha));
        assert!(!k.same_as(&declared));
        assert!(!k.same_as(&Quantity::ATTENUATION));
        assert_eq!(
            Quantity::density(
                Method::AttenuationOnly,
                ReferenceMaterial::CalciumHydroxyapatite
            ),
            Quantity::ATTENUATION
        );
    }
}
