use super::Error;
use super::imaging_study::{
    Coding, Fields, Identifier, Members, Reference, decode_coding, decode_identifier, decode_list,
    decode_reference, decode_string, decode_struct, field, object_members,
};
use super::search_page::check_json;
use super::valid_resource_id;
use crate::dicomjson::jsonwire::{self, JVal};
use crate::dicomjson::sizedparse::{base64_decode, base64_encode};
use crate::net::ul::Ctx;
pub const DIAGNOSTIC_REPORT_TYPE: &str = "DiagnosticReport";
pub const OBSERVATION_TYPE: &str = "Observation";
pub const URI_SYSTEM: &str = "urn:ietf:rfc:3986";
pub const DICOM_UID_SYSTEM: &str = "urn:dicom:uid";
pub const UCUM_SYSTEM: &str = "http://unitsofmeasure.org";
pub const LOINC_SYSTEM: &str = "http://loinc.org";
pub const SERVICE_SECTION_SYSTEM: &str = "http://terminology.hl7.org/CodeSystem/v2-0074";
const XHTML_NS: &str = "http://www.w3.org/1999/xhtml";
const MAX_RESOURCE_BYTES: usize = 64 << 20;
pub const REPORT_STATUSES: [&str; 10] = [
    "registered",
    "partial",
    "preliminary",
    "final",
    "amended",
    "corrected",
    "appended",
    "cancelled",
    "entered-in-error",
    "unknown",
];
pub const OBSERVATION_STATUSES: [&str; 8] = [
    "registered",
    "preliminary",
    "final",
    "amended",
    "corrected",
    "cancelled",
    "entered-in-error",
    "unknown",
];
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodeableConcept {
    pub coding: Vec<Coding>,
    pub text: String,
}
impl CodeableConcept {
    pub fn coded(system: &str, code: &str, display: &str) -> CodeableConcept {
        CodeableConcept {
            coding: vec![Coding {
                system: system.into(),
                code: code.into(),
                display: display.into(),
            }],
            text: display.into(),
        }
    }
    pub fn text(text: &str) -> CodeableConcept {
        CodeableConcept {
            coding: Vec::new(),
            text: text.into(),
        }
    }
    fn is_empty(&self) -> bool {
        self.coding.is_empty() && self.text.is_empty()
    }
    fn to_jval(&self) -> JVal {
        let mut f = Fields::default();
        f.list("coding", &self.coding, Coding::to_jval);
        f.text("text", &self.text);
        JVal::Obj(f.0)
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Quantity {
    pub value: f64,
    pub unit: String,
    pub system: String,
    pub code: String,
}
impl Quantity {
    fn to_jval(&self) -> JVal {
        let mut f = Fields::default();
        f.always("value", JVal::F64(self.value));
        f.text("unit", &self.unit);
        f.text("system", &self.system);
        f.text("code", &self.code);
        JVal::Obj(f.0)
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Observation {
    pub id: String,
    pub status: String,
    pub code: CodeableConcept,
    pub value_quantity: Option<Quantity>,
    pub method: CodeableConcept,
    pub note: Vec<String>,
}
impl Observation {
    fn to_jval(&self) -> JVal {
        let mut f = Fields::default();
        f.always("resourceType", JVal::Str(OBSERVATION_TYPE.into()));
        f.text("id", &self.id);
        f.always("status", JVal::Str(self.status.clone()));
        f.always("code", self.code.to_jval());
        if let Some(q) = &self.value_quantity {
            f.always("valueQuantity", q.to_jval());
        }
        if !self.method.is_empty() {
            f.always("method", self.method.to_jval());
        }
        f.list("note", &self.note, |n| {
            JVal::Obj(vec![("text".into(), JVal::Str(n.clone()))])
        });
        JVal::Obj(f.0)
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Attachment {
    pub content_type: String,
    pub language: String,
    pub data: Vec<u8>,
    pub title: String,
    pub creation: String,
}
impl Attachment {
    fn to_jval(&self) -> JVal {
        let mut f = Fields::default();
        f.text("contentType", &self.content_type);
        f.text("language", &self.language);
        f.always("data", JVal::Str(base64_encode(&self.data)));
        f.always("size", JVal::I64(self.data.len() as i64));
        f.text("title", &self.title);
        f.text("creation", &self.creation);
        JVal::Obj(f.0)
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiagnosticReport {
    pub id: String,
    pub identifiers: Vec<Identifier>,
    pub status: String,
    pub category: Vec<CodeableConcept>,
    pub code: CodeableConcept,
    pub subject: Reference,
    pub effective: String,
    pub issued: String,
    pub results_interpreter: Vec<Reference>,
    pub imaging_study: Vec<Reference>,
    pub results: Vec<Reference>,
    pub contained: Vec<Observation>,
    pub conclusion: String,
    pub presented_form: Vec<Attachment>,
    pub narrative: Vec<String>,
}
pub fn report_identifiers(report_uri: &str, version: &str) -> [Identifier; 2] {
    [
        Identifier {
            system: URI_SYSTEM.into(),
            value: report_uri.into(),
        },
        Identifier {
            system: report_uri.into(),
            value: version.into(),
        },
    ]
}
pub fn imaging_study_reference(study_uid: &str) -> Reference {
    Reference {
        reference: String::new(),
        identifier: Some(Identifier {
            system: DICOM_UID_SYSTEM.into(),
            value: format!("urn:oid:{study_uid}"),
        }),
        display: String::new(),
    }
}
fn escape_xml(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if (c as u32) < 0x20 && c != '\t' => out.push(' '),
            c => out.push(c),
        }
    }
}
fn unescape_xml(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}
fn narrative_div(paragraphs: &[String]) -> String {
    let mut out = format!("<div xmlns=\"{XHTML_NS}\">");
    for p in paragraphs {
        out.push_str("<p>");
        escape_xml(&mut out, p);
        out.push_str("</p>");
    }
    out.push_str("</div>");
    out
}
fn narrative_paragraphs(div: &str) -> Vec<String> {
    if div.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut rest = div;
    let mut ours = true;
    while let Some(start) = rest.find("<p>") {
        let after = &rest[start + 3..];
        let Some(end) = after.find("</p>") else {
            ours = false;
            break;
        };
        let inner = &after[..end];
        if inner.contains('<') {
            ours = false;
            break;
        }
        out.push(unescape_xml(inner));
        rest = &after[end + 4..];
    }
    if ours && !out.is_empty() {
        return out;
    }
    let mut text = String::new();
    let mut in_tag = false;
    for c in div.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => text.push(c),
            _ => {}
        }
    }
    vec![unescape_xml(text.trim())]
}
impl DiagnosticReport {
    pub fn report_uri(&self) -> &str {
        self.identifiers
            .iter()
            .find(|i| i.system == URI_SYSTEM)
            .map_or("", |i| i.value.as_str())
    }
    pub fn report_version(&self) -> &str {
        let uri = self.report_uri();
        if uri.is_empty() {
            return "";
        }
        self.identifiers
            .iter()
            .find(|i| i.system == uri)
            .map_or("", |i| i.value.as_str())
    }
    pub fn study_uids(&self) -> Vec<String> {
        self.imaging_study
            .iter()
            .filter_map(|r| r.identifier.as_ref())
            .filter(|i| i.system == DICOM_UID_SYSTEM)
            .filter_map(|i| i.value.strip_prefix("urn:oid:"))
            .map(str::to_string)
            .collect()
    }
    pub fn form(&self, media_type: &str) -> Option<&Attachment> {
        self.presented_form.iter().find(|a| {
            a.content_type
                .split(';')
                .next()
                .is_some_and(|m| m.trim().eq_ignore_ascii_case(media_type))
        })
    }
    pub fn validate(&self) -> Result<(), Error> {
        let bad = Err(Error::Resource);
        if (!self.id.is_empty() && !valid_resource_id(&self.id))
            || !REPORT_STATUSES.contains(&self.status.as_str())
            || self.code.is_empty()
            || (self.subject.reference.is_empty()
                && self.subject.identifier.is_none()
                && self.subject.display.is_empty())
        {
            return bad;
        }
        for (i, o) in self.contained.iter().enumerate() {
            if !valid_resource_id(&o.id)
                || self.contained[..i].iter().any(|p| p.id == o.id)
                || !OBSERVATION_STATUSES.contains(&o.status.as_str())
                || o.code.is_empty()
                || o.value_quantity
                    .as_ref()
                    .is_some_and(|q| !q.value.is_finite())
            {
                return bad;
            }
        }
        for r in &self.results {
            if let Some(local) = r.reference.strip_prefix('#')
                && !self.contained.iter().any(|o| o.id == local)
            {
                return bad;
            }
            if r.reference.is_empty() && r.identifier.is_none() {
                return bad;
            }
        }
        Ok(())
    }
    pub fn to_json(&self) -> String {
        let mut f = Fields::default();
        f.always("resourceType", JVal::Str(DIAGNOSTIC_REPORT_TYPE.into()));
        f.text("id", &self.id);
        if !self.narrative.is_empty() {
            f.always(
                "text",
                JVal::Obj(vec![
                    ("status".into(), JVal::Str("generated".into())),
                    ("div".into(), JVal::Str(narrative_div(&self.narrative))),
                ]),
            );
        }
        f.list("contained", &self.contained, Observation::to_jval);
        f.list("identifier", &self.identifiers, Identifier::to_jval);
        f.always("status", JVal::Str(self.status.clone()));
        f.list("category", &self.category, CodeableConcept::to_jval);
        f.always("code", self.code.to_jval());
        f.always("subject", self.subject.to_jval());
        f.text("effectiveDateTime", &self.effective);
        f.text("issued", &self.issued);
        f.list(
            "resultsInterpreter",
            &self.results_interpreter,
            Reference::to_jval,
        );
        f.list("imagingStudy", &self.imaging_study, Reference::to_jval);
        f.list("result", &self.results, Reference::to_jval);
        f.text("conclusion", &self.conclusion);
        f.list("presentedForm", &self.presented_form, Attachment::to_jval);
        let mut out = String::new();
        jsonwire::write_compact(&JVal::Obj(f.0), &mut out);
        out
    }
}
fn decode_concept(m: &Members) -> Result<CodeableConcept, ()> {
    Ok(CodeableConcept {
        coding: decode_list(field(m, "coding"), decode_coding)?,
        text: decode_string(m, "text")?,
    })
}
fn decode_number(m: &Members, name: &str) -> Result<f64, ()> {
    let Some(raw) = field(m, name) else {
        return Err(());
    };
    match raw.first() {
        Some(b'-' | b'0'..=b'9') => std::str::from_utf8(raw)
            .ok()
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .ok_or(()),
        _ => Err(()),
    }
}
fn decode_quantity(m: &Members) -> Result<Quantity, ()> {
    Ok(Quantity {
        value: decode_number(m, "value")?,
        unit: decode_string(m, "unit")?,
        system: decode_string(m, "system")?,
        code: decode_string(m, "code")?,
    })
}
#[derive(Default)]
struct Note(String);
fn decode_note(m: &Members) -> Result<Note, ()> {
    decode_string(m, "text").map(Note)
}
fn decode_observation(m: &Members) -> Result<Observation, ()> {
    if decode_string(m, "resourceType")? != OBSERVATION_TYPE {
        return Err(());
    }
    let value_quantity = match field(m, "valueQuantity")
        .map(object_members)
        .transpose()?
        .flatten()
    {
        Some(q) => Some(decode_quantity(&q)?),
        None => None,
    };
    Ok(Observation {
        id: decode_string(m, "id")?,
        status: decode_string(m, "status")?,
        code: decode_struct(field(m, "code"), decode_concept)?,
        value_quantity,
        method: decode_struct(field(m, "method"), decode_concept)?,
        note: decode_list(field(m, "note"), decode_note)?
            .into_iter()
            .map(|n| n.0)
            .collect(),
    })
}
fn decode_attachment(m: &Members) -> Result<Attachment, ()> {
    let data = decode_string(m, "data")?;
    let data = base64_decode(data.as_bytes(), false).map_err(|_| ())?;
    if let Some(raw) = field(m, "size")
        && raw.first() != Some(&b'n')
    {
        let size: usize = std::str::from_utf8(raw)
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or(())?;
        if size != data.len() {
            return Err(());
        }
    }
    Ok(Attachment {
        content_type: decode_string(m, "contentType")?,
        language: decode_string(m, "language")?,
        data,
        title: decode_string(m, "title")?,
        creation: decode_string(m, "creation")?,
    })
}
#[derive(Default)]
struct Narrative(String);
fn decode_narrative(m: &Members) -> Result<Narrative, ()> {
    decode_string(m, "div").map(Narrative)
}
fn decode_contained(m: &Members) -> Result<Observation, ()> {
    decode_observation(m)
}
fn decode_report(m: &Members) -> Result<DiagnosticReport, ()> {
    if decode_string(m, "resourceType")? != DIAGNOSTIC_REPORT_TYPE {
        return Err(());
    }
    Ok(DiagnosticReport {
        id: decode_string(m, "id")?,
        identifiers: decode_list(field(m, "identifier"), decode_identifier)?,
        status: decode_string(m, "status")?,
        category: decode_list(field(m, "category"), decode_concept)?,
        code: decode_struct(field(m, "code"), decode_concept)?,
        subject: decode_struct(field(m, "subject"), decode_reference)?,
        effective: decode_string(m, "effectiveDateTime")?,
        issued: decode_string(m, "issued")?,
        results_interpreter: decode_list(field(m, "resultsInterpreter"), decode_reference)?,
        imaging_study: decode_list(field(m, "imagingStudy"), decode_reference)?,
        results: decode_list(field(m, "result"), decode_reference)?,
        contained: decode_list(field(m, "contained"), decode_contained)?,
        conclusion: decode_string(m, "conclusion")?,
        presented_form: decode_list(field(m, "presentedForm"), decode_attachment)?,
        narrative: narrative_paragraphs(&decode_struct(field(m, "text"), decode_narrative)?.0),
    })
}
pub fn parse_diagnostic_report(ctx: &Ctx, raw: &[u8]) -> Result<DiagnosticReport, Error> {
    if raw.len() > MAX_RESOURCE_BYTES {
        return Err(Error::Limit);
    }
    check_json(ctx, raw)?;
    let members = match object_members(raw) {
        Ok(Some(m)) => m,
        _ => return Err(Error::Resource),
    };
    let report = decode_report(&members).map_err(|()| Error::Resource)?;
    report.validate()?;
    Ok(report)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> DiagnosticReport {
        DiagnosticReport {
            id: "r1".into(),
            identifiers: report_identifiers("urn:oid:2.25.1", "2+a1").to_vec(),
            status: "appended".into(),
            category: vec![CodeableConcept::coded(
                SERVICE_SECTION_SYSTEM,
                "RAD",
                "Radiology",
            )],
            code: CodeableConcept::coded(LOINC_SYSTEM, "18748-4", "Diagnostic imaging study"),
            subject: Reference {
                identifier: Some(Identifier {
                    system: "urn:oid:1.2.3".into(),
                    value: "P1".into(),
                }),
                display: "Phantom^One".into(),
                ..Reference::default()
            },
            effective: "2026-01-02T10:15:00Z".into(),
            issued: "2026-01-02T12:00:00Z".into(),
            imaging_study: vec![imaging_study_reference("1.2.3.4")],
            results: vec![Reference {
                reference: "#n1".into(),
                ..Reference::default()
            }],
            contained: vec![Observation {
                id: "n1".into(),
                status: "final".into(),
                code: CodeableConcept::text("Long axis"),
                value_quantity: Some(Quantity {
                    value: 12.3456789,
                    unit: "mm".into(),
                    system: UCUM_SYSTEM.into(),
                    code: "mm".into(),
                }),
                method: CodeableConcept::text("ROI length"),
                note: vec!["derived".into()],
            }],
            conclusion: String::new(),
            presented_form: vec![Attachment {
                content_type: "text/plain; charset=utf-8".into(),
                data: "a < b & c\nline".as_bytes().to_vec(),
                ..Attachment::default()
            }],
            narrative: vec!["a < b & \"c\"".into(), "second".into()],
            ..DiagnosticReport::default()
        }
    }
    #[test]
    fn a_report_reads_back_as_written() {
        let r = sample();
        r.validate().unwrap();
        let json = r.to_json();
        assert!(json.contains("\"value\":12.3456789"), "{json}");
        let back = parse_diagnostic_report(&Ctx::background(), json.as_bytes()).unwrap();
        assert_eq!(back, r);
        assert_eq!(back.report_uri(), "urn:oid:2.25.1");
        assert_eq!(back.report_version(), "2+a1");
        assert_eq!(back.study_uids(), ["1.2.3.4"]);
        assert_eq!(
            back.form("text/plain").map(|a| a.data.as_slice()),
            Some("a < b & c\nline".as_bytes())
        );
    }
    #[test]
    fn a_report_that_does_not_stand_alone_is_refused() {
        let mut r = sample();
        r.results.push(Reference {
            reference: "#missing".into(),
            ..Reference::default()
        });
        assert_eq!(r.validate(), Err(Error::Resource));
        let mut r = sample();
        r.status = "done".into();
        assert_eq!(r.validate(), Err(Error::Resource));
        let mut r = sample();
        r.contained.push(r.contained[0].clone());
        assert_eq!(r.validate(), Err(Error::Resource));
        let json = sample().to_json().replace("\"size\":14", "\"size\":15");
        assert_eq!(
            parse_diagnostic_report(&Ctx::background(), json.as_bytes()),
            Err(Error::Resource)
        );
        let json = sample()
            .to_json()
            .replacen("DiagnosticReport", "Composition", 1);
        assert_eq!(
            parse_diagnostic_report(&Ctx::background(), json.as_bytes()),
            Err(Error::Resource)
        );
    }
    #[test]
    fn foreign_narrative_is_kept_as_text() {
        assert_eq!(
            narrative_paragraphs("<div><b>x</b> &amp; y</div>"),
            ["x & y"]
        );
        assert!(narrative_paragraphs("").is_empty());
    }
}
