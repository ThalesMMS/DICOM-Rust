#![cfg(feature = "render")]
#[path = "support/build.rs"]
mod build;
use build::*;
use dicom_rust::object::{File, Vr};
use dicom_rust::pixel::extract::render_frame;
use dicom_rust::pixel::frame::FrameImage;
use dicom_rust::pixel::render_single::render_single_frame;
use dicom_rust::render::window::{WindowLevel, windowed_gray};
fn gray(img: FrameImage) -> (usize, usize, Vec<u8>) {
    match img {
        FrameImage::Gray(g) => (g.width, g.height, g.pixels),
        FrameImage::Rgba(_) => panic!("colour output for a grayscale frame"),
    }
}
fn with_window(
    mut ds: dicom_rust::object::Object,
    center: &str,
    width: &str,
    slope: &str,
    intercept: &str,
) -> File {
    ds.put(text(0x0028, 0x1050, Vr::DS, center));
    ds.put(text(0x0028, 0x1051, Vr::DS, width));
    ds.put(text(0x0028, 0x1053, Vr::DS, slope));
    ds.put(text(0x0028, 0x1052, Vr::DS, intercept));
    write_and_read(ds, EXPLICIT_LE).1
}
#[test]
fn grayscale_frames_follow_the_window() {
    for (allocated, bits, center, width, slope, intercept) in [
        (8, 8, 128.0, 256.0, 1.0, 0.0),
        (8, 8, 60.0, 40.0, 1.0, 0.0),
        (16, 12, 1000.0, 2000.0, 1.0, -1024.0),
        (16, 12, 40.0, 400.0, 2.0, -2048.0),
    ] {
        let (rows, cols) = (7, 9);
        let f = with_window(
            image(rows, cols, 1, allocated, bits),
            &center.to_string(),
            &width.to_string(),
            &slope.to_string(),
            &intercept.to_string(),
        );
        let window = WindowLevel::new(center, width);
        let stored = samples(rows, cols, 1, bits);
        for img in [render_frame(&f, 0), render_single_frame(&f, 0)] {
            let (w, h, pixels) = gray(img.expect("render"));
            assert_eq!((w, h), (cols, rows));
            let want: Vec<u8> = stored
                .iter()
                .map(|&s| windowed_gray(s as f64 * slope + intercept, &window))
                .collect();
            assert_eq!(
                pixels, want,
                "bits {bits} window {center}/{width} rescale {slope}/{intercept}"
            );
        }
    }
    let w = WindowLevel::new(100.0, 50.0);
    assert_eq!(windowed_gray(0.0, &w), 0);
    assert_eq!(windowed_gray(1000.0, &w), 255);
    assert!(
        (129..=131).contains(&windowed_gray(100.0, &w)),
        "{}",
        windowed_gray(100.0, &w)
    );
}
#[test]
fn monochrome1_is_inverted() {
    let mut ds = image(4, 6, 1, 8, 8);
    let normal = gray(render_frame(&with_window(ds.clone(), "128", "256", "1", "0"), 0).unwrap()).2;
    ds.put(text(0x0028, 0x0004, Vr::CS, "MONOCHROME1"));
    let inverted = gray(render_frame(&with_window(ds, "128", "256", "1", "0"), 0).unwrap()).2;
    for (a, b) in normal.iter().zip(&inverted) {
        assert!((255 - *a as i32 - *b as i32).abs() <= 1, "{a} {b}");
    }
}
#[test]
fn colour_frames_keep_their_samples() {
    let (rows, cols) = (5, 3);
    let f = write_and_read(image(rows, cols, 3, 8, 8), EXPLICIT_LE).1;
    let rgb = samples(rows, cols, 3, 8);
    match render_frame(&f, 0).expect("render") {
        FrameImage::Rgba(img) => {
            assert_eq!((img.width, img.height), (cols, rows));
            for (i, px) in img.pixels.chunks(4).enumerate() {
                assert_eq!(
                    &px[..3],
                    &[rgb[3 * i] as u8, rgb[3 * i + 1] as u8, rgb[3 * i + 2] as u8]
                );
                assert_eq!(px[3], 255);
            }
        }
        FrameImage::Gray(_) => panic!("gray output for RGB"),
    }
}
#[test]
fn each_frame_of_a_multi_frame_file_renders() {
    let (rows, cols) = (4, 4);
    let one = samples(rows, cols, 1, 8);
    let mut pixels: Vec<u8> = one.iter().map(|&s| s as u8).collect();
    pixels.extend(one.iter().map(|&s| 255 - s as u8));
    let mut ds = image(rows, cols, 1, 8, 8);
    ds.put(raw(0x7FE0, 0x0010, Vr::OB, pixels.clone()));
    ds.put(text(0x0028, 0x0008, Vr::IS, "2"));
    let f = with_window(ds, "127.5", "256", "1", "0");
    let first = gray(render_frame(&f, 0).unwrap()).2;
    let second = gray(render_frame(&f, 1).unwrap()).2;
    assert_ne!(first, second);
    for (a, b) in first.iter().zip(&second) {
        assert!((*a as i32 + *b as i32 - 255).abs() <= 2, "{a} {b}");
    }
    assert!(render_frame(&f, 2).is_err(), "no third frame");
}
#[test]
fn indexed_native_frames_match_full_extraction_including_packed_bits() {
    use dicom_rust::pixel::extract::{extract_frame, extract_frames};
    use dicom_rust::pixel::frame_reader::decode_file_frame;
    for (bits, syntax, bytes) in [
        (1, EXPLICIT_LE, vec![0x57, 0x36, 0x41, 0x03]),
        (8, EXPLICIT_BE, (0..28).collect()),
        (16, EXPLICIT_LE, (0..54).collect()),
    ] {
        let mut ds = image(3, 3, 1, 8, 8);
        ds.put(text(0x0028, 0x0008, Vr::IS, "3"));
        ds.put(us(0x0028, 0x0100, &[bits]));
        ds.put(us(0x0028, 0x0101, &[bits]));
        ds.put(us(0x0028, 0x0102, &[bits - 1]));
        ds.put(raw(0x7FE0, 0x0010, Vr::OW, bytes));
        let f = write_and_read(ds, syntax).1;
        let all = extract_frames(&f).unwrap();
        for index in [2, 0, 1] {
            let single = extract_frame(&f, index).unwrap().unwrap();
            assert_eq!(single, all[index as usize]);
            let (_, data, _) = decode_file_frame(&f, index, None).unwrap();
            assert_eq!(data, single.native_frame().unwrap().data);
        }
        for index in [-1, 3] {
            assert!(decode_file_frame(&f, index, None).is_err());
            assert!(extract_frame(&f, index).unwrap().is_none());
        }
    }
}
#[test]
fn plane_conversion_and_window_match_scalar_samples() {
    use dicom_rust::display::*;
    let bytes: Vec<_> = (0..=u16::MAX).flat_map(u16::to_le_bytes).collect();
    for (allocated, bits, high, signed, big_endian) in [
        (8, 7, 7, true, false),
        (8, 8, 7, false, false),
        (16, 12, 14, true, true),
        (16, 12, 11, false, false),
        (16, 16, 15, true, false),
        (16, 16, 15, false, true),
        (32, 31, 31, true, true),
    ] {
        let reader = StoredSampleReader::new(allocated, bits, high, signed, big_endian).unwrap();
        let n = bytes.len() / reader.width();
        let mut frame = Frame {
            pixels: &bytes,
            rows: 256,
            columns: (n / 256) as i64,
            format: PixelFormat {
                bits_allocated: allocated,
                bits_stored: bits,
                high_bit: high,
                signed,
                big_endian,
            },
            ..Frame::default()
        };
        let stored: Vec<_> = bytes
            .chunks_exact(reader.width())
            .map(|b| reader.value(b))
            .collect();
        if allocated == 16 {
            let mut out = vec![0i16; n];
            let result = decode_stored_into(&mut out, &frame);
            let valid = stored
                .iter()
                .take_while(|&&v| i16::try_from(v).is_ok())
                .count();
            assert_eq!(result.is_ok(), valid == n);
            assert!(
                out[..valid]
                    .iter()
                    .zip(&stored)
                    .all(|(&o, &s)| i64::from(o) == s)
            );
            assert!(out[valid..].iter().all(|&v| v == 0));
        }
        for (slope, intercept, function, width) in [
            (1., -1024., VoiFunction::Linear, 400.),
            (-1.137, 0.3, VoiFunction::LinearExact, 128.5),
            (0., 2.5, VoiFunction::Linear, 1.),
            (1., 0., VoiFunction::Sigmoid, 63.),
        ] {
            frame.modality = ModalityLut {
                slope,
                intercept,
                lut: None,
            };
            frame.voi = VoiLut {
                center: 40.,
                width,
                function,
                ..Default::default()
            };
            let reference: Vec<_> = stored.iter().map(|&v| frame.modality.apply(v)).collect();
            assert_eq!(decode_modality(&frame).unwrap(), reference);
            let mut out = vec![0.; n + 1];
            decode_modality_f32_into(&frame, &mut out).unwrap();
            assert_eq!(out[n], 0.);
            assert!(
                out.iter()
                    .zip(&reference)
                    .all(|(&v, &r)| v.to_bits() == (r as f32).to_bits())
            );
            if allocated <= 16 {
                let image = render_gray(&frame).unwrap();
                assert!(
                    image
                        .pixels
                        .iter()
                        .zip(&reference)
                        .all(|(&o, &r)| o == frame.voi.window_byte(r))
                );
            }
        }
    }
}
