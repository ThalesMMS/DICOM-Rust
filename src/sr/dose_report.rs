use super::read::{default_read_options, read_document_with_options};
use super::template_metadata::TemplateValidationMetadata;
use super::{CodedEntry, ContentItem, Document, SrError, value};
use crate::object::Object;
pub const XRAY_RADIATION_DOSE_SR_STORAGE: &str = "1.2.840.10008.5.1.4.1.1.88.67";
pub const ENHANCED_XRAY_RADIATION_DOSE_SR_STORAGE: &str = "1.2.840.10008.5.1.4.1.1.88.76";
const DCM: &str = "DCM";
const UCUM: &str = "UCUM";
const TITLE: &str = "113701";
const CT_ACCUMULATED: &str = "113811";
const CT_ACQUISITION: &str = "113819";
const XRAY_ACCUMULATED: &str = "113702";
const XRAY_EVENT: &str = "113706";
const EVENT_UID: &str = "113769";
const ACQUISITION_PROTOCOL: &str = "125203";
const TARGET_REGION: &str = "123014";
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DoseTemplate {
    #[default]
    Unknown,
    ProjectionXRay,
    Ct,
}
impl DoseTemplate {
    pub fn identifier(self) -> &'static str {
        match self {
            DoseTemplate::Unknown => "",
            DoseTemplate::ProjectionXRay => "10001",
            DoseTemplate::Ct => "10011",
        }
    }
    fn from_identifier(identifier: &str) -> DoseTemplate {
        match identifier.trim() {
            "10001" => DoseTemplate::ProjectionXRay,
            "10011" => DoseTemplate::Ct,
            _ => DoseTemplate::Unknown,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DoseScope {
    #[default]
    Document,
    Accumulated,
    Event(usize),
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DoseQuantity {
    pub concept: CodedEntry,
    pub value: f64,
    pub units: CodedEntry,
    pub scope: DoseScope,
    pub path: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DoseAttribute {
    pub concept: CodedEntry,
    pub value_type: String,
    pub text: String,
    pub code: CodedEntry,
    pub scope: DoseScope,
    pub path: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnrecognizedReason {
    Template,
    Concept,
    Units,
    NoValue,
}
impl UnrecognizedReason {
    pub fn as_str(self) -> &'static str {
        match self {
            UnrecognizedReason::Template => "template",
            UnrecognizedReason::Concept => "concept",
            UnrecognizedReason::Units => "units",
            UnrecognizedReason::NoValue => "no-value",
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct UnrecognizedItem {
    pub concept: CodedEntry,
    pub value: Option<f64>,
    pub units: CodedEntry,
    pub expected_units: String,
    pub scope: DoseScope,
    pub path: String,
    pub reason: UnrecognizedReason,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DoseEvent {
    pub index: usize,
    pub uid: String,
    pub acquisition_protocol: String,
    pub target_region: CodedEntry,
    pub path: String,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DoseReport {
    pub sop_class_uid: String,
    pub sop_instance_uid: String,
    pub study_instance_uid: String,
    pub series_instance_uid: String,
    pub content_date: String,
    pub content_time: String,
    pub completion_flag: String,
    pub verification_flag: String,
    pub predecessors: Vec<String>,
    pub title: CodedEntry,
    pub template: DoseTemplate,
    pub declared_template: String,
    pub declared_template_version: String,
    pub quantities: Vec<DoseQuantity>,
    pub attributes: Vec<DoseAttribute>,
    pub events: Vec<DoseEvent>,
    pub unrecognized: Vec<UnrecognizedItem>,
}
impl DoseReport {
    pub fn accumulated(&self, code: &str) -> Option<&DoseQuantity> {
        let mut found = self
            .quantities
            .iter()
            .filter(|q| q.scope == DoseScope::Accumulated && q.concept.code_value == code);
        let first = found.next()?;
        found.next().is_none().then_some(first)
    }
    pub fn event_quantities(&self, index: usize) -> impl Iterator<Item = &DoseQuantity> {
        self.quantities
            .iter()
            .filter(move |q| q.scope == DoseScope::Event(index))
    }
}
fn expected_units(template: DoseTemplate, scope: DoseScope, code: &str) -> Option<&'static str> {
    let event = matches!(scope, DoseScope::Event(_));
    let accumulated = scope == DoseScope::Accumulated;
    match template {
        DoseTemplate::Ct if accumulated => match code {
            "113812" => Some("{events}"),
            "113813" => Some("mGy.cm"),
            _ => None,
        },
        DoseTemplate::Ct if event => match code {
            "113824" => Some("s"),
            "113825" => Some("mm"),
            "113830" | "113930" => Some("mGy"),
            "113838" => Some("mGy.cm"),
            "113733" => Some("kV"),
            "113734" => Some("mA"),
            _ => None,
        },
        DoseTemplate::ProjectionXRay if accumulated => match code {
            "113722" | "113726" | "113727" => Some("Gy.m2"),
            "113725" | "113728" | "113729" => Some("Gy"),
            "113730" | "113855" => Some("s"),
            "113731" => Some("1"),
            _ => None,
        },
        DoseTemplate::ProjectionXRay if event => match code {
            "122130" => Some("Gy.m2"),
            "113738" => Some("Gy"),
            "113733" => Some("kV"),
            "113734" => Some("mA"),
            _ => None,
        },
        _ => None,
    }
}
fn is_dcm(code: &CodedEntry, value: &str) -> bool {
    code.coding_scheme_designator == DCM && code.code_value == value
}
struct Walk<'a> {
    report: &'a mut DoseReport,
}
impl Walk<'_> {
    fn items(&mut self, items: &[ContentItem], parent: &str, scope: DoseScope) {
        for (i, item) in items.iter().enumerate() {
            let path = format!("{parent}.{}", i + 1);
            self.item(item, &path, scope);
        }
    }
    fn item(&mut self, item: &ContentItem, path: &str, scope: DoseScope) {
        let concept = &item.concept_name;
        match item.value_type.as_str() {
            value::CONTAINER => {
                let mut inner = scope;
                if is_dcm(concept, CT_ACCUMULATED) || is_dcm(concept, XRAY_ACCUMULATED) {
                    inner = DoseScope::Accumulated;
                } else if is_dcm(concept, CT_ACQUISITION) || is_dcm(concept, XRAY_EVENT) {
                    let index = self.report.events.len() + 1;
                    self.report.events.push(DoseEvent {
                        index,
                        path: path.to_string(),
                        ..DoseEvent::default()
                    });
                    inner = DoseScope::Event(index);
                }
                self.items(&item.children, path, inner);
                return;
            }
            value::NUM => self.numeric(item, path, scope),
            _ => self.attribute(item, path, scope),
        }
        self.items(&item.children, path, scope);
    }
    fn numeric(&mut self, item: &ContentItem, path: &str, scope: DoseScope) {
        let template = self.report.template;
        let (value, units) = match &item.measurement {
            Some(m) => (Some(m.value), m.units.clone()),
            None => (None, CodedEntry::default()),
        };
        let expected = if item.concept_name.coding_scheme_designator == DCM {
            expected_units(template, scope, &item.concept_name.code_value)
        } else {
            None
        };
        let reason = if template == DoseTemplate::Unknown {
            Some(UnrecognizedReason::Template)
        } else if expected.is_none() {
            Some(UnrecognizedReason::Concept)
        } else if value.is_none_or(|v| !v.is_finite()) {
            Some(UnrecognizedReason::NoValue)
        } else if units.coding_scheme_designator != UCUM
            || Some(units.code_value.as_str()) != expected
        {
            Some(UnrecognizedReason::Units)
        } else {
            None
        };
        match (reason, value) {
            (None, Some(value)) => self.report.quantities.push(DoseQuantity {
                concept: item.concept_name.clone(),
                value,
                units,
                scope,
                path: path.to_string(),
            }),
            (reason, value) => self.report.unrecognized.push(UnrecognizedItem {
                concept: item.concept_name.clone(),
                value,
                units,
                expected_units: expected.unwrap_or_default().to_string(),
                scope,
                path: path.to_string(),
                reason: reason.unwrap_or(UnrecognizedReason::NoValue),
            }),
        }
    }
    fn attribute(&mut self, item: &ContentItem, path: &str, scope: DoseScope) {
        let text = match item.value_type.as_str() {
            value::TEXT => item.text.clone(),
            value::UIDREF => item.uid.clone(),
            value::DATETIME => item.date_time.clone(),
            value::DATE => item.date.clone(),
            value::TIME => item.time.clone(),
            value::PNAME => item.person_name.clone(),
            value::CODE => item.code.code_meaning.clone(),
            _ => return,
        };
        if let DoseScope::Event(index) = scope
            && let Some(event) = self.report.events.get_mut(index - 1)
        {
            let concept = &item.concept_name;
            if is_dcm(concept, EVENT_UID) && event.uid.is_empty() {
                event.uid = item.uid.clone();
            } else if is_dcm(concept, ACQUISITION_PROTOCOL) && event.acquisition_protocol.is_empty()
            {
                event.acquisition_protocol = item.text.clone();
            } else if is_dcm(concept, TARGET_REGION) && event.target_region.empty() {
                event.target_region = item.code.clone();
            }
        }
        self.report.attributes.push(DoseAttribute {
            concept: item.concept_name.clone(),
            value_type: item.value_type.clone(),
            text,
            code: item.code.clone(),
            scope,
            path: path.to_string(),
        });
    }
}
fn has_container(items: &[ContentItem], code: &str) -> bool {
    items
        .iter()
        .any(|i| i.value_type == value::CONTAINER && is_dcm(&i.concept_name, code))
}
pub fn dose_report_from_document(
    document: &Document,
    metadata: &TemplateValidationMetadata,
) -> DoseReport {
    let declared = metadata
        .template_identifications
        .iter()
        .find(|t| t.path == "1");
    let declared_template = declared.map(|t| t.identifier.clone()).unwrap_or_default();
    let titled = is_dcm(&document.title, TITLE);
    let template = if !titled {
        DoseTemplate::Unknown
    } else if !declared_template.is_empty() {
        DoseTemplate::from_identifier(&declared_template)
    } else if has_container(&document.content, CT_ACCUMULATED) {
        DoseTemplate::Ct
    } else if has_container(&document.content, XRAY_ACCUMULATED) {
        DoseTemplate::ProjectionXRay
    } else {
        DoseTemplate::Unknown
    };
    let mut report = DoseReport {
        sop_class_uid: document.sop_class_uid.clone(),
        sop_instance_uid: document.sop_instance_uid.clone(),
        study_instance_uid: document.study_instance_uid.clone(),
        series_instance_uid: document.series_instance_uid.clone(),
        content_date: document.content_date.clone(),
        content_time: document.content_time.clone(),
        completion_flag: document.completion_flag.clone(),
        verification_flag: document.verification_flag.clone(),
        predecessors: document
            .predecessor_documents
            .iter()
            .map(|p| p.sop_instance_uid.clone())
            .collect(),
        title: document.title.clone(),
        template,
        declared_template,
        declared_template_version: declared.map(|t| t.version.clone()).unwrap_or_default(),
        ..DoseReport::default()
    };
    Walk {
        report: &mut report,
    }
    .items(&document.content, "1", DoseScope::Document);
    report
}
pub fn read_dose_report(obj: &Object) -> Result<DoseReport, SrError> {
    let (result, err) = read_document_with_options(Some(obj), default_read_options());
    if let Some(e) = err {
        return Err(e);
    }
    let Some(document) = result.document else {
        return Err(SrError::invalid_document(": no document"));
    };
    Ok(dose_report_from_document(
        &document,
        &result.template_metadata,
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::sr::template_metadata::TemplateIdentification;
    use crate::sr::{Measurement, RELATIONSHIP_CONTAINS};
    fn code(value: &str, meaning: &str) -> CodedEntry {
        CodedEntry::new(value, DCM, meaning)
    }
    fn container(concept: CodedEntry, children: Vec<ContentItem>) -> ContentItem {
        ContentItem {
            value_type: value::CONTAINER.into(),
            relationship_type: RELATIONSHIP_CONTAINS.into(),
            concept_name: concept,
            continuity_of_content: "SEPARATE".into(),
            children,
            ..ContentItem::default()
        }
    }
    fn num(concept: CodedEntry, v: f64, unit: &str) -> ContentItem {
        ContentItem {
            value_type: value::NUM.into(),
            relationship_type: RELATIONSHIP_CONTAINS.into(),
            concept_name: concept,
            measurement: Some(Measurement {
                value: v,
                units: CodedEntry::new(unit, UCUM, unit),
            }),
            ..ContentItem::default()
        }
    }
    fn text(concept: CodedEntry, t: &str) -> ContentItem {
        ContentItem {
            value_type: value::TEXT.into(),
            relationship_type: RELATIONSHIP_CONTAINS.into(),
            concept_name: concept,
            text: t.into(),
            ..ContentItem::default()
        }
    }
    fn ct_document() -> Document {
        Document {
            sop_class_uid: XRAY_RADIATION_DOSE_SR_STORAGE.into(),
            sop_instance_uid: "1.2.3.4".into(),
            study_instance_uid: "1.2.3".into(),
            series_instance_uid: "1.2.3.9".into(),
            title: code(TITLE, "X-Ray Radiation Dose Report"),
            content: vec![
                container(
                    code(CT_ACCUMULATED, "CT Accumulated Dose Data"),
                    vec![
                        num(
                            code("113812", "Total Number of Irradiation Events"),
                            2.0,
                            "{events}",
                        ),
                        num(
                            code("113813", "CT Dose Length Product Total"),
                            512.25,
                            "mGy.cm",
                        ),
                    ],
                ),
                container(
                    code(CT_ACQUISITION, "CT Acquisition"),
                    vec![
                        text(code(ACQUISITION_PROTOCOL, "Acquisition Protocol"), "Chest"),
                        num(code("113830", "Mean CTDIvol"), 7.5, "mGy"),
                        num(code("113838", "DLP"), 300.0, "mGy.cm"),
                    ],
                ),
                container(
                    code(CT_ACQUISITION, "CT Acquisition"),
                    vec![
                        num(code("113830", "Mean CTDIvol"), 0.75, "cGy"),
                        num(code("999001", "Vendor figure"), 3.0, "mGy"),
                        num(code("113838", "DLP"), 212.25, "mGy.cm"),
                    ],
                ),
            ],
            ..Document::default()
        }
    }
    fn declared(identifier: &str) -> TemplateValidationMetadata {
        TemplateValidationMetadata {
            template_identifications: vec![TemplateIdentification {
                path: "1".into(),
                mapping_resource: "DCMR".into(),
                identifier: identifier.into(),
                ..TemplateIdentification::default()
            }],
            ..TemplateValidationMetadata::default()
        }
    }
    #[test]
    fn ct_dose_is_read_with_units_scope_and_paths() {
        let report = dose_report_from_document(&ct_document(), &declared("10011"));
        assert_eq!(report.template, DoseTemplate::Ct);
        assert_eq!(report.declared_template, "10011");
        let dlp = report.accumulated("113813").expect("total DLP");
        assert_eq!(dlp.value, 512.25);
        assert_eq!(dlp.units.code_value, "mGy.cm");
        assert_eq!(dlp.path, "1.1.2");
        assert_eq!(report.events.len(), 2);
        assert_eq!(report.events[0].acquisition_protocol, "Chest");
        let first: Vec<_> = report.event_quantities(1).map(|q| q.value).collect();
        assert_eq!(first, vec![7.5, 300.0]);
        let second: Vec<_> = report.event_quantities(2).map(|q| q.value).collect();
        assert_eq!(second, vec![212.25]);
    }
    #[test]
    fn other_units_and_concepts_are_named_not_converted() {
        let report = dose_report_from_document(&ct_document(), &declared("10011"));
        assert_eq!(report.unrecognized.len(), 2);
        let units = &report.unrecognized[0];
        assert_eq!(units.reason, UnrecognizedReason::Units);
        assert_eq!(units.value, Some(0.75));
        assert_eq!(units.units.code_value, "cGy");
        assert_eq!(units.expected_units, "mGy");
        assert_eq!(units.scope, DoseScope::Event(2));
        assert_eq!(units.path, "1.3.1");
        let concept = &report.unrecognized[1];
        assert_eq!(concept.reason, UnrecognizedReason::Concept);
        assert_eq!(concept.expected_units, "");
        assert!(
            report
                .quantities
                .iter()
                .all(|q| q.concept.code_value != "999001")
        );
    }
    #[test]
    fn an_accumulated_concept_is_not_taken_from_an_event() {
        let mut doc = ct_document();
        doc.content[1].children.push(num(
            code("113813", "CT Dose Length Product Total"),
            1.0,
            "mGy.cm",
        ));
        let report = dose_report_from_document(&doc, &declared("10011"));
        assert_eq!(report.accumulated("113813").map(|q| q.value), Some(512.25));
        assert!(
            report
                .unrecognized
                .iter()
                .any(|u| u.path == "1.2.4" && u.reason == UnrecognizedReason::Concept)
        );
    }
    #[test]
    fn another_template_gives_no_quantities() {
        let report = dose_report_from_document(&ct_document(), &declared("10021"));
        assert_eq!(report.template, DoseTemplate::Unknown);
        assert!(report.quantities.is_empty());
        assert_eq!(report.unrecognized.len(), 7);
        assert!(
            report
                .unrecognized
                .iter()
                .all(|u| u.reason == UnrecognizedReason::Template)
        );
        let mut doc = ct_document();
        doc.title = code("126000", "Imaging Measurement Report");
        let report = dose_report_from_document(&doc, &TemplateValidationMetadata::default());
        assert_eq!(report.template, DoseTemplate::Unknown);
        assert!(report.quantities.is_empty());
    }
    #[test]
    fn an_undeclared_template_is_told_by_its_accumulated_container() {
        let report =
            dose_report_from_document(&ct_document(), &TemplateValidationMetadata::default());
        assert_eq!(report.template, DoseTemplate::Ct);
        assert_eq!(report.declared_template, "");
        let projection = Document {
            title: code(TITLE, "X-Ray Radiation Dose Report"),
            content: vec![container(
                code(XRAY_ACCUMULATED, "Accumulated X-Ray Dose Data"),
                vec![
                    num(code("113722", "Dose Area Product Total"), 0.0012, "Gy.m2"),
                    num(code("113730", "Total Fluoro Time"), 95.0, "s"),
                    num(code("113725", "Dose (RP) Total"), 120.0, "mGy"),
                ],
            )],
            ..Document::default()
        };
        let report = dose_report_from_document(&projection, &TemplateValidationMetadata::default());
        assert_eq!(report.template, DoseTemplate::ProjectionXRay);
        assert_eq!(report.accumulated("113722").map(|q| q.value), Some(0.0012));
        assert!(report.accumulated("113725").is_none());
        assert_eq!(report.unrecognized[0].expected_units, "Gy");
    }
    #[test]
    fn a_written_document_reads_back() {
        let dataset = ct_document()
            .dataset_with_template_metadata(&declared("10011"))
            .expect("dataset");
        let report = read_dose_report(&dataset).expect("read");
        assert_eq!(report.template, DoseTemplate::Ct);
        assert_eq!(report.sop_instance_uid, "1.2.3.4");
        assert_eq!(report.quantities.len(), 5);
        assert_eq!(report.unrecognized.len(), 2);
    }
}
