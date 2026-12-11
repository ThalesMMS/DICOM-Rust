#![forbid(unsafe_code)]
use std::fmt;
pub mod curves;
pub mod deconv;
pub mod leakage;
pub mod signal;
pub use curves::{CurveFeatures, features};
pub use deconv::{
    DEFAULT_OSCILLATION_INDEX, Deconvolver, Method, OSCILLATION_THRESHOLDS, Residue,
    oscillation_index,
};
pub use leakage::{LeakageFit, boxerman, cumulative};
pub use signal::{
    UniformGrid, baseline, bolus_arrival, ct_concentration, dsc_concentration, gamma_variate,
    resample, trapezoid,
};
pub const ERR_PERFUSION: &str = "dicom/perfusion: cannot compute";
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    message: String,
}
impl Error {
    pub(crate) fn new(detail: impl fmt::Display) -> Error {
        Error {
            message: format!("{ERR_PERFUSION}: {detail}"),
        }
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Error {}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TissueConstants {
    pub density: f64,
    pub hematocrit_large: f64,
    pub hematocrit_small: f64,
}
impl Default for TissueConstants {
    fn default() -> TissueConstants {
        TissueConstants {
            density: 1.04,
            hematocrit_large: 0.45,
            hematocrit_small: 0.25,
        }
    }
}
impl TissueConstants {
    pub fn hematocrit_factor(&self) -> f64 {
        (1.0 - self.hematocrit_large) / (1.0 - self.hematocrit_small)
    }
    pub fn flow(&self, residue_max: f64) -> f64 {
        residue_max * 60.0 * 100.0 * self.hematocrit_factor() / self.density
    }
    pub fn volume(&self, area_ratio: f64) -> f64 {
        area_ratio * 100.0 * self.hematocrit_factor() / self.density
    }
    pub fn residue_max(&self, flow: f64) -> f64 {
        flow * self.density / (60.0 * 100.0 * self.hematocrit_factor())
    }
    pub fn area_ratio(&self, volume: f64) -> f64 {
        volume * self.density / (100.0 * self.hematocrit_factor())
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Haemodynamics {
    pub flow: f64,
    pub volume: f64,
    pub mtt: f64,
    pub tmax: f64,
    pub ttp: f64,
    pub threshold: f64,
    pub oscillation_met: bool,
}
pub fn haemodynamics(
    deconvolver: &Deconvolver,
    tissue: &[f64],
    scratch: &mut Residue,
) -> Haemodynamics {
    deconvolver.residue_into(tissue, scratch);
    let (mut peak, mut peak_index) = (f64::NEG_INFINITY, 0usize);
    for (i, &v) in tissue.iter().enumerate() {
        if v > peak {
            (peak, peak_index) = (v, i);
        }
    }
    let area = trapezoid(tissue, deconvolver.dt());
    let volume = area / deconvolver.arterial_area();
    let flow = scratch.maximum;
    Haemodynamics {
        flow,
        volume,
        mtt: if flow > 0.0 { volume / flow } else { f64::NAN },
        tmax: scratch.tmax,
        ttp: peak_index as f64 * deconvolver.dt(),
        threshold: scratch.threshold,
        oscillation_met: scratch.oscillation_met,
    }
}
#[cfg(test)]
mod tests;
