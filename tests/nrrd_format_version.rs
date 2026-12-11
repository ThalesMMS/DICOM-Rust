#![cfg(feature = "render")]
use dicom_rust::nrrd::{self, ReadOptions, Sentinel};
fn file(magic: &str, lines: &[&str], payload: &[u8]) -> Vec<u8> {
    let mut text = format!("{magic}\n");
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    text.push('\n');
    let mut out = text.into_bytes();
    out.extend_from_slice(payload);
    out
}
const VOLUME: [&str; 8] = [
    "type: uint8",
    "dimension: 3",
    "space: left-posterior-superior",
    "sizes: 2 2 2",
    "space directions: (0.5,0,0) (0,1,0) (0,0,2)",
    "kinds: domain domain domain",
    "encoding: raw",
    "space origin: (10,-20,30)",
];
fn read(data: &[u8]) -> Result<nrrd::Image, nrrd::Error> {
    nrrd::read(data, &ReadOptions::default())
}
#[test]
fn nrrd0006_reads_as_nrrd0005() {
    let payload: Vec<u8> = (0u8..8).collect();
    let old = read(&file("NRRD0005", &VOLUME, &payload)).expect("NRRD0005");
    let new = read(&file("NRRD0006", &VOLUME, &payload)).expect("NRRD0006");
    assert_eq!(new.header.version, 6);
    assert_eq!(old.header.version, 5);
    assert_eq!(new.volume, old.volume);
    assert_eq!(new.warnings, old.warnings);
}
#[test]
fn nrrd0006_with_gzip_reads() {
    let payload: Vec<u8> = (0u8..8).collect();
    let mut gz = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    gz.extend_from_slice(&[1, 8, 0, 0xf7, 0xff]);
    gz.extend_from_slice(&payload);
    gz.extend_from_slice(&crc32(&payload).to_le_bytes());
    gz.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    let mut lines = VOLUME;
    lines[6] = "encoding: gzip";
    let image = read(&file("NRRD0006", &lines, &gz)).expect("NRRD0006 gzip");
    let raw = read(&file("NRRD0006", &VOLUME, &payload)).expect("NRRD0006 raw");
    assert_eq!(image.volume, raw.volume);
}
fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}
#[test]
fn other_magics_stay_refused() {
    for magic in ["NRRD0000", "NRRD0007", "NRRD0009", "NRRD00006"] {
        let err = read(&file(magic, &VOLUME, &[0; 8])).expect_err(magic);
        assert!(err.is(Sentinel::NotNrrd), "{magic}: {err}");
    }
}
#[test]
fn zero_run_length_encoding_is_unsupported() {
    let mut lines = VOLUME;
    lines[6] = "encoding: zrl";
    let err = read(&file("NRRD0006", &lines, &[0; 8])).expect_err("zrl");
    assert!(err.is(Sentinel::Unsupported), "{err}");
    assert_eq!(
        err.to_string(),
        "nrrd: unsupported feature: encoding \"zrl\""
    );
}
#[test]
fn two_dimensional_spaces_have_no_patient_space() {
    for space in ["right-up", "right-down", "Right-Up"] {
        let lines = [
            "type: uint8",
            "dimension: 2",
            &format!("space: {space}"),
            "sizes: 2 2",
            "space directions: (1,0) (0,1)",
            "encoding: raw",
        ];
        let data = file("NRRD0006", &lines, &[0; 4]);
        let err = read(&data).expect_err(space);
        assert!(err.is(Sentinel::NoPatientSpace), "{space}: {err}");
        let lenient = ReadOptions {
            allow_non_anatomical_space: true,
            ..ReadOptions::default()
        };
        let err = nrrd::read(&data, &lenient).expect_err(space);
        assert!(err.is(Sentinel::Unsupported), "{space}: {err}");
        assert_eq!(
            err.to_string(),
            "nrrd: unsupported feature: space dimension 2"
        );
    }
}
#[test]
fn per_file_skip_lists_are_unsupported() {
    let dir = std::env::temp_dir().join(format!("nrrd-skiplist-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temporary directory");
    for data_file in ["SKIPLIST", "SKIPLIST 2"] {
        let mut lines: Vec<String> = VOLUME.iter().map(|s| s.to_string()).collect();
        lines.push(format!("data file: {data_file}"));
        let mut text = String::from("NRRD0006\n");
        for line in &lines {
            text.push_str(line);
            text.push('\n');
        }
        let path = dir.join("volume.nhdr");
        std::fs::write(&path, text).expect("header");
        std::fs::write(dir.join("SKIPLIST"), [0u8; 8]).expect("decoy data file");
        let err = nrrd::read_file(&path, &ReadOptions::default()).expect_err(data_file);
        assert!(err.is(Sentinel::Unsupported), "{data_file}: {err}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn a_vector_axis_and_a_list_axis_are_refused_by_kind() {
    let lines = [
        "type: float",
        "dimension: 5",
        "space: left-posterior-superior",
        "sizes: 3 2 2 2 2",
        "space directions: none (1,0,0) (0,1,0) (0,0,1) none",
        "kinds: vector domain domain domain list",
        "endian: little",
        "encoding: raw",
        "space origin: (0,0,0)",
    ];
    for magic in ["NRRD0005", "NRRD0006"] {
        let err = read(&file(magic, &lines, &[0; 3 * 8 * 2 * 4])).expect_err(magic);
        assert!(err.is(Sentinel::Unsupported), "{magic}: {err}");
        assert_eq!(
            err.to_string(),
            "nrrd: unsupported feature: more than one non-spatial axis"
        );
    }
    let vector = [
        "type: float",
        "dimension: 4",
        "space: left-posterior-superior",
        "sizes: 3 2 2 2",
        "space directions: none (1,0,0) (0,1,0) (0,0,1)",
        "kinds: vector domain domain domain",
        "endian: little",
        "encoding: raw",
        "space origin: (0,0,0)",
    ];
    let image = read(&file("NRRD0006", &vector, &[0; 3 * 8 * 4])).expect("vector volume");
    assert_eq!(image.volume.dimensions, [2, 2, 2, 3]);
    assert_eq!(image.non_spatial_axis, 0);
}
