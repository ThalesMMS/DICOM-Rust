use super::{FrameReader, FrameReaderOptions, FrameSource};
use crate::object::read_file;
use std::borrow::Cow;
const EXPLICIT_LE: &str = "1.2.840.10008.1.2.1";
const EXPLICIT_BE: &str = "1.2.840.10008.1.2.2";
const JPEG_BASELINE: &str = "1.2.840.10008.1.2.4.50";
const RLE: &str = "1.2.840.10008.1.2.5";
fn element(out: &mut Vec<u8>, big: bool, group: u16, elem: u16, vr: &str, value: &[u8]) {
    let mut data = value.to_vec();
    if data.len() % 2 == 1 {
        data.push(if vr == "UI" || vr == "OB" { 0 } else { b' ' });
    }
    let word = |v: u16| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    out.extend_from_slice(&word(group));
    out.extend_from_slice(&word(elem));
    out.extend_from_slice(vr.as_bytes());
    let length = data.len() as u32;
    if ["OB", "OW"].contains(&vr) {
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&if big {
            length.to_be_bytes()
        } else {
            length.to_le_bytes()
        });
    } else {
        out.extend_from_slice(&word(length as u16));
    }
    out.extend_from_slice(&data);
}
fn header(syntax: &str, bits: u16, frames: u32) -> Vec<u8> {
    let big = syntax == EXPLICIT_BE;
    let mut meta = Vec::new();
    element(&mut meta, false, 0x0002, 0x0001, "OB", &[0, 1]);
    element(
        &mut meta,
        false,
        0x0002,
        0x0002,
        "UI",
        b"1.2.840.10008.5.1.4.1.1.7.3",
    );
    element(&mut meta, false, 0x0002, 0x0003, "UI", b"1.2.3.4");
    element(&mut meta, false, 0x0002, 0x0010, "UI", syntax.as_bytes());
    let mut out = vec![0u8; 128];
    out.extend_from_slice(b"DICM");
    let length = (meta.len() as u32).to_le_bytes();
    element(&mut out, false, 0x0002, 0x0000, "UL", &length);
    out.extend_from_slice(&meta);
    let us = |v: u16| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    element(&mut out, big, 0x0028, 0x0002, "US", &us(1));
    element(&mut out, big, 0x0028, 0x0004, "CS", b"MONOCHROME2");
    element(
        &mut out,
        big,
        0x0028,
        0x0008,
        "IS",
        frames.to_string().as_bytes(),
    );
    element(&mut out, big, 0x0028, 0x0010, "US", &us(2));
    element(&mut out, big, 0x0028, 0x0011, "US", &us(2));
    element(&mut out, big, 0x0028, 0x0100, "US", &us(bits));
    element(&mut out, big, 0x0028, 0x0101, "US", &us(bits));
    element(&mut out, big, 0x0028, 0x0102, "US", &us(bits - 1));
    element(&mut out, big, 0x0028, 0x0103, "US", &us(0));
    out
}
fn encapsulated(out: &mut Vec<u8>, table: &[u32], items: &[&[u8]]) {
    out.extend_from_slice(&[0xE0, 0x7F, 0x10, 0x00, b'O', b'B', 0, 0]);
    out.extend_from_slice(&u32::MAX.to_le_bytes());
    let mut item = |data: &[u8]| {
        out.extend_from_slice(&[0xFE, 0xFF, 0x00, 0xE0]);
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(data);
    };
    let table: Vec<u8> = table.iter().flat_map(|o| o.to_le_bytes()).collect();
    item(&table);
    for data in items {
        item(data);
    }
    out.extend_from_slice(&[0xFE, 0xFF, 0xDD, 0xE0, 0, 0, 0, 0]);
}
fn views(bytes: &[u8]) -> Vec<(Vec<u8>, bool)> {
    let read = |reader: &FrameReader<'_>| -> Vec<(Vec<u8>, bool)> {
        (0..reader.metadata().number_of_frames)
            .map(|i| {
                let view = reader.raw_frame_view(i).expect("a view");
                let owned = reader.raw_frame(i).expect("a frame");
                assert_eq!(view.as_ref(), owned.as_slice(), "frame {i}");
                assert_eq!(reader.raw_frame_length(i).ok(), Some(owned.len() as i64));
                let borrowed = matches!(view, Cow::Borrowed(_));
                (owned, borrowed)
            })
            .collect()
    };
    let file = read_file(bytes).map_err(|(_, e)| e).expect("a file");
    let materialized =
        read(&FrameReader::new(&file, FrameReaderOptions::default()).expect("a reader"));
    let source = FrameSource::from_bytes(bytes.to_vec()).expect("a source");
    let deferred = read(
        &source
            .reader(FrameReaderOptions::default())
            .expect("a reader"),
    );
    assert_eq!(materialized, deferred);
    materialized
}
#[test]
fn a_native_frame_is_a_view_of_the_pixel_data() {
    let mut bytes = header(EXPLICIT_LE, 16, 3);
    let pixels: Vec<u8> = (0u8..24).collect();
    element(&mut bytes, false, 0x7FE0, 0x0010, "OW", &pixels);
    let frames = views(&bytes);
    assert_eq!(frames.len(), 3);
    for (i, (frame, borrowed)) in frames.iter().enumerate() {
        assert_eq!(frame.as_slice(), &pixels[i * 8..i * 8 + 8]);
        assert!(borrowed, "frame {i}");
    }
}
#[test]
fn a_realigned_native_frame_is_assembled() {
    let mut bytes = header(EXPLICIT_BE, 8, 3);
    let pixels: Vec<u8> = (1u8..=12).collect();
    element(&mut bytes, true, 0x7FE0, 0x0010, "OW", &pixels);
    let frames = views(&bytes);
    assert_eq!(frames.len(), 3);
    assert!(
        frames
            .iter()
            .all(|(frame, borrowed)| frame.len() == 4 && !borrowed)
    );
}
#[test]
fn one_item_per_frame_is_a_view_of_the_item() {
    for syntax in [RLE, JPEG_BASELINE] {
        let mut bytes = header(syntax, 8, 2);
        let items: [&[u8]; 2] = [&[1, 2, 3, 4, 5, 6], &[7, 8, 9, 10]];
        encapsulated(&mut bytes, &[], &items);
        let frames = views(&bytes);
        assert_eq!(frames.len(), 2, "{syntax}");
        for ((frame, borrowed), item) in frames.iter().zip(items) {
            assert_eq!(frame.as_slice(), item, "{syntax}");
            assert!(borrowed, "{syntax}");
        }
    }
}
#[test]
fn a_frame_of_several_items_is_joined() {
    let mut bytes = header(JPEG_BASELINE, 8, 2);
    let items: [&[u8]; 3] = [&[1, 2, 3, 4], &[5, 6, 7, 8, 9, 10], &[11, 12]];
    encapsulated(&mut bytes, &[0, 8 + 4 + 8 + 6], &items);
    let frames = views(&bytes);
    assert_eq!(
        frames,
        vec![
            (vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10], false),
            (vec![11, 12], true),
        ]
    );
}
