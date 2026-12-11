use dicom_rust::net::ul::Ctx;
use dicom_rust::object::{DataSet, Element, ElementHeader, Object, Tag, Value, Vr};
use dicom_rust::pixel::pixeldata::extract_native_frames;
use dicom_rust::pixel::sample_format;
use dicom_rust::pixel::samples::stored_samples;
use dicom_rust::pixel::transcode::{
    DIAGNOSTIC_BIT_COUNT_MASKS, DIAGNOSTIC_BITS_ALLOCATED_12_AS_16, DIAGNOSTIC_HIGH_BIT_ZERO,
    DIAGNOSTIC_UNPACKED_12_BIT, DecodeRecovery, DecompressOptions, DecompressReport,
    JpegColorConversion, decompress_data_set_with_recovery, detectable_decode_recovery,
};
const EXPLICIT_LE: &str = "1.2.840.10008.1.2.1";
const EXPLICIT_BE: &str = "1.2.840.10008.1.2.2";
const IMPLICIT_LE: &str = "1.2.840.10008.1.2";
const TAG_HIGH_BIT: Tag = Tag::new(0x0028, 0x0102);
fn element(tag: Tag, vr: Vr, value: Vec<u8>) -> Element {
    Element {
        header: ElementHeader::new(tag, vr, value.len() as u32),
        value: Value::Raw(value),
    }
}
fn us(tag: Tag, value: u16, big_endian: bool) -> Element {
    let raw = if big_endian {
        value.to_be_bytes()
    } else {
        value.to_le_bytes()
    };
    element(tag, Vr::US, raw.to_vec())
}
fn image(
    big_endian: bool,
    (rows, columns): (u16, u16),
    (allocated, stored, high): (u16, u16, u16),
    pixel: Vec<u8>,
) -> Object {
    let mut ds = DataSet {
        elements: vec![
            us(Tag::new(0x0028, 0x0002), 1, big_endian),
            element(Tag::new(0x0028, 0x0004), Vr::CS, b"MONOCHROME2 ".to_vec()),
            us(Tag::new(0x0028, 0x0010), rows, big_endian),
            us(Tag::new(0x0028, 0x0011), columns, big_endian),
            us(Tag::new(0x0028, 0x0100), allocated, big_endian),
            us(Tag::new(0x0028, 0x0101), stored, big_endian),
            us(TAG_HIGH_BIT, high, big_endian),
            us(Tag::new(0x0028, 0x0103), 0, big_endian),
            element(Tag::new(0x7FE0, 0x0010), Vr::OW, pixel),
        ],
        item_offset: None,
    };
    ds.elements.sort_by_key(|e| e.tag());
    let mut obj = Object::from_data_set(ds);
    obj.set_value_big_endian(big_endian);
    obj
}
fn decoded(
    obj: &Object,
    source: &str,
    recovery: &DecodeRecovery,
) -> Result<(Vec<i32>, DecompressReport), String> {
    let mut report = DecompressReport::default();
    let (out, _) = decompress_data_set_with_recovery(
        obj,
        source,
        &DecompressOptions::default(),
        recovery,
        JpegColorConversion::default(),
        Some(&mut report),
    )
    .map_err(|e| e.to_string())?;
    let frames = extract_native_frames(&out).map_err(|e| e.to_string())?;
    let format = sample_format(&frames.metadata, out.value_big_endian());
    let samples = stored_samples::<i32>(&Ctx::background(), &frames.data[0], &format, 0)
        .map_err(|e| e.to_string())?;
    Ok((samples, report))
}
fn words(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}
#[test]
fn high_bit_zero_decodes_like_its_high_bit_eleven_twin() {
    let pixels = words(&[0x0000, 0x0123, 0x0fff, 0xf800, 0x5a5a, 0x0800]);
    let twin = image(false, (2, 3), (16, 12, 11), pixels.clone());
    let zero = image(false, (2, 3), (16, 12, 0), pixels);
    let (want, _) = decoded(&twin, EXPLICIT_LE, &DecodeRecovery::default()).unwrap();
    assert_eq!(want, [0x000, 0x123, 0xfff, 0x800, 0xa5a, 0x800]);
    let strict = decoded(&zero, EXPLICIT_LE, &DecodeRecovery::default()).unwrap_err();
    assert!(strict.contains("HighBit"), "{strict}");
    let repair = DecodeRecovery {
        repair_bit_count_masks: true,
        ..DecodeRecovery::default()
    };
    let (got, report) = decoded(&zero, EXPLICIT_LE, &repair).unwrap();
    assert_eq!(got, want);
    assert_eq!(report.diagnostics, [DIAGNOSTIC_HIGH_BIT_ZERO]);
    assert_eq!(report.reconciliations.len(), 1);
    let r = &report.reconciliations[0];
    assert_eq!(
        (r.attribute, r.tag, r.declared.as_str(), r.used.as_str()),
        ("HighBit", TAG_HIGH_BIT, "0", "11")
    );
    let (got, _) = decoded(&zero, EXPLICIT_LE, &detectable_decode_recovery()).unwrap();
    assert_eq!(got, want);
}
#[test]
fn high_bit_zero_repair_keeps_its_scope() {
    let repair = DecodeRecovery {
        repair_bit_count_masks: true,
        ..DecodeRecovery::default()
    };
    let pixels = vec![0u8; 12];
    let (_, report) = decoded(
        &image(false, (2, 3), (16, 1, 0), pixels.clone()),
        EXPLICIT_LE,
        &repair,
    )
    .unwrap();
    assert!(report.diagnostics.is_empty() && report.reconciliations.is_empty());
    for (bits, data) in [
        ((8, 12, 0), vec![0u8; 6]),
        ((16, 12, 0), vec![0u8; 6]),
        ((12, 12, 0), pixels.clone()),
    ] {
        let err = decoded(&image(false, (2, 3), bits, data), EXPLICIT_LE, &repair).unwrap_err();
        assert!(!err.is_empty(), "{bits:?}");
    }
    let (_, report) = decoded(
        &image(false, (2, 3), (16, 0x0fff, 0), pixels),
        EXPLICIT_LE,
        &repair,
    )
    .unwrap();
    assert_eq!(
        report.diagnostics,
        [DIAGNOSTIC_BIT_COUNT_MASKS, DIAGNOSTIC_HIGH_BIT_ZERO]
    );
    assert_eq!(report.reconciliations.len(), 2);
    let (samples, report) = decoded(
        &image(false, (2, 3), (32, 24, 0), vec![0xffu8; 24]),
        EXPLICIT_LE,
        &repair,
    )
    .unwrap();
    assert_eq!(report.diagnostics, [DIAGNOSTIC_HIGH_BIT_ZERO]);
    assert_eq!(samples, [0x00ff_ffff; 6]);
}
#[test]
fn bits_allocated_twelve_is_read_by_length() {
    let want: [i32; 6] = [0x000, 0x123, 0xfff, 0x800, 0xa5a, 0x001];
    let packed = vec![0x00, 0x30, 0x12, 0xff, 0x0f, 0x80, 0x5a, 0x1a, 0x00, 0x00];
    let as_words = |big_endian: bool| -> Vec<u8> {
        want.iter()
            .enumerate()
            .flat_map(|(i, &v)| {
                let word = v as u16 | ((i % 2) as u16) << 15;
                if big_endian {
                    word.to_be_bytes()
                } else {
                    word.to_le_bytes()
                }
            })
            .collect()
    };
    let unpack = DecodeRecovery {
        unpack_12_bit_packed: true,
        ..DecodeRecovery::default()
    };
    for (name, big_endian, syntax, pixel, diagnostic) in [
        (
            "packed",
            false,
            EXPLICIT_LE,
            packed.clone(),
            DIAGNOSTIC_UNPACKED_12_BIT,
        ),
        (
            "packed unpadded",
            false,
            IMPLICIT_LE,
            packed[..9].to_vec(),
            DIAGNOSTIC_UNPACKED_12_BIT,
        ),
        (
            "words",
            false,
            EXPLICIT_LE,
            as_words(false),
            DIAGNOSTIC_BITS_ALLOCATED_12_AS_16,
        ),
        (
            "words big endian",
            true,
            EXPLICIT_BE,
            as_words(true),
            DIAGNOSTIC_BITS_ALLOCATED_12_AS_16,
        ),
    ] {
        let obj = image(big_endian, (2, 3), (12, 12, 11), pixel);
        assert!(
            decoded(&obj, syntax, &DecodeRecovery::default()).is_err(),
            "{name}: strict decode read Bits Allocated 12"
        );
        let (got, report) =
            decoded(&obj, syntax, &unpack).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(got, want, "{name}");
        assert_eq!(report.diagnostics, [diagnostic], "{name}");
    }
    for (rows, size) in [(2, 8), (2, 11), (2, 13), (2, 14), (2, 18), (1, 4), (1, 5)] {
        let obj = image(false, (rows, 3), (12, 12, 11), vec![0u8; size]);
        let err = decoded(&obj, EXPLICIT_LE, &unpack).unwrap_err();
        assert!(
            err.starts_with("dicom: pixel data size does not match metadata")
                && err.contains("Bits Allocated 12"),
            "{rows}x3 samples in {size} bytes: {err}"
        );
    }
    let obj = image(false, (1, 3), (12, 12, 11), as_words(false)[..6].to_vec());
    let (got, _) = decoded(&obj, EXPLICIT_LE, &unpack).unwrap();
    assert_eq!(got, want[..3]);
}
