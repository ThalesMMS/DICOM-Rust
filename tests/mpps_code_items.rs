#![cfg(feature = "net")]
use dicom_rust::mpps::{
    self, Code, CreateAttributes, DIMSE_STATUS_INVALID_ATTRIBUTE_VALUE,
    DIMSE_STATUS_MISSING_ATTRIBUTE, DIMSE_STATUS_MISSING_ATTRIBUTE_VALUE, ScheduledStep,
};
use dicom_rust::object::{
    DataSet, Element, ElementHeader, Object, Tag, UNDEFINED_LENGTH, Value, Vr,
};
const CODE_VALUE: Tag = Tag::new(0x0008, 0x0100);
const CODING_SCHEME_DESIGNATOR: Tag = Tag::new(0x0008, 0x0102);
const CODING_SCHEME_VERSION: Tag = Tag::new(0x0008, 0x0103);
const CODE_MEANING: Tag = Tag::new(0x0008, 0x0104);
const LONG_CODE_VALUE: Tag = Tag::new(0x0008, 0x0119);
const URN_CODE_VALUE: Tag = Tag::new(0x0008, 0x0120);
const PROCEDURE_CODE_SEQUENCE: Tag = Tag::new(0x0008, 0x1032);
const SCHEDULED_PROTOCOL_CODE_SEQUENCE: Tag = Tag::new(0x0040, 0x0008);
const SCHEDULED_STEP_ATTRIBUTES_SEQUENCE: Tag = Tag::new(0x0040, 0x0270);
fn text(tag: Tag, vr: Vr, value: &str) -> Element {
    Element {
        header: ElementHeader::new(tag, vr, 0),
        value: Value::Strings(if value.is_empty() {
            Vec::new()
        } else {
            vec![value.to_owned()]
        }),
    }
}
fn sequence(tag: Tag, mut elements: Vec<Element>) -> Element {
    elements.sort_by_key(|e| e.tag());
    Element {
        header: ElementHeader::new(tag, Vr::SQ, UNDEFINED_LENGTH),
        value: Value::Sequence(vec![DataSet {
            elements,
            item_offset: None,
        }]),
    }
}
fn meaning() -> Element {
    text(CODE_MEANING, Vr::LO, "Synthetic procedure")
}
fn scheme() -> Element {
    text(CODING_SCHEME_DESIGNATOR, Vr::SH, "99SYNTH")
}
fn version() -> Element {
    text(CODING_SCHEME_VERSION, Vr::SH, "1.0")
}
fn code() -> Element {
    text(CODE_VALUE, Vr::SH, "P1")
}
fn long() -> Element {
    text(LONG_CODE_VALUE, Vr::UC, "SYNTHETIC-LONG-CODE-VALUE-0001")
}
fn urn() -> Element {
    text(
        URN_CODE_VALUE,
        Vr::UR,
        "urn:oid:1.2.826.0.1.3680043.10.947.9",
    )
}
fn create() -> Object {
    mpps::build_create(&CreateAttributes {
        scheduled_steps: vec![ScheduledStep {
            study_instance_uid: "1.2.826.0.1.3680043.10.947.1".into(),
            accession_number: "ACC947".into(),
            requested_procedure_id: "RP947".into(),
            requested_procedure_description: "SYNTHETIC CT".into(),
            scheduled_procedure_step_id: "SPS947".into(),
            scheduled_procedure_step_description: "SYNTHETIC STEP".into(),
            scheduled_protocol_codes: vec![Code {
                value: "P1".into(),
                scheme: "99SYNTH".into(),
                meaning: "Synthetic protocol".into(),
            }],
            ..Default::default()
        }],
        patient_name: "SYNTHETIC^PATIENT".into(),
        patient_id: "SYN947".into(),
        patient_birth_date: "19700101".into(),
        patient_sex: "O".into(),
        performed_procedure_step_id: "PPS947".into(),
        performed_station_ae_title: "MODALITY".into(),
        performed_station_name: "CT1".into(),
        performed_location: "ROOM1".into(),
        start_date: "20260925".into(),
        start_time: "101500".into(),
        modality: "CT".into(),
        description: "SYNTHETIC".into(),
        study_id: "S947".into(),
        ..Default::default()
    })
    .unwrap()
}
fn procedure(elements: Vec<Element>) -> Object {
    let mut ds = create();
    ds.put(sequence(PROCEDURE_CODE_SEQUENCE, elements));
    ds
}
fn scheduled(elements: Vec<Element>) -> Object {
    let mut ds = create();
    let steps = ds
        .get_sequence(SCHEDULED_STEP_ATTRIBUTES_SEQUENCE)
        .unwrap_or_default();
    assert_eq!(steps.len(), 1);
    let mut step: Vec<Element> = steps[0]
        .elements()
        .iter()
        .filter(|e| e.tag() != SCHEDULED_PROTOCOL_CODE_SEQUENCE)
        .cloned()
        .collect();
    step.push(sequence(SCHEDULED_PROTOCOL_CODE_SEQUENCE, elements));
    ds.put(sequence(SCHEDULED_STEP_ATTRIBUTES_SEQUENCE, step));
    ds
}
fn status(ds: &Object) -> (u16, Vec<Tag>) {
    match mpps::validate_create(Some(ds)) {
        Ok(()) => (0, Vec::new()),
        Err(mpps::Error::Status(s)) => (s.status, s.tags),
        Err(e) => panic!("not a status error: {e}"),
    }
}
#[test]
fn a_code_item_is_identified_by_code_long_code_or_urn_value() {
    for (name, elements) in [
        ("URN Code Value", vec![urn(), meaning()]),
        (
            "URN Code Value with scheme",
            vec![scheme(), urn(), meaning()],
        ),
        (
            "Long Code Value with scheme",
            vec![scheme(), meaning(), long()],
        ),
        ("Code Value with scheme", vec![code(), scheme(), meaning()]),
    ] {
        assert_eq!(status(&procedure(elements)), (0, Vec::new()), "{name}");
    }
    for (name, elements, want, tag) in [
        (
            "Code Value without scheme",
            vec![code(), meaning()],
            DIMSE_STATUS_MISSING_ATTRIBUTE,
            CODING_SCHEME_DESIGNATOR,
        ),
        (
            "Long Code Value without scheme",
            vec![meaning(), long()],
            DIMSE_STATUS_MISSING_ATTRIBUTE,
            CODING_SCHEME_DESIGNATOR,
        ),
        (
            "no identifier",
            vec![scheme(), meaning()],
            DIMSE_STATUS_MISSING_ATTRIBUTE,
            CODE_VALUE,
        ),
        (
            "empty URN Code Value",
            vec![meaning(), text(URN_CODE_VALUE, Vr::UR, "")],
            DIMSE_STATUS_MISSING_ATTRIBUTE_VALUE,
            URN_CODE_VALUE,
        ),
        (
            "two identifiers",
            vec![code(), scheme(), meaning(), urn()],
            DIMSE_STATUS_INVALID_ATTRIBUTE_VALUE,
            CODE_VALUE,
        ),
    ] {
        let (got, tags) = status(&procedure(elements));
        assert_eq!(got, want, "{name}: {tags:?}");
        assert_eq!(tags.first(), Some(&tag), "{name}");
    }
}
#[test]
fn code_meaning_and_scheme_version_follow_the_mpps_tables() {
    for (name, ds) in [
        (
            "procedure code without meaning",
            procedure(vec![code(), scheme()]),
        ),
        (
            "procedure code with version",
            procedure(vec![code(), scheme(), version(), meaning()]),
        ),
        (
            "scheduled protocol with meaning",
            scheduled(vec![code(), scheme(), meaning()]),
        ),
        (
            "scheduled protocol URN with meaning",
            scheduled(vec![urn(), meaning()]),
        ),
    ] {
        assert_eq!(status(&ds), (0, Vec::new()), "{name}");
    }
    for (name, ds, want, tag) in [
        (
            "procedure URN with version, no designator",
            procedure(vec![urn(), version(), meaning()]),
            DIMSE_STATUS_INVALID_ATTRIBUTE_VALUE,
            CODING_SCHEME_VERSION,
        ),
        (
            "scheduled protocol without meaning",
            scheduled(vec![code(), scheme()]),
            DIMSE_STATUS_MISSING_ATTRIBUTE,
            CODE_MEANING,
        ),
    ] {
        let (got, tags) = status(&ds);
        assert_eq!(got, want, "{name}: {tags:?}");
        assert_eq!(tags.first(), Some(&tag), "{name}");
    }
}
