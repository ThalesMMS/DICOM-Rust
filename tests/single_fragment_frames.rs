#[path = "support/build.rs"]
mod build;
use build::*;
use dicom_rust::object::frame_writer::{
    FrameSource, FrameWriteOptions, offset_table, write_file_frames,
};
use dicom_rust::object::{self, File, Object, Tag, Value, Vr};
const SINGLE_FRAGMENT: [&str; 9] = [
    "1.2.840.10008.1.2.5",
    "1.2.840.10008.1.2.1.98",
    "1.2.840.10008.1.2.8.1",
    "1.2.840.10008.1.2.4.201",
    "1.2.840.10008.1.2.4.202",
    "1.2.840.10008.1.2.4.203",
    "1.2.840.10008.1.2.4.110",
    "1.2.840.10008.1.2.4.111",
    "1.2.840.10008.1.2.4.112",
];
const FRAGMENTABLE: [&str; 6] = [
    "1.2.840.10008.1.2.4.50",
    "1.2.840.10008.1.2.4.70",
    "1.2.840.10008.1.2.4.80",
    "1.2.840.10008.1.2.4.81",
    "1.2.840.10008.1.2.4.90",
    "1.2.840.10008.1.2.4.91",
];
fn frames_file(uid: &str, frames: usize) -> File {
    let mut ds: Object = image(2, 2, 1, 8, 8);
    ds.put(text(0x0028, 0x0008, Vr::IS, &frames.to_string()));
    file(ds, uid)
}
fn write(uid: &str, frames: &[Vec<u8>], opts: &FrameWriteOptions) -> Result<Vec<u8>, String> {
    let f = frames_file(uid, frames.len());
    write_file_frames(
        &f,
        FrameSource {
            frames,
            packed_bits: None,
        },
        opts,
    )
    .map_err(|e| e.to_string())
}
fn fragment_lengths(bytes: &[u8]) -> Vec<usize> {
    let back = object::read_file(bytes)
        .map_err(|(_, e)| e)
        .expect("read back");
    match back.dataset.get(Tag::PIXEL_DATA).map(|e| &e.value) {
        Some(Value::Fragments { fragments, .. }) => fragments.iter().map(Vec::len).collect(),
        other => panic!("Pixel Data is not encapsulated: {other:?}"),
    }
}
fn cap(bytes: i64) -> FrameWriteOptions {
    FrameWriteOptions {
        max_fragment_bytes: bytes,
        ..FrameWriteOptions::default()
    }
}
#[test]
fn frame_writer_refuses_to_split_a_single_fragment_frame() {
    let frame = vec![vec![1u8, 2, 3, 4, 5]];
    for uid in SINGLE_FRAGMENT {
        for table in [offset_table::AUTO, offset_table::BASIC, offset_table::EMPTY] {
            let opts = FrameWriteOptions {
                offset_table: table,
                ..cap(4)
            };
            let err = write(uid, &frame, &opts).expect_err(uid);
            assert!(
                err.contains("frame 1 must fit one Fragment"),
                "{uid} table {table}: {err}"
            );
        }
    }
}
#[test]
fn frame_writer_keeps_one_fragment_per_frame_under_a_cap_that_fits() {
    let frames = vec![vec![1u8, 2, 3, 4], vec![5u8, 6]];
    for uid in SINGLE_FRAGMENT {
        let out = write(uid, &frames, &cap(4)).unwrap_or_else(|e| panic!("{uid}: {e}"));
        assert_eq!(fragment_lengths(&out), [4, 2], "{uid}");
        let out = write(uid, &frames, &cap(0)).unwrap_or_else(|e| panic!("{uid}: {e}"));
        assert_eq!(fragment_lengths(&out), [4, 2], "{uid}");
    }
}
#[test]
fn frame_writer_still_splits_where_a_frame_may_span_fragments() {
    let frame = vec![vec![1u8, 2, 3, 4, 5, 6]];
    for uid in FRAGMENTABLE {
        let out = write(uid, &frame, &cap(4)).unwrap_or_else(|e| panic!("{uid}: {e}"));
        assert_eq!(fragment_lengths(&out), [2, 4], "{uid}");
    }
}
#[cfg(all(feature = "jpeg2000", feature = "jpeg-xl"))]
mod transcode {
    use super::*;
    use dicom_rust::codec::jpeg2000::encoder::{Encoder, Options};
    use dicom_rust::pixel::transcode::{
        DecoderRegistry, EncoderRegistry, FrameEncoder, TranscodeOptions, transcode_file,
    };
    const HTJ2K_LOSSLESS: &str = "1.2.840.10008.1.2.4.201";
    const JPEG_XL_LOSSLESS: &str = "1.2.840.10008.1.2.4.110";
    const JPEG_2000_LOSSLESS: &str = "1.2.840.10008.1.2.4.90";
    fn native() -> File {
        file(image(16, 16, 1, 8, 8), EXPLICIT_LE)
    }
    fn options(cap: i64) -> TranscodeOptions {
        let mut encoders = EncoderRegistry::new();
        for uid in [HTJ2K_LOSSLESS, JPEG_2000_LOSSLESS] {
            let j2k = Encoder::new(&Options {
                transfer_syntax_uid: uid.to_string(),
                color_transform: false,
                levels: 0,
                step_size: 0.0,
                allow_lossy: false,
            })
            .expect("JPEG 2000 encoder");
            encoders
                .register_own(FrameEncoder::Jpeg2000(j2k))
                .expect("register");
        }
        encoders
            .register_own(FrameEncoder::JpegXlLossless)
            .expect("register");
        TranscodeOptions {
            decoder: Some(DecoderRegistry::Builtin),
            encoders: Some(encoders),
            max_fragment_bytes: cap,
            ..TranscodeOptions::default()
        }
    }
    fn fragments(f: &File) -> Vec<usize> {
        let bytes = object::writer::write_file(f).expect("write");
        fragment_lengths(&bytes)
    }
    #[test]
    fn transcode_refuses_to_split_htj2k_and_jpeg_xl_frames() {
        for uid in [HTJ2K_LOSSLESS, JPEG_XL_LOSSLESS] {
            let (whole, _) = transcode_file(&native(), uid, &options(0))
                .unwrap_or_else(|e| panic!("{uid}: {e}"));
            let lengths = fragments(&whole);
            assert_eq!(lengths.len(), 1, "{uid}: {lengths:?}");
            assert!(lengths[0] > 4, "{uid}: frame of {} bytes", lengths[0]);
            let err = transcode_file(&native(), uid, &options(4))
                .err()
                .unwrap_or_else(|| panic!("{uid}: the frame was split"))
                .to_string();
            assert!(err.contains("must fit one Fragment"), "{uid}: {err}");
            let err = transcode_file(&whole, uid, &options(4))
                .err()
                .unwrap_or_else(|| panic!("{uid}: the repack split the frame"))
                .to_string();
            assert!(err.contains("must fit one Fragment"), "{uid} repack: {err}");
        }
    }
    #[test]
    fn transcode_still_splits_jpeg_2000_part_1_frames() {
        let (out, _) = transcode_file(&native(), JPEG_2000_LOSSLESS, &options(4))
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(fragments(&out).len() > 1);
    }
}
