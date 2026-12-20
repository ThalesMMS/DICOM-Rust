use super::measurement_report::MeasurementReport;
use super::read::{Decoder, decode_code};
use super::{CodedEntry, tg, value};
use crate::object::Object;
pub const MEASUREMENT_REPORT_TEMPLATE: &str = "1500";
const MAX_ITEMS: usize = 200_000;
const MAX_DEPTH: usize = 64;
const MAX_CONCEPTS: usize = 32;
#[derive(Clone, Debug, PartialEq)]
pub struct NumericFinding {
    pub concept: CodedEntry,
    pub value: f64,
    pub unit: CodedEntry,
}
fn finding(item: &Object, concept: &CodedEntry) -> Option<NumericFinding> {
    let mut decoder = Decoder::default();
    let (m, _, _) = super::read::read_measurement(&mut decoder, item)?;
    if decoder.err.is_some()
        || !m.value.is_finite()
        || concept.code_value.trim().is_empty()
        || m.units.code_value.trim().is_empty()
    {
        return None;
    }
    Some(NumericFinding {
        concept: concept.clone(),
        value: m.value,
        unit: m.units,
    })
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReportCoverage {
    pub findings: Vec<NumericFinding>,
    pub template_identifier: String,
    pub mapping_resource: String,
    pub title: CodedEntry,
    pub numeric_items: usize,
    pub read_numeric_items: usize,
    pub unread_concepts: Vec<CodedEntry>,
    pub truncated: bool,
}
impl ReportCoverage {
    pub fn complete(&self) -> bool {
        !self.truncated && self.read_numeric_items >= self.numeric_items
    }
    pub fn unread_numeric_items(&self) -> usize {
        self.numeric_items.saturating_sub(self.read_numeric_items)
    }
    pub fn measurement_report_template(&self) -> bool {
        self.template_identifier == MEASUREMENT_REPORT_TEMPLATE
            && (self.mapping_resource.is_empty() || self.mapping_resource == "DCMR")
    }
}
fn key(code: &CodedEntry) -> (String, String) {
    (
        code.coding_scheme_designator.trim().to_string(),
        code.code_value.trim().to_string(),
    )
}
pub fn measurement_report_coverage(obj: &Object, report: &MeasurementReport) -> ReportCoverage {
    let mut dec = Decoder::default();
    let mut coverage = ReportCoverage {
        title: decode_code(&mut dec, Some(obj), tg::CONCEPT_NAME_CODE_SEQ).0,
        ..ReportCoverage::default()
    };
    if let Some(ids) = obj.get_sequence(tg::CONTENT_TEMPLATE_SEQUENCE)
        && let Some(first) = ids.first()
    {
        coverage.template_identifier = first
            .get_string(tg::TEMPLATE_IDENTIFIER)
            .unwrap_or_default()
            .trim()
            .to_string();
        coverage.mapping_resource = first
            .get_string(tg::MAPPING_RESOURCE)
            .unwrap_or_default()
            .trim()
            .to_string();
    }
    let vascular = matches!(coverage.template_identifier.as_str(), "3900" | "3906")
        && matches!(coverage.mapping_resource.as_str(), "" | "DCMR");
    let mut concepts: Vec<CodedEntry> = Vec::new();
    let mut walked = 0usize;
    let mut stack: Vec<(Object, usize)> = obj
        .get_sequence(tg::CONTENT_SEQUENCE)
        .unwrap_or_default()
        .into_iter()
        .rev()
        .map(|item| (item, 1))
        .collect();
    while let Some((item, depth)) = stack.pop() {
        walked += 1;
        if walked > MAX_ITEMS {
            coverage.truncated = true;
            break;
        }
        if item
            .get_string(tg::VALUE_TYPE)
            .is_some_and(|v| v.trim() == value::NUM)
        {
            let concept = decode_code(
                &mut Decoder::default(),
                Some(&item),
                tg::CONCEPT_NAME_CODE_SEQ,
            )
            .0;
            if vascular && let Some(row) = finding(&item, &concept) {
                coverage.findings.push(row);
            } else {
                concepts.push(concept);
            }
        }
        if depth >= MAX_DEPTH {
            coverage.truncated |= item.has(tg::CONTENT_SEQUENCE);
            continue;
        }
        for child in item
            .get_sequence(tg::CONTENT_SEQUENCE)
            .unwrap_or_default()
            .into_iter()
            .rev()
        {
            stack.push((child, depth + 1));
        }
    }
    coverage.read_numeric_items = coverage.findings.len();
    coverage.numeric_items = concepts.len() + coverage.read_numeric_items;
    let mut read: Vec<(String, String)> = report
        .groups
        .iter()
        .flat_map(|g| g.measurements.iter())
        .map(|m| key(&m.concept_name))
        .collect();
    if vascular {
        read.clear();
    }
    for concept in concepts {
        let k = key(&concept);
        if let Some(at) = read.iter().position(|r| *r == k) {
            read.swap_remove(at);
            coverage.read_numeric_items += 1;
        } else if coverage.unread_concepts.len() < MAX_CONCEPTS
            && !coverage.unread_concepts.iter().any(|c| key(c) == k)
        {
            coverage.unread_concepts.push(concept);
        }
    }
    coverage
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::derivedio;
    use crate::sr::ImageReference;
    use crate::sr::code_sequence;
    use crate::sr::measurement_export::{
        MEASUREMENT_KIND_LENGTH, MeasurementExportOptions, ViewerMeasurement, from_measurements,
    };
    use crate::sr::measurement_report::COMPREHENSIVE_3D_SR_STORAGE;
    use crate::sr::measurement_report::{
        Point3D, SpatialReference, TrackingIdentifier, read_measurement_report,
        write_measurement_report,
    };
    const CT: &str = "1.2.840.10008.5.1.4.1.1.2";
    fn written() -> Object {
        let image = ImageReference {
            study_instance_uid: "1.2.3".into(),
            series_instance_uid: "1.2.3.1".into(),
            sop_class_uid: CT.into(),
            sop_instance_uid: "1.2.3.1.1".into(),
            frames: Vec::new(),
        };
        let line = |n: u32, value: f64| ViewerMeasurement {
            tracking: TrackingIdentifier {
                uid: format!("1.2.3.9.{n}"),
                identifier: format!("Line {n}"),
            },
            kind: MEASUREMENT_KIND_LENGTH.into(),
            value,
            source_image: image.clone(),
            spatial: SpatialReference {
                frame_of_reference_uid: "1.2.3.7".into(),
                graphic_type: "POLYLINE".into(),
                coordinates: vec![
                    Point3D {
                        x: 0.0,
                        y: 0.0,
                        z: 0.0,
                    },
                    Point3D {
                        x: value,
                        y: 0.0,
                        z: 0.0,
                    },
                ],
                ..SpatialReference::default()
            },
            ..ViewerMeasurement::default()
        };
        let report = from_measurements(&MeasurementExportOptions {
            sop_class_uid: COMPREHENSIVE_3D_SR_STORAGE.into(),
            sop_instance_uid: "1.2.3.8".into(),
            study_instance_uid: "1.2.3".into(),
            series_instance_uid: "1.2.3.2".into(),
            frame_of_reference_uid: "1.2.3.7".into(),
            content_date: "20240102".into(),
            content_time: "030405".into(),
            measurements: vec![line(1, 12.5), line(2, 4.0)],
            ..MeasurementExportOptions::default()
        })
        .expect("report");
        write_measurement_report(Some(&report))
            .expect("write")
            .dataset
    }
    #[test]
    fn a_written_measurement_report_is_read_whole() {
        let obj = written();
        let report = read_measurement_report(Some(&obj)).expect("read");
        let coverage = measurement_report_coverage(&obj, &report);
        assert_eq!(coverage.template_identifier, "1500");
        assert!(coverage.measurement_report_template());
        assert_eq!(coverage.title.code_value, "126000");
        assert_eq!(
            (coverage.numeric_items, coverage.read_numeric_items),
            (2, 2)
        );
        assert!(coverage.complete());
        assert!(coverage.unread_concepts.is_empty());
    }
    #[test]
    fn numbers_outside_the_measurement_groups_are_named_as_unread() {
        let mut obj = written();
        let mut children: Vec<_> = obj
            .get_sequence(tg::CONTENT_SEQUENCE)
            .expect("content")
            .iter()
            .map(|item| derivedio::data_set(item.elements().to_vec()))
            .collect();
        for _ in 0..2 {
            children.push(derivedio::data_set(vec![
                derivedio::cs(tg::RELATIONSHIP_TYPE, "CONTAINS"),
                derivedio::cs(tg::VALUE_TYPE, "NUM"),
                code_sequence(
                    tg::CONCEPT_NAME_CODE_SEQ,
                    &CodedEntry::new("8867-4", "LN", "Heart rate"),
                ),
            ]));
        }
        obj.put(derivedio::seq(tg::CONTENT_SEQUENCE, children));
        obj.put(derivedio::seq(
            tg::CONTENT_TEMPLATE_SEQUENCE,
            vec![derivedio::data_set(vec![
                derivedio::cs(tg::MAPPING_RESOURCE, "DCMR"),
                derivedio::cs(tg::TEMPLATE_IDENTIFIER, "3900"),
            ])],
        ));
        let report = read_measurement_report(Some(&obj)).expect("read");
        let coverage = measurement_report_coverage(&obj, &report);
        assert_eq!(coverage.template_identifier, "3900");
        assert!(!coverage.measurement_report_template());
        assert_eq!(
            (coverage.numeric_items, coverage.read_numeric_items),
            (4, 2)
        );
        assert!(!coverage.complete());
        assert_eq!(coverage.unread_numeric_items(), 2);
        let unread: Vec<(&str, &str)> = coverage
            .unread_concepts
            .iter()
            .map(|c| (c.coding_scheme_designator.as_str(), c.code_value.as_str()))
            .collect();
        assert_eq!(unread, [("LN", "8867-4")]);
    }
    #[test]
    fn vascular_documents_retain_values_units_and_private_codes() {
        for (tid, code, scheme, meaning, number, unit) in [
            ("3900", "8867-4", "LN", "Heart rate", 72.0, "/min"),
            ("3906", "V17", "99TEST", "Synthetic velocity", -17.5, "cm/s"),
        ] {
            let mut obj = written();
            obj.put(derivedio::seq(
                tg::CONTENT_TEMPLATE_SEQUENCE,
                vec![derivedio::data_set(vec![
                    derivedio::cs(tg::MAPPING_RESOURCE, "DCMR"),
                    derivedio::cs(tg::TEMPLATE_IDENTIFIER, tid),
                ])],
            ));
            let item = derivedio::data_set(vec![
                derivedio::cs(tg::RELATIONSHIP_TYPE, "CONTAINS"),
                derivedio::cs(tg::VALUE_TYPE, "NUM"),
                code_sequence(
                    tg::CONCEPT_NAME_CODE_SEQ,
                    &CodedEntry::new(code, scheme, meaning),
                ),
                derivedio::seq(
                    tg::MEASURED_VALUE_SEQ,
                    vec![derivedio::data_set(vec![
                        derivedio::ds(tg::NUMERIC_VALUE, &[number]),
                        code_sequence(
                            tg::MEASUREMENT_UNITS_CODE,
                            &CodedEntry::new(unit, "UCUM", unit),
                        ),
                    ])],
                ),
            ]);
            obj.put(derivedio::seq(tg::CONTENT_SEQUENCE, vec![item]));
            let report = read_measurement_report(Some(&obj)).unwrap();
            assert!(report.groups.is_empty());
            let coverage = measurement_report_coverage(&obj, &report);
            assert!(coverage.complete());
            assert_eq!(coverage.findings.len(), 1);
            let row = &coverage.findings[0];
            assert_eq!(row.concept, CodedEntry::new(code, scheme, meaning));
            assert_eq!(row.value, number);
            assert_eq!(row.unit.code_value, unit);
        }
    }
}
