#![cfg(feature = "render")]
use dicom_rust::pixel::Metadata;
use dicom_rust::render::frame::Frame;
use dicom_rust::render::view_contracts::volume_in_plane_smooth_kernel;
use dicom_rust::render::volume::{Stack, build_volume};
use dicom_rust::render::vr_transfer::VrPrefilterId;
use dicom_rust::render::{Rescale, WindowLevel};
use std::sync::Arc;
const SIDE: usize = 7;
fn smoothed(images: &[[i16; SIDE * SIDE]]) -> Vec<f32> {
    let window = WindowLevel::new(40.0, 400.0);
    let mut stack = Stack::new(Vec::new());
    stack.uid = "1.2.826.0.1.3680043.10.1010.91".into();
    stack.modality = "CT".into();
    stack.default_window = window.clone();
    stack.pixel_spacing = vec![1.0, 1.0];
    stack.slice_thickness = 1.0;
    for (z, samples) in images.iter().enumerate() {
        stack.frames.push(Some(Arc::new(Frame {
            sop_instance_uid: format!("1.2.826.0.1.3680043.10.1010.91.{}", z + 1),
            metadata: Metadata {
                rows: SIDE as u16,
                columns: SIDE as u16,
                samples_per_pixel: 1,
                bits_allocated: 16,
                bits_stored: 16,
                high_bit: 15,
                pixel_representation: 1,
                photometric_interpretation: "MONOCHROME2".into(),
                number_of_frames: 1,
                ..Default::default()
            },
            pixel_bytes: Arc::new(samples.iter().flat_map(|v| v.to_le_bytes()).collect()),
            default_window: window.clone(),
            rescale: Rescale {
                slope: 1.0,
                intercept: 0.0,
            },
            image_position: vec![0.0, 0.0, z as f64],
            image_orientation: vec![1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            pixel_spacing: vec![1.0, 1.0],
            slice_thickness: 1.0,
            instance_number: z as i64 + 1,
            ..Default::default()
        })));
    }
    let volume = build_volume(&stack).unwrap_or_else(|e| panic!("build_volume: {e}"));
    volume
        .prepare_vr_volume(None, VrPrefilterId::IN_PLANE_SMOOTH_5X5)
        .unwrap_or_else(|e| panic!("prepare_vr_volume: {e}"))
        .prefiltered_values()
        .expect("smoothed values")
        .to_vec()
}
#[test]
fn constant_slices_keep_their_value_and_do_not_mix() {
    let values = [-1000, 40, 3071];
    let result = smoothed(&values.map(|value| [value; SIDE * SIDE]));
    let (images, remainder) = result.as_chunks::<{ SIDE * SIDE }>();
    assert!(remainder.is_empty());
    assert_eq!(images.len(), values.len());
    for (image, value) in images.iter().zip(values) {
        assert!(
            image.iter().all(|v| (v - f32::from(value)).abs() <= 1e-3),
            "{value}: {image:?}"
        );
    }
}
#[test]
fn an_impulse_spreads_over_its_neighbours_and_keeps_its_sum() {
    const PEAK: i16 = 10_000;
    let mut middle = [0; SIDE * SIDE];
    middle[3 * SIDE + 3] = PEAK;
    let result = smoothed(&[[0; SIDE * SIDE], middle, [0; SIDE * SIDE]]);
    let (before, rest) = result.split_at(SIDE * SIDE);
    let (image, after) = rest.split_at(SIDE * SIDE);
    assert!(before.iter().chain(after).all(|v| *v == 0.0));
    let kernel = volume_in_plane_smooth_kernel();
    for (i, value) in image.iter().enumerate() {
        let (row, column) = (i / SIDE, i % SIDE);
        let inside = (1..=5).contains(&row) && (1..=5).contains(&column);
        let weight = if inside {
            kernel[row - 1][column - 1]
        } else {
            0.0
        };
        let expected = weight * f32::from(PEAK);
        assert!(
            (value - expected).abs() <= 1e-2,
            "[{row}][{column}] {value}"
        );
    }
    let sum: f32 = image.iter().sum();
    assert!((sum - f32::from(PEAK)).abs() <= 0.1, "{sum}");
}
