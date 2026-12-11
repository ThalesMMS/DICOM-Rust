#![cfg(feature = "jpeg2000")]
#[path = "support/build.rs"]
mod build;
use build::*;
use dicom_rust::codec::jpeg2000::encoder::{Encoder, Options};
use dicom_rust::codec::jpeg2000::{self, CoreOptions, ErrorKind, Metadata, Registration};
use dicom_rust::object::{Element, ElementHeader, Object, Tag, Value, Vr};
use dicom_rust::pixel::transcode::{self as tc, DecoderRegistry, DecompressOptions};
const LOSSLESS: &str = "1.2.840.10008.1.2.4.90";
const ROWS: usize = 6;
const COLUMNS: usize = 16;
fn encode_plane(samples: &[u8], rows: usize, columns: usize) -> Vec<u8> {
    let encoder = Encoder::new(&Options {
        transfer_syntax_uid: LOSSLESS.into(),
        levels: 1,
        ..Options::default()
    })
    .expect("encoder");
    let m = Metadata {
        rows: rows as u16,
        columns: columns as u16,
        samples_per_pixel: 1,
        bits_allocated: 8,
        bits_stored: 8,
        high_bit: 7,
        number_of_frames: 1,
        photometric_interpretation: "MONOCHROME2".into(),
        ..Metadata::default()
    };
    encoder.encode_frame(samples, &m).expect("encode").data
}
struct Parts {
    siz: Vec<u8>,
    cod: Vec<u8>,
    qcd: Vec<u8>,
    body: Vec<u8>,
}
fn be16(b: &[u8], at: usize) -> usize {
    usize::from(u16::from_be_bytes([b[at], b[at + 1]]))
}
fn parts(cs: &[u8]) -> Parts {
    assert_eq!(&cs[..2], [0xff, 0x4f]);
    let (mut siz, mut cod, mut qcd) = (Vec::new(), Vec::new(), Vec::new());
    let mut i = 2;
    loop {
        let marker = cs[i + 1];
        let length = be16(cs, i + 2);
        let segment = cs[i + 4..i + 2 + length].to_vec();
        match marker {
            0x51 => siz = segment,
            0x52 => cod = segment,
            0x5c => qcd = segment,
            0x90 => break,
            0x64 => {}
            other => panic!("unexpected main header marker FF{other:02X}"),
        }
        i += 2 + length;
    }
    let sot = i;
    let psot = u32::from_be_bytes([cs[sot + 6], cs[sot + 7], cs[sot + 8], cs[sot + 9]]) as usize;
    assert_eq!(cs[sot + 11], 1, "one tile-part");
    let sod = sot + 12;
    assert_eq!(
        &cs[sod..sod + 2],
        [0xff, 0x93],
        "no tile-part header segments"
    );
    let end = if psot == 0 { cs.len() - 2 } else { sot + psot };
    Parts {
        siz,
        cod,
        qcd,
        body: cs[sod + 2..end].to_vec(),
    }
}
fn segment(marker: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![0xff, marker];
    out.extend_from_slice(&((body.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(body);
    out
}
fn joined(planes: [(&[u8], usize, usize); 3], sampling: [(u8, u8); 3]) -> Vec<u8> {
    let coded: Vec<Parts> = planes
        .iter()
        .map(|&(s, rows, columns)| parts(&encode_plane(s, rows, columns)))
        .collect();
    let y = &coded[0];
    for other in &coded[1..] {
        assert_eq!(other.cod, y.cod, "same coding style");
        assert_eq!(other.qcd, y.qcd, "same quantization");
    }
    let mut siz = y.siz[..34].to_vec();
    let tile = |at: usize| u32::from_be_bytes([siz[at], siz[at + 1], siz[at + 2], siz[at + 3]]);
    assert!(
        tile(18) as usize >= COLUMNS && tile(22) as usize >= ROWS,
        "one tile"
    );
    siz.extend_from_slice(&3u16.to_be_bytes());
    for (dx, dy) in sampling {
        siz.extend_from_slice(&[7, dx, dy]);
    }
    let mut cod = y.cod.clone();
    cod[1] = 4;
    cod[4] = 0;
    let body: Vec<u8> = coded.iter().flat_map(|p| p.body.clone()).collect();
    let mut out = vec![0xff, 0x4f];
    out.extend(segment(0x51, &siz));
    out.extend(segment(0x52, &cod));
    out.extend(segment(0x5c, &y.qcd));
    let mut sot = vec![0, 0];
    sot.extend_from_slice(&((12 + 2 + body.len()) as u32).to_be_bytes());
    sot.extend_from_slice(&[0, 1]);
    out.extend(segment(0x90, &sot));
    out.extend_from_slice(&[0xff, 0x93]);
    out.extend(body);
    out.extend_from_slice(&[0xff, 0xd9]);
    out
}
fn plane(rows: usize, columns: usize, f: impl Fn(usize, usize) -> u8) -> Vec<u8> {
    (0..rows)
        .flat_map(|r| (0..columns).map(move |c| (r, c)))
        .map(|(r, c)| f(r, c))
        .collect()
}
fn luma() -> Vec<u8> {
    plane(ROWS, COLUMNS, |r, c| (20 + 13 * c + 7 * r) as u8)
}
fn blue(columns: usize) -> Vec<u8> {
    plane(ROWS, columns, |r, c| (90 + 9 * c + 5 * r) as u8)
}
fn red(columns: usize) -> Vec<u8> {
    plane(ROWS, columns, |r, c| (170 - 11 * c + 3 * r) as u8)
}
fn rgb(y: &[u8], cb: &[u8], cr: &[u8], step: usize) -> Vec<u8> {
    let chroma_columns = COLUMNS / step;
    let clamp = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    let mut out = Vec::new();
    for r in 0..ROWS {
        for c in 0..COLUMNS {
            let luma = f64::from(y[r * COLUMNS + c]);
            let k = r * chroma_columns + c / step;
            let (b, red) = (f64::from(cb[k]) - 128.0, f64::from(cr[k]) - 128.0);
            out.push(clamp(luma + 1.402 * red));
            out.push(clamp(luma - 0.344136 * b - 0.714136 * red));
            out.push(clamp(luma + 1.772 * b));
        }
    }
    out
}
fn metadata(photometric: &str) -> Metadata {
    Metadata {
        rows: ROWS as u16,
        columns: COLUMNS as u16,
        samples_per_pixel: 3,
        bits_allocated: 8,
        bits_stored: 8,
        high_bit: 7,
        planar_configuration_present: true,
        number_of_frames: 1,
        photometric_interpretation: photometric.into(),
        ..Metadata::default()
    }
}
fn decode(codestream: &[u8], m: &Metadata) -> Result<jpeg2000::DecodedFrames, jpeg2000::Error> {
    jpeg2000::decode_frames(
        &[codestream],
        m,
        LOSSLESS,
        Registration::Default,
        CoreOptions::default(),
    )
}
fn subsampled_422() -> Vec<u8> {
    let half = COLUMNS / 2;
    joined(
        [
            (&luma(), ROWS, COLUMNS),
            (&blue(half), ROWS, half),
            (&red(half), ROWS, half),
        ],
        [(1, 1), (2, 1), (2, 1)],
    )
}
#[test]
fn ybr_full_422_with_half_width_chroma_decodes_to_rgb() {
    let half = COLUMNS / 2;
    let decoded = decode(&subsampled_422(), &metadata("YBR_FULL_422")).expect("decode 4:2:2");
    assert_eq!(decoded.photometric_interpretation, "RGB");
    assert_eq!(decoded.data.len(), 1);
    assert_eq!(decoded.data[0], rgb(&luma(), &blue(half), &red(half), 2));
}
#[test]
fn ybr_full_without_subsampling_decodes_to_rgb() {
    let cs = joined(
        [
            (&luma(), ROWS, COLUMNS),
            (&blue(COLUMNS), ROWS, COLUMNS),
            (&red(COLUMNS), ROWS, COLUMNS),
        ],
        [(1, 1); 3],
    );
    let decoded = decode(&cs, &metadata("YBR_FULL")).expect("decode YBR_FULL");
    assert_eq!(decoded.photometric_interpretation, "RGB");
    assert_eq!(
        decoded.data[0],
        rgb(&luma(), &blue(COLUMNS), &red(COLUMNS), 1)
    );
}
#[test]
fn other_ybr_shapes_keep_their_error() {
    let unsupported = |cs: &[u8], m: &Metadata| {
        let e = decode(cs, m).expect_err("refused");
        assert!(
            matches!(
                e.kind(),
                ErrorKind::UnsupportedPhotometricInterpretation | ErrorKind::Frame
            ) && e
                .to_string()
                .contains("unsupported PhotometricInterpretation"),
            "{e}"
        );
    };
    let half = COLUMNS / 2;
    let full = joined(
        [
            (&luma(), ROWS, COLUMNS),
            (&blue(COLUMNS), ROWS, COLUMNS),
            (&red(COLUMNS), ROWS, COLUMNS),
        ],
        [(1, 1); 3],
    );
    unsupported(&full, &metadata("YBR_FULL_422"));
    unsupported(&subsampled_422(), &metadata("YBR_FULL"));
    let quarter = |p: Vec<u8>| -> Vec<u8> {
        p.chunks(half)
            .enumerate()
            .filter(|(r, _)| r % 2 == 0)
            .flat_map(|(_, row)| row.to_vec())
            .collect()
    };
    let cs420 = joined(
        [
            (&luma(), ROWS, COLUMNS),
            (&quarter(blue(half)), ROWS / 2, half),
            (&quarter(red(half)), ROWS / 2, half),
        ],
        [(1, 1), (2, 2), (2, 2)],
    );
    unsupported(&cs420, &metadata("YBR_FULL_422"));
    let mut signed = metadata("YBR_FULL_422");
    signed.pixel_representation = 1;
    unsupported(&subsampled_422(), &signed);
    unsupported(&subsampled_422(), &metadata("YBR_PARTIAL_422"));
}
#[test]
fn decompressing_a_422_file_gives_rgb_marked_lossy() {
    let half = COLUMNS / 2;
    let mut ds = image(ROWS, COLUMNS, 3, 8, 8);
    ds.put(text(0x0028, 0x0004, Vr::CS, "YBR_FULL_422"));
    ds.put(Element {
        header: ElementHeader::new(Tag::PIXEL_DATA, Vr::OB, 0xFFFF_FFFF),
        value: Value::Fragments {
            offset_table: Vec::new(),
            fragments: vec![pad(subsampled_422())],
        },
    });
    let (_, read) = write_and_read(ds, LOSSLESS);
    let decoded = tc::decompress_file(
        &read,
        &DecompressOptions {
            registry: Some(DecoderRegistry::Builtin),
            ..DecompressOptions::default()
        },
    )
    .expect("decompress");
    let out: &Object = &decoded.dataset;
    assert_eq!(
        out.get_string(Tag::new(0x0028, 0x0004)).as_deref(),
        Some("RGB")
    );
    assert_eq!(
        out.get_string(Tag::new(0x0028, 0x2110)).as_deref(),
        Some("01")
    );
    assert_eq!(
        pixel_bytes(&decoded),
        rgb(&luma(), &blue(half), &red(half), 2)
    );
}
#[test]
fn a_wrapped_tile_grid_is_checked_without_visiting_every_tile() {
    let mut cs = joined(
        [
            (&luma(), ROWS, COLUMNS),
            (&blue(COLUMNS), ROWS, COLUMNS),
            (&red(COLUMNS), ROWS, COLUMNS),
        ],
        [(1, 1); 3],
    );
    assert_eq!(&cs[2..4], &[0xFF, 0x51]);
    cs[32..36].copy_from_slice(&183u32.to_be_bytes());
    cs[36..40].copy_from_slice(&0x0200_0000u32.to_be_bytes());
    let start = std::time::Instant::now();
    let _ = decode(&cs, &metadata("YBR_FULL"));
    assert!(
        start.elapsed() < std::time::Duration::from_secs(10),
        "took {:?}",
        start.elapsed()
    );
}
fn pad(mut b: Vec<u8>) -> Vec<u8> {
    if b.len() % 2 == 1 {
        b.push(0);
    }
    b
}
