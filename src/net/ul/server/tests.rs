use super::accept_error_is_fatal;
use super::accept_retry::FATAL_ACCEPT_ERRORS as FATAL_ACCEPT_ERRORS_FOR_TESTS;
use crate::net::ul::{
    AcceptOptions, Association, AssociationHandler, AssociationServer, AssociationServerOptions,
    Ctx, DialOptions, ListenOptions, Listener, Nanos, Pdu, PresentationContext, SaturationPolicy,
    dial, listen,
};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;
const VERIFY: &str = "1.2.840.10008.1.1";
const IVR: &str = "1.2.840.10008.1.2";
#[cfg(windows)]
const TOO_MANY_OPEN_FILES: i32 = 10024;
#[cfg(not(windows))]
const TOO_MANY_OPEN_FILES: i32 = 24;
#[cfg(windows)]
const CONNECTION_RESET: i32 = 10054;
#[cfg(any(target_os = "linux", target_os = "android"))]
const CONNECTION_RESET: i32 = 104;
#[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
const CONNECTION_RESET: i32 = 54;
fn releasing_handler() -> AssociationHandler {
    Arc::new(|_ctx: &Ctx, a: &Association| {
        loop {
            match a.receive(None)? {
                Pdu::ReleaseRq => {
                    a.send(None, &Pdu::ReleaseRp)?;
                    return Ok(());
                }
                _ => continue,
            }
        }
    })
}
struct Running {
    server: Arc<AssociationServer>,
    listener: Arc<Listener>,
    addr: String,
    serving: std::thread::JoinHandle<crate::net::ul::Result<()>>,
    reported: Arc<Mutex<Vec<String>>>,
}
fn start(policy: SaturationPolicy, max: i64) -> Running {
    timed_server(policy, max, None)
}
fn timed_server(policy: SaturationPolicy, max: i64, timeout: Option<Nanos>) -> Running {
    let listener = Arc::new(listen(ListenOptions::default()).expect("listen"));
    let addr = listener.local_addr().expect("address").to_string();
    let reported = Arc::new(Mutex::new(Vec::new()));
    let sink = reported.clone();
    let server = AssociationServer::new(
        listener.clone(),
        AssociationServerOptions {
            accept: AcceptOptions {
                ae_title: "SCP".into(),
                supported_abstract_syntaxes: vec![VERIFY.into()],
                supported_transfer_syntaxes: vec![IVR.into()],
                artim_timeout: Nanos::from_secs(2),
                ..Default::default()
            },
            max_concurrent_associations: max,
            saturation_policy: policy,
            handler: Some(releasing_handler()),
            on_accept_error: Some(Arc::new(move |e| {
                sink.lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .push(e.text().to_string());
            })),
        },
    )
    .expect("server");
    let server = Arc::new(match timeout {
        Some(limit) => server.with_first_byte_wait(limit),
        None => server,
    });
    let serving = {
        let server = server.clone();
        std::thread::spawn(move || server.serve(None))
    };
    Running {
        server,
        listener,
        addr,
        serving,
        reported,
    }
}
#[test]
fn first_byte_waiters_have_their_own_budget_and_stop_promptly() {
    use std::io::Read;
    use std::net::TcpStream;
    use std::time::Instant;
    let r = timed_server(SaturationPolicy::Reject, 1, Some(Nanos::from_secs(30)));
    let mut idle = vec![TcpStream::connect(&r.addr).unwrap()];
    let until = Instant::now() + Duration::from_secs(6);
    while r.server.waiting_for_first_byte() != 1 {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(5));
    }
    associate(&r.addr).unwrap().release(None).unwrap();
    for _ in 1..64 {
        idle.push(TcpStream::connect(&r.addr).unwrap());
    }
    while r.server.waiting_for_first_byte() != 64 {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut extra = TcpStream::connect(&r.addr).unwrap();
    extra
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    assert!(matches!(extra.read(&mut [0]), Ok(0)) || extra.take_error().unwrap().is_some());
    let then = Instant::now();
    stop(r).0.unwrap();
    assert!(then.elapsed() < Duration::from_secs(2));
    drop(idle);
}
#[test]
fn first_byte_expiry_reports_the_numeric_peer() {
    use std::io::Read;
    let r = timed_server(SaturationPolicy::Reject, 1, Some(Nanos::from_millis(90)));
    let mut idle = std::net::TcpStream::connect(&r.addr).unwrap();
    idle.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let address = idle.local_addr().unwrap();
    assert_eq!(idle.read(&mut [0]).unwrap(), 0);
    let (result, reports) = stop(r);
    result.unwrap();
    assert!(
        reports
            .iter()
            .any(|msg| msg.contains(&address.port().to_string()) && msg.contains("first byte"))
    );
}
fn associate(addr: &str) -> crate::net::ul::Result<Association> {
    dial(
        addr,
        DialOptions {
            called_ae_title: "SCP".into(),
            calling_ae_title: "SCU".into(),
            contexts: vec![PresentationContext::new(VERIFY, &[IVR])],
            artim_timeout: Nanos::from_secs(2),
            ..Default::default()
        },
    )
}
fn stop(r: Running) -> (crate::net::ul::Result<()>, Vec<String>) {
    r.server
        .shutdown(Some(
            &Ctx::background().with_timeout(Duration::from_secs(5)),
        ))
        .expect("shutdown");
    let served = r.serving.join().expect("serve thread");
    let reported = r.reported.lock().unwrap_or_else(|p| p.into_inner()).clone();
    (served, reported)
}
#[test]
fn only_errors_of_the_listening_socket_are_fatal() {
    for &code in FATAL_ACCEPT_ERRORS_FOR_TESTS {
        assert!(accept_error_is_fatal(&std::io::Error::from_raw_os_error(
            code
        )));
    }
    for code in [TOO_MANY_OPEN_FILES, CONNECTION_RESET] {
        assert!(!accept_error_is_fatal(&std::io::Error::from_raw_os_error(
            code
        )));
    }
    assert!(!accept_error_is_fatal(&std::io::Error::from(
        std::io::ErrorKind::ConnectionAborted
    )));
}
#[test]
fn transient_accept_errors_leave_associations_in_progress_alone() {
    for policy in [SaturationPolicy::Reject, SaturationPolicy::Backpressure] {
        let r = start(policy, 4);
        let first = associate(&r.addr).expect("the association in progress");
        r.listener.inject_accept_errors([
            std::io::Error::from_raw_os_error(TOO_MANY_OPEN_FILES),
            std::io::Error::from_raw_os_error(CONNECTION_RESET),
        ]);
        let second = associate(&r.addr).expect("accepted after the failed accepts");
        second
            .release(None)
            .expect("release of the new association");
        first
            .release(None)
            .expect("the association in progress was not touched");
        let (served, reported) = stop(r);
        served.expect("serve ends without an error");
        assert_eq!(reported.len(), 2, "{policy:?}: {reported:?}");
        assert!(
            reported
                .iter()
                .all(|t| t.starts_with("accept a connection: ")),
            "{reported:?}"
        );
    }
}
#[test]
fn accept_error_metrics_count_each_failure() {
    let r = start(SaturationPolicy::Reject, 4);
    r.listener.inject_accept_errors([
        std::io::Error::from(std::io::ErrorKind::ConnectionAborted),
        std::io::Error::from(std::io::ErrorKind::ConnectionReset),
        std::io::Error::from(std::io::ErrorKind::OutOfMemory),
    ]);
    let a = associate(&r.addr).expect("association");
    a.release(None).expect("release");
    let server = r.server.clone();
    let (served, _) = stop(r);
    served.expect("serve");
    let m = server.snapshot();
    assert_eq!((m.accept_errors, m.accepted, m.released), (3, 1, 1));
}
#[test]
fn a_fatal_accept_error_still_ends_serve() {
    let r = start(SaturationPolicy::Reject, 4);
    r.listener
        .inject_accept_errors([std::io::Error::from_raw_os_error(
            FATAL_ACCEPT_ERRORS_FOR_TESTS[0],
        )]);
    let served = r.serving.join().expect("serve thread");
    let err = served.expect_err("the listening socket is unusable");
    assert!(
        err.text().starts_with("accept a connection: "),
        "{}",
        err.text()
    );
    assert_eq!(r.server.snapshot().accept_errors, 0);
}
#[test]
fn a_thread_that_does_not_start_refuses_its_connection_only() {
    let r = start(SaturationPolicy::Backpressure, 1);
    r.server.shared.failing_spawns.store(1, Ordering::SeqCst);
    associate(&r.addr).expect_err("refused: closed before any PDU");
    let a = associate(&r.addr).expect("the slot was given back");
    a.release(None).expect("release");
    let server = r.server.clone();
    let (served, reported) = stop(r);
    served.expect("serve");
    assert_eq!(reported.len(), 1, "{reported:?}");
    assert!(
        reported[0].contains("connection thread did not start"),
        "{reported:?}"
    );
    assert!(
        server
            .shared
            .connections
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_empty()
    );
    assert_eq!(
        *server
            .shared
            .slots
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner()),
        0
    );
    let m = server.snapshot();
    assert_eq!(
        (m.accept_errors, m.accepted, m.negotiating, m.active),
        (1, 1, 0, 0)
    );
}
