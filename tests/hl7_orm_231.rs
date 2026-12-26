use dicom_rust::hl7::{CodedElement, OrderMessage, parse, parse_order};
fn order(control: &str, alternate_start: bool, visit: bool) -> OrderMessage {
    let mut fields = vec![""; 45];
    for (i, value) in [
        (0, "OBR"),
        (1, "1"),
        (2, "PL107^RIS"),
        (3, "FL108^PACS"),
        (4, "SERVICE^Local service^L^STEP^Step protocol^99SITE"),
        (17, "CALLBACK"),
        (18, "ACC118"),
        (19, "REQ119"),
        (20, "STEP120"),
        (21, "UNRELATED"),
        (24, "MR"),
        (44, "PROC144^Requested exam^99SITE"),
    ] {
        fields[i] = value;
    }
    if alternate_start {
        fields[36] = "20261216090000";
    }
    let mut segments = vec![
        r"MSH|^~\&|RIS|SITE|ARCHIVE|DEPT|20261212093000||ORM^O01^ORM_O01|ORD1045|T|2.3.1"
            .to_owned(),
        "PID|1||SYNTHETIC^^^FAC&1.2.3&ISO^MR||Test^Only||19700101|O".to_owned(),
    ];
    if visit {
        segments.push("PV1|1|O|RAD".into());
    }
    segments.push(format!(
        "ORC|{control}|PL107^RIS|FL108^PACS||SC||^^^20261215081500^^R||20261212092500"
    ));
    segments.push(fields.join("|"));
    segments.push("ZDS|1.2.826.0.1.1045.10^SITE^Application^DICOM".into());
    parse_order(&parse(segments.join("\r").as_bytes()).unwrap()).unwrap()
}
#[test]
fn rad4_and_rad13_positions() {
    for control in ["NW", "XO"] {
        let m = order(control, false, true);
        assert_eq!(m.header.version, "2.3.1");
        assert_eq!(m.header.control_id, "ORD1045");
        assert_eq!(m.patient.identifiers[0].id(), "SYNTHETIC");
        assert_eq!(m.visit.unwrap().patient_class, "O");
        let [item] = m.orders.as_slice() else {
            panic!("one order expected")
        };
        assert_eq!(item.control, control);
        assert_eq!(item.placer_order_number.id, "PL107");
        assert_eq!(item.filler_order_number.id, "FL108");
        assert_eq!(item.order_status, "SC");
        assert_eq!(item.transaction_date_time, "20261212092500");
        assert_eq!(item.scheduled_date_time, "20261215081500");
        assert_eq!(item.accession_number.id, "ACC118");
        assert_eq!(item.requested_procedure_id, "REQ119");
        assert_eq!(item.scheduled_procedure_step_id, "STEP120");
        assert_eq!(item.modality, "MR");
        assert_eq!(item.study_instance_uid, "1.2.826.0.1.1045.10");
        assert_eq!(
            item.procedure,
            CodedElement::new("SERVICE", "Local service", "L")
        );
    }
}
#[test]
fn generic_parser_is_more_permissive_than_the_receiver_profile() {
    let m = order("NW", true, false);
    assert!(m.visit.is_none());
    assert_ne!(m.orders[0].scheduled_date_time, "20261215081500");
}
