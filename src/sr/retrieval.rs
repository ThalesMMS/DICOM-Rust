use super::{ImageReference, SrError, clean};
use crate::object::{Object, Tag};
pub(crate) const RETRIEVE_URL: Tag = Tag::new(0x0008, 0x1190);
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct SeriesRetrieval {
    pub study_instance_uid: String,
    pub series_instance_uid: String,
    pub retrieve_url: String,
}
pub(crate) fn series_retrieval(
    series: &Object,
    study_uid: &str,
    series_uid: &str,
) -> Option<SeriesRetrieval> {
    let url = series.get_string(RETRIEVE_URL)?;
    let url = clean(&url);
    if url.is_empty() {
        return None;
    }
    Some(SeriesRetrieval {
        study_instance_uid: study_uid.to_string(),
        series_instance_uid: series_uid.to_string(),
        retrieve_url: url.to_string(),
    })
}
pub(crate) fn retrieve_url<'a>(
    retrieval: &'a [SeriesRetrieval],
    study_uid: &str,
    series_uid: &str,
) -> Option<&'a str> {
    retrieval
        .iter()
        .find(|r| {
            clean(&r.study_instance_uid) == study_uid
                && clean(&r.series_instance_uid) == series_uid
                && !clean(&r.retrieve_url).is_empty()
        })
        .map(|r| clean(&r.retrieve_url))
}
pub(crate) fn check_series_retrieval(
    retrieval: &[SeriesRetrieval],
    evidence: &[ImageReference],
) -> Result<(), SrError> {
    for (i, r) in retrieval.iter().enumerate() {
        let url = clean(&r.retrieve_url);
        if url.is_empty() {
            continue;
        }
        let fail = |why: &str| {
            Err(SrError::invalid_document(&format!(
                ": series retrieval {i} {why}"
            )))
        };
        if url.contains('\\') || url.chars().any(char::is_control) {
            return fail("has a Retrieve URL that is not one UR value");
        }
        let (study, series) = (clean(&r.study_instance_uid), clean(&r.series_instance_uid));
        if !evidence.iter().any(|e| {
            clean(&e.study_instance_uid) == study && clean(&e.series_instance_uid) == series
        }) {
            return fail("names a series the evidence does not reference");
        }
        if retrieve_url(&retrieval[..i], study, series).is_some_and(|other| other != url) {
            return fail("gives a second Retrieve URL to its series");
        }
    }
    Ok(())
}
