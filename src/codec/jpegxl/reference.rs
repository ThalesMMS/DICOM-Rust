use super::{bitio::*, codestream::*, encode::*, entropy_enc::*, modular::*, transforms::*, *};
#[test]
fn stored_metadata_prefixes_padding_and_expansion_limit() {
    let mut w = BitWriter::default();
    w.bool(false);
    for (meta, bytes) in [
        (true, &[][..]),
        (false, b"AB"),
        (true, b"abc"),
        (false, b"C"),
    ] {
        w.bool(false);
        if meta {
            w.write(2, 3);
            w.bool(false);
            w.write(2, u64::from(!bytes.is_empty()));
            if !bytes.is_empty() {
                w.write(8, (bytes.len() - 1) as u64);
            }
        } else {
            w.write(2, 0);
            w.write(16, (bytes.len() - 1) as u64);
            w.bool(true);
        }
        w.zero_pad();
        for &byte in bytes {
            w.write(8, u64::from(byte));
        }
    }
    w.write(2, 3);
    let mut data = vec![255];
    data.extend(w.into_bytes());
    assert_eq!(brotli::decode(&data[1..], 3).unwrap(), b"ABC");
    assert!(brotli::decode(&data[1..], 2).unwrap_err().is_too_large());
    assert_eq!(brotli::decode(&[0x1a], 16).unwrap(), b"");
    let prefix = [0x42, 0, 0, 0, 0x64, 0x50, 0x80, 0x40, 0x60, 0x10, 0x80, 6];
    assert_eq!(brotli::decode(&prefix, 3).unwrap(), [65, 1, 2]);
    let inflated = [0x9f, 255, 255, 31, 0, 36, 0, 226, 177, 64, 114, 239, 63, 0];
    assert!(
        brotli::decode(&inflated, 1 << 20)
            .unwrap_err()
            .is_too_large()
    );
    assert_eq!(
        brotli::decode(&inflated, 2 << 20).unwrap(),
        vec![0; 2 << 20]
    );
    for src in [&[0x8c][..], &[0x4c, 0, 0]] {
        assert!(brotli::decode(src, 16).unwrap_err().is_invalid());
    }
}
#[test]
fn scalar_fields_and_container_slices_keep_the_next_field_aligned() {
    for val in [1, 256, 1u32 << 31, u32::MAX] {
        let mut w = BitWriter::default();
        let d = bits_n(32);
        w.u32(val, d, d, d, d);
        w.write(5, 23);
        let buf = w.into_bytes();
        let mut reader = BitReader::new(&buf);
        assert_eq!(reader.u32(d, d, d, d), val);
        assert_eq!(reader.read_bits(5), 23);
        reader.check().unwrap();
    }
    for val in [0, 1, 16, 17, 272, 273, 1 << 48, 1 << 60, 1 << 63, u64::MAX] {
        let mut w = BitWriter::default();
        w.u64(val);
        if val >= 1 << 60 {
            assert_eq!(w.bit_len(), 73);
        }
        w.write(5, 23);
        let buf = w.into_bytes();
        let mut reader = BitReader::new(&buf);
        assert_eq!(reader.u64(), val);
        assert_eq!(reader.u(5), 23);
        reader.check().unwrap();
    }
    let mut bytes = vec![0; 11];
    bytes.extend(container::wrap(&[255, 10, 4, 5], Some(b"payload")));
    let parsed = container::parse(&bytes[11..]).unwrap();
    assert_eq!(parsed.codestream.as_ref(), [255, 10, 4, 5]);
    assert_eq!(parsed.jbrd.unwrap().as_ref(), b"payload");
    let mut bad = container::SIGNATURE.to_vec();
    bad.extend_from_slice(b"\0\0\0\x01jxlc");
    bad.extend_from_slice(&u64::MAX.to_be_bytes());
    assert!(container::parse(&bad).is_err());
}
#[test]
fn checked_histogram_tree_offsets_and_present_empty_ans() {
    let mut source = TokenStream::default();
    source.add(0, 0);
    let enc = EntropyEncoder::build(1, &[&source]);
    let mut other = TokenStream::default();
    other.add(0, u32::MAX);
    let mut w = BitWriter::default();
    assert!(enc.write_stream(&mut w, &other.tokens).is_err());
    assert_eq!(w.bit_len(), 0);
    enc.write_ans(&mut w, &[]).unwrap();
    assert_eq!(w.bit_len(), 32);
    assert_eq!(w.into_bytes(), (0x13u32 << 16).to_le_bytes());
    for offset in [i64::from(i32::MIN), i64::from(i32::MAX), -1, 1] {
        let mut w = BitWriter::default();
        let mut leaf = leaf_node(0);
        leaf.offset = offset;
        write_tree(&mut w, &[&*leaf]).unwrap();
        let tree = read_tree(&mut BitReader::new(&w.into_bytes()), 5).unwrap();
        assert_eq!(tree.nodes[0].offset, offset);
    }
    for offset in [i64::from(i32::MIN) - 1, i64::from(i32::MAX) + 1] {
        let mut w = BitWriter::default();
        let mut leaf = leaf_node(0);
        leaf.offset = offset;
        assert!(write_tree(&mut w, &[&*leaf]).is_err());
        assert_eq!(w.bit_len(), 0);
    }
}
fn write_tokens(w: &mut BitWriter, contexts: usize, tokens: &[(usize, u32)]) {
    let mut ts = TokenStream::default();
    for &(c, v) in tokens {
        ts.add(c, v);
    }
    let enc = EntropyEncoder::build(contexts, &[&ts]);
    enc.write_header(w).unwrap();
    enc.write_stream(w, &ts.tokens).unwrap();
}
#[test]
fn residuals_wrap_after_32_bits_and_preserve_signed_predictions() {
    for (v, k, expected) in [(i32::MAX, 3, 2147483645), (i32::MIN, 2, 0), (7, 3, 21)] {
        let mut w = BitWriter::default();
        write_group_header(&mut w, false, &[]);
        write_tokens(&mut w, 6, &[(1, 0), (2, 0), (3, 0), (4, 0), (5, k - 1)]);
        write_tokens(&mut w, 1, &[(0, pack_signed(v))]);
        let mut image = ModularImage {
            channels: vec![Channel::new(1, 1)],
            bit_depth: 32,
            ..Default::default()
        };
        decode_modular(
            &mut BitReader::new(&w.into_bytes()),
            &mut image,
            0,
            None,
            1,
            true,
        )
        .unwrap();
        assert_eq!(image.channels[0].data, [expected]);
    }
    let mut w = BitWriter::default();
    write_group_header(&mut w, false, &[]);
    write_tree(&mut w, &[&*leaf_node(1)]).unwrap();
    let residuals = [-3, 5, -6, 7, 4, -2, 5, -7].map(|x| (0, pack_signed(x)));
    write_tokens(&mut w, 1, &residuals);
    let mut image = ModularImage {
        channels: vec![Channel::new(4, 2)],
        bit_depth: 8,
        ..Default::default()
    };
    decode_modular(
        &mut BitReader::new(&w.into_bytes()),
        &mut image,
        0,
        None,
        4,
        true,
    )
    .unwrap();
    assert_eq!(image.channels[0].data, [-3, 2, -4, 3, 1, -1, 4, -3]);
    for (id, expected) in [(3, -3), (10, -4), (11, -3), (12, -4), (13, -4)] {
        assert_eq!(predict_value(id, -5, -2, -4, -7, -3, -8, -7, 0), expected);
    }
}
#[test]
fn absent_tree_or_oversized_property_stops_before_the_first_token() {
    struct Never;
    impl PixelCoder for Never {
        fn code(&mut self, _: &TreeNode, _: i64, _: i32) -> i32 {
            panic!("unexpected sample")
        }
        fn row_done(&mut self) -> Result<(), Error> {
            panic!("unexpected row")
        }
    }
    for (nodes, max_prop) in [
        (vec![], -1),
        (
            vec![TreeNode {
                property: -1,
                ..Default::default()
            }],
            1 << 26,
        ),
    ] {
        let tree = MaTree {
            nodes,
            max_prop,
            uses_wp: false,
        };
        let mut img = ModularImage {
            channels: vec![Channel {
                w: 1,
                h: 1,
                data: vec![123],
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(walk_channel(&tree, &DEFAULT_WP, &mut img, 0, 0, &mut Never).is_err());
        assert_eq!(img.channels[0].data, [123]);
    }
}
#[test]
fn squeeze_checks_both_axes_and_restores_meta_channels() {
    for horizontal in [true, false] {
        let make = |n| {
            if horizontal {
                Channel::new(n, 1)
            } else {
                Channel::new(1, n)
            }
        };
        let mut t = TransformInfo {
            id: TRANSFORM_SQUEEZE,
            squeezes: vec![SqueezeParams {
                horizontal,
                in_place: true,
                begin_c: 0,
                num_c: 1,
            }],
            ..Default::default()
        };
        for (lo, hi) in [(0, 1), (1, 2), (3, 1)] {
            let mut img = ModularImage {
                channels: vec![make(lo), make(hi)],
                ..Default::default()
            };
            assert!(undo_transforms(&mut img, std::slice::from_ref(&t), &DEFAULT_WP).is_err());
        }
        let mut img = ModularImage {
            channels: vec![make(2)],
            nb_meta: 1,
            bit_depth: 8,
        };
        meta_apply(&mut img, &mut t).unwrap();
        assert_eq!(img.nb_meta, 2);
        undo_transforms(&mut img, &[t], &DEFAULT_WP).unwrap();
        assert_eq!(img.nb_meta, 1);
        assert_eq!(img.channels.len(), 1);
        assert_eq!(img.channels[0].data, [0, 0]);
    }
}
#[test]
fn all_reversible_color_transforms_restore_the_scalar_triples() {
    for id in 0..42u32 {
        let mut img = ModularImage {
            channels: [11, -5, 3]
                .map(|n| Channel {
                    w: 1,
                    h: 1,
                    data: vec![n],
                    ..Default::default()
                })
                .to_vec(),
            ..Default::default()
        };
        let t = TransformInfo {
            id: TRANSFORM_RCT,
            rct_type: id,
            ..Default::default()
        };
        undo_transforms(&mut img, &[t], &DEFAULT_WP).unwrap();
        let base = [
            [11, -5, 3],
            [11, -5, 14],
            [11, 6, 3],
            [11, 6, 14],
            [11, 2, 3],
            [11, 7, 14],
            [8, 13, 13],
        ][id as usize % 7];
        let order = [
            [0, 1, 2],
            [1, 2, 0],
            [2, 0, 1],
            [0, 2, 1],
            [1, 0, 2],
            [2, 1, 0],
        ][id as usize / 7];
        for (i, k) in order.into_iter().enumerate() {
            assert_eq!(img.channels[k].data, [base[i]]);
        }
    }
}
#[test]
fn monochrome_metadata_and_truncated_sections() {
    let img = Image {
        width: 9,
        height: 7,
        channels: 1,
        bits_per_sample: 8,
        samples: (0..63).collect(),
    };
    let cs = encode_lossless(&img, Default::default()).unwrap();
    let mut r = BitReader::new(&cs);
    let header = read_codestream_header(&mut r).unwrap();
    assert_eq!(header.meta.colour.colour_space, COLOUR_SPACE_GREY);
    assert_eq!((header.meta.width, header.meta.height), (9, 7));
    let (_, offsets, sizes) = read_first_frame(&mut r, &header).unwrap();
    assert!(
        !section_readers(&r, &cs, &offsets, &sizes)
            .unwrap()
            .is_empty()
    );
    assert!(section_readers(&r, &cs[..cs.len() - 1], &offsets, &sizes).is_err());
    assert_eq!(super::decode(&cs).unwrap().samples, img.samples);
    assert!(super::decode(&cs[..cs.len() - 1]).is_err());
}
#[test]
fn jpeg_structure_stops_at_eoi_before_padding() {
    let image = jpeg();
    for extra in [&[][..], &[0], &[0, 0, 0], &[255, 255, 0]] {
        let bytes = [image.as_slice(), extra].concat();
        let parsed = jpegparse::parse_jpeg(&bytes).unwrap();
        assert_eq!((parsed.data.width, parsed.data.height), (16, 16));
        assert_eq!(parsed.data.tail_data, extra);
    }
}
fn jpeg() -> Vec<u8> {
    let m = crate::codec::jpeg::Metadata {
        columns: 16,
        rows: 16,
        bits_allocated: 8,
        bits_stored: 8,
        high_bit: 7,
        samples_per_pixel: 1,
        number_of_frames: 1,
        photometric_interpretation: "MONOCHROME2".into(),
        ..Default::default()
    };
    crate::codec::jpeg::Encoder::new(90)
        .unwrap()
        .encode_frame(&(0..=255).collect::<Vec<_>>(), &m)
        .unwrap()
        .data
}
fn grayscale_jpeg_for_recompression() -> Vec<u8> {
    let mut data = jpeg();
    let dqt = data.windows(2).position(|s| s == [255, 219]).unwrap();
    assert_eq!(&data[dqt + 2..dqt + 5], &[0, 132, 0]);
    assert_eq!(data[dqt + 69], 1);
    data.drain(dqt + 69..dqt + 134);
    data[dqt + 3] = 67;
    data
}
#[test]
fn recompression_preserves_process_and_refuses_damaged_streams() {
    let unsupported = recompress_jpeg(&jpeg()).unwrap_err();
    assert_eq!(unsupported.kind(), ErrorKind::NotReversible);
    assert!(
        unsupported
            .to_string()
            .contains("unused quantization table")
    );
    let jpeg = grayscale_jpeg_for_recompression();
    let pos = jpeg.windows(2).position(|s| s == [255, 192]).unwrap();
    for process in [192, 193] {
        let mut input = jpeg.clone();
        input[pos + 1] = process;
        let output = recompress_jpeg(&input).unwrap();
        assert_eq!(reconstruct_jpeg(&output).unwrap(), input);
        let reference = container::parse(&output).unwrap();
        let bare = container::wrap(&reference.codestream, None);
        assert!(
            reconstruct_jpeg(&bare)
                .unwrap_err()
                .is_no_reconstruction_data()
        );
        let damage = container::wrap(&reference.codestream, Some(&[0]));
        assert!(reconstruct_jpeg(&damage).is_err());
        assert!(reconstruct_jpeg(&output[..output.len() / 2]).is_err());
        assert!(
            recompress::recompress_for(&input, Some(if process == 192 { 193 } else { 192 }))
                .is_err()
        );
    }
    for process in [195, 197, 201, 202, 203] {
        let mut corrupt = jpeg.clone();
        corrupt[pos + 1] = process;
        assert!(recompress_jpeg(&corrupt).is_err());
    }
    for length in 2..8 {
        let mut short = jpeg.clone();
        short[pos + 2..pos + 4].copy_from_slice(&(length as u16).to_be_bytes());
        assert!(jpegparse::parse_jpeg(&short).is_err());
    }
    let mut short = jpeg.clone();
    let dqt = short.windows(2).position(|s| s == [255, 219]).unwrap();
    for size in [0, 1, 63, 65] {
        short[dqt + 2..dqt + 4].copy_from_slice(&((size + 3) as u16).to_be_bytes());
        assert!(jpegparse::parse_jpeg(&short).is_err());
    }
}
#[test]
fn jpeg_reconstruction_validates_scan_quantizer_and_marker_values() {
    let original = jpegparse::parse_jpeg(&jpeg()).unwrap().data;
    assert_eq!(jpegwriter::write_jpeg(&original).unwrap(), jpeg());
    for count in [0, 5] {
        let mut j = original.clone();
        j.scans[0].num_components = count;
        assert!(recompress::write_jpeg_data(&j).is_err());
        assert!(jpegwriter::write_jpeg(&j).is_err());
    }
    for id in [4, 255] {
        for i in 0..3 {
            let mut j = original.clone();
            let c = &mut j.scans[0].components[0];
            match i {
                0 => c.comp_idx = id,
                1 => c.dc_tbl = id,
                _ => c.ac_tbl = id,
            }
            assert!(recompress::write_jpeg_data(&j).is_err());
            assert!(jpegwriter::write_jpeg(&j).is_err());
        }
    }
    for value in [-1, 0, 256, 65536] {
        let mut j = original.clone();
        j.quant[0].values[0] = value;
        assert!(jpegwriter::write_jpeg(&j).is_err());
    }
    for m in [0, 1, 127, 191] {
        let mut j = original.clone();
        j.marker_order.insert(0, m);
        assert!(recompress::write_jpeg_data(&j).is_err());
    }
    let mut j = original.clone();
    j.com_data.push(Vec::new());
    assert!(recompress::write_jpeg_data(&j).is_err());
    j.com_data.clear();
    j.app_data.push(Vec::new());
    j.app_marker_type.push(0);
    assert!(recompress::write_jpeg_data(&j).is_err());
}
#[test]
fn jpeg_metadata_counts_and_payloads_are_representable() {
    use jbrd::{APP_EXIF, APP_ICC, APP_XMP, read_jpeg_data};
    let original = jpegparse::parse_jpeg(&jpeg()).unwrap().data;
    let make = |kind, size, count| {
        let mut j = original.clone();
        for _ in 0..count {
            j.marker_order.insert(0, 0xe2);
            j.app_data.insert(0, vec![0; size]);
            j.app_marker_type.insert(0, kind);
        }
        recompress::write_jpeg_data(&j).unwrap()
    };
    let d = read_jpeg_data(&make(APP_ICC, 17, 255)).unwrap();
    for (i, marker) in d.app_data[..255].iter().enumerate() {
        assert_eq!(&marker[15..17], &[i as u8 + 1, 255]);
    }
    assert!(read_jpeg_data(&make(APP_ICC, 17, 256)).is_err());
    for k in [APP_EXIF, APP_XMP] {
        assert!(read_jpeg_data(&make(k, 4, 1)).is_err());
    }
    let mut j = original.clone();
    j.marker_order.insert(0, 255);
    j.inter_marker.push(vec![0; 65535]);
    let out = read_jpeg_data(&recompress::write_jpeg_data(&j).unwrap()).unwrap();
    assert_eq!(out.inter_marker[0].len(), 65535);
    j.inter_marker[0].push(0);
    assert!(recompress::write_jpeg_data(&j).is_err());
}
#[test]
fn descriptor_bounds_color_and_precision_are_checked_on_the_dicom_path() {
    use dicom::*;
    let mono = crate::pixel::Metadata {
        columns: 16,
        rows: 16,
        bits_allocated: 16,
        bits_stored: 12,
        high_bit: 11,
        samples_per_pixel: 1,
        number_of_frames: 1,
        photometric_interpretation: "MONOCHROME2".into(),
        ..Default::default()
    };
    let signed = crate::pixel::Metadata {
        pixel_representation: 1,
        ..mono.clone()
    };
    let codes: Vec<i16> = (0..256).map(|i| i * 16 - 2048).collect();
    let raw: Vec<_> = codes.iter().flat_map(|i| i.to_le_bytes()).collect();
    let unsigned: Vec<_> = codes
        .iter()
        .flat_map(|i| (i + 2048).to_le_bytes())
        .collect();
    let data = encode_lossless_frame(&raw, &signed).unwrap();
    assert_eq!(
        decode_native_frame(&data, &signed, UID_LOSSLESS).unwrap().0,
        raw
    );
    assert_eq!(
        decode_native_frame(&data, &mono, UID_LOSSLESS).unwrap().0,
        unsigned
    );
    for cut in (1..data.len()).step_by(7) {
        assert!(
            decode_native_frame(&data[..cut], &mono, UID_LOSSLESS).is_err(),
            "cut {cut}"
        );
    }
    for short in [false, true] {
        let mut wrong = mono.clone();
        if short {
            wrong.columns = 0;
        } else {
            wrong.columns = 15;
        }
        assert!(decode_native_frame(&data, &wrong, UID_LOSSLESS).is_err());
    }
    let rgb = crate::pixel::Metadata {
        samples_per_pixel: 3,
        planar_configuration_present: true,
        photometric_interpretation: "RGB".to_owned(),
        ..mono.clone()
    };
    assert!(decode_native_frame(&data, &rgb, UID_LOSSLESS).is_err());
    assert!(
        LossyEncoder::new(85)
            .unwrap()
            .encode_frame(&raw.repeat(3), &rgb)
            .is_err()
    );
    let huge = crate::pixel::Metadata {
        rows: 65535,
        columns: 65535,
        ..mono.clone()
    };
    let e = decode_native_frame(&[], &huge, UID_JPEG_XL).unwrap_err();
    assert_eq!(e.kind, DicomErrorKind::Codec(ErrorKind::Limit));
    let normal = decode_native_frame(&[], &mono, UID_JPEG_XL).unwrap_err();
    assert_ne!(normal.kind, e.kind);
    for wrong in [
        crate::pixel::Metadata {
            bits_allocated: 1,
            ..mono.clone()
        },
        crate::pixel::Metadata {
            high_bit: 12,
            ..mono.clone()
        },
        crate::pixel::Metadata {
            pixel_representation: 2,
            ..mono.clone()
        },
        crate::pixel::Metadata {
            samples_per_pixel: 2,
            ..mono.clone()
        },
        crate::pixel::Metadata {
            planar_configuration: 1,
            ..rgb.clone()
        },
        crate::pixel::Metadata {
            photometric_interpretation: "YBR_FULL".into(),
            ..rgb.clone()
        },
    ] {
        assert!(encode_lossless_frame(&raw, &wrong).is_err());
    }
    let gray = crate::pixel::Metadata {
        bits_allocated: 8,
        bits_stored: 8,
        high_bit: 7,
        ..mono
    };
    let lossy = LossyEncoder::new(85)
        .unwrap()
        .encode_frame(&(0..=255).collect::<Vec<_>>(), &gray)
        .unwrap();
    assert_eq!(
        decode_native_frame(&lossy, &gray, UID_JPEG_XL)
            .unwrap()
            .0
            .len(),
        256
    );
    assert!(decode_native_frame(&lossy[..lossy.len() / 2], &gray, UID_JPEG_XL).is_err());
    assert_eq!((FLAG_PATCHES, FLAG_SPLINES, FLAG_NOISE), (2, 16, 1));
}
fn mono16() -> crate::pixel::Metadata {
    crate::pixel::Metadata {
        columns: 16,
        rows: 16,
        bits_allocated: 8,
        bits_stored: 8,
        high_bit: 7,
        samples_per_pixel: 1,
        number_of_frames: 1,
        photometric_interpretation: "MONOCHROME2".into(),
        ..Default::default()
    }
}
fn metadata_bits(w: &mut BitWriter, orientation: u32, extra: Option<u32>) {
    w.bool(false);
    w.bool(orientation != 1);
    if orientation != 1 {
        w.write(3, u64::from(orientation - 1));
        w.write(3, 0);
    }
    w.write(3, 0);
    w.bool(true);
    w.write(2, u64::from(extra.is_some()));
    if let Some(kind) = extra {
        w.bool(false);
        w.enum_value(kind);
        w.write(3, 0);
        w.write(2, 0);
        w.write(2, 1);
        w.write(4, 5);
        for b in b"layer" {
            w.write(8, u64::from(*b));
        }
        match kind {
            0 => w.bool(true),
            2 => {
                for raw in [0x3c00, 0x3800, 0x3400, 0x3c00] {
                    w.write(16, raw);
                }
            }
            5 => w.write(2, 0),
            _ => {}
        }
    }
    w.bool(false);
    w.bool(false);
    w.bool(false);
    w.enum_value(1);
    w.enum_value(1);
    w.bool(false);
    w.enum_value(13);
    w.enum_value(1);
    if orientation != 1 {
        w.bool(true);
    }
    w.u64(0);
    w.bool(true);
}
#[test]
fn auxiliary_channel_names_spot_components_and_header_boundaries() {
    for kind in [0, 1, 2, 3, 4, 5, 6, 15, 16] {
        let mut w = BitWriter::default();
        metadata_bits(&mut w, 1, Some(kind));
        w.write(5, 23);
        let raw = w.into_bytes();
        let mut r = BitReader::new(&raw);
        let m = read_image_metadata(&mut r);
        assert_eq!(m.extra_channels.len(), 1);
        let e = &m.extra_channels[0];
        assert_eq!(e.kind, kind);
        assert_eq!(e.name, b"layer");
        assert_eq!(e.depth.bits_per_sample, 8);
        assert_eq!(e.dim_shift, 0);
        assert_eq!(e.spot, (kind == 2).then_some([1., 0.5, 0.25, 1.]));
        assert_eq!(m.colour.colour_space, COLOUR_SPACE_GREY);
        assert_eq!(r.u(5), 23);
        r.check().unwrap();
    }
}
#[test]
fn inverse_opsin_preserves_matrix_biases_and_next_field() {
    let values = [
        9.5,
        -8.25,
        -0.25,
        -3.5,
        4.5,
        -0.125,
        -3.75,
        2.75,
        2.,
        -0.00390625,
        -0.001953125,
        -0.0009765625,
        0.875,
        0.9375,
        0.96875,
        0.125,
    ];
    for custom in [false, true] {
        let mut w = BitWriter::default();
        w.bool(true);
        w.bool(false);
        w.bool(!custom);
        if custom {
            for f in values {
                w.f16(f);
            }
        }
        w.write(3, 0);
        w.write(5, 22);
        let raw = w.into_bytes();
        let mut r = BitReader::new(&raw);
        let m = read_image_metadata(&mut r);
        assert_eq!(m.custom_opsin, custom.then_some(values));
        assert_eq!(m.upsampling_mask, 0);
        assert_eq!(r.u(5), 22);
        r.check().unwrap();
    }
}
#[test]
fn only_original_jpeg_reconstruction_can_bypass_pixel_orientation() {
    let original = grayscale_jpeg_for_recompression();
    let jxl = recompress_jpeg(&original).unwrap();
    let c = container::parse(&jxl).unwrap();
    let mut r = BitReader::new(&c.codestream);
    let h = read_codestream_header(&mut r).unwrap();
    assert_eq!(h.meta.orientation, 1);
    let mut w = BitWriter::default();
    w.write(16, 0x0aff);
    write_size_header(&mut w, 16, 16);
    metadata_bits(&mut w, 3, None);
    w.zero_pad();
    let mut changed = w.into_bytes();
    changed.extend_from_slice(&c.codestream[r.byte_pos()..]);
    let oriented = container::wrap(&changed, c.jbrd.as_deref());
    let m = mono16();
    for (data, uid) in [
        (&jxl, dicom::UID_JPEG_XL),
        (&oriented, dicom::UID_JPEG_RECOMPRESSION),
    ] {
        assert_eq!(
            checked::decode(data, &m, uid, || false).unwrap(),
            checked::Frame::Jpeg(original.clone())
        );
    }
    assert_eq!(reconstruct_jpeg(&oriented).unwrap(), original);
    let e = checked::decode(&oriented, &m, dicom::UID_JPEG_XL, || false).unwrap_err();
    assert_eq!(e.kind, checked::Kind::Unsupported);
    assert!(e.reason.contains("orientation 3"));
}
#[derive(Default)]
struct Features {
    flags: u64,
    extra: Option<u32>,
    scale: u64,
    origin: Option<(i32, i32)>,
    blend: u32,
    lf: bool,
}
fn header_only(f: Features) -> Vec<u8> {
    let mut w = BitWriter::default();
    w.write(16, 0x0aff);
    write_size_header(&mut w, 16, 16);
    metadata_bits(&mut w, 1, f.extra);
    w.zero_pad();
    w.bool(false);
    w.write(2, u64::from(f.lf));
    w.bool(false);
    w.u64(f.flags);
    w.bool(false);
    w.write(2, f.scale);
    if f.extra.is_some() {
        w.write(2, 0);
    }
    w.write(2, 0);
    if f.lf {
        w.write(2, 0);
    } else {
        w.bool(f.origin.is_some());
        if let Some((x, y)) = f.origin {
            for v in [pack_signed(x), pack_signed(y), 16, 12] {
                w.write(2, 0);
                w.write(8, u64::from(v));
            }
        }
        w.u32(f.blend, val(0), val(1), val(2), bits_off(2, 3));
        if f.origin.is_some() || f.blend != 0 {
            w.write(2, 1);
        }
        if f.extra.is_some() {
            w.write(2, 0);
        }
        w.bool(true);
    }
    w.write(2, 0);
    w.bool(true);
    w.u64(0);
    w.into_bytes()
}
fn refused(f: Features, expected: &str) {
    let e = checked::decode(&header_only(f), &mono16(), dicom::UID_JPEG_XL, || false).unwrap_err();
    assert_eq!(e.kind, checked::Kind::Unsupported, "{expected}: {e:?}");
    assert!(e.reason.contains(expected), "{expected}: {e:?}");
}
#[test]
fn patch_spline_and_isolated_dc_frames_are_refused_before_section_reads() {
    refused(
        Features {
            flags: 2,
            ..Default::default()
        },
        "patch dictionary",
    );
    refused(
        Features {
            flags: 16,
            ..Default::default()
        },
        "splines",
    );
    refused(
        Features {
            lf: true,
            ..Default::default()
        },
        "DC frame",
    );
    let header = header_only(Features::default());
    assert_eq!(
        checked::decode(&header, &mono16(), dicom::UID_JPEG_XL, || false)
            .unwrap_err()
            .kind,
        checked::Kind::Malformed
    );
}
#[test]
fn auxiliary_planes_with_upsampling_require_a_compositor() {
    for kind in [0, 1, 2] {
        for scale in [1, 2, 3] {
            refused(
                Features {
                    extra: Some(kind),
                    scale,
                    ..Default::default()
                },
                "extra channels in an upsampled frame",
            );
        }
    }
}
#[test]
fn cropped_or_blended_images_do_not_expose_uncomposited_pixels() {
    for origin in [(0, 0), (1, 2), (-1, -2)] {
        let input = Features {
            origin: Some(origin),
            ..Default::default()
        };
        let raw = header_only(input);
        let mut r = BitReader::new(&raw);
        let hdr = read_codestream_header(&mut r).unwrap();
        let f = read_frame_fields(&mut r, &hdr.meta).unwrap();
        assert_eq!((f.x0, f.y0), origin);
        assert_eq!((f.width, f.height), (16, 12));
        refused(
            Features {
                origin: Some(origin),
                ..Default::default()
            },
            "custom size or origin",
        );
    }
    for blend in [1, 4] {
        refused(
            Features {
                blend,
                ..Default::default()
            },
            "blending",
        );
    }
}
#[test]
fn square_sizes_omit_width_in_strict_encoding_without_changing_the_default_stream() {
    for (cols, rows, nbits) in [(300, 300, 15), (2048, 2048, 19), (1, 1, 15), (17, 9, 26)] {
        let mut w = BitWriter::default();
        write_dimensions(&mut w, cols, rows, true);
        assert_eq!(w.bit_len(), nbits);
        w.write(5, 19);
        let raw = w.into_bytes();
        let mut r = BitReader::new(&raw);
        assert_eq!(read_size_header(&mut r), (cols as u64, rows as u64));
        assert_eq!(r.u(5), 19);
        r.check().unwrap();
    }
    let m = mono16();
    let pixels = (0..=255).collect::<Vec<_>>();
    let default = dicom::encode_lossless_frame(&pixels, &m).unwrap();
    let compact = checked::encode(&pixels, &m).unwrap();
    assert!(compact.len() < default.len());
    for src in [compact, default] {
        assert_eq!(
            checked::decode(&src, &m, dicom::UID_LOSSLESS, || false).unwrap(),
            checked::Frame::Pixels(pixels.clone())
        );
    }
}
fn redefined_quantizer(per_scan: bool) -> Vec<u8> {
    fn segment(dst: &mut Vec<u8>, id: u8, payload: &[u8]) {
        dst.extend([255, id]);
        dst.extend(((payload.len() + 2) as u16).to_be_bytes());
        dst.extend_from_slice(payload);
    }
    let mut buf = vec![255, 216];
    segment(
        &mut buf,
        192,
        &[8, 0, 8, 0, 8, 3, b'R', 17, 0, b'G', 17, 0, b'B', 17, 0],
    );
    let mut tables = Vec::new();
    for (id, symbol) in [(0, 4), (16, 0)] {
        tables.extend([id, 1]);
        tables.extend([0; 15]);
        tables.push(symbol);
    }
    segment(&mut buf, 196, &tables);
    let table = |dst: &mut Vec<u8>, value: u8| {
        let mut q = [value; 65];
        q[0] = 0;
        segment(dst, 219, &q);
    };
    if !per_scan {
        table(&mut buf, 3);
        table(&mut buf, 5);
    }
    for (channel, step) in [(b'R', 3), (b'G', 5), (b'B', 7)] {
        if per_scan {
            table(&mut buf, step);
        }
        segment(&mut buf, 218, &[1, channel, 0, 0, 63, 0]);
        buf.push(0b0100_0011);
    }
    buf.extend([255, 217]);
    buf
}
#[test]
fn quantizer_destinations_bind_when_a_component_first_appears_in_a_scan() {
    for (per_scan, indices, samples) in [
        (true, [0, 1, 2], [131, 133, 135]),
        (false, [1, 1, 1], [133, 133, 133]),
    ] {
        let raw = redefined_quantizer(per_scan);
        let j = jpegparse::parse_jpeg(&raw).unwrap().data;
        assert_eq!(
            j.components.iter().map(|c| c.quant_idx).collect::<Vec<_>>(),
            indices
        );
        assert_eq!(j.quant.len(), if per_scan { 3 } else { 2 });
        for (c, p) in j.components.iter().zip(samples) {
            assert_eq!(j.quant[c.quant_idx as usize].values, [p - 128; 64]);
            assert_eq!(c.coeffs[0], 8);
        }
        assert_eq!(
            render::render_jpeg(&j, false, 8).samples,
            samples.repeat(64)
        );
        assert_eq!(jpegwriter::write_jpeg(&j).unwrap(), raw);
        let wire = recompress::encode_recompressed(&j, false).unwrap();
        let boxed = container::parse(&wire).unwrap();
        let (_, state) = reconstruct::read_jpeg_compatible_frame(&boxed.codestream).unwrap();
        assert_eq!(state.raw_q_table.len(), 3 * 64);
        for (p, plane) in samples.iter().zip(state.raw_q_table.as_chunks::<64>().0) {
            assert_eq!(plane, &[*p - 128; 64]);
        }
        if per_scan {
            let rebuilt = recompress_jpeg(&raw).unwrap();
            assert_eq!(reconstruct_jpeg(&rebuilt).unwrap(), raw);
        }
    }
    let mut missing = redefined_quantizer(true);
    let t = missing.windows(2).position(|s| s == [255, 219]).unwrap();
    missing.drain(t..t + 69);
    assert!(jpegparse::parse_jpeg(&missing).is_err());
}
#[test]
fn inverse_dct_saturates_before_narrowing_the_output_precision() {
    let mut j = jpegparse::parse_jpeg(&jpeg()).unwrap().data;
    for dc in [i16::MIN, i16::MAX] {
        j.quant[0].values.fill(65535);
        j.components[0].coeffs.fill(dc);
        for precision in [8, 12] {
            let img = render::render_jpeg(&j, false, precision);
            assert_eq!(img.samples.len(), 256);
            let max = (1 << precision) - 1;
            assert!(img.samples.iter().all(|&v| (0..=max).contains(&v)));
            assert!(img.samples.contains(&0));
            assert!(img.samples.contains(&max));
            assert_eq!(img.samples[0], if dc < 0 { 0 } else { max });
        }
    }
}
#[test]
fn modular_gradient_context_uses_the_previous_value_until_row_end() {
    struct Trace(Vec<i32>);
    impl PixelCoder for Trace {
        fn code(&mut self, leaf: &TreeNode, _prediction: i64, current: i32) -> i32 {
            self.0.push(leaf.lchild);
            current
        }
        fn row_done(&mut self) -> Result<(), Error> {
            Ok(())
        }
    }
    for (property, expected) in [(8, [0, 2, 7, 2, 2, 9]), (9, [0, 2, 9, 2, 11, 23])] {
        for split_val in -8..=24 {
            let tree = MaTree {
                nodes: vec![
                    TreeNode {
                        property,
                        split_val,
                        lchild: 1,
                        rchild: 2,
                        ..Default::default()
                    },
                    TreeNode {
                        property: -1,
                        lchild: 1,
                        ..Default::default()
                    },
                    TreeNode {
                        property: -1,
                        lchild: 0,
                        ..Default::default()
                    },
                ],
                max_prop: property.into(),
                uses_wp: false,
            };
            let mut ch = Channel::new(3, 2);
            ch.data = vec![2, 9, 12, 4, 20, 7];
            let mut img = ModularImage {
                channels: vec![ch],
                bit_depth: 8,
                ..Default::default()
            };
            let mut trace = Trace(Vec::new());
            walk_channel(&tree, &DEFAULT_WP, &mut img, 0, 0, &mut trace).unwrap();
            assert_eq!(trace.0, expected.map(|value| i32::from(value > split_val)));
        }
    }
}
