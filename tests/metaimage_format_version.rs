#![cfg(feature = "render")]
use dicom_rust::metaimage::{self, ReadOptions, Sentinel, WriteOptions};
const ROTATION: &str = "0 1 0 -1 0 0 0 0 1";
fn mha(lines: &[(&str, &str)]) -> Vec<u8> {
    let mut text = String::new();
    for (key, value) in lines {
        text.push_str(&format!("{key} = {value}\n"));
    }
    text.push_str("ElementType = MET_UCHAR\nElementDataFile = LOCAL\n");
    let mut out = text.into_bytes();
    out.extend(0u8..8);
    out
}
fn base() -> Vec<(&'static str, &'static str)> {
    vec![
        ("ObjectType", "Image"),
        ("NDims", "3"),
        ("BinaryData", "True"),
        ("BinaryDataByteOrderMSB", "False"),
        ("CompressedData", "False"),
        ("ElementSpacing", "0.5 1 2"),
        ("DimSize", "2 2 2"),
    ]
}
fn read(lines: &[(&str, &str)]) -> Result<metaimage::Image, metaimage::Error> {
    metaimage::read(&mha(lines), &ReadOptions::default())
}
fn affine(image: &metaimage::Image) -> [f64; 16] {
    image.volume.geometry.index_to_lps.0
}
const EXPECTED: [f64; 16] = [
    0.0, -1.0, 0.0, 10.0, 0.5, 0.0, 0.0, -20.0, 0.0, 0.0, 2.0, 30.0, 0.0, 0.0, 0.0, 1.0,
];
#[test]
fn version_1_takes_element_origin_and_direction() {
    let mut lines = base();
    lines.splice(
        1..1,
        [
            ("FileFormatVersion", "1"),
            ("TransformMatrix", "1 0 0 0 1 0 0 0 1"),
            ("Offset", "0 0 0"),
            ("CenterOfRotation", "0 0 0"),
            ("ElementOrigin", "10 -20 30"),
            ("ElementDirection", ROTATION),
        ],
    );
    let image = read(&lines).expect("version-1 file");
    assert_eq!(affine(&image), EXPECTED);
    assert_eq!(image.header.offset, vec![10.0, -20.0, 30.0]);
    assert_eq!(
        image.header.direction,
        vec![0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0]
    );
    assert!(image.warnings.is_empty(), "{:?}", image.warnings);
    let mut version0 = base();
    version0.splice(
        1..1,
        [("TransformMatrix", ROTATION), ("Offset", "10 -20 30")],
    );
    let old = read(&version0).expect("version-0 file");
    assert_eq!(old.volume, image.volume);
}
#[test]
fn version_0_ignores_element_origin_and_direction() {
    let mut lines = base();
    lines.splice(
        1..1,
        [
            ("TransformMatrix", ROTATION),
            ("Offset", "10 -20 30"),
            ("ElementOrigin", "1 2 3"),
            ("ElementDirection", "1 0 0 0 1 0 0 0 1"),
        ],
    );
    assert_eq!(affine(&read(&lines).expect("version-0 file")), EXPECTED);
    let mut explicit = lines.clone();
    explicit.insert(1, ("FileFormatVersion", "0"));
    assert_eq!(affine(&read(&explicit).expect("version 0 named")), EXPECTED);
}
#[test]
fn version_1_without_element_fields_falls_back_to_offset_and_matrix() {
    let mut lines = base();
    lines.splice(
        1..1,
        [
            ("FileFormatVersion", "1"),
            ("TransformMatrix", ROTATION),
            ("Offset", "10 -20 30"),
        ],
    );
    let image = read(&lines).expect("version-1 file without element fields");
    assert_eq!(affine(&image), EXPECTED);
    assert!(image.warnings.is_empty(), "{:?}", image.warnings);
}
#[test]
fn version_1_ignores_the_version_0_aliases() {
    let mut lines = base();
    lines.splice(
        1..1,
        [
            ("FileFormatVersion", "1"),
            ("Position", "7 8 9"),
            ("Orientation", ROTATION),
        ],
    );
    let image = read(&lines).expect("version-1 file with aliases");
    let a = affine(&image);
    assert_eq!(
        a,
        [
            0.5, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 1.0
        ]
    );
}
#[test]
fn version_1_parent_transform_is_reported_when_not_identity() {
    let mut lines = base();
    lines.splice(
        1..1,
        [
            ("FileFormatVersion", "1"),
            ("TransformMatrix", "1 0 0 0 1 0 0 0 1"),
            ("Offset", "5 0 0"),
            ("ElementOrigin", "10 -20 30"),
            ("ElementDirection", ROTATION),
        ],
    );
    let image = read(&lines).expect("version-1 file in a scene");
    assert_eq!(affine(&image), EXPECTED);
    assert_eq!(
        image.warnings,
        vec![metaimage::WARNING_PARENT_TRANSFORM_IGNORED.to_string()]
    );
    lines[3] = ("Offset", "0 0 0");
    lines[2] = ("TransformMatrix", "0 1 0 1 0 0 0 0 1");
    let image = read(&lines).expect("version-1 file with a rotated parent");
    assert_eq!(affine(&image), EXPECTED);
    assert_eq!(
        image.warnings,
        vec![metaimage::WARNING_PARENT_TRANSFORM_IGNORED.to_string()]
    );
}
#[test]
fn version_1_element_fields_are_checked() {
    let mut lines = base();
    lines.splice(
        1..1,
        [("FileFormatVersion", "1"), ("ElementOrigin", "10 -20")],
    );
    let err = read(&lines).expect_err("short ElementOrigin");
    assert!(err.is(Sentinel::MalformedHeader), "{err}");
    assert_eq!(
        err.to_string(),
        "metaimage: malformed header: ElementOrigin has 2 values, want 3"
    );
    lines[2] = ("ElementDirection", "1 0 0 0 1 0 0 0 nan");
    let err = read(&lines).expect_err("NaN in ElementDirection");
    assert!(err.is(Sentinel::MalformedHeader), "{err}");
}
#[test]
fn unknown_format_versions_are_refused() {
    for (value, sentinel) in [
        ("2", Sentinel::Unsupported),
        ("-1", Sentinel::MalformedHeader),
        ("one", Sentinel::MalformedHeader),
    ] {
        let mut lines = base();
        lines.insert(1, ("FileFormatVersion", value));
        let err = read(&lines).expect_err(value);
        assert!(err.is(sentinel), "{value}: {err}");
    }
}
#[test]
fn writer_keeps_version_0_and_refuses_the_version_1_keys_as_extra_fields() {
    let mut lines = base();
    lines.splice(
        1..1,
        [
            ("FileFormatVersion", "1"),
            ("ElementOrigin", "10 -20 30"),
            ("ElementDirection", ROTATION),
        ],
    );
    let image = read(&lines).expect("version-1 file");
    let written = metaimage::write(&image.volume, &WriteOptions::default()).expect("write");
    let text = String::from_utf8_lossy(&written);
    assert!(!text.contains("FileFormatVersion"), "{text}");
    let again = metaimage::read(&written, &ReadOptions::default()).expect("read back");
    assert_eq!(again.volume.geometry, image.volume.geometry);
    for key in ["FileFormatVersion", "ElementOrigin", "elementdirection"] {
        let mut options = WriteOptions::default();
        options.fields.insert(key.to_string(), "1".to_string());
        let err = metaimage::write(&image.volume, &options).expect_err(key);
        assert!(err.is(Sentinel::MalformedHeader), "{key}: {err}");
    }
}
