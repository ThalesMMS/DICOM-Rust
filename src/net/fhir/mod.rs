#![forbid(unsafe_code)]
mod client;
mod diagnostic_report;
mod imaging_study;
mod search_page;
mod smart;
pub mod token;
use crate::net::ul::Kind as CtxKind;
pub use client::{AuthorizeFn, Client, ClientOptions, ImagingSearch, SmartGrant, WriteOutcome};
pub use diagnostic_report::{
    Attachment, CodeableConcept, DIAGNOSTIC_REPORT_TYPE, DICOM_UID_SYSTEM, DiagnosticReport,
    LOINC_SYSTEM, OBSERVATION_STATUSES, OBSERVATION_TYPE, Observation, Quantity, REPORT_STATUSES,
    SERVICE_SECTION_SYSTEM, UCUM_SYSTEM, URI_SYSTEM, imaging_study_reference,
    parse_diagnostic_report, report_identifiers,
};
pub use imaging_study::{
    Coding, Identifier, ImagingInstance, ImagingSeries, ImagingStudy, ImagingStudyOptions,
    Reference, map_imaging_study,
};
pub use smart::{SMART_PATIENT, SMART_SYSTEM, SMART_USER, check_smart_scopes};
use std::fmt;
pub use token::{
    BackendKey, SmartConfiguration, TokenOptions, TokenResponse, request_authorization_code_token,
    request_client_credentials_token, smart_configuration,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Endpoint,
    Options,
    Limit,
    PageLimit,
    PageLoop,
    Request,
    Auth,
    Response,
    Transport,
    ImagingIdentity,
    SmartScopeDenied,
    SmartTarget,
    HttpStatus(i64),
    Resource,
    Context(CtxKind),
}
impl Error {
    pub fn is_limit(&self) -> bool {
        matches!(self, Error::Limit | Error::PageLimit)
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::Endpoint => "fhir: invalid or out-of-scope endpoint",
            Error::Options => "fhir: invalid client options",
            Error::Limit => "fhir: resource limit exceeded",
            Error::PageLimit => "fhir: resource limit exceeded: page count exceeded",
            Error::PageLoop => "fhir: repeated search page",
            Error::Request => "fhir: invalid search request",
            Error::Auth => "fhir: authorization unavailable or out of scope",
            Error::Response => "fhir: invalid search response",
            Error::Transport => "fhir: HTTP exchange failed",
            Error::ImagingIdentity => "fhir: invalid DICOM imaging identity",
            Error::SmartScopeDenied => "fhir: SMART scope does not cover interaction",
            Error::SmartTarget => "fhir: unsupported SMART scope target",
            Error::HttpStatus(code) => return write!(f, "fhir: server returned HTTP {code}"),
            Error::Resource => "fhir: invalid or incomplete resource",
            Error::Context(CtxKind::Canceled) => "context canceled",
            Error::Context(_) => "context deadline exceeded",
        })
    }
}
impl std::error::Error for Error {}
fn valid_resource_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id != "."
        && id != ".."
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
}
