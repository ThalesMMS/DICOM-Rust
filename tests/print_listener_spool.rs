#![cfg(feature = "net")]
use dicom_rust::net::ul::{self, Ctx};
use dicom_rust::printmgmt as pm;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!(
            "dicom-rust-print-spool-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch");
        Scratch(dir)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn listener(spool: &pm::Spool, name: &str, options: pm::PrintListenerOptions) -> pm::PrintListener {
    let (spool, name) = (spool.clone(), name.to_string());
    pm::PrintListener::start(
        pm::PrintListenerOptions {
            ae_title: name.clone(),
            ..options
        },
        Arc::new(move |assoc: &ul::Association| {
            Arc::new(pm::SpoolBackend::new(
                spool.clone(),
                pm::JobOrigin::of(assoc, &name),
            )) as Arc<dyn pm::Backend>
        }),
    )
    .expect("listener")
}
fn image(seed: u8, columns: usize, rows: usize) -> pm::Image {
    let pix: Vec<u8> = (0..columns * rows)
        .map(|i| (i as u8).wrapping_mul(3).wrapping_add(seed))
        .collect();
    pm::image_from_gray(columns, rows, columns, &pix)
}
fn film(reverse: bool) -> pm::Film {
    pm::Film {
        session: pm::FilmSessionPresentation {
            number_of_copies: 1,
            print_priority: "MED".into(),
            medium_type: "BLUE FILM".into(),
            film_destination: "MAGAZINE".into(),
            label: "PHANTOM^SHEET".into(),
            owner_id: "SYNTH".into(),
            ..Default::default()
        },
        columns: 2,
        rows: 2,
        presentation: pm::FilmBoxPresentation {
            film_orientation: "LANDSCAPE".into(),
            film_size_id: "14INX17IN".into(),
            magnification_type: "NONE".into(),
            border_density: "BLACK".into(),
            empty_image_density: "BLACK".into(),
            ..Default::default()
        },
        polarity: if reverse { "REVERSE" } else { "NORMAL" }.into(),
        images: vec![
            Some(image(1, 64, 48)),
            Some(image(2, 64, 48)),
            Some(image(3, 64, 48)),
            Some(image(4, 64, 48)),
        ],
        ..Default::default()
    }
}
fn send(port: u16, calling: &str, called: &str, film: &pm::Film) -> pm::Result<pm::FilmResult> {
    let assoc = ul::dial(
        &format!("127.0.0.1:{port}"),
        ul::DialOptions {
            called_ae_title: called.into(),
            calling_ae_title: calling.into(),
            contexts: pm::presentation_contexts(false),
            ..Default::default()
        },
    )
    .map_err(|e| pm::Error::Other(e.to_string()))?;
    let client = pm::Client::new(&assoc, false);
    let ctx = Ctx::background().with_timeout(Duration::from_secs(20));
    let (result, err) = client.print_film(&ctx, film);
    let _ = assoc.release(Some(&ctx));
    assoc.close();
    err.map(|()| result)
}
#[test]
fn a_2x2_film_is_kept_as_received() {
    let scratch = Scratch::new("kept");
    let spool = pm::Spool::new(scratch.0.join("jobs"));
    let server = listener(&spool, "FILMS", pm::PrintListenerOptions::default());
    let port = server.local_addr().expect("address").port();
    let sent = film(true);
    let result = send(port, "CT_ROOM_1", "FILMS", &sent).expect("print");
    assert!(result.printed);
    server.stop(Duration::from_secs(5));
    assert!(!server.running());
    let names = spool.list().expect("list");
    assert_eq!(names.len(), 1);
    let stored = spool.load(&names[0]).expect("load");
    assert_eq!(stored.origin.calling_ae_title, "CT_ROOM_1");
    assert_eq!(stored.origin.called_ae_title, "FILMS");
    assert_eq!(stored.origin.remote_address, "127.0.0.1");
    assert_eq!(stored.origin.receiver, "FILMS");
    let job = &stored.job;
    assert_eq!(job.calling_ae_title, "CT_ROOM_1");
    assert_eq!(job.session, sent.session);
    assert_eq!(job.film_boxes.len(), 1);
    let box0 = &job.film_boxes[0];
    assert_eq!((box0.columns, box0.rows), (2, 2));
    assert_eq!(box0.presentation.film_size_id, "14INX17IN");
    assert_eq!(box0.presentation.film_orientation, "LANDSCAPE");
    assert_eq!(box0.image_boxes.len(), 4);
    for (i, ib) in box0.image_boxes.iter().enumerate() {
        assert_eq!(ib.position, i as i64 + 1);
        assert_eq!(ib.polarity, "REVERSE");
        let got = ib.image.as_ref().expect("image");
        let want = sent.images[i].as_ref().expect("sent");
        assert_eq!((got.rows, got.columns, got.bits), (48, 64, 8));
        assert_eq!(got.photometric, "MONOCHROME2");
        assert_eq!(got.pixel_data, want.pixel_data, "box {}", i + 1);
    }
    let header = spool.load_header(&names[0]).expect("header");
    assert!(
        header.job.film_boxes[0].image_boxes[0]
            .image
            .as_ref()
            .is_some_and(|i| i.pixel_data.is_empty() && i.columns == 64)
    );
    let sheet = pm::compose_sheet(box0, pm::SheetOptions::default()).expect("sheet");
    assert!(!sheet.color);
    assert!(sheet.columns > sheet.rows, "landscape");
    let ratio = sheet.columns as f64 / sheet.rows as f64;
    assert!((ratio - 17.0 / 14.0).abs() < 0.02, "{ratio}");
    for (i, placed) in sheet.placed.iter().enumerate() {
        let p = placed.expect("placed");
        let want = &sent.images[i].as_ref().expect("sent").pixel_data;
        for y in 0..p.rows {
            for x in 0..p.columns {
                assert_eq!(
                    sheet.pixels[(p.y + y) * sheet.columns + p.x + x],
                    255 - want[y * p.columns + x]
                );
            }
        }
    }
    let (a, b, c) = (
        sheet.placed[0].expect("1"),
        sheet.placed[1].expect("2"),
        sheet.placed[2].expect("3"),
    );
    assert!(b.x > a.x && b.y == a.y, "position 2 is right of position 1");
    assert!(c.y > a.y && c.x == a.x, "position 3 is below position 1");
    let raw = spool.job_dir(&names[0]).join("film001-box002.raw");
    let mut bytes = std::fs::read(&raw).expect("pixel file");
    bytes[0] ^= 0xFF;
    std::fs::write(&raw, bytes).expect("rewrite");
    assert!(spool.load(&names[0]).is_err());
    spool.remove(&names[0]).expect("remove");
    assert!(spool.list().expect("list").is_empty());
}
#[test]
fn two_listeners_receive_at_the_same_time() {
    let scratch = Scratch::new("two");
    let spool = pm::Spool::new(scratch.0.join("jobs"));
    let first = listener(&spool, "FILMS_A", pm::PrintListenerOptions::default());
    let second = listener(&spool, "FILMS_B", pm::PrintListenerOptions::default());
    let ports = [
        first.local_addr().expect("address").port(),
        second.local_addr().expect("address").port(),
    ];
    assert_ne!(ports[0], ports[1]);
    let threads: Vec<_> = [
        (ports[0], "US_ROOM", "FILMS_A"),
        (ports[1], "MR_ROOM", "FILMS_B"),
    ]
    .into_iter()
    .map(|(port, calling, called)| {
        std::thread::spawn(move || send(port, calling, called, &film(false)).map(|r| r.printed))
    })
    .collect();
    for t in threads {
        assert!(t.join().expect("thread").expect("print"));
    }
    first.stop(Duration::from_secs(5));
    second.stop(Duration::from_secs(5));
    let mut seen: Vec<(String, String, String)> = spool
        .list()
        .expect("list")
        .iter()
        .map(|n| spool.load_header(n).expect("header").origin)
        .map(|o| (o.receiver, o.calling_ae_title, o.remote_address))
        .collect();
    seen.sort();
    assert_eq!(
        seen,
        vec![
            ("FILMS_A".into(), "US_ROOM".into(), "127.0.0.1".into()),
            ("FILMS_B".into(), "MR_ROOM".into(), "127.0.0.1".into()),
        ]
    );
}
#[test]
fn a_refused_origin_stores_nothing_and_a_taken_port_is_reported() {
    let scratch = Scratch::new("refused");
    let spool = pm::Spool::new(scratch.0.join("jobs"));
    let rejected = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = rejected.clone();
    let server = listener(
        &spool,
        "FILMS",
        pm::PrintListenerOptions {
            admission: Some(Arc::new(|_: &Ctx, request: &ul::AdmissionRequest| {
                (request.calling_ae_title.trim() != "CT_ROOM_1").then(ul::reject_calling_ae_title)
            })),
            on_rejection: Some(Arc::new(move |r: &ul::RejectedAssociation| {
                seen.lock().unwrap().push(r.calling_ae_title.clone());
            })),
            ..Default::default()
        },
    );
    let port = server.local_addr().expect("address").port();
    assert!(send(port, "STRANGER", "FILMS", &film(false)).is_err());
    assert!(spool.list().expect("list").is_empty());
    assert_eq!(*rejected.lock().unwrap(), vec!["STRANGER".to_string()]);
    assert!(send(port, "CT_ROOM_1", "FILMS", &film(false)).is_ok());
    assert_eq!(spool.list().expect("list").len(), 1);
    let taken = pm::PrintListener::start(
        pm::PrintListenerOptions {
            address: format!("127.0.0.1:{port}"),
            ae_title: "OTHER".into(),
            ..Default::default()
        },
        Arc::new(|_: &ul::Association| Arc::new(pm::MemoryBackend::new(1)) as Arc<dyn pm::Backend>),
    );
    let err = taken.err().expect("taken port");
    assert!(
        err.dimse_error()
            .is_some_and(|e| e.is_ul(ul::Kind::AddressInUse)),
        "{err}"
    );
    assert!(server.running());
    assert!(send(port, "CT_ROOM_1", "FILMS", &film(false)).is_ok());
    server.stop(Duration::from_secs(5));
}
#[test]
fn an_interrupted_store_is_not_listed() {
    let scratch = Scratch::new("partial");
    let spool = pm::Spool::new(scratch.0.join("jobs"));
    std::fs::create_dir_all(spool.root().join(".incoming-20260101T000000-abc")).expect("partial");
    std::fs::create_dir_all(spool.root().join("20260101T000000-nomanifest")).expect("empty");
    assert!(spool.list().expect("list").is_empty());
    assert_eq!(spool.discard_incomplete().expect("discard"), 1);
    assert!(!spool.root().join(".incoming-20260101T000000-abc").exists());
}
#[test]
fn a_colour_image_box_is_laid_out_from_its_planes() {
    let rgba = [200u8, 10, 20, 255, 5, 15, 250, 255];
    let film = pm::FilmBox {
        color: true,
        columns: 1,
        rows: 1,
        image_boxes: vec![pm::ImageBox {
            position: 1,
            polarity: "NORMAL".into(),
            image: Some(pm::image_from_rgba(2, 1, 8, &rgba)),
            ..Default::default()
        }],
        ..Default::default()
    };
    let sheet = pm::compose_sheet(
        &film,
        pm::SheetOptions {
            grid_only: true,
            ..Default::default()
        },
    )
    .expect("sheet");
    assert!(sheet.color);
    let at = sheet.placed[0].expect("placed");
    assert_eq!((at.columns, at.rows), (2, 1));
    let start = (at.y * sheet.columns + at.x) * 3;
    assert_eq!(sheet.pixels[start..start + 6], [200, 10, 20, 5, 15, 250]);
}
#[test]
fn numbered_annotations_requested_width_and_job_lut() {
    let mut film = pm::FilmBox {
        columns: 1,
        rows: 1,
        presentation: pm::FilmBoxPresentation {
            film_size_id: "24CMX24CM".into(),
            presentation_lut_uid: "1.2.3".into(),
            ..Default::default()
        },
        image_boxes: vec![pm::ImageBox {
            position: 1,
            image: Some(image(50, 64, 64)),
            presentation: pm::ImageBoxPresentation {
                requested_width_mm: 120.,
                ..Default::default()
            },
            ..Default::default()
        }],
        annotation_boxes: vec![pm::AnnotationBox {
            position: 2,
            text: "ABC".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let options = pm::SheetOptions {
        border: -1,
        ..Default::default()
    };
    assert!(pm::compose_sheet(&film, options).is_err());
    let lut = pm::PresentationLutInstance {
        sop_instance_uid: "1.2.3".into(),
        lut: pm::PresentationLut {
            shape: "LIN OD".into(),
            ..Default::default()
        },
    };
    let table = lut
        .lut
        .display_lut(8, &film.presentation.native_print_density().unwrap(), None)
        .unwrap();
    let sheet = pm::compose_job_sheet(&film, std::slice::from_ref(&lut), options).unwrap();
    let pos = sheet.placed[0].as_ref().unwrap();
    assert_eq!((pos.x, pos.y, pos.columns, pos.rows), (16, 16, 32, 32));
    assert_eq!(sheet.rows, 81);
    assert!(sheet.pixels[64 * 64..].contains(&255));
    let data = &film.image_boxes[0].image.as_ref().unwrap().pixel_data;
    for y in 0..32 {
        for x in 0..32 {
            let expected = table.lookup(data[(y * 2 + 1) * 64 + x * 2 + 1] as i64);
            assert_eq!(sheet.pixels[(16 + y) * 64 + x + 16], (expected >> 8) as u8);
        }
    }
    film.annotation_boxes[0].position = 1;
    let top = pm::compose_job_sheet(&film, &[lut], options).unwrap();
    assert_eq!(top.pixels[..17 * 64], sheet.pixels[64 * 64..]);
    assert_eq!(top.pixels[17 * 64..], sheet.pixels[..64 * 64]);
}
