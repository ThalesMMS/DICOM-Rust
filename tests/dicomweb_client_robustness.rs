#![cfg(feature = "dicomweb")]
#[path = "support/build.rs"]
mod build;
use build::*;
use dicom_rust::net::dicomweb::server::stow::{
    StoreBackend, StoreOutcome, StoreRequest, StoreStatus,
};
use dicom_rust::net::dicomweb::server::{Backend, Server, ServerError, ServerOptions};
use dicom_rust::net::dicomweb::types::{Endpoint, ErrorKind, InstanceRef};
use dicom_rust::net::dicomweb::urlrules::Values;
use dicom_rust::net::dicomweb::{
    AccessToken, BearerTokenSource, Client, ClientError, Options, RedirectPolicy, RetrieveOptions,
    SearchPagerOptions, StoreBatch, StoreBatchLimits, StoreInstance, TokenError, TokenManager,
};
use dicom_rust::net::ul::Ctx;
use dicom_rust::object::{Vr, writer};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
const STUDY: &str = "1.2.826.0.1.3680043.10.7.1";
const SERIES: &str = "1.2.826.0.1.3680043.10.7.1.1";
fn instance(n: u32) -> (InstanceRef, Vec<u8>) {
    let mut ds = image(4, 4, 1, 8, 8);
    let sop = format!("{SERIES}.{n}");
    ds.put(text(0x0008, 0x0018, Vr::UI, &sop));
    ds.put(text(0x0020, 0x000D, Vr::UI, STUDY));
    ds.put(text(0x0020, 0x000E, Vr::UI, SERIES));
    let bytes = writer::write_file(&file(ds, EXPLICIT_LE)).unwrap();
    let r = InstanceRef {
        study_instance_uid: STUDY.into(),
        series_instance_uid: SERIES.into(),
        sop_instance_uid: sop,
    };
    (r, bytes)
}
fn uploads(count: u32) -> Vec<StoreInstance> {
    (1..=count)
        .map(|n| {
            let (r, bytes) = instance(n);
            StoreInstance {
                sop_class_uid: SECONDARY_CAPTURE.into(),
                sop_instance_uid: r.sop_instance_uid,
                size: bytes.len() as i64,
                data: bytes,
                ..Default::default()
            }
        })
        .collect()
}
struct TokenGatedStore {
    accepted: Mutex<String>,
    rotate_after: usize,
    stored: Mutex<Vec<String>>,
    requests: AtomicUsize,
    refused: AtomicUsize,
}
impl StoreBackend for TokenGatedStore {
    fn store(&self, _: &Ctx, request: StoreRequest<'_>) -> StoreOutcome {
        let mut bytes = Vec::new();
        let _ = request.reader.read_to_end(&mut bytes);
        let mut stored = self.stored.lock().unwrap();
        stored.push(request.reference.sop_instance_uid.clone());
        if stored.len() == self.rotate_after {
            *self.accepted.lock().unwrap() = "token-2".into();
        }
        StoreOutcome {
            status: StoreStatus::Stored,
            reference: request.reference,
            sop_class_uid: request.sop_class_uid,
            ..Default::default()
        }
    }
}
impl Backend for TokenGatedStore {
    fn store_backend(&self) -> Option<&dyn StoreBackend> {
        Some(self)
    }
}
fn gated_store(rotate_after: usize) -> (Arc<TokenGatedStore>, String) {
    let store = Arc::new(TokenGatedStore {
        accepted: Mutex::new("token-1".into()),
        rotate_after,
        stored: Mutex::default(),
        requests: AtomicUsize::new(0),
        refused: AtomicUsize::new(0),
    });
    let gate = store.clone();
    let server = Server::new(ServerOptions {
        backend: Some(store.clone()),
        authorize: Some(Arc::new(move |_ctx, request, _operation| {
            gate.requests.fetch_add(1, Ordering::SeqCst);
            let expected = format!("Bearer {}", gate.accepted.lock().unwrap());
            if request.header.get("Authorization") == expected {
                Ok(())
            } else {
                gate.refused.fetch_add(1, Ordering::SeqCst);
                Err(ServerError::Unauthorized)
            }
        })),
        ..Default::default()
    })
    .expect("server");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || server.serve(listener));
    (store, format!("http://{addr}"))
}
fn far_future() -> Option<i128> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as i128;
    Some(now + 3_600_000_000_000)
}
fn rotating_tokens(refreshes: Arc<AtomicUsize>) -> Arc<TokenManager> {
    let initial = AccessToken::new("token-1", far_future()).unwrap();
    Arc::new(TokenManager::new(
        Some(initial),
        Some(Arc::new(move |_ctx: &Ctx| {
            let n = refreshes.fetch_add(1, Ordering::SeqCst) + 2;
            AccessToken::new(&format!("token-{n}"), far_future())
        })),
    ))
}
fn batched(
    client: &Client,
    instances: &mut [StoreInstance],
) -> (Vec<StoreBatch>, Option<ClientError>) {
    let mut batches = Vec::new();
    let mut record = |batch: StoreBatch| -> Result<(), ClientError> {
        batches.push(batch);
        Ok(())
    };
    let limits = StoreBatchLimits {
        max_instances: 2,
        max_bytes: 0,
    };
    let err = client
        .store_instances_batched(&Ctx::background(), instances, limits, Some(&mut record))
        .err();
    (batches, err)
}
#[test]
fn stow_batch_refused_for_an_expired_token_is_sent_once_more_with_a_fresh_one() {
    let (store, url) = gated_store(2);
    let refreshes = Arc::new(AtomicUsize::new(0));
    let client = Client {
        endpoint: Endpoint {
            base_url: url,
            ..Default::default()
        },
        options: Options {
            bearer_token_source: Some(rotating_tokens(refreshes.clone())),
            ..Options::default()
        },
    };
    let mut instances = uploads(5);
    let (batches, err) = batched(&client, &mut instances);
    assert!(err.is_none(), "{err:?}");
    assert_eq!(
        batches.iter().map(|b| (b.start, b.end)).collect::<Vec<_>>(),
        [(0, 2), (2, 4), (4, 5)]
    );
    for batch in &batches {
        assert!(batch.err.is_none(), "{:?}", batch.err);
        assert_eq!(
            batch.result.stored.as_ref().map(Vec::len),
            Some(batch.end - batch.start)
        );
    }
    assert_eq!(store.refused.load(Ordering::SeqCst), 1);
    assert_eq!(store.requests.load(Ordering::SeqCst), 4);
    assert_eq!(refreshes.load(Ordering::SeqCst), 1);
    let mut stored = store.stored.lock().unwrap().clone();
    stored.sort();
    let expected: Vec<String> = (1..=5).map(|n| format!("{SERIES}.{n}")).collect();
    assert_eq!(stored, expected);
}
#[test]
fn stow_refused_without_a_renewable_token_is_reported_and_not_repeated() {
    let (store, url) = gated_store(0);
    *store.accepted.lock().unwrap() = "token-2".into();
    let client = Client {
        endpoint: Endpoint {
            base_url: url,
            ..Default::default()
        },
        options: Options {
            bearer_token: "token-1".into(),
            ..Options::default()
        },
    };
    let mut instances = uploads(3);
    let (batches, err) = batched(&client, &mut instances);
    assert!(err.is_none(), "{err:?}");
    assert_eq!(batches.len(), 2);
    for batch in &batches {
        match &batch.err {
            Some(ClientError::Web(web)) => {
                assert_eq!(web.kind, ErrorKind::AuthStatus);
                assert_eq!(web.status_code, 401);
            }
            other => panic!("batch {}..{}: {other:?}", batch.start, batch.end),
        }
    }
    assert_eq!(store.requests.load(Ordering::SeqCst), 2);
    assert!(store.stored.lock().unwrap().is_empty());
}
struct EndedSession {
    dropped: Mutex<bool>,
}
impl BearerTokenSource for EndedSession {
    fn token(&self, _ctx: &Ctx) -> Result<AccessToken, TokenError> {
        if *self.dropped.lock().unwrap() {
            return Err(TokenError::SignInRequired);
        }
        AccessToken::new("token-1", far_future())
    }
    fn can_invalidate(&self) -> bool {
        true
    }
    fn invalidate(&self, _challenged: &AccessToken) {
        *self.dropped.lock().unwrap() = true;
    }
}
#[test]
fn stow_refused_after_the_sign_in_ended_names_the_sign_in_for_every_batch() {
    let (store, url) = gated_store(0);
    *store.accepted.lock().unwrap() = "token-2".into();
    let client = Client {
        endpoint: Endpoint {
            base_url: url,
            ..Default::default()
        },
        options: Options {
            bearer_token_source: Some(Arc::new(EndedSession {
                dropped: Mutex::new(false),
            })),
            ..Options::default()
        },
    };
    let mut instances = uploads(4);
    let (batches, err) = batched(&client, &mut instances);
    assert!(err.is_none(), "{err:?}");
    assert_eq!(batches.len(), 2);
    for batch in &batches {
        let Some(ClientError::Web(web)) = &batch.err else {
            panic!("batch {}..{}: {:?}", batch.start, batch.end, batch.err);
        };
        assert_eq!(web.kind, ErrorKind::AuthToken, "{web}");
        assert!(web.to_string().contains("sign-in"), "{web}");
    }
    assert_eq!(store.requests.load(Ordering::SeqCst), 1);
    assert!(store.stored.lock().unwrap().is_empty());
}
struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}
impl Answer {
    fn json(body: String, headers: &[(&str, &str)]) -> Answer {
        let mut all = vec![(
            "Content-Type".to_string(),
            "application/dicom+json".to_string(),
        )];
        all.extend(headers.iter().map(|(k, v)| (k.to_string(), v.to_string())));
        Answer {
            status: 200,
            headers: all,
            body: body.into_bytes(),
        }
    }
}
#[derive(Clone, Debug)]
struct Seen {
    target: String,
    headers: HashMap<String, String>,
}
type Script = Arc<dyn Fn(&Seen) -> Answer + Send + Sync>;
fn scripted_peer(script: Script) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            let (script, log) = (script.clone(), log.clone());
            thread::spawn(move || answer(stream, &script, &log));
        }
    });
    (origin, seen)
}
fn answer(stream: TcpStream, script: &Script, log: &Mutex<Vec<Seen>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let target = line.split_whitespace().nth(1).unwrap_or("").to_string();
    let mut headers = HashMap::new();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = header.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let seen = Seen { target, headers };
    log.lock().unwrap().push(seen.clone());
    let reply = script(&seen);
    let mut out = format!(
        "HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n",
        reply.status,
        reply.body.len()
    );
    for (k, v) in &reply.headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("\r\n");
    let mut stream = reader.into_inner();
    let _ = stream.write_all(out.as_bytes());
    let _ = stream.write_all(&reply.body);
    let _ = stream.flush();
}
fn query_value(target: &str, key: &str) -> Option<i64> {
    let query = target.split_once('?')?.1;
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(k, _)| *k == key)
        .and_then(|(_, v)| v.parse().ok())
}
fn study_json(n: usize) -> String {
    format!(
        "{{\"0020000D\":{{\"vr\":\"UI\",\"Value\":[\"{STUDY}.{n}\"]}},\
         \"00100020\":{{\"vr\":\"LO\",\"Value\":[\"P{n}\"]}}}}"
    )
}
fn client_of(origin: &str) -> Client {
    Client {
        endpoint: Endpoint {
            base_url: origin.to_string(),
            ..Default::default()
        },
        options: Options::default(),
    }
}
#[test]
fn original_syntax_fallback_is_shared_and_reset_on_alternate_refusal() {
    for status in [400, 404, 406] {
        let count = AtomicUsize::new(0);
        let (item, payload) = instance(1);
        let (origin, seen) = scripted_peer(Arc::new(move |_| {
            let index = count.fetch_add(1, Ordering::SeqCst);
            Answer {
                status: if index == 0 || index == 3 {
                    status
                } else {
                    200
                },
                headers: vec![("Content-Type".into(), "application/dicom".into())],
                body: payload.clone(),
            }
        }));
        let mut observations = Vec::new();
        for ok in [true, true, false, true] {
            let mut client = client_of(&origin);
            client.endpoint.wado_uri_path = "wado".into();
            client.options.bearer_token = "fixture".into();
            let result = client.retrieve_wado_uri_observed(
                &Ctx::background(),
                &item,
                "*",
                false,
                &mut |code| observations.push(code),
                Some(&mut |_| Ok(())),
            );
            assert_eq!(result.is_ok(), ok, "{result:?}");
        }
        assert_eq!(observations, [i64::from(status)]);
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 5);
        for (request, wildcard) in seen.iter().zip([true, false, false, false, true]) {
            assert_eq!(request.target.contains("transferSyntax=*"), wildcard);
            assert!(request.target.contains("useOrig=true"));
            assert!(request.target.contains("objectUID="));
            assert!(
                request
                    .headers
                    .values()
                    .any(|value| value == "Bearer fixture")
            );
        }
    }
}
const PEER_STUDIES: usize = 7;
const PEER_PAGE: usize = 3;
fn capped_peer(warn: bool) -> Script {
    Arc::new(move |seen: &Seen| {
        let offset = query_value(&seen.target, "offset").unwrap_or(0) as usize;
        let page =
            query_value(&seen.target, "limit").map_or(PEER_PAGE, |l| (l as usize).min(PEER_PAGE));
        let end = (offset + page).min(PEER_STUDIES);
        let page: Vec<String> = (offset..end).map(|n| study_json(n + 1)).collect();
        let mut headers = Vec::new();
        if warn && end < PEER_STUDIES {
            headers.push((
                "Warning",
                "299 peer: There are additional results that can be requested",
            ));
        }
        Answer::json(format!("[{}]", page.join(",")), &headers)
    })
}
fn study_uids(datasets: &[dicom_rust::dicomjson::Dataset]) -> Vec<String> {
    datasets
        .iter()
        .map(|d| dicom_rust::dicomjson::element_string(d, "0020000D"))
        .collect()
}
#[test]
fn qido_pager_reads_every_page_of_a_peer_that_caps_its_pages() {
    let (origin, seen) = scripted_peer(capped_peer(true));
    let client = client_of(&origin);
    let mut pager = client.study_pager(
        &Values::new(),
        SearchPagerOptions {
            page_size: 10,
            ..SearchPagerOptions::default()
        },
    );
    let (all, err) = pager.all(&Ctx::background());
    assert!(err.is_none(), "{err:?}");
    let expected: Vec<String> = (1..=PEER_STUDIES).map(|n| format!("{STUDY}.{n}")).collect();
    assert_eq!(study_uids(&all), expected);
    let offsets: Vec<Option<i64>> = seen
        .lock()
        .unwrap()
        .iter()
        .map(|s| query_value(&s.target, "offset"))
        .collect();
    assert_eq!(offsets, [None, Some(3), Some(6)]);
}
#[test]
fn qido_enumeration_stops_on_missing_overlap_and_result_limit_at_each_level() {
    use dicom_rust::net::dicomweb::{
        ERR_SEARCH_MISSING_UID, ERR_SEARCH_OVERLAP, ERR_SEARCH_RESULTS,
    };
    for tag in ["0020000D", "0020000E", "00080018"] {
        for reason in [
            ERR_SEARCH_MISSING_UID,
            ERR_SEARCH_OVERLAP,
            ERR_SEARCH_RESULTS,
        ] {
            let size = if reason == ERR_SEARCH_RESULTS {
                10_000
            } else {
                2
            };
            let (origin, _) = scripted_peer(Arc::new(move |seen| {
                let item = |n| format!(r#"{{"{tag}":{{"vr":"UI","Value":["2.25.{n}"]}}}}"#);
                let rows = if query_value(&seen.target, "offset").is_none() {
                    (1..=size).map(item).collect::<Vec<_>>().join(",")
                } else if reason == ERR_SEARCH_MISSING_UID {
                    "{}".to_string()
                } else if reason == ERR_SEARCH_OVERLAP {
                    format!("{},{}", item(2), item(3))
                } else {
                    item(10001)
                };
                Answer::json(format!("[{rows}]"), &[])
            }));
            let client = client_of(&origin);
            let opts = SearchPagerOptions {
                page_size: size,
                ..Default::default()
            };
            let mut pager = match tag {
                "0020000D" => client.study_pager(&Values::new(), opts),
                "0020000E" => client.series_pager("2.25.1", &Values::new(), opts),
                _ => client.instance_pager("2.25.1", "2.25.2", &Values::new(), opts),
            };
            let (partial, error) = pager.all(&Ctx::background());
            assert_eq!(partial.len() as i64, size);
            assert_eq!(error.unwrap().to_string(), reason);
        }
    }
}
#[test]
fn qido_pager_refuses_a_peer_that_repeats_its_first_page() {
    let script: Script = Arc::new(|_seen: &Seen| {
        let page: Vec<String> = (1..=PEER_PAGE).map(study_json).collect();
        Answer::json(
            format!("[{}]", page.join(",")),
            &[(
                "Warning",
                "299 peer: There are additional results that can be requested",
            )],
        )
    });
    let (origin, seen) = scripted_peer(script);
    let client = client_of(&origin);
    let mut pager = client.study_pager(&Values::new(), SearchPagerOptions::default());
    let (all, err) = pager.all(&Ctx::background());
    assert!(
        matches!(err, Some(ClientError::SearchPagination)),
        "{err:?}"
    );
    assert_eq!(all.len(), PEER_PAGE, "the first page is kept, once");
    assert_eq!(seen.lock().unwrap().len(), 2);
}
#[test]
fn qido_pager_stops_at_its_result_bound() {
    let (origin, _) = scripted_peer(capped_peer(true));
    let client = client_of(&origin);
    let mut pager = client.study_pager(
        &Values::new(),
        SearchPagerOptions {
            page_size: 10,
            max_results: 5,
            ..SearchPagerOptions::default()
        },
    );
    let (all, err) = pager.all(&Ctx::background());
    assert!(err.is_none(), "{err:?}");
    assert_eq!(all.len(), 5);
    assert!(pager.done());
}
fn multipart(content_type: &str, body: Vec<u8>) -> Answer {
    Answer {
        status: 200,
        headers: vec![("Content-Type".into(), content_type.into())],
        body,
    }
}
fn wado_body(
    boundary: &str,
    part_head: &str,
    preamble: &str,
    epilogue: &str,
    data: &[u8],
) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(preamble.as_bytes());
    body.extend_from_slice(format!("--{boundary}\r\n{part_head}\r\n\r\n").as_bytes());
    body.extend_from_slice(data);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n{epilogue}").as_bytes());
    body
}
#[test]
fn wado_instance_reads_the_multipart_variants_peers_write() {
    let (reference, data) = instance(1);
    let ts = EXPLICIT_LE;
    let variants: Vec<(&str, String, Vec<u8>)> = vec![
        (
            "plain",
            "multipart/related; type=\"application/dicom\"; boundary=b1".into(),
            wado_body("b1", "Content-Type: application/dicom", "", "", &data),
        ),
        (
            "quoted boundary with separators",
            "multipart/related; type=\"application/dicom\"; boundary=\"a:b=c d\"".into(),
            wado_body("a:b=c d", "Content-Type: application/dicom", "", "", &data),
        ),
        (
            "parameters reordered, media type in capitals",
            "Multipart/Related; boundary=b3; type=\"Application/DICOM\"".into(),
            wado_body("b3", "content-type: APPLICATION/DICOM", "", "", &data),
        ),
        (
            "preamble and epilogue",
            "multipart/related; type=\"application/dicom\"; boundary=b4".into(),
            wado_body(
                "b4",
                "Content-Type: application/dicom",
                "This is the preamble.\r\n",
                "trailing epilogue text",
                &data,
            ),
        ),
        (
            "transfer syntax and location in the part",
            "multipart/related; type=\"application/dicom\"; boundary=b5".into(),
            wado_body(
                "b5",
                &format!(
                    "Content-Type: application/dicom; transfer-syntax={ts}\r\n\
                     Content-Location: /studies/{STUDY}/series/{SERIES}/instances/{}",
                    reference.sop_instance_uid
                ),
                "",
                "",
                &data,
            ),
        ),
    ];
    for (name, content_type, body) in variants {
        let script: Script = Arc::new(move |_seen: &Seen| multipart(&content_type, body.clone()));
        let (origin, _) = scripted_peer(script);
        let parts = client_of(&origin)
            .retrieve_instance(&Ctx::background(), &reference, &RetrieveOptions::default())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(parts.len(), 1, "{name}");
        assert_eq!(parts[0].data, data, "{name}: bytes differ");
    }
}
#[test]
fn wado_instance_refuses_multipart_that_loses_data() {
    let (reference, data) = instance(1);
    let mut truncated = wado_body("b1", "Content-Type: application/dicom", "", "", &data);
    truncated.truncate(truncated.len() - 10);
    let cases: Vec<(&str, String, Vec<u8>)> = vec![
        (
            "no boundary parameter",
            "multipart/related; type=\"application/dicom\"".into(),
            wado_body("b1", "Content-Type: application/dicom", "", "", &data),
        ),
        (
            "boundary does not match the body",
            "multipart/related; type=\"application/dicom\"; boundary=other".into(),
            wado_body("b1", "Content-Type: application/dicom", "", "", &data),
        ),
        (
            "body cut before the closing delimiter",
            "multipart/related; type=\"application/dicom\"; boundary=b1".into(),
            truncated,
        ),
        (
            "part of another media type",
            "multipart/related; type=\"application/dicom\"; boundary=b1".into(),
            wado_body("b1", "Content-Type: text/html", "", "", b"<html></html>"),
        ),
        (
            "type parameter not quoted",
            "multipart/related; type=application/dicom; boundary=b1".into(),
            wado_body("b1", "Content-Type: application/dicom", "", "", &data),
        ),
    ];
    for (name, content_type, body) in cases {
        let script: Script = Arc::new(move |_seen: &Seen| multipart(&content_type, body.clone()));
        let (origin, _) = scripted_peer(script);
        let result = client_of(&origin).retrieve_instance(
            &Ctx::background(),
            &reference,
            &RetrieveOptions::default(),
        );
        assert!(
            result.is_err(),
            "{name}: accepted {:?}",
            result.map(|p| p.len())
        );
    }
}
#[test]
fn bulk_data_references_stay_on_the_endpoint_origin() {
    let (origin, seen) = scripted_peer(Arc::new(|_seen: &Seen| Answer {
        status: 200,
        headers: vec![("Content-Type".into(), "application/octet-stream".into())],
        body: vec![1, 2, 3, 4],
    }));
    let (elsewhere, elsewhere_seen) = scripted_peer(Arc::new(|_seen: &Seen| Answer {
        status: 200,
        headers: vec![("Content-Type".into(), "application/octet-stream".into())],
        body: vec![9, 9],
    }));
    let client = Client {
        endpoint: Endpoint {
            base_url: format!("{origin}/dicom-web"),
            ..Default::default()
        },
        options: Options {
            bearer_token: "secret".into(),
            ..Options::default()
        },
    };
    let ctx = Ctx::background();
    for uri in ["bulk/1", &format!("{origin}/dicom-web/bulk/2")] {
        let data = client.resolve_bulk_data_uri(&ctx, uri, 0).expect(uri);
        assert_eq!(data, [1, 2, 3, 4], "{uri}");
    }
    for uri in [
        format!("{elsewhere}/bulk/3"),
        "https://127.0.0.1/bulk/4".to_string(),
        format!("{}/bulk/5", origin.replace("http://", "http://user:pw@")),
        "//example.invalid/bulk/6".to_string(),
    ] {
        let err = client.resolve_bulk_data_uri(&ctx, &uri, 0).expect_err(&uri);
        let ClientError::Web(web) = &err else {
            panic!("{uri}: {err:?}");
        };
        assert_eq!(web.kind, ErrorKind::InvalidEndpoint, "{uri}: {web}");
    }
    assert!(elsewhere_seen.lock().unwrap().is_empty());
    assert_eq!(seen.lock().unwrap().len(), 2);
    assert!(
        client
            .endpoint
            .bulk_data_url_from_metadata(&format!("{elsewhere}/studies/1/metadata"), "bulk/7")
            .is_err()
    );
}
#[test]
fn credentials_never_follow_a_redirect_to_another_origin() {
    let (elsewhere, elsewhere_seen) = scripted_peer(Arc::new(|_seen: &Seen| {
        Answer::json(format!("[{}]", study_json(1)), &[])
    }));
    let target = format!("{elsewhere}/studies");
    let (origin, _) = scripted_peer(Arc::new(move |_seen: &Seen| Answer {
        status: 302,
        headers: vec![("Location".into(), target.clone())],
        body: Vec::new(),
    }));
    let client = Client {
        endpoint: Endpoint {
            base_url: origin,
            ..Default::default()
        },
        options: Options {
            bearer_token: "secret".into(),
            redirect_policy: RedirectPolicy::Authenticated,
            ..Options::default()
        },
    };
    let result = client.search_studies(&Ctx::background(), &Values::new());
    assert!(result.is_err(), "followed: {result:?}");
    let reached = elsewhere_seen.lock().unwrap();
    assert!(
        reached
            .iter()
            .all(|s| !s.headers.contains_key("authorization")),
        "the bearer token went to another origin"
    );
}
