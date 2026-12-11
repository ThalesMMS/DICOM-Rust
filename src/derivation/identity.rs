use crate::deid::trim_space;
use crate::derivedio::{
    self as dio, TAG_NUMBER_OF_FRAMES, TAG_REF_FRAME_NUMBER, TAG_REF_SOP_CLASS_UID,
    TAG_REF_SOP_INSTANCE_UID, TAG_SERIES_INSTANCE_UID, TAG_SOP_CLASS_UID, TAG_SOP_INSTANCE_UID,
    TAG_STUDY_INSTANCE_UID,
};
use crate::object::{Object, Tag};
const TAG_IMAGE_TYPE: Tag = Tag::new(0x0008, 0x0008);
const TAG_REFERENCED_SERIES_SEQUENCE: Tag = Tag::new(0x0008, 0x1115);
const TAG_REFERENCED_IMAGE_SEQUENCE: Tag = Tag::new(0x0008, 0x1140);
const TAG_REFERENCED_INSTANCE_SEQUENCE: Tag = Tag::new(0x0008, 0x114a);
const TAG_REFERENCED_SOP_SEQUENCE: Tag = Tag::new(0x0008, 0x1199);
const TAG_STUDIES_CONTAINING_OTHER_REFERENCED: Tag = Tag::new(0x0008, 0x1200);
const TAG_DERIVATION_DESCRIPTION: Tag = Tag::new(0x0008, 0x2111);
const TAG_SOURCE_IMAGE_SEQUENCE: Tag = Tag::new(0x0008, 0x2112);
const TAG_DERIVATION_IMAGE_SEQUENCE: Tag = Tag::new(0x0008, 0x9124);
const TAG_DERIVATION_CODE_SEQUENCE: Tag = Tag::new(0x0008, 0x9215);
const TAG_CURRENT_REQUESTED_PROCEDURE_EVIDENCE: Tag = Tag::new(0x0040, 0xa375);
const TAG_PERTINENT_OTHER_EVIDENCE: Tag = Tag::new(0x0040, 0xa385);
const TAG_SHARED_FUNCTIONAL_GROUPS: Tag = Tag::new(0x5200, 0x9229);
const TAG_PER_FRAME_FUNCTIONAL_GROUPS: Tag = Tag::new(0x5200, 0x9230);
const TAG_PIXEL_DATA: Tag = Tag::new(0x7fe0, 0x0010);
const TAG_FLOAT_PIXEL_DATA: Tag = Tag::new(0x7fe0, 0x0008);
const TAG_DOUBLE_FLOAT_PIXEL_DATA: Tag = Tag::new(0x7fe0, 0x0009);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReferenceKind {
    Source,
    Series,
    Evidence,
    Other,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reference {
    pub sop_class_uid: String,
    pub sop_instance_uid: String,
    pub series_instance_uid: String,
    pub frames: Vec<i64>,
    pub kind: Option<ReferenceKind>,
}
fn instance_reference(item: &Object, series: &str, kind: ReferenceKind) -> Option<Reference> {
    let sop_instance_uid = dio::clean_uid(item, TAG_REF_SOP_INSTANCE_UID);
    if sop_instance_uid.is_empty() {
        return None;
    }
    Some(Reference {
        sop_class_uid: dio::clean_uid(item, TAG_REF_SOP_CLASS_UID),
        sop_instance_uid,
        series_instance_uid: series.to_string(),
        frames: dio::ints(Some(item), TAG_REF_FRAME_NUMBER).unwrap_or_default(),
        kind: Some(kind),
    })
}
fn push_items(out: &mut Vec<Reference>, items: &[Object], series: &str, kind: ReferenceKind) {
    out.extend(
        items
            .iter()
            .filter_map(|item| instance_reference(item, series, kind)),
    );
}
fn push_series(out: &mut Vec<Reference>, holder: &Object, kind: ReferenceKind) {
    for series in dio::sequence(holder, TAG_REFERENCED_SERIES_SEQUENCE) {
        let uid = dio::clean_uid(&series, TAG_SERIES_INSTANCE_UID);
        for tag in [
            TAG_REFERENCED_IMAGE_SEQUENCE,
            TAG_REFERENCED_INSTANCE_SEQUENCE,
            TAG_REFERENCED_SOP_SEQUENCE,
        ] {
            push_items(out, &dio::sequence(&series, tag), &uid, kind);
        }
    }
}
fn push_functional_group(out: &mut Vec<Reference>, group: &Object) {
    for derivation in dio::sequence(group, TAG_DERIVATION_IMAGE_SEQUENCE) {
        push_items(
            out,
            &dio::sequence(&derivation, TAG_SOURCE_IMAGE_SEQUENCE),
            "",
            ReferenceKind::Source,
        );
    }
}
pub fn referenced_instances(obj: &Object) -> Vec<Reference> {
    let mut out = Vec::new();
    push_items(
        &mut out,
        &dio::sequence(obj, TAG_SOURCE_IMAGE_SEQUENCE),
        "",
        ReferenceKind::Source,
    );
    for tag in [
        TAG_SHARED_FUNCTIONAL_GROUPS,
        TAG_PER_FRAME_FUNCTIONAL_GROUPS,
    ] {
        for group in dio::sequence(obj, tag) {
            push_functional_group(&mut out, &group);
        }
    }
    push_series(&mut out, obj, ReferenceKind::Series);
    for tag in [
        TAG_CURRENT_REQUESTED_PROCEDURE_EVIDENCE,
        TAG_PERTINENT_OTHER_EVIDENCE,
        TAG_STUDIES_CONTAINING_OTHER_REFERENCED,
    ] {
        for study in dio::sequence(obj, tag) {
            push_series(&mut out, &study, ReferenceKind::Evidence);
        }
    }
    for tag in [
        TAG_REFERENCED_IMAGE_SEQUENCE,
        TAG_REFERENCED_INSTANCE_SEQUENCE,
    ] {
        push_items(&mut out, &dio::sequence(obj, tag), "", ReferenceKind::Other);
    }
    out
}
pub fn frame_count(obj: &Object) -> i64 {
    match dio::int(obj, TAG_NUMBER_OF_FRAMES) {
        n if n >= 1 => n,
        _ => 1,
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdentityProblem {
    MissingIdentity(&'static str),
    ReusesSourceInstance(String),
    JoinsSourceSeries(String),
    OtherStudy {
        derived: String,
        source: String,
    },
    NoSourceReference,
    FrameOutOfRange {
        sop_instance_uid: String,
        frame: i64,
        frames: i64,
    },
    SourceClassMismatch {
        sop_instance_uid: String,
        referenced: String,
        actual: String,
    },
    NotMarkedDerived,
    NoDerivationDescription,
}
impl std::fmt::Display for IdentityProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IdentityProblem::MissingIdentity(name) => write!(f, "derived object has no {name}"),
            IdentityProblem::ReusesSourceInstance(uid) => {
                write!(
                    f,
                    "derived object reuses the SOP Instance UID {uid} of a source"
                )
            }
            IdentityProblem::JoinsSourceSeries(uid) => {
                write!(f, "derived object is in the source series {uid}")
            }
            IdentityProblem::OtherStudy { derived, source } => write!(
                f,
                "derived object is in study {derived}, its source in study {source}"
            ),
            IdentityProblem::NoSourceReference => {
                f.write_str("derived object references none of its sources")
            }
            IdentityProblem::FrameOutOfRange {
                sop_instance_uid,
                frame,
                frames,
            } => write!(
                f,
                "reference to frame {frame} of {sop_instance_uid}, which has {frames} frames"
            ),
            IdentityProblem::SourceClassMismatch {
                sop_instance_uid,
                referenced,
                actual,
            } => write!(
                f,
                "reference to {sop_instance_uid} records SOP Class {referenced}, the source is {actual}"
            ),
            IdentityProblem::NotMarkedDerived => {
                f.write_str("derived image does not have Image Type DERIVED")
            }
            IdentityProblem::NoDerivationDescription => f.write_str(
                "derived image has neither a Derivation Description nor a Derivation Code Sequence",
            ),
        }
    }
}
fn has_pixels(obj: &Object) -> bool {
    obj.has(TAG_PIXEL_DATA) || obj.has(TAG_FLOAT_PIXEL_DATA) || obj.has(TAG_DOUBLE_FLOAT_PIXEL_DATA)
}
fn has_derivation_record(obj: &Object) -> bool {
    if !dio::clean_string(obj, TAG_DERIVATION_DESCRIPTION).is_empty()
        || !dio::sequence(obj, TAG_DERIVATION_CODE_SEQUENCE).is_empty()
    {
        return true;
    }
    [
        TAG_SHARED_FUNCTIONAL_GROUPS,
        TAG_PER_FRAME_FUNCTIONAL_GROUPS,
    ]
    .iter()
    .flat_map(|&tag| dio::sequence(obj, tag))
    .flat_map(|group| dio::sequence(&group, TAG_DERIVATION_IMAGE_SEQUENCE))
    .any(|item| {
        !dio::clean_string(&item, TAG_DERIVATION_DESCRIPTION).is_empty()
            || !dio::sequence(&item, TAG_DERIVATION_CODE_SEQUENCE).is_empty()
    })
}
fn image_type_derived(obj: &Object) -> bool {
    obj.get_strings(TAG_IMAGE_TYPE)
        .and_then(|values| values.into_iter().next())
        .is_some_and(|first| trim_space(&first).eq_ignore_ascii_case("DERIVED"))
}
pub fn check_derived(derived: &Object, sources: &[&Object]) -> Vec<IdentityProblem> {
    let mut problems = Vec::new();
    let sop = dio::clean_uid(derived, TAG_SOP_INSTANCE_UID);
    let series = dio::clean_uid(derived, TAG_SERIES_INSTANCE_UID);
    let study = dio::clean_uid(derived, TAG_STUDY_INSTANCE_UID);
    for (value, name) in [
        (&sop, "SOP Instance UID"),
        (&series, "Series Instance UID"),
        (&study, "Study Instance UID"),
    ] {
        if value.is_empty() {
            problems.push(IdentityProblem::MissingIdentity(name));
        }
    }
    if dio::clean_uid(derived, TAG_SOP_CLASS_UID).is_empty() {
        problems.push(IdentityProblem::MissingIdentity("SOP Class UID"));
    }
    let references = referenced_instances(derived);
    let mut referenced_any = false;
    for source in sources {
        let source_sop = dio::clean_uid(source, TAG_SOP_INSTANCE_UID);
        let source_series = dio::clean_uid(source, TAG_SERIES_INSTANCE_UID);
        let source_study = dio::clean_uid(source, TAG_STUDY_INSTANCE_UID);
        let source_class = dio::clean_uid(source, TAG_SOP_CLASS_UID);
        if !sop.is_empty() && sop == source_sop {
            problems.push(IdentityProblem::ReusesSourceInstance(sop.clone()));
        }
        if !series.is_empty() && series == source_series {
            let problem = IdentityProblem::JoinsSourceSeries(series.clone());
            if !problems.contains(&problem) {
                problems.push(problem);
            }
        }
        if !study.is_empty() && !source_study.is_empty() && study != source_study {
            let problem = IdentityProblem::OtherStudy {
                derived: study.clone(),
                source: source_study,
            };
            if !problems.contains(&problem) {
                problems.push(problem);
            }
        }
        let frames = frame_count(source);
        for r in references
            .iter()
            .filter(|r| !source_sop.is_empty() && r.sop_instance_uid == source_sop)
        {
            referenced_any = true;
            if !r.sop_class_uid.is_empty()
                && !source_class.is_empty()
                && r.sop_class_uid != source_class
            {
                problems.push(IdentityProblem::SourceClassMismatch {
                    sop_instance_uid: source_sop.clone(),
                    referenced: r.sop_class_uid.clone(),
                    actual: source_class.clone(),
                });
            }
            for &frame in &r.frames {
                if frame < 1 || frame > frames {
                    problems.push(IdentityProblem::FrameOutOfRange {
                        sop_instance_uid: source_sop.clone(),
                        frame,
                        frames,
                    });
                }
            }
        }
    }
    if !sources.is_empty() && !referenced_any {
        problems.push(IdentityProblem::NoSourceReference);
    }
    if has_pixels(derived) {
        if !image_type_derived(derived) {
            problems.push(IdentityProblem::NotMarkedDerived);
        }
        if !has_derivation_record(derived) {
            problems.push(IdentityProblem::NoDerivationDescription);
        }
    }
    problems
}
pub fn method_description(method: &str, parameters: &[(&str, String)]) -> String {
    let method = trim_space(method);
    let parts: Vec<String> = parameters
        .iter()
        .filter_map(|(name, value)| {
            let (name, value) = (trim_space(name), trim_space(value));
            (!name.is_empty() && !value.is_empty()).then(|| format!("{name} {value}"))
        })
        .collect();
    if parts.is_empty() {
        method.to_string()
    } else {
        format!("{method}; {}", parts.join(", "))
    }
}
#[cfg(test)]
#[path = "identity_tests.rs"]
mod tests;
