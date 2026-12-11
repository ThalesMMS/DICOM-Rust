#![cfg(feature = "render")]
use dicom_rust::pixel::Metadata;
use dicom_rust::render::cpr::{CprPath, new_cpr_path_checked};
use dicom_rust::render::frame::Frame;
use dicom_rust::render::vec3::Vec3;
use dicom_rust::render::volume::{Stack, Volume, build_volume};
use dicom_rust::render::{Rescale, WindowLevel};
use dicom_rust::roi::cpr_lumen::{CprLumenOptions, analyze_cpr_lumen};
use dicom_rust::roi::cpr_plaque::{CprPlaqueOptions, CprPlaqueProfile, analyze_cpr_plaque};
use dicom_rust::roi::vessel_tube::{VesselTubeGrid, isolate_vessel_tubes};
use std::f64::consts::PI;
use std::sync::Arc;
const SPACING: f64 = 0.4;
const SIDE: usize = 48;
const SLICES: usize = 60;
const AXIS: (f64, f64) = (9.7, 9.75);
fn volume(value: impl Fn(Vec3) -> f64) -> Arc<Volume> {
    let window = WindowLevel::new(200.0, 800.0);
    let mut stack = Stack::new(Vec::new());
    stack.uid = "1.2.826.0.1.3680043.10.1561.78".into();
    stack.default_window = window.clone();
    stack.pixel_spacing = vec![SPACING, SPACING];
    stack.slice_thickness = SPACING;
    stack.modality = "CT".into();
    let sub = [-1.0 / 3.0, 0.0, 1.0 / 3.0];
    for z in 0..SLICES {
        let mut pixels = vec![0u8; SIDE * SIDE * 2];
        for y in 0..SIDE {
            for x in 0..SIDE {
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
                let v = (sum / 27.0).round().clamp(-1024.0, 3071.0) as i16;
                let o = (y * SIDE + x) * 2;
                pixels[o..o + 2].copy_from_slice(&v.to_le_bytes());
            }
        }
        let frame = Frame {
            sop_instance_uid: format!("1.2.826.0.1.3680043.10.1561.78.{}", z + 1),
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
    let at = |z: f64| Vec3::new(AXIS.0, AXIS.1, z);
    new_cpr_path_checked(&[at(2.0), at(12.0), at(22.0)]).unwrap_or_else(|e| panic!("{e}"))
}
fn options() -> CprLumenOptions {
    CprLumenOptions {
        threshold_min: 220.0,
        threshold_max: 1500.0,
        section_step_mm: 1.0,
        pixel_spacing_mm: 0.1,
        radius_mm: 5.0,
        ..Default::default()
    }
}
fn plaque(volume: &Arc<Volume>, plaque: CprPlaqueOptions) -> CprPlaqueProfile {
    analyze_cpr_plaque(
        None,
        Some(volume),
        Some(&centerline()),
        options(),
        plaque,
        Some((0.0, 4.0)),
        &[],
    )
    .unwrap_or_else(|e| panic!("{e}"))
}
fn lens(a: f64, b: f64, d: f64) -> f64 {
    let x = (d * d + a * a - b * b) / (2.0 * d);
    let y = (d * d + b * b - a * a) / (2.0 * d);
    a * a * (x / a).acos() + b * b * (y / b).acos()
        - 0.5 * ((a + b - d) * (d + a - b) * (d - a + b) * (d + a + b)).sqrt()
}
fn altered(arc: f64) -> bool {
    (8.0..=12.0).contains(&arc)
}
#[test]
fn calcium_beside_the_lumen_is_left_out_with_its_error_recorded() {
    let volume = volume(|p| {
        let r = (p.x - AXIS.0).hypot(p.y - AXIS.1);
        let calcium =
            (9.0..=15.0).contains(&p.z) && (p.x - AXIS.0 - 1.9).hypot(p.y - AXIS.1) <= 0.8;
        if calcium {
            1100.0
        } else if r <= 1.5 {
            400.0
        } else {
            40.0
        }
    });
    let truth = PI * 2.25 - lens(1.5, 0.8, 1.9);
    let plain = analyze_cpr_lumen(None, Some(&volume), Some(&centerline()), options())
        .unwrap_or_else(|e| panic!("{e}"));
    let told = plaque(&volume, CprPlaqueOptions::default());
    let margin = plaque(
        &volume,
        CprPlaqueOptions {
            calcium_margin_mm: 0.3,
            ..Default::default()
        },
    );
    let (mut worst_plain, mut worst_told, mut worst_margin) = (0.0f64, 0.0f64, 0.0f64);
    for (i, section) in told.profile.sections.iter().enumerate() {
        let arc = section.arc_length_mm;
        let quality = told.quality[i];
        if !altered(arc) {
            if !(6.0..=14.0).contains(&arc) {
                assert_eq!(section, &plain.sections[i], "{arc} mm");
                assert!(!quality.limited(), "{arc} mm");
            }
            continue;
        }
        assert!(
            section.valid && quality.calcium_beside && quality.limited(),
            "{arc} mm"
        );
        assert!(!quality.bright_ring && !quality.narrow, "{arc} mm");
        let error = |area: f64| (area - truth) / truth * 100.0;
        worst_plain = worst_plain.max(error(plain.sections[i].area_mm2).abs());
        worst_told = worst_told.max(error(section.area_mm2).abs());
        worst_margin = worst_margin.max(error(margin.profile.sections[i].area_mm2).abs());
        assert!(margin.profile.sections[i].area_mm2 < section.area_mm2);
    }
    println!(
        "calcium beside: true lumen {truth:.3} mm2; worst area error threshold alone \
         {worst_plain:.1}%, calcium told (160%) {worst_told:.1}%, with a 0.3 mm margin \
         {worst_margin:.1}%; contrast {:?}",
        told.contrast
    );
    assert!(worst_plain > 20.0, "{worst_plain}");
    assert!(worst_told < worst_plain * 0.75, "{worst_told}");
    assert!(worst_margin < 10.0, "{worst_margin}");
    let stretches = told.limited_stretches();
    assert_eq!(stretches.len(), 1, "{stretches:?}");
    assert!(stretches[0].calcium && stretches[0].from_mm <= 8.0 && stretches[0].to_mm >= 12.0);
}
#[test]
fn an_oval_stent_is_flagged_and_its_error_recorded() {
    let level = |p: Vec3| ((p.x - AXIS.0) / 2.0).hypot((p.y - AXIS.1) / 1.3);
    let volume = volume(|p| {
        let e = level(p);
        let stent = (9.0..=15.0).contains(&p.z);
        if stent && (1.0..=1.0 + 0.3 / 1.3).contains(&e) {
            2500.0
        } else if e <= 1.0 {
            400.0
        } else {
            40.0
        }
    });
    let truth = PI * 2.0 * 1.3;
    let told = plaque(&volume, CprPlaqueOptions::default());
    let (mut worst, mut least_share) = (0.0f64, 1.0f64);
    for (section, quality) in told.profile.sections.iter().zip(&told.quality) {
        let arc = section.arc_length_mm;
        if !altered(arc) {
            if !(6.0..=14.0).contains(&arc) {
                assert!(section.valid && !quality.limited(), "{arc} mm");
                let error = (section.area_mm2 - truth).abs() / truth * 100.0;
                assert!(error < 8.0, "{arc} mm: plain ellipse off by {error:.1}%");
            }
            continue;
        }
        assert!(section.valid, "{arc} mm: {}", section.reason);
        assert!(
            quality.bright_ring && quality.struts && quality.limited(),
            "{arc} mm: {quality:?}"
        );
        assert!(
            !quality.calcium_beside,
            "{arc} mm: the struts are no calcium"
        );
        least_share = least_share.min(quality.ring_share);
        let error = (section.area_mm2 - truth) / truth * 100.0;
        assert!(
            error < 0.0,
            "{arc} mm: the ring's blooming narrows the lumen"
        );
        worst = worst.max(error.abs());
        assert!(
            section.max_diameter_mm / section.min_diameter_mm > 1.3,
            "{arc} mm"
        );
    }
    println!(
        "oval stent: true lumen {truth:.3} mm2; worst area error inside the ring -{worst:.1}%; \
         ring seen in at least {:.0}% of the directions",
        least_share * 100.0
    );
    assert!(worst < 35.0, "{worst}");
    assert!(told.holds_stent);
    assert!(told.limited_stretches().iter().any(|s| s.ring));
}
#[test]
fn a_narrow_lumen_is_flagged_and_a_lost_one_reported() {
    let narrowed = |radius: f64| {
        volume(move |p| {
            let r = (p.x - AXIS.0).hypot(p.y - AXIS.1);
            let here = if (9.0..=15.0).contains(&p.z) {
                radius
            } else {
                1.5
            };
            if r <= here { 400.0 } else { 40.0 }
        })
    };
    let told = plaque(&narrowed(0.5), CprPlaqueOptions::default());
    let truth = PI * 0.25;
    let (mut worst, mut seen) = (0.0f64, 0);
    for (section, quality) in told.profile.sections.iter().zip(&told.quality) {
        if !altered(section.arc_length_mm) {
            continue;
        }
        assert!(
            section.valid,
            "{} mm: {}",
            section.arc_length_mm, section.reason
        );
        assert!(
            quality.narrow && quality.limited(),
            "{} mm",
            section.arc_length_mm
        );
        worst = worst.max(((section.area_mm2 - truth) / truth * 100.0).abs());
        seen += 1;
    }
    println!(
        "narrow lumen: true {truth:.3} mm2 (1 mm across, 2.5 voxels); worst area error {worst:.1}% over {seen} sections, all flagged narrow"
    );
    assert!(seen == 5 && worst < 40.0, "{worst}");
    assert!(told.limited_stretches().iter().any(|s| s.narrow));
    let lost = plaque(&narrowed(0.25), CprPlaqueOptions::default());
    let without: Vec<&str> = lost
        .profile
        .sections
        .iter()
        .filter(|s| altered(s.arc_length_mm))
        .map(|s| s.reason.as_str())
        .collect();
    println!("lost lumen (0.5 mm across, 1.25 voxels): {without:?}");
    assert!(
        without
            .iter()
            .all(|reason| *reason == "centerline seed outside threshold or source"),
        "{without:?}"
    );
}
#[test]
fn the_tube_isolation_keeps_the_vessel_and_drops_the_cavity() {
    let cavity = |p: Vec3| p.x <= 4.0;
    let source = volume(|p| {
        let r = (p.x - AXIS.0).hypot(p.y - AXIS.1);
        if cavity(p) {
            600.0
        } else if r <= 1.5 {
            400.0
        } else {
            40.0
        }
    });
    let route = [
        Vec3::new(AXIS.0, AXIS.1, 2.0),
        Vec3::new(AXIS.0, AXIS.1, 22.0),
    ];
    let radius = 3.0;
    let isolated = isolate_vessel_tubes(None, &source, &[&route], radius, -1024.0)
        .unwrap_or_else(|e| panic!("{e}"));
    let grid = VesselTubeGrid::of(&source).unwrap_or_else(|| panic!("grid"));
    assert_eq!((grid.width, grid.height, grid.depth), (SIDE, SIDE, SLICES));
    let before = source.acquire_reader().unwrap_or_else(|e| panic!("{e}"));
    let after = isolated
        .volume
        .acquire_reader()
        .unwrap_or_else(|e| panic!("{e}"));
    let (mut inside, mut bright_outside, mut changed_inside, mut lumen) = (0, 0, 0, 0);
    for z in 0..SLICES {
        for y in 0..SIDE {
            for x in 0..SIDE {
                let p = Vec3::new(x as f64 * SPACING, y as f64 * SPACING, z as f64 * SPACING);
                let along = (p.z - 2.0).clamp(0.0, 20.0);
                let near = p.sub(Vec3::new(AXIS.0, AXIS.1, 2.0 + along)).length() <= radius;
                let was = before.sample_patient(p).unwrap_or(f64::NAN);
                let is = after.sample_patient(p).unwrap_or(f64::NAN);
                if near {
                    inside += 1;
                    changed_inside += usize::from((was - is).abs() > 1e-6);
                    lumen += usize::from(is >= 300.0);
                } else {
                    bright_outside += usize::from(is != -1024.0);
                }
            }
        }
    }
    println!(
        "tube isolation: {inside} voxels in the tube of {radius} mm ({:.2}% of the volume, \
         {:.1} mm3), {lumen} of them lumen",
        isolated.coverage.share() * 100.0,
        isolated.coverage.volume_mm3
    );
    assert_eq!(isolated.coverage.voxels, inside);
    assert_eq!(isolated.coverage.per_path, [inside]);
    assert_eq!((bright_outside, changed_inside), (0, 0));
    assert!(lumen > 500);
    let range_after = isolated
        .volume
        .hu_range()
        .unwrap_or_else(|| panic!("range"));
    assert_eq!(range_after, (-1024.0, 400.0));
    assert_eq!(source.hu_range().map(|r| r.1), Some(600.0));
    assert!(isolate_vessel_tubes(None, &source, &[&route], 0.0, -1024.0).is_err());
    assert!(source.masked_copy(None, &[1, 0], -1024.0).is_err());
}
