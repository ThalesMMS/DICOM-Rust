use super::*;
use crate::derivedio as dio;
use crate::object::{DataSet, Element, Object, Tag};
fn code(value: &str, scheme: &str) -> DataSet {
    dio::data_set(vec![
        dio::sh(Tag::new(0x0008, 0x0100), value),
        dio::sh(Tag::new(0x0008, 0x0102), scheme),
    ])
}
fn view_code(value: &str, scheme: &str, modifiers: &[&str]) -> Element {
    let mut item = vec![
        dio::sh(Tag::new(0x0008, 0x0100), value),
        dio::sh(Tag::new(0x0008, 0x0102), scheme),
    ];
    if !modifiers.is_empty() {
        item.push(dio::seq(
            VIEW_MODIFIER_CODE_SEQUENCE,
            modifiers.iter().map(|m| code(m, "SCT")).collect(),
        ));
    }
    dio::seq(VIEW_CODE_SEQUENCE, vec![dio::data_set(item)])
}
fn base(class: &str, sop: &str) -> Vec<Element> {
    vec![
        dio::ui(SOP_CLASS_UID, class),
        dio::ui(SOP_INSTANCE_UID, sop),
        dio::cs(MODALITY, "MG"),
        dio::ui(STUDY_INSTANCE_UID, "1.2.3"),
        dio::ui(SERIES_INSTANCE_UID, "1.2.3.1"),
    ]
}
fn object(mut elements: Vec<Element>, extra: Vec<Element>) -> Object {
    elements.extend(extra);
    dio::object(elements)
}
fn mg(sop: &str, extra: Vec<Element>) -> Facts {
    read(&object(
        base(DIGITAL_MAMMOGRAPHY_FOR_PRESENTATION, sop),
        extra,
    ))
    .expect("breast")
}
#[test]
fn view_from_code_then_position() {
    let f = mg(
        "1",
        vec![
            view_code("399162004", "SCT", &[]),
            dio::cs(VIEW_POSITION, "CC"),
            dio::cs(IMAGE_LATERALITY, "R"),
        ],
    );
    assert_eq!(f.view, Some(View::Cc));
    assert_eq!(f.view_source, ViewSource::ViewCodeSequence);
    assert_eq!(f.side, Some(Side::Right));
    assert!(!f.needs_review(), "{:?}", f.issues);
    assert_eq!(f.label(), "R CC");
    let legacy = mg(
        "2",
        vec![
            view_code("R-1024A", "SRT", &[]),
            dio::cs(IMAGE_LATERALITY, "L"),
        ],
    );
    assert_eq!(legacy.view, Some(View::Xccl));
    assert_eq!(legacy.view_source, ViewSource::LegacyViewCode);
    let position = mg(
        "3",
        vec![
            dio::cs(VIEW_POSITION, "mlo"),
            dio::cs(IMAGE_LATERALITY, "L"),
        ],
    );
    assert_eq!(position.view, Some(View::Mlo));
    assert_eq!(position.view_source, ViewSource::ViewPosition);
    assert!(!position.needs_review());
}
#[test]
fn contradictions_are_reported_not_resolved_silently() {
    let f = mg(
        "1",
        vec![
            view_code("399162004", "SCT", &[]),
            dio::cs(VIEW_POSITION, "MLO"),
            dio::cs(IMAGE_LATERALITY, "R"),
            dio::cs(LATERALITY, "L"),
        ],
    );
    assert!(f.needs_review());
    assert!(f.issues.contains(&Issue::ViewDisagrees {
        coded: View::Cc,
        position: "MLO".into()
    }));
    assert!(f.issues.contains(&Issue::SideDisagrees {
        taken: Side::Right,
        other: Side::Left,
        source: SideSource::SeriesLaterality
    }));
    let missing = mg("2", vec![]);
    assert_eq!(missing.view, None);
    assert_eq!(missing.side, None);
    assert!(missing.issues.contains(&Issue::NoView));
    assert!(missing.issues.contains(&Issue::NoSide));
    assert_eq!(missing.label(), "? ?");
    let unknown = mg(
        "3",
        vec![
            view_code("12345", "99LOCAL", &[]),
            dio::cs(VIEW_POSITION, "AP"),
            dio::cs(IMAGE_LATERALITY, "B"),
        ],
    );
    assert!(unknown.issues.contains(&Issue::UnknownViewCode {
        scheme: "99LOCAL".into(),
        value: "12345".into()
    }));
    assert!(
        unknown
            .issues
            .contains(&Issue::UnknownViewPosition("AP".into()))
    );
    assert!(unknown.issues.contains(&Issue::BothSides));
}
#[test]
fn modifiers_and_labels() {
    let f = mg(
        "1",
        vec![
            view_code("399162004", "SCT", &["399163009", "399055006"]),
            dio::cs(IMAGE_LATERALITY, "L"),
        ],
    );
    assert_eq!(
        f.modifiers,
        vec![Modifier::Magnification, Modifier::SpotCompression]
    );
    assert_eq!(f.label(), "L CC M S");
}
fn frame_anatomy(side: &str) -> DataSet {
    dio::data_set(vec![dio::seq(
        FRAME_ANATOMY_SEQUENCE,
        vec![dio::data_set(vec![dio::cs(FRAME_LATERALITY, side)])],
    )])
}
#[test]
fn tomosynthesis_frame_laterality() {
    let per_frame = |sides: &[&str]| {
        dio::seq(
            PER_FRAME_FUNCTIONAL_GROUPS,
            sides.iter().map(|s| frame_anatomy(s)).collect(),
        )
    };
    let dbt = read(&object(
        base(BREAST_TOMOSYNTHESIS, "1"),
        vec![
            dio::is(NUMBER_OF_FRAMES, &[3]),
            view_code("399162004", "SCT", &[]),
            per_frame(&["R", "R", "R"]),
        ],
    ))
    .expect("breast");
    assert_eq!(dbt.kind, Kind::Tomosynthesis);
    assert_eq!(dbt.side, Some(Side::Right));
    assert_eq!(dbt.side_source, SideSource::FrameLaterality);
    assert!(!dbt.needs_review(), "{:?}", dbt.issues);
    let mixed = read(&object(
        base(BREAST_TOMOSYNTHESIS, "2"),
        vec![
            dio::is(NUMBER_OF_FRAMES, &[3]),
            dio::cs(IMAGE_LATERALITY, "R"),
            view_code("399162004", "SCT", &[]),
            per_frame(&["R", "L", "R"]),
        ],
    ))
    .expect("breast");
    assert!(mixed.issues.contains(&Issue::FramesDisagree));
}
fn source(class: &str, sop: &str) -> Element {
    dio::seq(
        SOURCE_IMAGE_SEQUENCE,
        vec![dio::data_set(vec![
            dio::ui(REFERENCED_SOP_CLASS_UID, class),
            dio::ui(REFERENCED_SOP_INSTANCE_UID, sop),
            dio::seq(
                PURPOSE_OF_REFERENCE_CODE_SEQUENCE,
                vec![code("121322", "DCM")],
            ),
        ])],
    )
}
#[test]
fn kinds_from_class_image_type_and_references() {
    let acquired = mg("1", vec![dio::cs(IMAGE_TYPE, "ORIGINAL\\PRIMARY")]);
    assert_eq!(acquired.kind, Kind::Acquired2D);
    assert_eq!(acquired.intent, Intent::Presentation);
    let by_value = mg(
        "2",
        vec![dio::cs(
            IMAGE_TYPE,
            "DERIVED\\PRIMARY\\TOMOSYNTHESIS\\GENERATED_2D",
        )],
    );
    assert_eq!(by_value.kind, Kind::Synthesized2D);
    assert_eq!(by_value.kind_evidence, KindEvidence::ImageType);
    let by_reference = mg(
        "3",
        vec![
            dio::cs(IMAGE_TYPE, "DERIVED\\PRIMARY"),
            source(BREAST_TOMOSYNTHESIS, "9"),
        ],
    );
    assert_eq!(by_reference.kind, Kind::Synthesized2D);
    assert_eq!(by_reference.kind_evidence, KindEvidence::SourceReference);
    assert!(by_reference.references_instance("9"));
    assert_eq!(by_reference.references[0].purpose, "121322");
    let processing = read(&object(
        base(DIGITAL_MAMMOGRAPHY_FOR_PROCESSING, "4"),
        vec![dio::cs(IMAGE_TYPE, "ORIGINAL\\PRIMARY")],
    ))
    .expect("breast");
    assert_eq!(processing.intent, Intent::Processing);
    assert_eq!(processing.kind, Kind::Acquired2D);
    let projection = read(&object(
        base(BREAST_PROJECTION_FOR_PRESENTATION, "5"),
        vec![],
    ))
    .expect("breast");
    assert_eq!(projection.kind, Kind::TomosynthesisProjection);
    let odd = read(&object(
        base(BREAST_TOMOSYNTHESIS, "6"),
        vec![dio::cs(IMAGE_TYPE, "DERIVED\\PRIMARY\\SYNTHETIC")],
    ))
    .expect("breast");
    assert_eq!(odd.kind, Kind::Tomosynthesis);
    assert!(
        odd.issues
            .contains(&Issue::KindDisagrees("SYNTHETIC".into()))
    );
    let ct = dio::object(vec![
        dio::ui(SOP_CLASS_UID, "1.2.840.10008.5.1.4.1.1.2"),
        dio::cs(MODALITY, "CT"),
    ]);
    assert!(read(&ct).is_none());
}
#[test]
fn relations_follow_references_and_frames_of_reference_only() {
    let mut dbt = read(&object(
        base(BREAST_TOMOSYNTHESIS, "10"),
        vec![
            dio::cs(IMAGE_LATERALITY, "R"),
            view_code("399162004", "SCT", &[]),
            dio::ui(FRAME_OF_REFERENCE_UID, "1.9"),
        ],
    ))
    .expect("breast");
    let synthesized = mg(
        "11",
        vec![
            dio::cs(IMAGE_TYPE, "DERIVED\\PRIMARY"),
            dio::cs(IMAGE_LATERALITY, "R"),
            source(BREAST_TOMOSYNTHESIS, "10"),
        ],
    );
    assert_eq!(
        relation(&synthesized, &dbt),
        Relation::Linked(Basis::Reference {
            purpose: "121322".into()
        })
    );
    assert_eq!(relation(&dbt, &synthesized), relation(&synthesized, &dbt));
    let acquired = mg(
        "12",
        vec![
            dio::cs(IMAGE_LATERALITY, "R"),
            view_code("399162004", "SCT", &[]),
            dio::ui(FRAME_OF_REFERENCE_UID, "1.9"),
        ],
    );
    assert_eq!(
        relation(&acquired, &dbt),
        Relation::Linked(Basis::SharedFrameOfReference)
    );
    let unrelated = mg(
        "13",
        vec![
            dio::cs(IMAGE_LATERALITY, "R"),
            view_code("399162004", "SCT", &[]),
            dio::ui(FRAME_OF_REFERENCE_UID, "1.8"),
        ],
    );
    assert_eq!(relation(&unrelated, &dbt), Relation::None);
    dbt.side = Some(Side::Left);
    assert_eq!(relation(&synthesized, &dbt), Relation::Refused);
}
#[test]
fn implant_disk_baseline_and_tissue_window() {
    let mut pixels = Vec::new();
    let mut expected = Vec::new();
    for y in 0..256i32 {
        for x in 0..256i32 {
            let disk = (x - 97).pow(2) + (y - 128).pow(2) <= 49 * 49;
            expected.push(disk);
            pixels.push(if disk {
                3200 + (x % 2) as u16 * 8
            } else if x < 220 && (20..236).contains(&y) {
                900 + (x % 201) as u16
            } else {
                0
            });
        }
    }
    let result = implant::correct(256, 256, &pixels, None).unwrap();
    assert_eq!(result.mask, expected);
    assert!(result.window[0] >= 900 && result.window[1] < 1200);
    assert_eq!(
        result.pixels[128 * 256 + 97] - result.pixels[128 * 256 + 96],
        8
    );
    assert!(result.pixels[128 * 256 + 96] < 1200);
    assert_eq!(result.pixels[128 * 256 + 15], pixels[128 * 256 + 15]);
    assert!(implant::correct(256, 256, &pixels, Some((97, 128))).is_ok());
    assert!(implant::correct(256, 256, &pixels, Some((2, 2))).is_err());
    assert!(implant::correct(256, 256, &vec![50; 65536], None).is_err());
}
#[test]
fn implant_vetoes_precede_detection() {
    use implant::Refusal::*;
    let ds = |extra| {
        object(
            base(DIGITAL_MAMMOGRAPHY_FOR_PRESENTATION, "1.2.3.1.1"),
            extra,
        )
    };
    assert_eq!(implant::eligible(&ds(vec![])), Ok(()));
    let present = Tag::new(0x28, 0x1300);
    assert_eq!(
        implant::eligible(&ds(vec![dio::cs(present, "NO")])),
        Err(Absent)
    );
    assert_eq!(
        implant::eligible(&ds(vec![
            dio::cs(present, "YES"),
            dio::cs(VIEW_POSITION, "IDCC")
        ])),
        Err(Displaced)
    );
    assert_eq!(
        implant::eligible(&ds(vec![dio::cs(
            PRESENTATION_INTENT_TYPE,
            "FOR PROCESSING"
        )])),
        Err(Unsupported)
    );
    for (modifier, reason) in [
        ("399209000", Displaced),
        ("399163009", SpecialView),
        ("399055006", SpecialView),
    ] {
        assert_eq!(
            implant::eligible(&ds(vec![view_code("399162004", "SCT", &[modifier])])),
            Err(reason)
        );
    }
}
