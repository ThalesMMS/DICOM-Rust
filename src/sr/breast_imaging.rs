use super::template_catalog::{standard_template_key, standard_templates};
use super::template_registry::{TemplateValidationOptions, new_template_validator};
use super::{
    CodedEntry, ContentItem, Document, Kind, Measurement, RELATIONSHIP_CONTAINS,
    RELATIONSHIP_HAS_CONCEPT_MOD, RELATIONSHIP_HAS_PROPERTIES, SrError, ValidationReport, value,
};
use crate::codes::{self, Code};
use crate::object::Object;
use std::sync::Arc;
pub const BREAST_IMAGING_REPORT_TEMPLATE: &str = "4200";
pub const ENHANCED_SR_STORAGE: &str = "1.2.840.10008.5.1.4.1.1.88.22";
pub const CID_ASSESSMENT: i64 = 6026;
pub const CID_RECOMMENDED_FOLLOW_UP: i64 = 6028;
pub const CID_SIDE: i64 = 6022;
pub const CID_COMPOSITION: i64 = 6000;
pub const CID_ECHOTEXTURE: i64 = 6151;
pub const CID_FINDING: i64 = 6054;
pub const CID_INTERVAL_UNIT: i64 = 6046;
pub const CID_LINEAR: i64 = 7470;
pub const CID_SECTION_TITLE: i64 = 6052;
pub const CID_REPORT_ELEMENT: i64 = 6053;
const TITLE: Code<'static> = Code::new("111400", "DCM", "Breast Imaging Report");
const LANGUAGE: Code<'static> =
    Code::new("121049", "DCM", "Language of Content Item and Descendants");
