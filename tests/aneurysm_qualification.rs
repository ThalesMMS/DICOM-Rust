#![cfg(feature = "render")]
use dicom_rust::pixel::Metadata;
use dicom_rust::render::cpr::{CprPath, new_cpr_path_checked};
use dicom_rust::render::frame::Frame;
use dicom_rust::render::vec3::Vec3;
use dicom_rust::render::volume::{Stack, Volume, build_volume};
use dicom_rust::render::{Rescale, WindowLevel};
use dicom_rust::roi::cpr_lumen::CprLumenOptions;
use dicom_rust::roi::cpr_stretch::{cpr_stretch_summary, measure_cpr_sections_at};
use std::f64::consts::PI;
use std::sync::Arc;
const SPACING: f64 = 0.5;
const COLUMNS: usize = 64;
const ROWS: usize = 40;
const SLICES: usize = 64;
const CENTRE: (f64, f64) = (-14.0, 16.0);
const BEND: f64 = 30.0;
const Y0: f64 = 10.1;
const FROM: f64 = -PI / 6.0;
const TO: f64 = PI / 6.0;
const BULGE: (f64, f64) = (10.0, 22.0);
const LUMEN_HU: f64 = 400.0;
const TISSUE_HU: f64 = 40.0;
fn bump(s: f64) -> f64 {
    if s <= BULGE.0 || s >= BULGE.1 {
        return 0.0;
    }
    0.5 * (1.0 - (2.0 * PI * (s - BULGE.0) / (BULGE.1 - BULGE.0)).cos())
}
fn semi_axes(s: f64) -> (f64, f64) {
    (3.0 + 4.0 * bump(s), 3.0 + 3.0 * bump(s))
}
fn truth(s: f64) -> (f64, f64, f64) {
    let (a, b) = semi_axes(s);
    (PI * a * b, 2.0 * a.min(b), 2.0 * a.max(b))
}
fn value(p: Vec3) -> f64 {
    let (dx, dz) = (p.x - CENTRE.0, p.z - CENTRE.1);
    let angle = dz.atan2(dx);
    let s = BEND * (angle - FROM);
    let (across, within) = semi_axes(s);
    let n = (dx * dx + dz * dz).sqrt() - BEND;
    let y = p.y - Y0;
    if (y / across).powi(2) + (n / within).powi(2) <= 1.0 {
        LUMEN_HU
    } else {
        TISSUE_HU
    }
}
fn volume() -> Arc<Volume> {
    let window = WindowLevel::new(200.0, 800.0);
    let mut stack = Stack::new(Vec::new());
    stack.uid = "1.2.826.0.1.3680043.10.1561.79".into();
    stack.default_window = window.clone();
    stack.pixel_spacing = vec![SPACING, SPACING];
    stack.slice_thickness = SPACING;
    stack.modality = "CT".into();
    let sub = [-1.0 / 3.0, 0.0, 1.0 / 3.0];
    for z in 0..SLICES {
        let mut pixels = vec![0u8; COLUMNS * ROWS * 2];
        for y in 0..ROWS {
            for x in 0..COLUMNS {
                let mut sum = 0.0;
                for a in sub {
                    for b in sub {
                        for c in sub {
                            sum += value(Vec3::new(
                                (x as f64 + a) * SPACING,
                                (y as f64 + b) * SPACING,
                                (z as f64 + c) * SPACING,
                            ));
                        }
                    }
                }
                let v = (sum / 27.0).round() as i16;
                let o = (y * COLUMNS + x) * 2;
                pixels[o..o + 2].copy_from_slice(&v.to_le_bytes());
            }
        }
        let frame = Frame {
            sop_instance_uid: format!("1.2.826.0.1.3680043.10.1561.79.{}", z + 1),
            metadata: Metadata {
                rows: ROWS as u16,
                columns: COLUMNS as u16,
                samples_per_pixel: 1,
                bits_allocated: 16,
                bits_stored: 16,
                high_bit: 15,
                pixel_representation: 1,
                photometric_interpretation: "MONOCHROME2".into(),
                number_of_frames: 1,
                ..Default::default()
            },
            pixel_bytes: Arc::new(pixels),
            default_window: window.clone(),
            rescale: Rescale {
                slope: 1.0,
                intercept: 0.0,
            },
            image_position: vec![0.0, 0.0, z as f64 * SPACING],
            image_orientation: vec![1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            pixel_spacing: vec![SPACING, SPACING],
            slice_thickness: SPACING,
            instance_number: z as i64 + 1,
            ..Default::default()
        };
        stack.frames.push(Some(Arc::new(frame)));
    }
    build_volume(&stack).unwrap_or_else(|e| panic!("build_volume: {e}"))
}
fn centerline() -> CprPath {
    let points: Vec<Vec3> = (0..=120)
        .map(|i| {
            let angle = FROM + (TO - FROM) * i as f64 / 120.0;
            Vec3::new(
                CENTRE.0 + BEND * angle.cos(),
                Y0,
                CENTRE.1 + BEND * angle.sin(),
            )
        })
        .collect();
    new_cpr_path_checked(&points).unwrap_or_else(|e| panic!("{e}"))
}
fn options() -> CprLumenOptions {
    CprLumenOptions {
        threshold_min: (LUMEN_HU + TISSUE_HU) / 2.0,
        threshold_max: 1500.0,
        pixel_spacing_mm: 0.1,
        radius_mm: 10.0,
        ..Default::default()
    }
}
#[test]
fn the_sections_of_a_curved_aneurysm_give_its_diameters_and_lengths() {
    let volume = volume();
    let path = centerline();
    let length = BEND * (TO - FROM);
    println!("centerline {:.3} mm, arc {length:.3} mm", path.length());
    assert!((path.length() - length).abs() < 0.01);
    let arcs = [4.0, 13.0, 16.0, 28.0];
    let sections = measure_cpr_sections_at(None, Some(&volume), Some(&path), options(), &arcs)
        .unwrap_or_else(|e| panic!("{e}"));
    for (arc, section) in arcs.iter().zip(&sections) {
        let (area, small, large) = truth(*arc);
        println!(
            "{arc:>5.1} mm: area {:.2} ({area:.2}), diameters {:.2} to {:.2} ({small:.2} to {large:.2})",
            section.area_mm2, section.min_diameter_mm, section.max_diameter_mm
        );
        assert!(section.valid, "{arc}: {}", section.reason);
        assert!((section.area_mm2 - area).abs() / area < 0.06, "{arc}: area");
        assert!(
            (section.min_diameter_mm - small).abs() < 0.35,
            "{arc}: smallest"
        );
        assert!(
            (section.max_diameter_mm - large).abs() < 0.35,
            "{arc}: largest"
        );
    }
    let along: Vec<f64> = (0..=32).map(|i| 8.0 + 0.5 * i as f64).collect();
    let sections = measure_cpr_sections_at(None, Some(&volume), Some(&path), options(), &along)
        .unwrap_or_else(|e| panic!("{e}"));
    let summary = cpr_stretch_summary(&sections, 24.0, 8.0).unwrap_or_else(|| panic!("no stretch"));
    println!("{summary:?}");
    assert_eq!((summary.from_mm, summary.to_mm), (8.0, 24.0));
    assert!((summary.length_mm - 16.0).abs() < 1e-9);
    assert_eq!((summary.sections, summary.valid_sections), (33, 33));
    assert!((summary.max_diameter_mm - 14.0).abs() < 0.35);
    assert!((summary.max_diameter_arc_mm - 16.0).abs() <= 1.0);
    assert!((summary.min_diameter_mm - 6.0).abs() < 0.35);
    assert!(summary.min_diameter_arc_mm <= BULGE.0 || summary.min_diameter_arc_mm >= BULGE.1);
    let (largest, _, _) = truth(16.0);
    assert!((summary.max_area_mm2 - largest).abs() / largest < 0.06);
    assert!(
        measure_cpr_sections_at(None, Some(&volume), Some(&path), options(), &[length + 1.0])
            .is_err()
    );
}
