use super::*;
use crate::derivation::{self, Code, Derivation, Source};
use crate::derivedio as dio;
use crate::object::{Object, Vr};
const CT: &str = "1.2.840.10008.5.1.4.1.1.2";
const SC: &str = "1.2.840.10008.5.1.4.1.1.7";
const GSPS: &str = "1.2.840.10008.5.1.4.1.1.11.1";
const STUDY: &str = "1.2.3.4";
const SOURCE_SERIES: &str = "1.2.3.4.1";
const SOURCE_SOP: &str = "1.2.3.4.1.1";
fn source(frames: Option<i64>) -> Object {
    let mut obj = dio::object(vec![
        dio::ui(TAG_SOP_CLASS_UID, CT),
        dio::ui(TAG_SOP_INSTANCE_UID, SOURCE_SOP),
        dio::ui(TAG_STUDY_INSTANCE_UID, STUDY),
        dio::ui(TAG_SERIES_INSTANCE_UID, SOURCE_SERIES),
    ]);
    if let Some(n) = frames {
        obj.put(dio::is(TAG_NUMBER_OF_FRAMES, &[n]));
    }
    obj
}
fn derived_image(sop: &str, series: &str, image_type: &str) -> Object {
    let mut obj = dio::object(vec![
        dio::strings(
            TAG_IMAGE_TYPE,
            Vr::CS,
            &[image_type.to_string(), "SECONDARY".to_string()],
        ),
        dio::ui(TAG_SOP_CLASS_UID, SC),
        dio::ui(TAG_SOP_INSTANCE_UID, sop),
        dio::ui(TAG_STUDY_INSTANCE_UID, STUDY),
        dio::ui(TAG_SERIES_INSTANCE_UID, series),
        dio::raw(TAG_PIXEL_DATA, Vr::OW, vec![0, 0]),
    ]);
    let d = Derivation {
        description: method_description("Resampled", &[("spacing", "1 mm".into())]),
        codes: vec![derivation::codes::SpatialResampling()],
        sources: vec![Source {
            sop_class_uid: CT.into(),
            sop_instance_uid: SOURCE_SOP.into(),
            ..Source::default()
        }],
    };
    derivation::apply(Some(&mut obj), &d).unwrap();
    obj
}
#[test]
fn a_well_formed_derived_image_keeps_every_rule() {
    let src = source(None);
    let obj = derived_image("1.2.3.4.9.1", "1.2.3.4.9", "DERIVED");
    assert_eq!(check_derived(&obj, &[&src]), Vec::new());
    let refs = referenced_instances(&obj);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].sop_instance_uid, SOURCE_SOP);
    assert_eq!(refs[0].sop_class_uid, CT);
    assert_eq!(refs[0].kind, Some(ReferenceKind::Source));
}
#[test]
fn reusing_the_source_identity_is_reported() {
    let src = source(None);
    let obj = derived_image(SOURCE_SOP, SOURCE_SERIES, "ORIGINAL");
    let problems = check_derived(&obj, &[&src]);
    assert!(problems.contains(&IdentityProblem::ReusesSourceInstance(SOURCE_SOP.into())));
    assert!(problems.contains(&IdentityProblem::JoinsSourceSeries(SOURCE_SERIES.into())));
    assert!(problems.contains(&IdentityProblem::NotMarkedDerived));
}
#[test]
fn an_image_without_a_derivation_record_or_reference_is_reported() {
    let src = source(None);
    let obj = dio::object(vec![
        dio::strings(TAG_IMAGE_TYPE, Vr::CS, &["DERIVED".to_string()]),
        dio::ui(TAG_SOP_CLASS_UID, SC),
        dio::ui(TAG_SOP_INSTANCE_UID, "1.2.3.4.9.1"),
        dio::ui(TAG_STUDY_INSTANCE_UID, "9.9.9"),
        dio::ui(TAG_SERIES_INSTANCE_UID, "1.2.3.4.9"),
        dio::raw(TAG_PIXEL_DATA, Vr::OW, vec![0, 0]),
    ]);
    let problems = check_derived(&obj, &[&src]);
    assert_eq!(
        problems,
        vec![
            IdentityProblem::OtherStudy {
                derived: "9.9.9".into(),
                source: STUDY.into()
            },
            IdentityProblem::NoSourceReference,
            IdentityProblem::NoDerivationDescription,
        ]
    );
    assert!(problems.iter().all(|p| !p.to_string().is_empty()));
}
#[test]
fn presentation_state_references_are_read_from_the_series_sequence() {
    let image = dio::data_set(vec![
        dio::ui(TAG_REF_SOP_CLASS_UID, CT),
        dio::ui(TAG_REF_SOP_INSTANCE_UID, SOURCE_SOP),
        dio::is(TAG_REF_FRAME_NUMBER, &[2, 5]),
    ]);
    let series = dio::data_set(vec![
        dio::seq(TAG_REFERENCED_IMAGE_SEQUENCE, vec![image]),
        dio::ui(TAG_SERIES_INSTANCE_UID, SOURCE_SERIES),
    ]);
    let obj = dio::object(vec![
        dio::ui(TAG_SOP_CLASS_UID, GSPS),
        dio::ui(TAG_SOP_INSTANCE_UID, "1.2.3.4.8.1"),
        dio::ui(TAG_STUDY_INSTANCE_UID, STUDY),
        dio::ui(TAG_SERIES_INSTANCE_UID, "1.2.3.4.8"),
        dio::seq(TAG_REFERENCED_SERIES_SEQUENCE, vec![series]),
    ]);
    let refs = referenced_instances(&obj);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].series_instance_uid, SOURCE_SERIES);
    assert_eq!(refs[0].frames, vec![2, 5]);
    assert_eq!(refs[0].kind, Some(ReferenceKind::Series));
    assert_eq!(check_derived(&obj, &[&source(Some(5))]), Vec::new());
    assert_eq!(
        check_derived(&obj, &[&source(Some(4))]),
        vec![IdentityProblem::FrameOutOfRange {
            sop_instance_uid: SOURCE_SOP.into(),
            frame: 5,
            frames: 4
        }]
    );
    assert_eq!(
        check_derived(&obj, &[&source(None)]),
        vec![
            IdentityProblem::FrameOutOfRange {
                sop_instance_uid: SOURCE_SOP.into(),
                frame: 2,
                frames: 1
            },
            IdentityProblem::FrameOutOfRange {
                sop_instance_uid: SOURCE_SOP.into(),
                frame: 5,
                frames: 1
            }
        ]
    );
}
#[test]
fn evidence_and_functional_group_references_are_found() {
    let sop_item = dio::data_set(vec![
        dio::ui(TAG_REF_SOP_CLASS_UID, CT),
        dio::ui(TAG_REF_SOP_INSTANCE_UID, SOURCE_SOP),
    ]);
    let series = dio::data_set(vec![
        dio::seq(TAG_REFERENCED_SOP_SEQUENCE, vec![sop_item]),
        dio::ui(TAG_SERIES_INSTANCE_UID, SOURCE_SERIES),
    ]);
    let study = dio::data_set(vec![
        dio::seq(TAG_REFERENCED_SERIES_SEQUENCE, vec![series]),
        dio::ui(TAG_STUDY_INSTANCE_UID, STUDY),
    ]);
    let mut obj = dio::object(vec![dio::seq(
        TAG_CURRENT_REQUESTED_PROCEDURE_EVIDENCE,
        vec![study],
    )]);
    obj.put(dio::seq(
        TAG_SHARED_FUNCTIONAL_GROUPS,
        vec![dio::data_set(Vec::new())],
    ));
    let d = Derivation {
        codes: vec![Code::new("113072", "DCM", "Multiplanar reformatting")],
        sources: vec![Source {
            sop_class_uid: CT.into(),
            sop_instance_uid: "1.2.3.4.1.2".into(),
            purpose: Some(derivation::codes::SourceImageForProcessing()),
            ..Source::default()
        }],
        ..Derivation::default()
    };
    derivation::apply_functional_groups(Some(&mut obj), &d).unwrap();
    let refs = referenced_instances(&obj);
    let kinds: Vec<_> = refs
        .iter()
        .map(|r| (r.sop_instance_uid.as_str(), r.kind))
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("1.2.3.4.1.2", Some(ReferenceKind::Source)),
            (SOURCE_SOP, Some(ReferenceKind::Evidence)),
        ]
    );
}
#[test]
fn method_descriptions_name_their_parameters() {
    assert_eq!(method_description(" N4 ", &[]), "N4");
    assert_eq!(
        method_description(
            "N4 bias field correction",
            &[
                ("levels", "4".into()),
                ("", "x".into()),
                ("shrink", " ".into()),
                ("iterations", "50".into())
            ]
        ),
        "N4 bias field correction; levels 4, iterations 50"
    );
    assert_eq!(frame_count(&source(Some(0))), 1);
    assert_eq!(frame_count(&source(Some(7))), 7);
}
