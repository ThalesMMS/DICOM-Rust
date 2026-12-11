#[allow(clippy::module_inception)]
pub mod calcium;
pub mod protocol;
pub mod report;
pub mod source;
#[cfg(test)]
mod tests;
pub use calcium::{
    Analysis, DEFAULT_MIN_LESION_AREA_MM2, DEFAULT_REFERENCE_THICKNESS_MM, DEFAULT_THRESHOLD_HU,
    ERR_INVALID_GEOMETRY, ERR_INVALID_OPTIONS, ERR_IRREGULAR_SPACING, ERR_UNKNOWN_LESION,
    ERR_UNKNOWN_VESSEL, Geometry, LAD, LCX, LM, Lesion, OTHER, Options, RCA, Score, SliceReader,
    TOTAL, UNASSIGNED, Vessel, VesselScore, density_weight, detect, increment, slice_values,
    vessels,
};
pub use protocol::{Limitation, Parameter, Protocol, STANDARD_KVP, acquisition_kvp};
pub use report::{ERR_INVALID_MEASUREMENT_REPORT, ReportOptions, tracking_identifier};
pub use source::{ERR_CONTRAST_ENHANCED, ERR_NOT_CT, check_source, contrast_agent};