const NARRATIVE: Code<'static> = Code::new("111412", "DCM", "Narrative Summary");
const SUPPLEMENTARY: Code<'static> = Code::new("111414", "DCM", "Supplementary Data");
const PROCEDURE_REPORTED: Code<'static> = Code::new("121058", "DCM", "Procedure reported");
const LATERALITY: Code<'static> = Code::new("272741003", "SCT", "Laterality");
const COMPOSITION: Code<'static> = Code::new("129715009", "SCT", "Breast composition");
const ECHOTEXTURE: Code<'static> = Code::new("111350", "DCM", "Breast background echo texture");
const FINDINGS: Code<'static> = Code::new("59776-5", "LN", "Findings");
const FINDING: Code<'static> = Code::new("121071", "DCM", "Finding");
const OVERALL: Code<'static> = Code::new("111413", "DCM", "Overall Assessment");
const CATEGORY: Code<'static> = Code::new("111005", "DCM", "Assessment Category");
const FOLLOW_UP: Code<'static> = Code::new("111053", "DCM", "Recommended Follow-up");
const INTERVAL: Code<'static> = Code::new("111055", "DCM", "Recommended Follow-up Interval");
const FOLLOW_UP_DATE: Code<'static> = Code::new("111054", "DCM", "Recommended Follow-up Date");
const MILLIMETRE: Code<'static> = Code::new("mm", "UCUM", "millimeter");
pub const FINDING_PROPERTIES: &[(Code<'static>, i64)] = &[
    (Code::new("111014", "DCM", "Clockface or region"), 6018),
    (Code::new("111048", "DCM", "Quadrant location"), 6020),
    (Code::new("111020", "DCM", "Depth"), 6024),
    (Code::new("111035", "DCM", "Lesion Density"), 6008),
    (Code::new("107644003", "SCT", "Shape"), 6004),
    (Code::new("112233002", "SCT", "Margin"), 6006),
    (Code::new("111009", "DCM", "Calcification Type"), 6010),
    (
        Code::new("111008", "DCM", "Calcification Distribution"),
        6012,
    ),
    (Code::new("111407", "DCM", "Implant finding"), 6072),
    (Code::new("246090004", "SCT", "Associated Finding"), 6056),
    (
        Code::new("129720009", "SCT", "Change since last mammogram"),
        6002,
    ),
    (Code::new("111354", "DCM", "Orientation"), 6152),
    (Code::new("111357", "DCM", "Lesion boundary"), 6153),
    (Code::new("111360", "DCM", "Echo pattern"), 6154),
    (
        Code::new("111366", "DCM", "Posterior acoustic features"),
        6155,
    ),
    (Code::new("111372", "DCM", "Vascularity"), 6157),
    (
        Code::new("111380", "DCM", "Correlation to Other Findings"),
        6158,
    ),
];
const BEFORE_SIZES: usize = 2;
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BreastProcedure {
    pub procedure: CodedEntry,
    pub laterality: CodedEntry,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NarrativeSection {
    pub title: CodedEntry,
    pub element: CodedEntry,
    pub text: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SidedCode {
    pub value: CodedEntry,
    pub laterality: CodedEntry,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recommendation {
    pub follow_up: CodedEntry,
    pub laterality: Option<CodedEntry>,
    pub interval: Option<(i64, CodedEntry)>,
    pub date: String,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BreastAssessment {
    pub category: CodedEntry,
    pub recommendations: Vec<Recommendation>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FindingProperty {
    pub concept: CodedEntry,
    pub value: CodedEntry,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinearSize {
    pub concept: CodedEntry,
    pub millimetres: f64,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BreastFinding {
    pub images: Vec<super::ImageReference>,
    pub finding: CodedEntry,
    pub laterality: Option<CodedEntry>,
    pub assessment: Option<BreastAssessment>,
    pub sizes: Vec<LinearSize>,
    pub properties: Vec<FindingProperty>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FindingSection {
    pub procedure: BreastProcedure,
    pub findings: Vec<BreastFinding>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BreastImagingReport {
    pub language: CodedEntry,
    pub narrative: Vec<NarrativeSection>,
    pub procedures: Vec<BreastProcedure>,
    pub composition: Vec<SidedCode>,
    pub echotexture: Vec<SidedCode>,
    pub finding_sections: Vec<FindingSection>,
    pub overall: Option<BreastAssessment>,
}
fn invalid(message: impl Into<String>) -> SrError {
    SrError::new(Kind::InvalidDocument, &format!(": {}", message.into()))
}
fn entry(c: Code<'_>) -> CodedEntry {
    CodedEntry::new(c.value, c.scheme, c.meaning)
}
fn same(a: &CodedEntry, c: Code<'_>) -> bool {
    a.code_value == c.value && a.coding_scheme_designator == c.scheme
}
pub fn in_context_group(cid: i64, code: &CodedEntry) -> bool {
    let Some(group) = codes::context_group_by_id(cid) else {
        return false;
    };
    let c = Code::new(
        &code.code_value,
        &code.coding_scheme_designator,
        &code.code_meaning,
    );
    group.contains(&c).0
}
fn check_member(cid: i64, code: &CodedEntry, what: &str) -> Result<(), SrError> {
    if code.code_value.trim().is_empty() || code.code_meaning.trim().is_empty() {
        return Err(invalid(format!("{what} has no code")));
    }
    if !in_context_group(cid, code) {
        return Err(invalid(format!(
            "{what} ({}, {}) is not in CID {cid}",
            code.code_value, code.coding_scheme_designator
        )));
    }
    Ok(())
}
fn item(value_type: &str, relationship: &str, concept: Code<'_>) -> ContentItem {
    ContentItem {
        value_type: value_type.into(),
        relationship_type: relationship.into(),
        concept_name: entry(concept),
        ..ContentItem::default()
    }
}
fn code_item(relationship: &str, concept: Code<'_>, value: &CodedEntry) -> ContentItem {
    let mut i = item(value::CODE, relationship, concept);
    i.code = value.clone();
    i
}
fn container(relationship: &str, concept: &CodedEntry, children: Vec<ContentItem>) -> ContentItem {
    ContentItem {
        value_type: value::CONTAINER.into(),
        relationship_type: relationship.into(),
        concept_name: concept.clone(),
        continuity_of_content: "SEPARATE".into(),
        children,
        ..ContentItem::default()
    }
}
fn laterality(code: &CodedEntry, what: &str) -> Result<ContentItem, SrError> {
    check_member(CID_SIDE, code, what)?;
    Ok(code_item(RELATIONSHIP_HAS_CONCEPT_MOD, LATERALITY, code))
}
fn procedure_item(p: &BreastProcedure) -> Result<ContentItem, SrError> {
    if p.procedure.code_value.trim().is_empty() || p.procedure.code_meaning.trim().is_empty() {
        return Err(invalid("a procedure reported has no code"));
    }
    let mut i = code_item(RELATIONSHIP_CONTAINS, PROCEDURE_REPORTED, &p.procedure);
    i.children
        .push(laterality(&p.laterality, "the laterality of a procedure")?);
    Ok(i)
}
fn assessment_items(a: &BreastAssessment, relationship: &str) -> Result<Vec<ContentItem>, SrError> {
    check_member(CID_ASSESSMENT, &a.category, "the assessment category")?;
    let mut out = vec![code_item(relationship, CATEGORY, &a.category)];
    for r in &a.recommendations {
        if r.follow_up.code_value.trim().is_empty() || r.follow_up.code_meaning.trim().is_empty() {
            return Err(invalid("a recommended follow-up has no code"));
        }
        let mut f = code_item(relationship, FOLLOW_UP, &r.follow_up);
        if let Some(side) = &r.laterality {
            f.children
                .push(laterality(side, "the laterality of a recommendation")?);
        }
        if let Some((n, unit)) = &r.interval {
            if *n < 0 {
                return Err(invalid("a follow-up interval is negative"));
            }
            check_member(CID_INTERVAL_UNIT, unit, "the unit of a follow-up interval")?;
            let mut num = item(value::NUM, RELATIONSHIP_HAS_PROPERTIES, INTERVAL);
            num.measurement = Some(Measurement {
                value: *n as f64,
                units: unit.clone(),
            });
            f.children.push(num);
        }
        if !r.date.trim().is_empty() {
            let d = r.date.trim();
            if d.len() != 8 || !d.bytes().all(|b| b.is_ascii_digit()) {
                return Err(invalid("a follow-up date is not YYYYMMDD"));
            }
            let mut date = item(value::DATE, RELATIONSHIP_HAS_PROPERTIES, FOLLOW_UP_DATE);
            date.date = d.to_string();
            f.children.push(date);
        }
        out.push(f);
    }
    Ok(out)
}
fn property_row(concept: &CodedEntry) -> Option<(usize, i64)> {
    FINDING_PROPERTIES
        .iter()
        .position(|(c, _)| same(concept, *c))
        .map(|i| (i, FINDING_PROPERTIES[i].1))
}
const IMPLANT_TYPE: Code<'static> = Code::new("111405", "DCM", "Implant type");
const LOCAL_DESCRIPTORS: [&str; 6] = [
    "BR_ELAST",
    "BR_ENH",
    "BR_DIST",
    "BR_PATTERN",
    "BR_EARLY",
    "BR_LATE",
];
fn local_descriptor(c: &CodedEntry) -> bool {
    c.coding_scheme_designator == "99ISIX" && LOCAL_DESCRIPTORS.contains(&c.code_value.as_str())
}
fn finding_item(f: &BreastFinding) -> Result<ContentItem, SrError> {
    if !(f.finding.coding_scheme_designator == "99ISIX"
        && !f.finding.code_meaning.trim().is_empty()
        && matches!(
            f.finding.code_value.as_str(),
            "focus" | "mr_mass" | "nme" | "non_enhancing" | "fat_containing"
        ))
    {
        check_member(CID_FINDING, &f.finding, "a finding")?;
    }
    let mut i = code_item(RELATIONSHIP_CONTAINS, FINDING, &f.finding);
    let implant = same(&f.finding, Code::new("40388003", "SCT", "Implant"));
    for p in &f.properties {
        if same(&p.concept, IMPLANT_TYPE) {
            if !implant {
                return Err(invalid("implant type requires an implant finding"));
            }
            check_member(6059, &p.value, "implant type")?;
            i.children.push(code_item(
                RELATIONSHIP_HAS_CONCEPT_MOD,
                IMPLANT_TYPE,
                &p.value,
            ));
        }
    }
    if let Some(side) = &f.laterality {
        i.children
            .push(laterality(side, "the laterality of a finding")?);
    }
    if let Some(a) = &f.assessment {
        i.children
            .extend(assessment_items(a, RELATIONSHIP_HAS_PROPERTIES)?);
    }
    let mut rows = Vec::new();
    for p in &f.properties {
        if same(&p.concept, IMPLANT_TYPE) {
            continue;
        }
        if local_descriptor(&p.concept) {
            if p.value.coding_scheme_designator != "99ISIX"
                || p.value.code_value.is_empty()
                || p.value.code_value.len() > 16
                || p.value.code_meaning.trim().is_empty()
            {
                return Err(invalid("invalid local breast descriptor"));
            }
            rows.push((
                FINDING_PROPERTIES.len(),
                ContentItem {
                    relationship_type: RELATIONSHIP_HAS_PROPERTIES.into(),
                    value_type: value::CODE.into(),
                    concept_name: p.concept.clone(),
                    code: p.value.clone(),
                    ..Default::default()
                },
            ));
            continue;
        }
        let Some((row, cid)) = property_row(&p.concept) else {
            return Err(invalid(format!(
                "({}, {}) is not a property of a finding",
                p.concept.code_value, p.concept.coding_scheme_designator
            )));
        };
        if cid == 6072 && !implant {
            return Err(invalid("implant property requires an implant finding"));
        }
        check_member(cid, &p.value, &p.concept.code_meaning)?;
        let concept = FINDING_PROPERTIES[row].0;
        rows.push((
            row,
            code_item(RELATIONSHIP_HAS_PROPERTIES, concept, &p.value),
        ));
    }
    rows.sort_by_key(|(row, _)| *row);
    let mut sizes = Vec::new();
    for s in &f.sizes {
        check_member(CID_LINEAR, &s.concept, "a linear size")?;
        if !s.millimetres.is_finite() || s.millimetres <= 0.0 {
            return Err(invalid("a linear size is not a positive number"));
        }
        let mut num = ContentItem {
            value_type: value::NUM.into(),
            relationship_type: RELATIONSHIP_HAS_PROPERTIES.into(),
            concept_name: s.concept.clone(),
            ..ContentItem::default()
        };
        num.measurement = Some(Measurement {
            value: s.millimetres,
            units: entry(MILLIMETRE),
        });
        sizes.push(num);
    }
    let split = rows.partition_point(|(row, _)| *row < BEFORE_SIZES);
    let mut rest = rows.split_off(split);
    i.children.extend(rows.into_iter().map(|(_, c)| c));
    i.children.extend(sizes);
    i.children.extend(rest.drain(..).map(|(_, c)| c));
    for image in &f.images {
        i.children.push(ContentItem {
            value_type: value::IMAGE.into(),
            relationship_type: super::RELATIONSHIP_INFERRED_FROM.into(),
            concept_name: CodedEntry::new("121200", "DCM", "Illustration of ROI"),
            image: image.clone(),
            ..Default::default()
        });
    }
    Ok(i)
}
impl BreastImagingReport {
    pub fn content(&self) -> Result<Vec<ContentItem>, SrError> {
        if self.language.code_value.trim().is_empty() || self.language.code_meaning.is_empty() {
            return Err(invalid("the language of the content has no code"));
        }
        if self.narrative.is_empty() {
            return Err(invalid("the narrative summary has no section"));
        }
        let mut out = vec![code_item(
            RELATIONSHIP_HAS_CONCEPT_MOD,
            LANGUAGE,
            &self.language,
        )];
        let mut sections = Vec::new();
        for s in &self.narrative {
            check_member(CID_SECTION_TITLE, &s.title, "a narrative section title")?;
            check_member(CID_REPORT_ELEMENT, &s.element, "a narrative element")?;
            if s.text.trim().is_empty() {
                return Err(invalid("a narrative section has no text"));
            }
            let mut text = ContentItem {
                value_type: value::TEXT.into(),
                relationship_type: RELATIONSHIP_CONTAINS.into(),
                concept_name: s.element.clone(),
                ..ContentItem::default()
            };
            text.text = s.text.clone();
            sections.push(container(RELATIONSHIP_CONTAINS, &s.title, vec![text]));
        }
        out.push(container(
            RELATIONSHIP_CONTAINS,
            &entry(NARRATIVE),
            sections,
        ));
        let supplementary = !self.procedures.is_empty()
            || !self.composition.is_empty()
            || !self.finding_sections.is_empty()
            || self.overall.is_some();
        if supplementary {
            if self.procedures.is_empty() {
                return Err(invalid("supplementary data need a procedure reported"));
            }
            let mut children = Vec::new();
            for p in &self.procedures {
                children.push(procedure_item(p)?);
            }
            if !self.composition.is_empty() {
                let mut c = Vec::new();
                for v in &self.composition {
                    check_member(CID_COMPOSITION, &v.value, "a breast composition")?;
                    let mut i = code_item(RELATIONSHIP_CONTAINS, COMPOSITION, &v.value);
                    i.children.push(laterality(
                        &v.laterality,
                        "the laterality of a composition",
                    )?);
                    c.push(i);
                }
                if self.echotexture.len() > 2 {
                    return Err(invalid("more than two background echotextures"));
                }
                for v in &self.echotexture {
                    check_member(CID_ECHOTEXTURE, &v.value, "a background echotexture")?;
                    let mut i = code_item(RELATIONSHIP_CONTAINS, ECHOTEXTURE, &v.value);
                    i.children.push(laterality(
                        &v.laterality,
                        "the laterality of an echotexture",
                    )?);
                    c.push(i);
                }
                children.push(container(RELATIONSHIP_CONTAINS, &entry(COMPOSITION), c));
            } else if !self.echotexture.is_empty() {
                return Err(invalid(
                    "a background echotexture is written only beside a breast composition",
                ));
            }
            for s in &self.finding_sections {
                if s.findings.is_empty() {
                    return Err(invalid("a finding section has no finding"));
                }
                let mut c = vec![procedure_item(&s.procedure)?];
                for f in &s.findings {
                    c.push(finding_item(f)?);
                }
                children.push(container(RELATIONSHIP_CONTAINS, &entry(FINDINGS), c));
            }
            if let Some(a) = &self.overall {
                children.push(container(
                    RELATIONSHIP_CONTAINS,
                    &entry(OVERALL),
                    assessment_items(a, RELATIONSHIP_CONTAINS)?,
                ));
            }
            out.push(container(
                RELATIONSHIP_CONTAINS,
                &entry(SUPPLEMENTARY),
                children,
            ));
        }
        Ok(out)
    }
    pub fn document(&self) -> Result<Document, SrError> {
        Ok(Document {
            sop_class_uid: ENHANCED_SR_STORAGE.into(),
            modality: "SR".into(),
            title: entry(TITLE),
            continuity_of_content: "SEPARATE".into(),
            content: self.content()?,
            ..Document::default()
        })
    }
}
pub fn breast_imaging_dataset(doc: &Document) -> Result<Object, SrError> {
    let mut dataset = doc.dataset()?;
    dataset.put(super::measurement_report::template_sequence(
        BREAST_IMAGING_REPORT_TEMPLATE,
    ));
    Ok(dataset)
}
pub fn validate_breast_imaging_report(doc: &Document) -> Result<ValidationReport, SrError> {
    use super::template_metadata::CodeKey;
    use super::template_registry::{
        TemplateRow, new_template_registry, reference_mode, requirement,
    };
    let (mut templates, groups) = standard_templates(&[4200])?;
    let section = templates
        .iter_mut()
        .find(|t| t.key.identifier == "4206" && t.extensible)
        .ok_or_else(|| invalid("missing extensible TID 4206"))?;
    let finding = section
        .rows
        .iter_mut()
        .flat_map(|r| &mut r.children)
        .find(|r| r.rule_id == "TID4206:4")
        .ok_or_else(|| invalid("missing breast finding row"))?;
    let pos = finding
        .children
        .iter()
        .position(|r| r.rule_id == "TID4206:30")
        .unwrap_or(finding.children.len());
    finding.children.insert(
        pos,
        TemplateRow {
            rule_id: "ISIX:BreastDescriptor".into(),
            relationship_types: vec![RELATIONSHIP_HAS_PROPERTIES.into()],
            value_types: vec![value::CODE.into()],
            reference_mode: reference_mode::BY_VALUE,
            requirement: requirement::OPTIONAL,
            concept_names: LOCAL_DESCRIPTORS
                .iter()
                .map(|name| CodeKey {
                    code_value: (*name).into(),
                    coding_scheme_designator: "99ISIX".into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        },
    );
    let registry = new_template_registry(&templates, &groups)?;
    let validator = new_template_validator(
        Some(Arc::new(registry)),
        TemplateValidationOptions::default(),
    )?;
    let key =
        standard_template_key(4200).ok_or_else(|| invalid("TID 4200 is not in the catalog"))?;
    let (report, err) = validator.validate(Some(doc), &key);
    match err {
        Some(e) if report.findings.is_empty() => Err(e),
        _ => Ok(report),
    }
}
fn child<'a>(i: &'a ContentItem, concept: Code<'_>) -> Option<&'a ContentItem> {
    i.children.iter().find(|c| same(&c.concept_name, concept))
}
fn read_procedure(i: &ContentItem) -> BreastProcedure {
    BreastProcedure {
        procedure: i.code.clone(),
        laterality: child(i, LATERALITY)
            .map(|l| l.code.clone())
            .unwrap_or_default(),
    }
}
fn read_assessment(items: &[ContentItem]) -> Option<BreastAssessment> {
    let category = items.iter().find(|c| same(&c.concept_name, CATEGORY))?;
    let mut a = BreastAssessment {
        category: category.code.clone(),
        recommendations: Vec::new(),
    };
    for f in items.iter().filter(|c| same(&c.concept_name, FOLLOW_UP)) {
        a.recommendations.push(Recommendation {
            follow_up: f.code.clone(),
            laterality: child(f, LATERALITY).map(|l| l.code.clone()),
            interval: child(f, INTERVAL).and_then(|n| {
                n.measurement
                    .as_ref()
                    .map(|m| (m.value.round() as i64, m.units.clone()))
            }),
            date: child(f, FOLLOW_UP_DATE)
                .map(|d| d.date.clone())
                .unwrap_or_default(),
        });
    }
    Some(a)
}
fn read_finding(i: &ContentItem) -> BreastFinding {
    let mut f = BreastFinding {
        finding: i.code.clone(),
        laterality: child(i, LATERALITY).map(|l| l.code.clone()),
        assessment: read_assessment(&i.children),
        ..BreastFinding::default()
    };
    for c in &i.children {
        if c.value_type == value::IMAGE && c.relationship_type == super::RELATIONSHIP_INFERRED_FROM
        {
            f.images.push(c.image.clone());
        } else if c.value_type == value::NUM && in_context_group(CID_LINEAR, &c.concept_name) {
            if let Some(m) = &c.measurement {
                f.sizes.push(LinearSize {
                    concept: c.concept_name.clone(),
                    millimetres: m.value,
                });
            }
        } else if c.value_type == value::CODE
            && (property_row(&c.concept_name).is_some()
                || same(&c.concept_name, IMPLANT_TYPE)
                || local_descriptor(&c.concept_name))
        {
            f.properties.push(FindingProperty {
                concept: c.concept_name.clone(),
                value: c.code.clone(),
            });
        }
    }
    f
}
pub fn read_breast_imaging_report(doc: &Document) -> Result<BreastImagingReport, SrError> {
    if !same(&doc.title, TITLE) {
        return Err(invalid("the document is not a Breast Imaging Report"));
    }
    let mut r = BreastImagingReport::default();
    for top in &doc.content {
        if same(&top.concept_name, LANGUAGE) {
            r.language = top.code.clone();
        } else if same(&top.concept_name, NARRATIVE) {
            for s in &top.children {
                if let Some(t) = s.children.iter().find(|t| t.value_type == value::TEXT) {
                    r.narrative.push(NarrativeSection {
                        title: s.concept_name.clone(),
                        element: t.concept_name.clone(),
                        text: t.text.clone(),
                    });
                }
            }
        } else if same(&top.concept_name, SUPPLEMENTARY) {
            for c in &top.children {
                if same(&c.concept_name, PROCEDURE_REPORTED) {
                    r.procedures.push(read_procedure(c));
                } else if same(&c.concept_name, COMPOSITION) && c.value_type == value::CONTAINER {
                    for v in &c.children {
                        let sided = SidedCode {
                            value: v.code.clone(),
                            laterality: child(v, LATERALITY)
                                .map(|l| l.code.clone())
                                .unwrap_or_default(),
                        };
                        if same(&v.concept_name, COMPOSITION) {
                            r.composition.push(sided);
                        } else if same(&v.concept_name, ECHOTEXTURE) {
                            r.echotexture.push(sided);
                        }
                    }
                } else if same(&c.concept_name, FINDINGS) {
                    let mut s = FindingSection::default();
                    for f in &c.children {
                        if same(&f.concept_name, PROCEDURE_REPORTED) {
                            s.procedure = read_procedure(f);
                        } else if same(&f.concept_name, FINDING) {
                            s.findings.push(read_finding(f));
                        }
                    }
                    r.finding_sections.push(s);
                } else if same(&c.concept_name, OVERALL) {
                    r.overall = read_assessment(&c.children);
                }
            }
        }
    }
    Ok(r)
}
#[cfg(test)]
#[path = "breast_imaging_tests.rs"]
mod tests;
