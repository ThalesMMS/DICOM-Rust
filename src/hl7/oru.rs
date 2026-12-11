use super::ack::AckTime;
use super::error::Error;
use super::{
    Field, FieldExt, Message, MessageHeader, MessageType, RepetitionExt, Segment, components,
};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ResultStatus {
    #[default]
    Preliminary,
    Final,
    Corrected,
    Cancelled,
}
impl ResultStatus {
    pub fn order_code(self) -> &'static str {
        match self {
            ResultStatus::Preliminary => "P",
            ResultStatus::Final => "F",
            ResultStatus::Corrected => "C",
            ResultStatus::Cancelled => "X",
        }
    }
    pub fn observation_code(self) -> &'static str {
        match self {
            ResultStatus::Preliminary => "P",
            ResultStatus::Final => "F",
            ResultStatus::Corrected => "C",
            ResultStatus::Cancelled => "D",
        }
    }
    fn from_order_code(code: &str) -> Option<ResultStatus> {
        match code {
            "P" => Some(ResultStatus::Preliminary),
            "F" => Some(ResultStatus::Final),
            "C" => Some(ResultStatus::Corrected),
            "X" => Some(ResultStatus::Cancelled),
            _ => None,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct CodedElement {
    pub identifier: String,
    pub text: String,
    pub system: String,
}
impl CodedElement {
    pub fn new(identifier: &str, text: &str, system: &str) -> CodedElement {
        CodedElement {
            identifier: identifier.into(),
            text: text.into(),
            system: system.into(),
        }
    }
    fn field(&self) -> Field {
        components(&[&self.identifier, &self.text, &self.system])
    }
    fn from_field(field: &[super::Repetition]) -> CodedElement {
        let rep = field.first_rep();
        CodedElement {
            identifier: rep.string(1).to_owned(),
            text: rep.string(2).to_owned(),
            system: rep.string(3).to_owned(),
        }
    }
    fn is_empty(&self) -> bool {
        self.identifier.is_empty() && self.text.is_empty() && self.system.is_empty()
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NumericObservation {
    pub identifier: CodedElement,
    pub sub_id: String,
    pub value: String,
    pub units: CodedElement,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObservationReport {
    pub header: MessageHeader,
    pub patient_id: String,
    pub patient_id_authority: String,
    pub patient_name: Vec<String>,
    pub birth_date: String,
    pub sex: String,
    pub placer_order_number: String,
    pub filler_order_number: String,
    pub accession_number: String,
    pub procedure: CodedElement,
    pub observation_date_time: String,
    pub report_date_time: String,
    pub status: ResultStatus,
    pub interpreter: String,
    pub report_identifier: String,
    pub report_version: String,
    pub replaces_version: String,
    pub study_instance_uid: String,
    pub sr_instance_uid: String,
    pub text: Vec<String>,
    pub numeric: Vec<NumericObservation>,
}
pub const OBX_SR_INSTANCE_UID: &str = "SR Instance UID";
pub const OBX_STUDY_INSTANCE_UID: &str = "Study Instance UID";
pub const OBX_REPORT_IDENTIFIER: &str = "Report Identifier";
pub const OBX_REPORT_VERSION: &str = "Report Version";
pub const OBX_REPLACES_REPORT_VERSION: &str = "Replaces Report Version";
pub const OBX_SR_TEXT: &str = "SR Text";
fn required(name: &str) -> Error {
    Error::text(format!("hl7: observation report requires {name}"))
}
fn obx<'a>(
    message: &'a mut Message,
    set_id: &mut usize,
    value_type: &str,
    identifier: Field,
    status: ResultStatus,
) -> &'a mut Segment {
    *set_id += 1;
    let segment = message.add("OBX");
    segment.set_value(1, &set_id.to_string());
    segment.set_value(2, value_type);
    segment.set_field(3, identifier);
    segment.set_value(11, status.observation_code());
    segment
}
fn named(name: &str) -> Field {
    components(&["", name])
}
pub fn new_observation_report(report: &ObservationReport) -> Result<Message, Error> {
    if report.header.control_id.trim().is_empty() {
        return Err(required("a message control ID"));
    }
    if report.patient_id.trim().is_empty() {
        return Err(required("a patient ID"));
    }
    if report.report_identifier.trim().is_empty() || report.report_version.trim().is_empty() {
        return Err(required("a report identifier and version"));
    }
    if report.study_instance_uid.trim().is_empty() {
        return Err(required("a Study Instance UID"));
    }
    let empty = report.text.iter().all(|t| t.trim().is_empty()) && report.numeric.is_empty();
    if empty && report.status != ResultStatus::Cancelled {
        return Err(required("text or numeric results"));
    }
    if report
        .numeric
        .iter()
        .any(|n| n.value.trim().parse::<f64>().is_err())
    {
        return Err(Error::text(
            "hl7: a numeric observation is not a decimal number",
        ));
    }
    let mut header = report.header.clone();
    header.message_type = MessageType {
        code: "ORU".to_owned(),
        trigger: "R01".to_owned(),
        structure: "ORU_R01".to_owned(),
    };
    if header.version.is_empty() {
        header.version = "2.5".to_owned();
    }
    if header.processing_id.is_empty() {
        header.processing_id = "P".to_owned();
    }
    if header.date_time.is_empty() {
        header.date_time = AckTime::now().format();
    }
    if header.character_set.is_empty() {
        header.character_set = "UNICODE UTF-8".to_owned();
    }
    let mut message = Message::new(&header);
    let pid = message.add("PID");
    pid.set_value(1, "1");
    pid.set_field(
        3,
        components(&[&report.patient_id, "", "", &report.patient_id_authority]),
    );
    let name: Vec<&str> = report.patient_name.iter().map(String::as_str).collect();
    pid.set_field(5, components(&name));
    pid.set_value(7, &report.birth_date);
    pid.set_value(8, &report.sex);
    let obr = message.add("OBR");
    obr.set_value(1, "1");
    obr.set_value(2, &report.placer_order_number);
    obr.set_value(3, &report.filler_order_number);
    obr.set_field(4, report.procedure.field());
    obr.set_value(7, &report.observation_date_time);
    obr.set_value(18, &report.accession_number);
    obr.set_value(22, &report.report_date_time);
    obr.set_value(25, report.status.order_code());
    if !report.interpreter.is_empty() {
        obr.set_field(
            32,
            vec![vec![vec![String::new(), report.interpreter.clone()]]],
        );
    }
    let status = report.status;
    let mut set_id = 0;
    for (name, value_type, value) in [
        (OBX_REPORT_IDENTIFIER, "ST", &report.report_identifier),
        (OBX_REPORT_VERSION, "ST", &report.report_version),
        (OBX_REPLACES_REPORT_VERSION, "ST", &report.replaces_version),
        (OBX_STUDY_INSTANCE_UID, "HD", &report.study_instance_uid),
        (OBX_SR_INSTANCE_UID, "HD", &report.sr_instance_uid),
    ] {
        if value.is_empty() {
            continue;
        }
        let segment = obx(&mut message, &mut set_id, value_type, named(name), status);
        if value_type == "HD" {
            segment.set_field(5, components(&["", value, "ISO"]));
        } else {
            segment.set_value(5, value);
        }
    }
    for line in &report.text {
        obx(&mut message, &mut set_id, "TX", named(OBX_SR_TEXT), status).set_value(5, line);
    }
    for n in &report.numeric {
        let segment = obx(
            &mut message,
            &mut set_id,
            "NM",
            n.identifier.field(),
            status,
        );
        segment.set_value(4, &n.sub_id);
        segment.set_value(5, n.value.trim());
        if !n.units.is_empty() {
            segment.set_field(6, n.units.field());
        }
    }
    Ok(message)
}
pub fn parse_observation_report(message: &Message) -> Result<ObservationReport, Error> {
    let header = message.header();
    if header.message_type.code != "ORU" || header.message_type.trigger != "R01" {
        return Err(Error::text("hl7: not an ORU^R01 message"));
    }
    let (Some(pid), Some(obr)) = (message.segment("PID"), message.segment("OBR")) else {
        return Err(Error::text("hl7: observation report without PID or OBR"));
    };
    let Some(status) = ResultStatus::from_order_code(obr.field(25).string()) else {
        return Err(Error::text("hl7: unknown result status"));
    };
    let name_rep = pid.field(5).first_rep();
    let mut patient_name: Vec<String> = (1..=name_rep.len())
        .map(|n| name_rep.string(n).to_owned())
        .collect();
    while patient_name.last().is_some_and(String::is_empty) {
        patient_name.pop();
    }
    let mut report = ObservationReport {
        header,
        patient_id: pid.value(3, 1, 1).to_owned(),
        patient_id_authority: pid.value(3, 4, 1).to_owned(),
        patient_name,
        birth_date: pid.field(7).string().to_owned(),
        sex: pid.field(8).string().to_owned(),
        placer_order_number: obr.field(2).string().to_owned(),
        filler_order_number: obr.field(3).string().to_owned(),
        accession_number: obr.field(18).string().to_owned(),
        procedure: CodedElement::from_field(obr.field(4)),
        observation_date_time: obr.field(7).string().to_owned(),
        report_date_time: obr.field(22).string().to_owned(),
        status,
        interpreter: obr.value(32, 1, 2).to_owned(),
        ..ObservationReport::default()
    };
    for segment in message.all("OBX") {
        let value_type = segment.field(2).string();
        let name = segment.value(3, 2, 1);
        let unnamed = segment.value(3, 1, 1).is_empty();
        match value_type {
            "HD" if unnamed && name == OBX_STUDY_INSTANCE_UID => {
                report.study_instance_uid = segment.value(5, 2, 1).to_owned();
            }
            "HD" if unnamed && name == OBX_SR_INSTANCE_UID => {
                report.sr_instance_uid = segment.value(5, 2, 1).to_owned();
            }
            "ST" if unnamed && name == OBX_REPORT_IDENTIFIER => {
                report.report_identifier = segment.field(5).string().to_owned();
            }
            "ST" if unnamed && name == OBX_REPORT_VERSION => {
                report.report_version = segment.field(5).string().to_owned();
            }
            "ST" if unnamed && name == OBX_REPLACES_REPORT_VERSION => {
                report.replaces_version = segment.field(5).string().to_owned();
            }
            "TX" => report.text.push(segment.field(5).string().to_owned()),
            "NM" => report.numeric.push(NumericObservation {
                identifier: CodedElement::from_field(segment.field(3)),
                sub_id: segment.field(4).string().to_owned(),
                value: segment.field(5).string().to_owned(),
                units: CodedElement::from_field(segment.field(6)),
            }),
            _ => {}
        }
    }
    Ok(report)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::hl7::{HierarchicDesignator, parse, parse_acknowledgment};
    fn sample() -> ObservationReport {
        ObservationReport {
            header: MessageHeader {
                sending_application: HierarchicDesignator {
                    namespace_id: "VIEWER".into(),
                    ..HierarchicDesignator::default()
                },
                receiving_application: HierarchicDesignator {
                    namespace_id: "RIS".into(),
                    ..HierarchicDesignator::default()
                },
                date_time: "20260102030405".into(),
                control_id: "RPT-ABC-3".into(),
                ..MessageHeader::default()
            },
            patient_id: "PHANTOM-7".into(),
            patient_id_authority: "TESTSITE".into(),
            patient_name: vec!["Phantom".into(), "Ação".into()],
            birth_date: "19700101".into(),
            sex: "O".into(),
            accession_number: "ACC7".into(),
            procedure: CodedElement::new("CTCHEST", "CT chest", "L"),
            observation_date_time: "20260101120000".into(),
            report_date_time: "20260102030000".into(),
            status: ResultStatus::Final,
            interpreter: "reader".into(),
            report_identifier: "2.25.1234".into(),
            report_version: "3".into(),
            study_instance_uid: "1.2.3".into(),
            sr_instance_uid: "2.25.99".into(),
            text: vec![
                "Findings: nodule | 5^6 mm & stable~".into(),
                "Impression: no change.".into(),
            ],
            numeric: vec![NumericObservation {
                identifier: CodedElement::new("410668003", "Length", "SCT"),
                sub_id: "L1".into(),
                value: "12.3456789".into(),
                units: CodedElement::new("mm", "mm", "UCUM"),
            }],
            ..ObservationReport::default()
        }
    }
    #[test]
    fn the_message_reads_back_as_written() {
        let report = sample();
        let message = new_observation_report(&report).expect("message");
        let bytes = message.marshal().expect("bytes");
        let text = String::from_utf8(bytes.clone()).expect("utf-8");
        assert!(
            text.starts_with(
                "MSH|^~\\&|VIEWER||RIS||20260102030405||ORU^R01^ORU_R01|RPT-ABC-3|P|2.5"
            )
        );
        assert!(text.contains("\rOBR|1|||CTCHEST^CT chest^L|||20260101120000"));
        assert!(text.contains("|HD|^Study Instance UID||^1.2.3^ISO||||||F"));
        assert!(text.contains("nodule \\F\\ 5\\S\\6 mm \\T\\ stable\\R\\"));
        let parsed = parse(&bytes).expect("parse");
        let back = parse_observation_report(&parsed).expect("report");
        assert_eq!(back.patient_id, report.patient_id);
        assert_eq!(back.patient_id_authority, "TESTSITE");
        assert_eq!(back.patient_name, report.patient_name);
        assert_eq!(back.status, ResultStatus::Final);
        assert_eq!(back.report_identifier, "2.25.1234");
        assert_eq!(back.report_version, "3");
        assert_eq!(back.study_instance_uid, "1.2.3");
        assert_eq!(back.sr_instance_uid, "2.25.99");
        assert_eq!(back.text, report.text);
        assert_eq!(back.numeric, report.numeric);
        assert_eq!(back.accession_number, "ACC7");
        assert_eq!(back.interpreter, "reader");
        assert_eq!(back.header.control_id, "RPT-ABC-3");
    }
    #[test]
    fn every_observation_carries_the_status() {
        let mut report = sample();
        report.status = ResultStatus::Corrected;
        let message = new_observation_report(&report).expect("message");
        assert_eq!(message.segment("OBR").map(|s| s.value(25, 1, 1)), Some("C"));
        assert!(message.all("OBX").iter().all(|s| s.value(11, 1, 1) == "C"));
        report.status = ResultStatus::Cancelled;
        report.text.clear();
        report.numeric.clear();
        let message = new_observation_report(&report).expect("a withdrawal needs no text");
        assert_eq!(message.segment("OBR").map(|s| s.value(25, 1, 1)), Some("X"));
        assert!(message.all("OBX").iter().all(|s| s.value(11, 1, 1) == "D"));
    }
    #[test]
    fn a_corrected_report_names_the_version_it_replaces() {
        let mut report = sample();
        report.status = ResultStatus::Corrected;
        report.report_version = "4".into();
        report.replaces_version = "3".into();
        let message = new_observation_report(&report).expect("message");
        let bytes = message.marshal().expect("bytes");
        let text = String::from_utf8(bytes.clone()).expect("utf-8");
        assert!(text.contains("|ST|^Replaces Report Version||3||||||C"));
        let back = parse_observation_report(&parse(&bytes).expect("parse")).expect("report");
        assert_eq!(back.report_identifier, "2.25.1234");
        assert_eq!(back.report_version, "4");
        assert_eq!(back.replaces_version, "3");
        let first = new_observation_report(&sample()).expect("message");
        assert!(
            first
                .all("OBX")
                .iter()
                .all(|s| s.value(3, 2, 1) != OBX_REPLACES_REPORT_VERSION)
        );
    }
    #[test]
    fn what_identifies_the_report_is_required() {
        for strip in [
            |r: &mut ObservationReport| r.header.control_id.clear(),
            |r: &mut ObservationReport| r.patient_id.clear(),
            |r: &mut ObservationReport| r.report_identifier.clear(),
            |r: &mut ObservationReport| r.report_version.clear(),
            |r: &mut ObservationReport| r.study_instance_uid.clear(),
            |r: &mut ObservationReport| {
                r.text.clear();
                r.numeric.clear();
            },
            |r: &mut ObservationReport| r.numeric[0].value = "about 12".into(),
        ] {
            let mut report = sample();
            strip(&mut report);
            assert!(new_observation_report(&report).is_err());
        }
    }
    #[test]
    fn an_acknowledgment_names_the_control_id() {
        let message = new_observation_report(&sample()).expect("message");
        let ack = crate::hl7::new_ack(&message, "AA", &crate::hl7::AckOptions::default());
        let parsed = parse_acknowledgment(&ack).expect("ack");
        assert_eq!(parsed.code, "AA");
        assert_eq!(parsed.control_id, "RPT-ABC-3");
    }
    #[test]
    fn another_message_type_is_refused() {
        let mut message = new_observation_report(&sample()).expect("message");
        message.segments[0].set_field(9, components(&["ADT", "A01"]));
        assert!(parse_observation_report(&message).is_err());
    }
}
