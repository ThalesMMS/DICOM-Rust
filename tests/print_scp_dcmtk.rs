#![cfg(feature = "net")]
use dicom_rust::net::ul;
use dicom_rust::object::{self, Element, ElementHeader, Object, Tag, Value, Vr};
use dicom_rust::printmgmt as pm;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;
const SC: &str = "1.2.840.10008.5.1.4.1.1.7";
const STORED_PRINT: &str = "1.2.840.10008.5.1.1.27";
const HARDCOPY_GRAYSCALE: &str = "1.2.840.10008.5.1.1.29";
const UID_ROOT: &str = "1.2.826.0.1.3680043.10.1337.595";
fn tool(name: &str) -> PathBuf {
    let exe = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    match std::env::var_os("DCMTK_BIN") {
        Some(dir) => Path::new(&dir).join(exe),
        None => PathBuf::from(exe),
    }
}
fn tools_present() -> bool {
    let missing: Vec<&str> = ["dcmpsprt", "dcmprscu", "echoscu"]
        .into_iter()
        .filter(|t| {
            Command::new(tool(t))
                .arg("--version")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_err()
        })
        .collect();
    if missing.is_empty() {
        return true;
    }
    let note = format!("print_scp_dcmtk: not run, missing {}", missing.join(", "));
    assert!(
        std::env::var_os("DICOM_RUST_REQUIRE_DCMTK").is_none(),
        "{note}"
    );
    eprintln!("{note}");
    false
}
struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!(
            "dicom-rust-print-dcmtk-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("db")).expect("scratch");
        Scratch(dir)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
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
fn write_image(dir: &Path, n: u32) -> PathBuf {
    let mut o = Object::from_elements(vec![
        text(Tag::new(0x0008, 0x0016), Vr::UI, SC),
        text(
            Tag::new(0x0008, 0x0018),
            Vr::UI,
            &format!("{UID_ROOT}.1.{n}"),
        ),
        text(Tag::new(0x0008, 0x0020), Vr::DA, "20260102"),
        text(Tag::new(0x0008, 0x0060), Vr::CS, "OT"),
        text(Tag::new(0x0008, 0x0064), Vr::CS, "WSD"),
        text(Tag::new(0x0010, 0x0010), Vr::PN, "PHANTOM^FILM"),
        text(Tag::new(0x0010, 0x0020), Vr::LO, "SYN-595"),
        text(Tag::new(0x0020, 0x000D), Vr::UI, UID_ROOT),
        text(Tag::new(0x0020, 0x000E), Vr::UI, &format!("{UID_ROOT}.1")),
        text(Tag::new(0x0020, 0x0010), Vr::SH, "1"),
        text(Tag::new(0x0020, 0x0011), Vr::IS, "1"),
        text(Tag::new(0x0020, 0x0013), Vr::IS, &n.to_string()),
        text(Tag::new(0x0028, 0x0004), Vr::CS, "MONOCHROME2"),
    ]);
    for (element, value) in [
        (0x0002u16, 1u16),
        (0x0010, 48),
        (0x0011, 64),
        (0x0100, 8),
        (0x0101, 8),
        (0x0102, 7),
        (0x0103, 0),
    ] {
        o.set_us(Tag::new(0x0028, element), &[value]);
    }
    let raw: Vec<u8> = (0..64u32 * 48)
        .map(|i| ((i * (n + 2)) % 251) as u8)
        .collect();
    o.put(Element {
        header: ElementHeader::new(Tag::PIXEL_DATA, Vr::OB, raw.len() as u32),
        value: Value::Raw(raw),
    });
    let file = object::File {
        preamble: Vec::new(),
        meta: Object::new(),
        dataset: o,
        transfer_syntax: object::transfer::EXPLICIT_VR_LITTLE_ENDIAN,
        partial_read: None,
        incomplete_pixel_data: None,
    };
    let path = dir.join(format!("image{n}.dcm"));
    std::fs::write(&path, object::writer::write_file(&file).expect("encode")).expect("image");
    path
}
fn run(dir: &Path, program: &str, args: &[&str]) {
    let out = Command::new(tool(program))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|e| panic!("run {program}: {e}"));
    assert!(
        out.status.success(),
        "{program} {args:?} failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
fn kept(dir: &Path, sop_class: &str) -> Vec<(String, Object)> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir.join("db"))
        .expect("database folder")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    paths.sort();
    let mut out = Vec::new();
    for path in paths {
        let Ok(file) = object::open_file(&path) else {
            continue;
        };
        let class = file
            .dataset
            .get_string(Tag::new(0x0008, 0x0016))
            .unwrap_or_default();
        if class.trim_end_matches(['\0', ' ']) == sop_class {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            out.push((name, file.dataset));
        }
    }
    out
}
fn config(port: u16) -> String {
    format!(
        "[[GENERAL]]\n[APPLICATION]\nLogDirectory = log\nLogLevel = WARN\n\
         [DATABASE]\nDirectory = db\n\
         [NETWORK]\nAetitle = DCMTK_SCU\nImplicitOnly = false\nDisableNewVRs = false\n\
         [PRINT]\nDirectory = spool\nDetailedLog = false\nBinaryLog = false\n\
         MinPrintResolution = 0\\0\nMaxPrintResolution = 8192\\8192\nDefaultIllumination = 2000\n\
         DefaultReflection = 10\n\
         [[COMMUNICATION]]\n[FILMS]\nAetitle = FILMS\n\
         Description = Receiving print SCP\nHostname = 127.0.0.1\nPort = {port}\n\
         Type = PRINTER\nBorderDensity = BLACK\\WHITE\n\
         DisableNewVRs = false\nDisplayFormat=1,1\\1,2\\2,1\\2,2\\2,3\\3,3\n\
         EmptyImageDensity = BLACK\\WHITE\nFilmDestination = MAGAZINE\\PROCESSOR\n\
         FilmSizeID = 8INX10IN\\10INX12IN\\14INX17IN\nImplicitOnly = false\n\
         MagnificationType = REPLICATE\\BILINEAR\\CUBIC\\NONE\nMaxDensity = 320\n\
         MaxPDU = 32768\nMediumType = PAPER\\CLEAR FILM\\BLUE FILM\nMinDensity = 20\n\
         OmitSOPClassUIDFromCreateResponse = false\nPresentationLUTMatchRequired = false\n\
         PresentationLUTinFilmSession = false\nResolutionID = STANDARD\\HIGH\n\
         SmoothingType = NONE\nSupports12Bit = true\nSupportsDecimateCrop = false\n\
         SupportsImageSize = false\nSupportsPresentationLUT = false\nSupportsTrim = false\n"
    )
}
#[test]
#[ignore = "starts DCMTK tools"]
fn dcmprscu_sends_a_2x2_film_that_is_kept_byte_for_byte() {
    if !tools_present() {
        return;
    }
    let scratch = Scratch::new("film");
    let dir = scratch.0.clone();
    let spool = pm::Spool::new(dir.join("jobs"));
    let kept_in = spool.clone();
    let server = pm::PrintListener::start(
        pm::PrintListenerOptions {
            ae_title: "FILMS".into(),
            require_matching_called_ae: true,
            ..Default::default()
        },
        Arc::new(move |assoc: &ul::Association| {
            Arc::new(pm::SpoolBackend::new(
                kept_in.clone(),
                pm::JobOrigin::of(assoc, "FILMS"),
            )) as Arc<dyn pm::Backend>
        }),
    )
    .expect("listener");
    let port = server.local_addr().expect("address").port();
    std::fs::write(dir.join("print.cfg"), config(port)).expect("configuration");
    run(
        &dir,
        "echoscu",
        &[
            "-aet",
            "DCMTK_SCU",
            "-aec",
            "FILMS",
            "127.0.0.1",
            &port.to_string(),
        ],
    );
    let images: Vec<String> = (1..=4)
        .map(|n| {
            write_image(&dir, n)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
        .collect();
    let mut args = vec![
        "-c",
        "print.cfg",
        "-p",
        "FILMS",
        "--layout",
        "2",
        "2",
        "--filmsize",
        "14INX17IN",
        "--landscape",
    ];
    args.extend(images.iter().map(String::as_str));
    run(&dir, "dcmpsprt", &args);
    let stored_print = kept(&dir, STORED_PRINT);
    assert_eq!(stored_print.len(), 1, "one Stored Print object");
    let hardcopies = kept(&dir, HARDCOPY_GRAYSCALE);
    assert_eq!(hardcopies.len(), 4, "four Hardcopy Grayscale images");
    let job_file = format!("db/{}", stored_print[0].0);
    run(
        &dir,
        "dcmprscu",
        &[
            "-c",
            "print.cfg",
            "-p",
            "FILMS",
            "--label",
            "PHANTOM FILM",
            "--owner",
            "SYNTH",
            "--medium-type",
            "BLUE FILM",
            "--destination",
            "MAGAZINE",
            "--priority",
            "MED",
            "--copies",
            "1",
            &job_file,
        ],
    );
    server.stop(Duration::from_secs(5));
    let names = spool.list().expect("list");
    assert_eq!(names.len(), 1, "one stored job");
    let stored = spool.load(&names[0]).expect("load");
    assert_eq!(stored.origin.calling_ae_title, "DCMTK_SCU");
    assert_eq!(stored.origin.called_ae_title, "FILMS");
    assert_eq!(stored.origin.remote_address, "127.0.0.1");
    let job = &stored.job;
    assert_eq!(job.session.label, "PHANTOM FILM");
    assert_eq!(job.session.owner_id, "SYNTH");
    assert_eq!(job.session.medium_type, "BLUE FILM");
    assert_eq!(job.session.film_destination, "MAGAZINE");
    assert_eq!(job.session.print_priority, "MED");
    assert_eq!(job.film_boxes.len(), 1);
    let film = &job.film_boxes[0];
    assert_eq!((film.columns, film.rows), (2, 2), "STANDARD\\2,2");
    assert_eq!(film.presentation.film_size_id, "14INX17IN");
    assert_eq!(film.presentation.film_orientation, "LANDSCAPE");
    assert_eq!(film.image_boxes.len(), 4);
    let content = stored_print[0]
        .1
        .get_sequence(Tag::new(0x2130, 0x0040))
        .expect("Image Box Content Sequence");
    assert_eq!(content.len(), 4);
    for item in content {
        let position = item
            .get_int(Tag::new(0x2020, 0x0010))
            .expect("Image Box Position");
        let reference = item
            .get_sequence(Tag::new(0x0008, 0x1140))
            .and_then(|s| s.first().cloned())
            .and_then(|r| r.get_uid(Tag::new(0x0008, 0x1155)))
            .expect("referenced image");
        let hardcopy = hardcopies
            .iter()
            .map(|(_, o)| o)
            .find(|o| o.get_uid(Tag::new(0x0008, 0x0018)).as_deref() == Some(reference.as_str()))
            .expect("hardcopy image of the box");
        let ib = film
            .image_boxes
            .iter()
            .find(|b| b.position == position)
            .expect("image box");
        let polarity = item
            .get_string(Tag::new(0x2020, 0x0020))
            .unwrap_or_default();
        let polarity = polarity.trim();
        if !polarity.is_empty() {
            assert_eq!(ib.polarity, polarity, "polarity of box {position}");
        }
        let got = ib.image.as_ref().expect("image");
        assert_eq!(
            Some(got.rows),
            hardcopy.get_int(Tag::new(0x0028, 0x0010)).ok(),
            "rows of box {position}"
        );
        assert_eq!(
            Some(got.columns),
            hardcopy.get_int(Tag::new(0x0028, 0x0011)).ok(),
            "columns of box {position}"
        );
        assert_eq!(
            Some(got.bits),
            hardcopy.get_int(Tag::new(0x0028, 0x0101)).ok(),
            "bits stored of box {position}"
        );
        let want = hardcopy.get_raw(Tag::PIXEL_DATA).expect("hardcopy pixels");
        assert_eq!(got.pixel_data.len(), want.len(), "box {position}");
        assert!(got.pixel_data == want, "pixels of box {position} differ");
    }
}
