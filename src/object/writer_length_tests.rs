use super::super::bulk::{BulkDataSource, BulkDataWriteOptions};
use super::*;
const EXPLICIT_LE: &str = "1.2.840.10008.1.2.1";
fn overflow(e: &Error) -> bool {
    e.to_string().contains(ERR_LENGTH_OVERFLOW)
}
#[test]
fn defined_length_refuses_the_marker_and_above() {
    assert_eq!(defined_length(0).ok(), Some(0));
    assert_eq!(defined_length(0xFFFF_FFFE).ok(), Some(0xFFFF_FFFE));
    for n in [0xFFFF_FFFF, 1 << 32, (1 << 32) + 2, u64::MAX] {
        let e = defined_length(n).err();
        assert!(e.as_ref().is_some_and(overflow), "{n}: {e:?}");
    }
}
#[cfg(target_pointer_width = "64")]
#[test]
fn raw_value_length_refuses_what_padding_takes_past_the_limit() {
    assert_eq!(raw_value_length(0xFFFF_FFFD).ok(), Some(0xFFFF_FFFE));
    assert_eq!(raw_value_length(0xFFFF_FFFE).ok(), Some(0xFFFF_FFFE));
    for n in [0xFFFF_FFFFusize, 1 << 32, (1 << 32) + 2] {
        let e = raw_value_length(n).err();
        assert!(e.as_ref().is_some_and(overflow), "{n}: {e:?}");
    }
}
#[cfg(target_pointer_width = "64")]
#[test]
fn string_value_length_refuses_four_gib() {
    assert_eq!(string_value_length(0xFFFF_FFFE).ok(), Some(0xFFFF_FFFE));
    for n in [0xFFFF_FFFFusize, 1 << 32, (1 << 32) + 4] {
        let e = string_value_length(n).err();
        let text = e.as_ref().map(ToString::to_string).unwrap_or_default();
        assert!(
            text.contains("string value length") && text.contains(ERR_LENGTH_OVERFLOW),
            "{n}: {text}"
        );
    }
}
#[cfg(target_pointer_width = "64")]
#[test]
fn fragment_item_length_refuses_four_gib() {
    assert_eq!(fragment_item_length(0xFFFF_FFFD).ok(), Some(0xFFFF_FFFE));
    for n in [0xFFFF_FFFFusize, 1 << 32, (1 << 32) + 1] {
        let e = fragment_item_length(n).err();
        assert!(e.as_ref().is_some_and(overflow), "{n}: {e:?}");
    }
}
fn write_declared_bulk_size(size: i64) -> Result<Vec<u8>, Error> {
    let mut obj = Object::new();
    obj.put(Element {
        header: ElementHeader {
            tag: Tag::new(0x0042, 0x0011),
            vr: Vr::OB,
            length: 0,
            length_set: false,
        },
        value: Value::BulkData("bulk://large".to_string()),
    });
    let bulk = BulkDataWriteOptions {
        resolver: Some(std::rc::Rc::new(move |_: &str| {
            Ok(BulkDataSource {
                reader: Some(Vec::new()),
                size,
            })
        })),
        size: None,
    };
    write_data_set_with_bulk_data(&obj, EXPLICIT_LE, WriteDataSetOptions::default(), &bulk)
}
#[test]
fn bulk_data_declared_four_gib_is_refused() {
    for size in [0xFFFF_FFFF_i64, 1 << 32, (1 << 32) + 2] {
        let e = write_declared_bulk_size(size).err();
        let text = e.as_ref().map(ToString::to_string).unwrap_or_default();
        assert!(text.contains("exceeds defined length"), "{size}: {text}");
    }
    let e = write_declared_bulk_size(0xFFFF_FFFD).err();
    let text = e.as_ref().map(ToString::to_string).unwrap_or_default();
    assert!(text.contains("copied 0 bytes"), "{text}");
}
#[test]
fn small_values_keep_their_lengths() {
    let mut obj = Object::new();
    obj.put(Element {
        header: ElementHeader::new(Tag::new(0x0010, 0x0010), Vr::PN, 0),
        value: Value::Strings(vec!["ABC".to_string()]),
    });
    obj.put(Element {
        header: ElementHeader::new(Tag::new(0x0042, 0x0011), Vr::OB, 3),
        value: Value::Raw(vec![1, 2, 3]),
    });
    let out = write_data_set(&obj, EXPLICIT_LE);
    assert!(out.is_ok(), "{out:?}");
    let out = out.unwrap_or_default();
    assert_eq!(out.len(), 28);
    assert_eq!(&out[..8], &[0x10, 0, 0x10, 0, b'P', b'N', 4, 0]);
    assert_eq!(&out[8..12], b"ABC ");
    assert_eq!(
        &out[12..24],
        &[0x42, 0, 0x11, 0, b'O', b'B', 0, 0, 4, 0, 0, 0]
    );
    assert_eq!(&out[24..28], &[1, 2, 3, 0]);
}
