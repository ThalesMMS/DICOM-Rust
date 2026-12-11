use super::{CGetLimits, DEFAULT_C_GET_MAX_SUB_OPERATIONS};
use crate::net::dimse::pdata::{PDataWriter, peer_max_pdu_with_header};
use crate::net::dimse::*;
use crate::net::ul::{self, Ctx};
use crate::object::transfer::IMPLICIT_VR_LITTLE_ENDIAN;
use crate::object::{Element, ElementHeader, Object, Tag, Value, Vr};
use std::sync::{Arc, Mutex};
use std::thread;
const CT: &str = "1.2.840.10008.5.1.4.1.1.2";
const VERIFY: &str = "1.2.840.10008.1.1";
const IVR: &str = "1.2.840.10008.1.2";
fn text(tag: Tag, vr: Vr, v: &str) -> Element {
    Element {
        header: ElementHeader {
            tag,
            vr,
            length: 0,
            length_set: false,
        },
        value: Value::Strings(vec![v.to_string()]),
    }
}
fn instance(inst: &str, pixels: usize) -> Vec<u8> {
    let mut e = vec![
        text(Tag::new(0x0008, 0x0016), Vr::UI, CT),
        text(Tag::new(0x0008, 0x0018), Vr::UI, inst),
    ];
    if pixels > 0 {
        let raw: Vec<u8> = (0..pixels).map(|i| (i % 251) as u8).collect();
        e.push(Element {
            header: ElementHeader::new(Tag::PIXEL_DATA, Vr::OW, raw.len() as u32),
            value: Value::Raw(raw),
        });
    }
    crate::object::writer::write_data_set(&Object::from_elements(e), IVR).expect("encode")
}
fn forged_instance(inst: &str, declared: u32) -> Vec<u8> {
    let mut bytes = instance(inst, 0);
    bytes.extend_from_slice(&[0xE0, 0x7F, 0x10, 0x00]);
    bytes.extend_from_slice(&declared.to_le_bytes());
    bytes.extend_from_slice(&[0x55; 64]);
    bytes
}
#[derive(Debug, Default)]
struct PeerLog {
    statuses: Vec<u16>,
    cut: bool,
}
struct Run {
    result: Result<CGetResponse>,
    stored: Vec<String>,
    peer: PeerLog,
}
fn context_id(assoc: &ul::Association, abstract_syntax: &str) -> u8 {
    assoc
        .accepted_contexts
        .iter()
        .find(|c| c.abstract_syntax_uid == abstract_syntax)
        .map(|c| c.id)
        .expect("accepted context")
}
fn provider(assoc: &ul::Association, script: &[(String, Vec<u8>)]) -> PeerLog {
    let mut log = PeerLog::default();
    let Ok((get_pc, _)) = receive_command_set_any(None, assoc) else {
        log.cut = true;
        return log;
    };
    if receive_data_set(None, assoc, get_pc, IMPLICIT_VR_LITTLE_ENDIAN).is_err() {
        log.cut = true;
        return log;
    }
    let ct_pc = context_id(assoc, CT);
    for (i, (inst, bytes)) in script.iter().enumerate() {
        let request = CStoreRequest {
            affected_sop_class_uid: CT.into(),
            message_id: (i % 65_535) as u16 + 1,
            affected_sop_instance_uid: inst.clone(),
            ..Default::default()
        };
        let sent = send_c_store_request(None, assoc, ct_pc, &request)
            .and_then(|()| {
                let mut w = PDataWriter::new(
                    None,
                    Some(assoc),
                    ct_pc,
                    false,
                    peer_max_pdu_with_header(assoc),
                );
                w.write(bytes)?;
                w.finish()
            })
            .and_then(|()| receive_c_store_response(None, assoc, ct_pc));
        match sent {
            Ok(rsp) => log.statuses.push(rsp.status),
            Err(_) => {
                log.cut = true;
                return log;
            }
        }
    }
    let done = log.statuses.len() as u16;
    let _ = send_c_get_response(
        None,
        assoc,
        get_pc,
        &CGetResponse {
            affected_sop_class_uid: STUDY_ROOT_GET_SOP_CLASS_UID.into(),
            message_id_being_responded_to: 1,
            status: STATUS_SUCCESS,
            counts: SubOperationCounts {
                completed: Some(done),
                failed: Some(0),
                warning: Some(0),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let _ = receive_command_set_any(None, assoc);
    log
}
fn run(ctx: Ctx, script: Vec<(String, Vec<u8>)>) -> Run {
    let listener = ul::listen(ul::ListenOptions::default()).expect("listen");
    let addr = listener.local_addr().expect("addr").to_string();
    let role = ul::RoleSelectionItem {
        sop_class_uid: CT.into(),
        scu_role: false,
        scp_role: true,
    };
    let accept = ul::AcceptOptions {
        ae_title: "SCP".into(),
        supported_abstract_syntaxes: vec![
            VERIFY.into(),
            STUDY_ROOT_GET_SOP_CLASS_UID.into(),
            CT.into(),
        ],
        supported_transfer_syntaxes: vec![IVR.into()],
        role_selections: vec![role.clone()],
        ..Default::default()
    };
    let peer = thread::spawn(move || {
        let assoc = listener.accept_association(accept).expect("accept");
        let log = provider(&assoc, &script);
        assoc.close();
        log
    });
    let assoc = ul::dial(
        &addr,
        ul::DialOptions {
            called_ae_title: "SCP".into(),
            calling_ae_title: "SCU".into(),
            contexts: vec![
                ul::PresentationContext::new(VERIFY, &[IVR]),
                ul::PresentationContext::new(STUDY_ROOT_GET_SOP_CLASS_UID, &[IVR]),
                ul::PresentationContext::new(CT, &[IVR]),
            ],
            role_selections: vec![role],
            ..Default::default()
        },
    )
    .expect("dial");
    let stored = Arc::new(Mutex::new(Vec::new()));
    let seen = stored.clone();
    let handler: CGetStoreHandler = Arc::new(move |_: &Ctx, r: &CGetStoreRequestContext| {
        if let Ok(mut s) = seen.lock() {
            s.push(r.request.affected_sop_instance_uid.clone());
        }
        (STATUS_SUCCESS, None)
    });
    let identifier = Object::from_elements(vec![text(Tag::new(0x0008, 0x0052), Vr::CS, "STUDY")]);
    let result = send_c_get_with_progress(
        Some(&ctx),
        &assoc,
        context_id(&assoc, STUDY_ROOT_GET_SOP_CLASS_UID),
        &CGetRequest {
            affected_sop_class_uid: STUDY_ROOT_GET_SOP_CLASS_UID.into(),
            message_id: 1,
            priority: PRIORITY_MEDIUM,
        },
        Some(&identifier),
        &IMPLICIT_VR_LITTLE_ENDIAN,
        CGetHandlers {
            store: Some(&handler),
            on_progress: &mut |_| {},
        },
    );
    assoc.close();
    let peer = peer.join().expect("provider thread");
    let stored = stored.lock().map(|s| s.clone()).unwrap_or_default();
    Run {
        result,
        stored,
        peer,
    }
}
fn small(n: usize) -> Vec<(String, Vec<u8>)> {
    (1..=n)
        .map(|i| {
            let inst = format!("1.2.3.{i}");
            let bytes = instance(&inst, 0);
            (inst, bytes)
        })
        .collect()
}
fn names(n: usize) -> Vec<String> {
    (1..=n).map(|i| format!("1.2.3.{i}")).collect()
}
#[test]
fn a_context_without_bounds_gets_the_defaults() {
    let defaults = CGetLimits {
        data_set_bytes: DEFAULT_STORAGE_MAX_DATA_SET_BYTES,
        sub_operations: DEFAULT_C_GET_MAX_SUB_OPERATIONS,
        total_bytes: 0,
    };
    assert_eq!(CGetLimits::of(&Ctx::background()), defaults);
    assert_eq!(DEFAULT_STORAGE_MAX_DATA_SET_BYTES, 2 << 30);
    assert_eq!(DEFAULT_C_GET_MAX_SUB_OPERATIONS, 65_535);
    let zero = with_c_get_max_total_bytes(
        &with_c_get_max_sub_operations(&with_c_get_max_data_set_bytes(&Ctx::background(), 0), -1),
        0,
    );
    assert_eq!(CGetLimits::of(&zero), defaults);
    let set = with_c_get_max_total_bytes(
        &with_c_get_max_sub_operations(&with_c_get_max_data_set_bytes(&Ctx::background(), 10), 3),
        25,
    );
    let limits = CGetLimits::of(&set);
    assert_eq!(
        limits,
        CGetLimits {
            data_set_bytes: 10,
            sub_operations: 3,
            total_bytes: 25,
        }
    );
    assert_eq!(limits.next_data_set_bytes(0), 10);
    assert_eq!(limits.next_data_set_bytes(20), 5);
    assert_eq!(limits.next_data_set_bytes(25), 1);
    assert_eq!(limits.next_data_set_bytes(i64::MAX), 1);
    assert_eq!(defaults.next_data_set_bytes(i64::MAX), 2 << 30);
}
#[test]
fn sub_operations_past_the_bound_abort_the_c_get() {
    let ctx = with_c_get_max_sub_operations(&Ctx::background(), 3);
    let run = run(ctx, small(5));
    let err = run.result.expect_err("the fourth sub-operation is refused");
    assert!(err.is(Kind::StoreResourceLimit), "{err}");
    assert_eq!(
        err.text(),
        "dicom dimse: C-STORE resource limit exceeded: C-GET C-STORE sub-operation 4 exceeds the limit of 3"
    );
    assert_eq!(run.stored, names(3));
    assert_eq!(run.peer.statuses, vec![STATUS_SUCCESS; 3]);
    assert!(
        run.peer.cut,
        "the provider's fourth C-STORE got no response"
    );
}
#[test]
fn a_c_get_takes_65535_sub_operations_by_default_and_no_more() {
    let run = run(Ctx::background(), small(65_536));
    let err = run.result.expect_err("sub-operation 65 536 is refused");
    assert!(err.is(Kind::StoreResourceLimit), "{err}");
    assert_eq!(
        err.text(),
        "dicom dimse: C-STORE resource limit exceeded: C-GET C-STORE sub-operation 65536 exceeds the limit of 65535"
    );
    assert_eq!(run.stored.len(), 65_535);
    assert_eq!(run.peer.statuses.len(), 65_535);
    assert!(run.peer.cut);
}
fn forged_then_good(ctx: Ctx) -> Run {
    run(
        ctx,
        vec![
            ("1.2.3.1".into(), forged_instance("1.2.3.1", 0x9000_0000)),
            ("1.2.3.2".into(), instance("1.2.3.2", 64)),
        ],
    )
}
#[test]
fn a_data_set_over_the_default_bound_is_refused_and_the_retrieve_goes_on() {
    let run = forged_then_good(Ctx::background());
    let last = run
        .result
        .expect("the retrieve ends with its final response");
    assert_eq!(last.status, STATUS_SUCCESS);
    assert_eq!(
        run.peer.statuses,
        vec![STATUS_C_STORE_OUT_OF_RESOURCES, STATUS_SUCCESS]
    );
    assert_eq!(run.stored, vec!["1.2.3.2".to_string()]);
    assert!(!run.peer.cut);
}
#[test]
fn a_spooled_data_set_over_the_default_bound_is_refused_and_the_retrieve_goes_on() {
    let dir = std::env::temp_dir().join(format!("cget-limit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("spool dir");
    let ctx = with_c_get_spool_dir(&Ctx::background(), &dir.to_string_lossy());
    let run = forged_then_good(ctx);
    let _ = std::fs::remove_dir_all(&dir);
    let last = run
        .result
        .expect("the retrieve ends with its final response");
    assert_eq!(last.status, STATUS_SUCCESS);
    assert_eq!(
        run.peer.statuses,
        vec![STATUS_C_STORE_OUT_OF_RESOURCES, STATUS_SUCCESS]
    );
    assert_eq!(run.stored, vec!["1.2.3.2".to_string()]);
}
#[test]
fn the_total_bound_refuses_the_data_set_that_does_not_fit() {
    let script: Vec<(String, Vec<u8>)> = (1..=3)
        .map(|i| {
            let inst = format!("1.2.3.{i}");
            let bytes = instance(&inst, 5000);
            (inst, bytes)
        })
        .collect();
    let two = (script[0].1.len() + script[1].1.len()) as i64;
    let ctx = with_c_get_max_total_bytes(&Ctx::background(), two + 100);
    let run = run(ctx, script);
    let last = run
        .result
        .expect("the retrieve ends with its final response");
    assert_eq!(last.status, STATUS_SUCCESS);
    assert_eq!(
        run.peer.statuses,
        vec![
            STATUS_SUCCESS,
            STATUS_SUCCESS,
            STATUS_C_STORE_OUT_OF_RESOURCES
        ]
    );
    assert_eq!(run.stored, names(2));
}
#[test]
fn bounds_lifted_with_the_largest_value_still_take_every_sub_operation() {
    let ctx = with_c_get_max_sub_operations(
        &with_c_get_max_total_bytes(
            &with_c_get_max_data_set_bytes(&Ctx::background(), i64::MAX),
            i64::MAX,
        ),
        i64::MAX,
    );
    let run = run(ctx, small(4));
    let last = run.result.expect("every sub-operation is taken");
    assert_eq!(last.status, STATUS_SUCCESS);
    assert_eq!(run.stored, names(4));
    assert_eq!(run.peer.statuses, vec![STATUS_SUCCESS; 4]);
}
