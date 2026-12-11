use super::ack::{
    ERROR_CODE_REQUIRED_FIELD_MISSING, ERROR_CODE_SEGMENT_SEQUENCE,
    ERROR_CODE_TABLE_VALUE_NOT_FOUND, ERROR_CODE_UNSUPPORTED_EVENT_CODE,
    ERROR_CODE_UNSUPPORTED_MESSAGE_TYPE,
};
use super::adt::{Patient, Visit, patient_from, visit_from};
use super::error::{ApplicationError, Error, ErrorLocation};
use super::oru::CodedElement;
use super::{
    Component, ComponentExt, FieldExt, HierarchicDesignator, Message, MessageHeader, NULL,
    RepetitionExt, Segment,
};
pub const ORDER_CONTROL_NEW: &str = "NW";
pub const ORDER_CONTROL_CHANGE: &str = "XO";
pub const ORDER_CONTROL_CANCEL: &str = "CA";
pub const ORDER_CONTROL_CANCELLED: &str = "OC";
pub const ORDER_CONTROL_DISCONTINUE: &str = "DC";
pub const ORDER_CONTROL_STATUS_CHANGED: &str = "SC";
pub const ORDER_CONTROLS: [&str; 6] = [
    ORDER_CONTROL_NEW,
    ORDER_CONTROL_CHANGE,
    ORDER_CONTROL_CANCEL,
    ORDER_CONTROL_CANCELLED,
    ORDER_CONTROL_DISCONTINUE,
    ORDER_CONTROL_STATUS_CHANGED,
];
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct EntityIdentifier {
    pub id: String,
    pub authority: HierarchicDesignator,
}
impl EntityIdentifier {
    fn from_repetition(r: &[Component]) -> EntityIdentifier {
        EntityIdentifier {
            id: clean(r.string(1)),
            authority: HierarchicDesignator {
                namespace_id: clean(r.string(2)),
                universal_id: clean(r.string(3)),
                universal_id_type: clean(r.string(4)),
            },
        }
    }
    pub fn is_empty(&self) -> bool {
        self.id.is_empty()
    }
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrderItem {
    pub control: String,
    pub placer_order_number: EntityIdentifier,
    pub filler_order_number: EntityIdentifier,
    pub order_status: String,
    pub transaction_date_time: String,
    pub procedure: CodedElement,
    pub accession_number: EntityIdentifier,
    pub requested_procedure_id: String,
    pub study_instance_uid: String,
    pub scheduled_procedure_step_id: String,
    pub modality: String,
    pub scheduled_date_time: String,
    pub obr_sequence: i64,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrderMessage {
    pub header: MessageHeader,
    pub patient: Patient,
    pub visit: Option<Visit>,
    pub orders: Vec<OrderItem>,
}
fn clean(value: &str) -> String {
    let v = value.trim();
    if v == NULL {
        String::new()
    } else {
        v.to_owned()
    }
}
fn app(code: &str, reject: bool, segment: &str, sequence: i64, field: i64, reason: &str) -> Error {
    ApplicationError {
        code: code.to_owned(),
        location: ErrorLocation {
            segment: segment.to_owned(),
            sequence,
            field,
            component: 0,
        },
        reject,
        err: Error::text(reason),
    }
    .into()
}
pub fn parse_order(m: &Message) -> Result<OrderMessage, Error> {
    let header = m.header();
    let t = &header.message_type;
    let supported = matches!(
        (t.code.as_str(), t.trigger.as_str()),
        ("ORM", "O01") | ("OMI", "O23")
    );
    if !supported {
        let (code, field) = if t.code == "ORM" || t.code == "OMI" {
            (ERROR_CODE_UNSUPPORTED_EVENT_CODE, 9)
        } else {
            (ERROR_CODE_UNSUPPORTED_MESSAGE_TYPE, 9)
        };
        return Err(app(code, true, "MSH", 1, field, "not an imaging order"));
    }
    let Some(pid) = m.segment("PID") else {
        return Err(app(
            ERROR_CODE_SEGMENT_SEQUENCE,
            false,
            "PID",
            1,
            0,
            "missing PID segment",
        ));
    };
    let patient = patient_from(pid);
    if patient.identifiers.is_empty() {
        return Err(app(
            ERROR_CODE_REQUIRED_FIELD_MISSING,
            false,
            "PID",
            1,
            3,
            "missing patient identifier",
        ));
    }
    let visit = m.segment("PV1").map(visit_from);
    let mut orders: Vec<OrderItem> = Vec::new();
    let (mut orc_count, mut obr_count) = (0i64, 0i64);
    let mut has_obr = false;
    let mut has_ipc = false;
    for segment in &m.segments {
        match segment.name.as_str() {
            "ORC" => {
                orc_count += 1;
                orders.push(order_from_orc(segment, orc_count)?);
                has_obr = false;
                has_ipc = false;
            }
            "OBR" => {
                obr_count += 1;
                let Some(order) = orders.last_mut().filter(|_| !has_obr) else {
                    return Err(app(
                        ERROR_CODE_SEGMENT_SEQUENCE,
                        false,
                        "OBR",
                        obr_count,
                        0,
                        "OBR without its ORC",
                    ));
                };
                has_obr = true;
                fill_from_obr(order, segment, obr_count);
            }
            "TQ1" => {
                if let Some(order) = orders.last_mut()
                    && order.scheduled_date_time.is_empty()
                {
                    order.scheduled_date_time = clean(segment.value(7, 1, 1));
                }
            }
            "IPC" => {
                if let Some(order) = orders.last_mut().filter(|_| has_obr && !has_ipc) {
                    has_ipc = true;
                    fill_from_ipc(order, segment);
                }
            }
            "ZDS" => {
                if let Some(order) = orders.last_mut()
                    && order.study_instance_uid.is_empty()
                {
                    order.study_instance_uid = clean(segment.value(1, 1, 1));
                }
            }
            _ => {}
        }
    }
    if orders.is_empty() {
        return Err(app(
            ERROR_CODE_SEGMENT_SEQUENCE,
            false,
            "ORC",
            1,
            0,
            "missing ORC segment",
        ));
    }
    for (i, order) in orders.iter().enumerate() {
        if order.placer_order_number.is_empty() && order.filler_order_number.is_empty() {
            return Err(app(
                ERROR_CODE_REQUIRED_FIELD_MISSING,
                false,
                "ORC",
                i as i64 + 1,
                2,
                "missing placer and filler order number",
            ));
        }
    }
    Ok(OrderMessage {
        header,
        patient,
        visit,
        orders,
    })
}
fn order_from_orc(orc: &Segment, sequence: i64) -> Result<OrderItem, Error> {
    let control = clean(orc.field(1).string()).to_ascii_uppercase();
    if control.is_empty() {
        return Err(app(
            ERROR_CODE_REQUIRED_FIELD_MISSING,
            false,
            "ORC",
            sequence,
            1,
            "missing order control",
        ));
    }
    if !ORDER_CONTROLS.contains(&control.as_str()) {
        return Err(app(
            ERROR_CODE_TABLE_VALUE_NOT_FOUND,
            false,
            "ORC",
            sequence,
            1,
            "unsupported order control",
        ));
    }
    Ok(OrderItem {
        control,
        placer_order_number: EntityIdentifier::from_repetition(orc.field(2).first_rep()),
        filler_order_number: EntityIdentifier::from_repetition(orc.field(3).first_rep()),
        order_status: clean(orc.field(5).string()),
        transaction_date_time: clean(orc.field(9).string()),
        scheduled_date_time: clean(orc.field(7).first_rep().component(4).sub(1)),
        ..OrderItem::default()
    })
}
fn fill_from_obr(order: &mut OrderItem, obr: &Segment, sequence: i64) {
    if order.placer_order_number.is_empty() {
        order.placer_order_number = EntityIdentifier::from_repetition(obr.field(2).first_rep());
    }
    if order.filler_order_number.is_empty() {
        order.filler_order_number = EntityIdentifier::from_repetition(obr.field(3).first_rep());
    }
    let service = obr.field(4).first_rep();
    order.procedure = CodedElement::new(
        &clean(service.string(1)),
        &clean(service.string(2)),
        &clean(service.string(3)),
    );
    order.accession_number = EntityIdentifier {
        id: clean(obr.field(18).string()),
        authority: HierarchicDesignator::default(),
    };
    order.requested_procedure_id = clean(obr.field(19).string());
    order.scheduled_procedure_step_id = clean(obr.field(20).string());
    order.modality = clean(obr.field(24).string());
    let scheduled = clean(obr.field(36).string());
    if !scheduled.is_empty() {
        order.scheduled_date_time = scheduled;
    }
    order.obr_sequence = sequence;
}
fn fill_from_ipc(order: &mut OrderItem, ipc: &Segment) {
    let accession = EntityIdentifier::from_repetition(ipc.field(1).first_rep());
    if !accession.is_empty() {
        order.accession_number = accession;
    }
    for (field, target) in [
        (2, &mut order.requested_procedure_id),
        (3, &mut order.study_instance_uid),
        (4, &mut order.scheduled_procedure_step_id),
        (5, &mut order.modality),
    ] {
        let value = clean(ipc.field(field).string());
        if !value.is_empty() {
            *target = value;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::hl7::{ack_for, parse};
    fn msg(segments: &[&str]) -> Message {
        parse(segments.join("\r").as_bytes()).expect("parse")
    }
    const MSH_ORM: &str = "MSH|^~\\&|RIS|SITE|VIEWER|DEPT|20260101120000||ORM^O01|C1|P|2.3.1";
    const PID: &str = "PID|1||PHANTOM-1^^^TESTSITE&1.2.3&ISO^MR||Phantom^Test||19700101|O";
    #[test]
    fn an_ihe_orm_new_order_reads_the_obr_imaging_fields() {
        let m = msg(&[
            MSH_ORM,
            PID,
            "PV1|1|O",
            "ORC|NW|PL-1^RIS|FL-1^PACS||SC||^^^20260102083000",
            "OBR|1|PL-1^RIS|FL-1^PACS|CTCH^CT chest^L||||||||||||||ACC-1|RP-1|SPS-1||||CT",
            "ZDS|1.2.3.4.5^100^Application^DICOM",
        ]);
        let o = parse_order(&m).unwrap();
        assert_eq!(o.patient.identifiers[0].id(), "PHANTOM-1");
        assert!(o.visit.is_some());
        assert_eq!(o.orders.len(), 1);
        let item = &o.orders[0];
        assert_eq!(item.control, ORDER_CONTROL_NEW);
        assert_eq!(item.placer_order_number.id, "PL-1");
        assert_eq!(item.placer_order_number.authority.namespace_id, "RIS");
        assert_eq!(item.filler_order_number.id, "FL-1");
        assert_eq!(item.order_status, "SC");
        assert_eq!(item.procedure, CodedElement::new("CTCH", "CT chest", "L"));
        assert_eq!(item.accession_number.id, "ACC-1");
        assert!(item.accession_number.authority.namespace_id.is_empty());
        assert_eq!(item.requested_procedure_id, "RP-1");
        assert_eq!(item.scheduled_procedure_step_id, "SPS-1");
        assert_eq!(item.modality, "CT");
        assert_eq!(item.study_instance_uid, "1.2.3.4.5");
        assert_eq!(item.scheduled_date_time, "20260102083000");
        assert_eq!(item.obr_sequence, 1);
    }
    #[test]
    fn an_omi_reads_the_ipc_with_the_accession_issuer() {
        let m = msg(&[
            "MSH|^~\\&|RIS|SITE|VIEWER|DEPT|20260101120000||OMI^O23^OMI_O23|C2|P|2.5.1",
            PID,
            "ORC|NW|PL-2|FL-2",
            "TQ1|1||||||20260103090000",
            "OBR|1|PL-2|FL-2|MRBR^MR brain^L",
            "IPC|ACC-2^TESTSITE^1.2.3^ISO|RP-2|1.2.3.9|SPS-2|MR",
            "IPC|ACC-X|RP-X|1.2.3.10|SPS-X|CT",
        ]);
        let item = &parse_order(&m).unwrap().orders[0];
        assert_eq!(item.accession_number.id, "ACC-2");
        assert_eq!(item.accession_number.authority.namespace_id, "TESTSITE");
        assert_eq!(item.accession_number.authority.universal_id, "1.2.3");
        assert_eq!(item.requested_procedure_id, "RP-2");
        assert_eq!(item.study_instance_uid, "1.2.3.9");
        assert_eq!(item.scheduled_procedure_step_id, "SPS-2");
        assert_eq!(item.modality, "MR");
        assert_eq!(item.scheduled_date_time, "20260103090000");
    }
    #[test]
    fn several_orders_and_a_cancel_keep_their_order() {
        let m = msg(&[
            MSH_ORM,
            PID,
            "ORC|CA|PL-1|FL-1||CA",
            "OBR|1|PL-1|FL-1|CTCH^CT chest^L||||||||||||||ACC-1",
            "ORC|nw|PL-3",
            "OBR|2|PL-3||XR^Chest X-ray^L||||||||||||||ACC-3",
        ]);
        let o = parse_order(&m).unwrap();
        assert_eq!(o.orders.len(), 2);
        assert_eq!(o.orders[0].control, ORDER_CONTROL_CANCEL);
        assert_eq!(o.orders[1].control, ORDER_CONTROL_NEW);
        assert_eq!(o.orders[1].accession_number.id, "ACC-3");
        assert_eq!(o.orders[1].obr_sequence, 2);
    }
    #[test]
    fn errors_name_segment_field_and_reason_without_values() {
        let cases: [(&[&str], &str, &str, i64); 6] = [
            (
                &["MSH|^~\\&|A|B|C|D|20260101||ADT^A01|C3|P|2.5", PID],
                ERROR_CODE_UNSUPPORTED_MESSAGE_TYPE,
                "MSH",
                9,
            ),
            (
                &["MSH|^~\\&|A|B|C|D|20260101||ORM^O02|C3|P|2.5", PID],
                ERROR_CODE_UNSUPPORTED_EVENT_CODE,
                "MSH",
                9,
            ),
            (
                &[MSH_ORM, "ORC|NW|PL-1"],
                ERROR_CODE_SEGMENT_SEQUENCE,
                "PID",
                0,
            ),
            (&[MSH_ORM, PID], ERROR_CODE_SEGMENT_SEQUENCE, "ORC", 0),
            (
                &[MSH_ORM, PID, "ORC|ZZ|PL-1"],
                ERROR_CODE_TABLE_VALUE_NOT_FOUND,
                "ORC",
                1,
            ),
            (
                &[MSH_ORM, PID, "ORC|NW", "OBR|1"],
                ERROR_CODE_REQUIRED_FIELD_MISSING,
                "ORC",
                2,
            ),
        ];
        for (segments, code, segment, field) in cases {
            let m = msg(segments);
            let err = parse_order(&m).unwrap_err();
            let a = err.as_application().expect("application error");
            assert_eq!(a.code, code, "{segments:?}");
            assert_eq!(a.location.segment, segment, "{segments:?}");
            assert_eq!(a.location.field, field, "{segments:?}");
            let text = err.to_string();
            assert!(!text.contains("PHANTOM"), "{text}");
            assert!(!text.contains("PL-1"), "{text}");
            let ack = ack_for(&m, Some(&err), &Default::default());
            let err_segment = ack.segment("ERR").expect("ERR");
            assert_eq!(err_segment.value(2, 1, 1), segment);
            assert_eq!(err_segment.value(3, 1, 1), code);
        }
    }
    #[test]
    fn an_obr_without_its_orc_is_a_sequence_error() {
        let m = msg(&[MSH_ORM, PID, "ORC|NW|PL-1", "OBR|1|PL-1", "OBR|2|PL-1"]);
        let a = parse_order(&m).unwrap_err();
        let a = a.as_application().unwrap();
        assert_eq!(a.location.segment, "OBR");
        assert_eq!(a.location.sequence, 2);
    }
}
