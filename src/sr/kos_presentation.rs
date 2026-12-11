#![forbid(unsafe_code)]
use crate::derivedio as dio;
use crate::object::{DataSet, Element, Object, Tag, Value};
const TAG_REF_SOP_CLASS_UID: Tag = Tag::new(0x0008, 0x1150);
const TAG_REF_SOP_INSTANCE_UID: Tag = Tag::new(0x0008, 0x1155);
const TAG_REFERENCED_SERIES_SEQUENCE: Tag = Tag::new(0x0008, 0x1115);
const TAG_REFERENCED_SOP_SEQUENCE: Tag = Tag::new(0x0008, 0x1199);
const TAG_STUDY_INSTANCE_UID: Tag = Tag::new(0x0020, 0x000d);
const TAG_SERIES_INSTANCE_UID: Tag = Tag::new(0x0020, 0x000e);
const TAG_VALUE_TYPE: Tag = Tag::new(0x0040, 0xa040);
const TAG_CURRENT_REQUESTED_PROCEDURE_EVIDENCE: Tag = Tag::new(0x0040, 0xa375);
const TAG_CONTENT_SEQUENCE: Tag = Tag::new(0x0040, 0xa730);
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImagePresentationState {
    pub image_sop_instance_uid: String,
    pub study_instance_uid: String,
    pub series_instance_uid: String,
    pub sop_class_uid: String,
    pub sop_instance_uid: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachError(pub String);
impl std::fmt::Display for AttachError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "dicom/sr: presentation state selection: {}", self.0)
    }
}
impl std::error::Error for AttachError {}
fn text(ds: &DataSet, tag: Tag) -> String {
    Object::from_data_set(ds.clone())
        .get_string(tag)
        .unwrap_or_default()
        .trim_matches(|c: char| c == '\0' || c.is_whitespace())
        .to_string()
}
fn items(elements: &[Element], tag: Tag) -> Vec<DataSet> {
    elements
        .iter()
        .find(|e| e.tag() == tag)
        .and_then(|e| match &e.value {
            Value::Sequence(items) => Some(items.clone()),
            _ => None,
        })
        .unwrap_or_default()
}
fn replace(elements: &mut Vec<Element>, element: Element) {
    let tag = element.tag();
    match elements.iter_mut().find(|e| e.tag() == tag) {
        Some(e) => *e = element,
        None => elements.push(element),
    }
}
fn state_item(state: &ImagePresentationState) -> DataSet {
    dio::data_set(vec![
        dio::ui(TAG_REF_SOP_CLASS_UID, state.sop_class_uid.trim()),
        dio::ui(TAG_REF_SOP_INSTANCE_UID, state.sop_instance_uid.trim()),
    ])
}
fn valid(state: &ImagePresentationState) -> bool {
    [
        &state.image_sop_instance_uid,
        &state.study_instance_uid,
        &state.series_instance_uid,
        &state.sop_class_uid,
        &state.sop_instance_uid,
    ]
    .iter()
    .all(|v| !v.trim().is_empty())
}
pub fn attach_presentation_states(
    dataset: &mut Object,
    states: &[ImagePresentationState],
) -> Result<usize, AttachError> {
    if let Some(state) = states.iter().find(|s| !valid(s)) {
        return Err(AttachError(format!(
            "incomplete presentation state reference for image {}",
            state.image_sop_instance_uid.trim()
        )));
    }
    let mut content = items(dataset.elements(), TAG_CONTENT_SEQUENCE);
    let mut changed = 0;
    let mut used = vec![false; states.len()];
    for item in &mut content {
        if text(item, TAG_VALUE_TYPE) != "IMAGE" {
            continue;
        }
        let mut refs = items(&item.elements, TAG_REFERENCED_SOP_SEQUENCE);
        let Some(image) = refs.first_mut() else {
            continue;
        };
        let sop = text(image, TAG_REF_SOP_INSTANCE_UID);
        let Some(index) = states
            .iter()
            .position(|s| s.image_sop_instance_uid.trim() == sop)
        else {
            continue;
        };
        used[index] = true;
        replace(
            &mut image.elements,
            dio::seq(
                TAG_REFERENCED_SOP_SEQUENCE,
                vec![state_item(&states[index])],
            ),
        );
        let refs = refs.clone();
        replace(
            &mut item.elements,
            dio::seq(TAG_REFERENCED_SOP_SEQUENCE, refs),
        );
        changed += 1;
    }
    if let Some(i) = used.iter().position(|u| !u) {
        return Err(AttachError(format!(
            "image {} is not selected by the document",
            states[i].image_sop_instance_uid.trim()
        )));
    }
    let mut evidence = items(dataset.elements(), TAG_CURRENT_REQUESTED_PROCEDURE_EVIDENCE);
    for state in states {
        add_evidence(&mut evidence, state);
    }
    dataset.put(dio::seq(TAG_CONTENT_SEQUENCE, content));
    dataset.put(dio::seq(TAG_CURRENT_REQUESTED_PROCEDURE_EVIDENCE, evidence));
    Ok(changed)
}
fn add_evidence(evidence: &mut Vec<DataSet>, state: &ImagePresentationState) {
    let (study, series) = (
        state.study_instance_uid.trim(),
        state.series_instance_uid.trim(),
    );
    let study_index = match evidence
        .iter()
        .position(|s| text(s, TAG_STUDY_INSTANCE_UID) == study)
    {
        Some(i) => i,
        None => {
            evidence.push(dio::data_set(vec![
                dio::seq(TAG_REFERENCED_SERIES_SEQUENCE, Vec::new()),
                dio::ui(TAG_STUDY_INSTANCE_UID, study),
            ]));
            evidence.len() - 1
        }
    };
    let study_item = &mut evidence[study_index];
    let mut series_items = items(&study_item.elements, TAG_REFERENCED_SERIES_SEQUENCE);
    let series_index = match series_items
        .iter()
        .position(|s| text(s, TAG_SERIES_INSTANCE_UID) == series)
    {
        Some(i) => i,
        None => {
            series_items.push(dio::data_set(vec![
                dio::seq(TAG_REFERENCED_SOP_SEQUENCE, Vec::new()),
                dio::ui(TAG_SERIES_INSTANCE_UID, series),
            ]));
            series_items.len() - 1
        }
    };
    let series_item = &mut series_items[series_index];
    let mut sops = items(&series_item.elements, TAG_REFERENCED_SOP_SEQUENCE);
    if !sops
        .iter()
        .any(|s| text(s, TAG_REF_SOP_INSTANCE_UID) == state.sop_instance_uid.trim())
    {
        sops.push(state_item(state));
    }
    replace(
        &mut series_item.elements,
        dio::seq(TAG_REFERENCED_SOP_SEQUENCE, sops),
    );
    replace(
        &mut study_item.elements,
        dio::seq(TAG_REFERENCED_SERIES_SEQUENCE, series_items),
    );
}
pub fn presentation_states(dataset: &Object) -> Vec<ImagePresentationState> {
    let mut located = Vec::new();
    for study in items(dataset.elements(), TAG_CURRENT_REQUESTED_PROCEDURE_EVIDENCE) {
        let study_uid = text(&study, TAG_STUDY_INSTANCE_UID);
        for series in items(&study.elements, TAG_REFERENCED_SERIES_SEQUENCE) {
            let series_uid = text(&series, TAG_SERIES_INSTANCE_UID);
            for sop in items(&series.elements, TAG_REFERENCED_SOP_SEQUENCE) {
                located.push((
                    text(&sop, TAG_REF_SOP_INSTANCE_UID),
                    study_uid.clone(),
                    series_uid.clone(),
                ));
            }
        }
    }
    let mut out = Vec::new();
    for item in items(dataset.elements(), TAG_CONTENT_SEQUENCE) {
        if text(&item, TAG_VALUE_TYPE) != "IMAGE" {
            continue;
        }
        let Some(image) = items(&item.elements, TAG_REFERENCED_SOP_SEQUENCE)
            .into_iter()
            .next()
        else {
            continue;
        };
        let Some(state) = items(&image.elements, TAG_REFERENCED_SOP_SEQUENCE)
            .into_iter()
            .next()
        else {
            continue;
        };
        let sop = text(&state, TAG_REF_SOP_INSTANCE_UID);
        let (study, series) = located
            .iter()
            .find(|(s, _, _)| *s == sop)
            .map(|(_, a, b)| (a.clone(), b.clone()))
            .unwrap_or_default();
        out.push(ImagePresentationState {
            image_sop_instance_uid: text(&image, TAG_REF_SOP_INSTANCE_UID),
            study_instance_uid: study,
            series_instance_uid: series,
            sop_class_uid: text(&state, TAG_REF_SOP_CLASS_UID),
            sop_instance_uid: sop,
        });
    }
    out
}
#[cfg(test)]
#[path = "kos_presentation_tests.rs"]
mod tests;
