use super::*;
use crate::sr::read_document;
fn c(value: &str, scheme: &str, meaning: &str) -> CodedEntry {
    CodedEntry::new(value, scheme, meaning)
}
fn left() -> CodedEntry {
    c("80248007", "SCT", "Left breast")
}
fn mammography() -> CodedEntry {
    c("36626-0", "LN", "breast - bilateral mammogram")
}
fn sample() -> BreastImagingReport {
    BreastImagingReport {
        language: c("en-US", "RFC5646", "English (US)"),
        narrative: vec![
            NarrativeSection {
                title: c("59776-5", "LN", "Findings"),
                element: c("121071", "DCM", "Finding"),
                text: "Left breast: irregular mass, 12 mm.".into(),
            },
            NarrativeSection {
                title: c("19005-8", "LN", "Impressions"),
                element: c("121073", "DCM", "Impression"),
                text: "Right 2, left 4B; final 4B.".into(),
            },
        ],
        procedures: vec![BreastProcedure {
            procedure: mammography(),
            laterality: c("63762007", "SCT", "Both breasts"),
        }],
        composition: vec![SidedCode {
            value: c("129718006", "SCT", "Heterogeneously dense"),
            laterality: c("63762007", "SCT", "Both breasts"),
        }],
        echotexture: Vec::new(),
        finding_sections: vec![FindingSection {
            procedure: BreastProcedure {
                procedure: mammography(),
                laterality: left(),
            },
            findings: vec![BreastFinding {
                images: vec![],
                finding: c("129788004", "SCT", "Mammographic breast mass"),
                laterality: Some(left()),
                assessment: Some(BreastAssessment {
                    category: c("MA.II.A.5.4B", "BI", "4B - Intermediate suspicion"),
                    recommendations: Vec::new(),
                }),
                sizes: vec![LinearSize {
                    concept: c("81827009", "SCT", "Diameter"),
                    millimetres: 12.0,
                }],
                properties: vec![
                    FindingProperty {
                        concept: c("112233002", "SCT", "Margin"),
                        value: c("129742005", "SCT", "Spiculated lesion"),
                    },
                    FindingProperty {
                        concept: c("111014", "DCM", "Clockface or region"),
                        value: c("129774003", "SCT", "3 o'clock position"),
                    },
                    FindingProperty {
                        concept: c("107644003", "SCT", "Shape"),
                        value: c("49608001", "SCT", "Irregular"),
                    },
                ],
            }],
        }],
        overall: Some(BreastAssessment {
            category: c("MA.II.A.5.4B", "BI", "4B - Intermediate suspicion"),
            recommendations: vec![Recommendation {
                follow_up: c("111143", "DCM", "Biopsy should be considered"),
                laterality: Some(left()),
                interval: Some((0, c("d", "UCUM", "day"))),
                date: String::new(),
            }],
        }),
    }
}
fn header(doc: &mut Document) {
    doc.sop_instance_uid = "2.25.4200001".into();
    doc.study_instance_uid = "2.25.4200002".into();
    doc.series_instance_uid = "2.25.4200003".into();
}
#[test]
fn a_report_passes_the_template_and_reads_back() {
    let report = sample();
    let mut doc = report.document().expect("document");
    header(&mut doc);
    let checked = validate_breast_imaging_report(&doc).expect("validation runs");
    assert!(
        !checked.has_errors(),
        "template findings: {:#?}",
        checked.findings
    );
    let dataset = breast_imaging_dataset(&doc).expect("dataset");
    let back = read_document(Some(&dataset)).expect("read");
    let typed = read_breast_imaging_report(&back).expect("typed");
    let mut expected = report.clone();
    expected.finding_sections[0].findings[0]
        .properties
        .sort_by_key(|p| {
            FINDING_PROPERTIES
                .iter()
                .position(|(c, _)| c.value == p.concept.code_value)
        });
    assert_eq!(typed, expected);
    assert!(in_context_group(
        CID_ASSESSMENT,
        &typed
            .overall
            .as_ref()
            .map(|a| a.category.clone())
            .unwrap_or_default()
    ));
}
#[test]
fn the_properties_follow_the_template_order() {
    let doc = sample().document().expect("document");
    let supplementary = doc.content.last().expect("supplementary");
    let section = &supplementary.children[2];
    let finding = &section.children[1];
    let names: Vec<&str> = finding
        .children
        .iter()
        .map(|c| c.concept_name.code_value.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "272741003",
            "111005",
            "111014",
            "81827009",
            "107644003",
            "112233002"
        ]
    );
}
#[test]
fn a_category_outside_cid_6026_is_refused() {
    let mut report = sample();
    if let Some(a) = report.overall.as_mut() {
        a.category = c("129718006", "SCT", "Heterogeneously dense");
    }
    let err = report.document().expect_err("refused");
    assert!(err.to_string().contains("CID 6026"), "{err}");
}
#[test]
fn a_value_outside_its_property_group_is_refused() {
    let mut report = sample();
    report.finding_sections[0].findings[0].properties[0].value = c("111361", "DCM", "Anechoic");
    assert!(report.document().is_err());
}
#[test]
fn a_narrative_only_report_is_valid() {
    let report = BreastImagingReport {
        language: c("pt-BR", "RFC5646", "Portuguese (Brazil)"),
        narrative: vec![NarrativeSection {
            title: c("19005-8", "LN", "Impressions"),
            element: c("121073", "DCM", "Impression"),
            text: "Sem achados.".into(),
        }],
        ..BreastImagingReport::default()
    };
    let mut doc = report.document().expect("document");
    header(&mut doc);
    let checked = validate_breast_imaging_report(&doc).expect("validation runs");
    assert!(!checked.has_errors(), "{:#?}", checked.findings);
}
#[test]
fn a_missing_mandatory_part_is_found_by_the_template() {
    let mut doc = sample().document().expect("document");
    header(&mut doc);
    doc.content
        .retain(|i| i.concept_name.code_value != "111412");
    let checked = validate_breast_imaging_report(&doc).expect("validation runs");
    assert!(checked.has_errors());
}
