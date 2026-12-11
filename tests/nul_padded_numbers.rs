use dicom_rust::display::{self, LutOptions};
use dicom_rust::object::deferred::DeferOptions;
use dicom_rust::object::frame_sink::{FrameSinkFn, ReadSinks, read_file_with_sinks};
use dicom_rust::object::frame_writer::{FrameSource, FrameWriteOptions, write_file_frames};
use dicom_rust::object::{
    self, DataSet, Element, ElementHeader, File, Object, ReadFileOptions, Tag, Value, Vr,
};
use dicom_rust::pixel::pixeldata::{extract_metadata, extract_native_frames};
use std::cell::Cell;
use std::rc::Rc;
const SIDE: usize = 2;
const FRAMES: usize = 3;
const NUMBER_OF_FRAMES: Tag = Tag::new(0x0028, 0x0008);
const SOP_CLASS: &str = "1.2.840.10008.5.1.4.1.1.12.1";
const SOP_INSTANCE: &str = "1.2.826.0.1.3680043.10.1.1";
fn element(tag: Tag, vr: Vr, value: Vec<u8>) -> Element {
    Element {
        header: ElementHeader::new(tag, vr, value.len() as u32),
        value: Value::Raw(value),
    }
}
fn text(tag: Tag, vr: Vr, value: &str) -> Element {
    let mut v = value.as_bytes().to_vec();
    if v.len() % 2 == 1 {
        v.push(if vr == Vr::UI { 0 } else { b' ' });
    }
    element(tag, vr, v)
}
fn us(tag: Tag, value: u16) -> Element {
    element(tag, Vr::US, value.to_le_bytes().to_vec())
}
fn padded(value: &str, pad: u8) -> Vec<u8> {
    let mut v = value.as_bytes().to_vec();
    assert!(v.len() % 2 == 1);
    v.push(pad);
    v
}
fn elements(pad: u8) -> Vec<Element> {
    let n = |tag: Tag, vr: Vr, value: &str| element(tag, vr, padded(value, pad));
    let mask = DataSet {
        elements: vec![text(Tag::new(0x0028, 0x6101), Vr::CS, "AVG_SUB")],
        item_offset: None,
    };
    vec![
        text(Tag::new(0x0008, 0x0016), Vr::UI, SOP_CLASS),
        text(Tag::new(0x0008, 0x0018), Vr::UI, SOP_INSTANCE),
        n(Tag::new(0x0018, 0x0050), Vr::DS, "2.5"),
        n(Tag::new(0x0020, 0x0013), Vr::IS, "7"),
        n(Tag::new(0x0020, 0x0032), Vr::DS, "1\\2\\3"),
        n(Tag::new(0x0020, 0x0037), Vr::DS, "1\\0\\0\\0\\1\\0"),
        us(Tag::new(0x0028, 0x0002), 1),
        text(Tag::new(0x0028, 0x0004), Vr::CS, "MONOCHROME2"),
        n(NUMBER_OF_FRAMES, Vr::IS, &FRAMES.to_string()),
        us(Tag::new(0x0028, 0x0010), SIDE as u16),
        us(Tag::new(0x0028, 0x0011), SIDE as u16),
        n(Tag::new(0x0028, 0x0030), Vr::DS, "0.5\\0.7"),
        us(Tag::new(0x0028, 0x0100), 8),
        us(Tag::new(0x0028, 0x0101), 8),
        us(Tag::new(0x0028, 0x0102), 7),
        us(Tag::new(0x0028, 0x0103), 0),
        n(Tag::new(0x0028, 0x1050), Vr::DS, "100"),
        n(Tag::new(0x0028, 0x1051), Vr::DS, "300"),
        n(Tag::new(0x0028, 0x1052), Vr::DS, "-50"),
        n(Tag::new(0x0028, 0x1053), Vr::DS, "2"),
        Element {
            header: ElementHeader::new(Tag::new(0x0028, 0x6100), Vr::SQ, u32::MAX),
            value: Value::Sequence(vec![mask]),
        },
        element(
            Tag::new(0x7FE0, 0x0010),
            Vr::OB,
            (0..FRAMES * SIDE * SIDE).map(|i| i as u8).collect(),
        ),
    ]
}
fn image(pad: u8) -> Object {
    Object::from_elements(elements(pad))
}
fn part10(pad: u8) -> Vec<u8> {
    let file: File =
        dicom_rust::derivedio::file(SOP_CLASS, SOP_INSTANCE, Some(image(pad))).expect("file");
    object::writer::write_file(&file).expect("write")
}
#[test]
fn pixel_metadata_reads_nul_padded_number_of_frames() {
    let spaces = extract_metadata(&image(b' ')).expect("space padded");
    let nuls = extract_metadata(&image(0)).expect("NUL padded");
    assert_eq!(spaces.number_of_frames, FRAMES as i64);
    assert_eq!(nuls, spaces);
    let frames = extract_native_frames(&image(0)).expect("native frames");
    assert_eq!(frames.data.len(), FRAMES);
}
#[test]
fn number_of_frames_keeps_rejecting_what_is_not_a_count() {
    for bad in [&b"0\0"[..], b"-3\0\0", b"x\0", b"1.5\0"] {
        let mut elements = elements(b' ');
        for e in &mut elements {
            if e.tag() == NUMBER_OF_FRAMES {
                *e = element(NUMBER_OF_FRAMES, Vr::IS, bad.to_vec());
            }
        }
        let obj = Object::from_elements(elements);
        assert!(extract_metadata(&obj).is_err(), "{bad:?}");
    }
    let mut elements = elements(b' ');
    for e in &mut elements {
        if e.tag() == NUMBER_OF_FRAMES {
            *e = element(NUMBER_OF_FRAMES, Vr::IS, b"\0\0".to_vec());
        }
    }
    let metadata = extract_metadata(&Object::from_elements(elements)).expect("empty");
    assert_eq!(metadata.number_of_frames, 1);
}
#[test]
fn typed_numeric_readers_remove_nul_padding() {
    let (spaces, nuls) = (image(b' '), image(0));
    for tag in [Tag::new(0x0020, 0x0013), NUMBER_OF_FRAMES] {
        assert_eq!(
            nuls.get_ints(tag).expect("IS"),
            spaces.get_ints(tag).expect("IS")
        );
    }
    assert_eq!(spaces.get_int(Tag::new(0x0020, 0x0013)).expect("IS"), 7);
    for tag in [
        Tag::new(0x0018, 0x0050),
        Tag::new(0x0020, 0x0032),
        Tag::new(0x0020, 0x0037),
        Tag::new(0x0028, 0x0030),
        Tag::new(0x0028, 0x1050),
        Tag::new(0x0028, 0x1051),
        Tag::new(0x0028, 0x1052),
        Tag::new(0x0028, 0x1053),
    ] {
        let want = spaces.get_floats(tag).expect("DS");
        assert!(!want.is_empty());
        assert_eq!(nuls.get_floats(tag).expect("DS"), want, "{tag}");
    }
    let geometry = |o: &Object| format!("{:?}", o.frame_geometry());
    assert_eq!(geometry(&nuls), geometry(&spaces));
    assert!(spaces.frame_geometry().pixel_spacing.is_some());
    let spacing = |o: &Object| format!("{:?}", o.pixel_spacing_at(0));
    assert_eq!(spacing(&nuls), spacing(&spaces));
    let modality = |o: &Object| {
        format!(
            "{:?}",
            display::modality_lut_at(o, 0, LutOptions::default())
        )
    };
    assert_eq!(modality(&nuls), modality(&spaces));
    let voi = |o: &Object| format!("{:?}", display::voi_at(o, 0, LutOptions::default()));
    assert_eq!(voi(&nuls), voi(&spaces));
}
#[test]
fn mask_module_reads_nul_padded_number_of_frames() {
    let spaces = dicom_rust::dsa::read_module(&image(b' ')).expect("mask module");
    let nuls = dicom_rust::dsa::read_module(&image(0)).expect("mask module");
    assert_eq!(spaces.number_of_frames, FRAMES as i64);
    assert_eq!(nuls.number_of_frames, FRAMES as i64);
}
#[test]
fn frame_sink_read_takes_nul_padded_number_of_frames() {
    for pad in [b' ', 0] {
        let seen = Rc::new(Cell::new(0usize));
        let counter = Rc::clone(&seen);
        let sinks = ReadSinks {
            frame_sink: Some(Box::new(FrameSinkFn(move |frame| {
                assert_eq!(frame.metadata.number_of_frames, FRAMES as i64);
                counter.set(counter.get() + 1);
                Ok(())
            }))),
            encapsulated_sink: None,
        };
        let read = read_file_with_sinks(
            &part10(pad),
            true,
            ReadFileOptions::default(),
            &DeferOptions::default(),
            sinks,
        );
        assert!(read.is_ok(), "pad {pad}: {:?}", read.err().map(|(_, e)| e));
        assert_eq!(seen.get(), FRAMES, "pad {pad}");
    }
}
#[test]
fn frame_writer_takes_nul_padded_number_of_frames() {
    let frames: Vec<Vec<u8>> = (0..FRAMES)
        .map(|f| {
            (0..SIDE * SIDE)
                .map(|i| (f * SIDE * SIDE + i) as u8)
                .collect()
        })
        .collect();
    for pad in [b' ', 0] {
        let data = part10(pad);
        let file = object::read_file(&data).map_err(|(_, e)| e).expect("read");
        let written = write_file_frames(
            &file,
            FrameSource {
                frames: &frames,
                packed_bits: None,
            },
            &FrameWriteOptions::default(),
        );
        assert!(written.is_ok(), "pad {pad}: {:?}", written.err());
    }
}
