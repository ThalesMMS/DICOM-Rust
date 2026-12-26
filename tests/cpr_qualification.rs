#![cfg(feature = "render")]
use dicom_rust::pixel::Metadata;
use dicom_rust::render::cpr::{CprPath, new_cpr_path_checked};
use dicom_rust::render::cpr_path_assistant::{CprPathAssistantOptions, find_cpr_assisted_path};
use dicom_rust::render::cpr_render::{CprMode, CprRequest, prepare_cpr_geometry};
use dicom_rust::render::cpr_route_check::{CPR_ROUTE_GAP_MIN_MM, cpr_column_scale, cpr_route_gaps};
use dicom_rust::render::frame::Frame;
use dicom_rust::render::vec3::Vec3;
use dicom_rust::render::volume::{Stack, Volume, build_volume};
use dicom_rust::render::{Rescale, WindowLevel};
use dicom_rust::roi::cpr_lumen::{CprLumenOptions, analyze_cpr_lumen};
use dicom_rust::roi::cpr_stenosis::{
    CprReferenceRange, CprStenosisReference, analyze_cpr_stenosis,
};
use std::f64::consts::PI;
use std::sync::Arc;
fn volume(n: [usize; 3], spacing: [f64; 3], value: impl Fn(Vec3) -> f64) -> Arc<Volume> {
    let window = WindowLevel::new(200.0, 800.0);
    let mut stack = Stack::new(Vec::new());
    stack.uid = "1.2.826.0.1.3680043.10.1010.77".into();
    stack.default_window = window.clone();
    stack.pixel_spacing = vec![spacing[1], spacing[0]];
    stack.slice_thickness = spacing[2];
    stack.modality = "CT".into();
    let sub = [-1.0 / 3.0, 0.0, 1.0 / 3.0];
    for z in 0..n[2] {
        let mut pixels = vec![0u8; n[0] * n[1] * 2];
        for y in 0..n[1] {
            for x in 0..n[0] {
                let mut sum = 0.0;
                for a in sub {
                    for b in sub {
                        for c in sub {
                            sum += value(Vec3::new(
                                (x as f64 + a) * spacing[0],
                                (y as f64 + b) * spacing[1],
                                (z as f64 + c) * spacing[2],
                            ));
                        }
                    }
                }
                let v = (sum / 27.0).round().clamp(-1024.0, 3071.0) as i16;
                let o = (y * n[0] + x) * 2;
                pixels[o..o + 2].copy_from_slice(&v.to_le_bytes());
            }
        }
        let frame = Frame {
            sop_instance_uid: format!("1.2.826.0.1.3680043.10.1010.77.{}", z + 1),
            metadata: Metadata {
                rows: n[1] as u16,
                columns: n[0] as u16,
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
            image_position: vec![0.0, 0.0, z as f64 * spacing[2]],
            image_orientation: vec![1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            pixel_spacing: vec![spacing[1], spacing[0]],
            slice_thickness: spacing[2],
            instance_number: z as i64 + 1,
            ..Default::default()
        };
        stack.frames.push(Some(Arc::new(frame)));
    }
    build_volume(&stack).unwrap_or_else(|e| panic!("build_volume: {e}"))
}
fn path(points: &[Vec3]) -> CprPath {
    new_cpr_path_checked(points).unwrap_or_else(|e| panic!("{e}"))
}
fn distance_to(line: &[Vec3], p: Vec3) -> f64 {
    line.windows(2)
        .map(|w| {
            let d = w[1].sub(w[0]);
            let t = (p.sub(w[0]).dot(d) / d.dot(d)).clamp(0.0, 1.0);
            p.sub(w[0].add(d.scale(t))).length()
        })
        .fold(f64::INFINITY, f64::min)
}
fn arc_distance(centre: Vec3, radius: f64, p: Vec3) -> f64 {
    let d = p.sub(centre);
    let angle = d.y.atan2(d.x);
    let limit = PI / 3.0;
    if angle.abs() <= limit {
        return ((d.x.hypot(d.y) - radius).powi(2) + d.z * d.z).sqrt();
    }
    let end = angle.signum() * limit;
    p.sub(centre.add(Vec3::new(radius * end.cos(), radius * end.sin(), 0.0)))
        .length()
}
#[test]
fn a_curved_path_gives_perpendicular_sections_at_their_arc_spacing() {
    let radius = 40.0;
    let at = |a: f64| Vec3::new(radius * a.cos(), radius * a.sin(), 6.0 * a);
    let controls: Vec<Vec3> = (0..=18).map(|i| at(f64::from(i) * PI / 12.0)).collect();
    let path = path(&controls);
    let expected = (radius * radius + 36.0f64).sqrt() * 1.5 * PI;
    let length = path.length();
    assert!(
        (length - expected).abs() / expected < 0.002,
        "{length} vs {expected}"
    );
    let step = 1.0;
    let samples = path
        .resample_checked(step)
        .unwrap_or_else(|e| panic!("{e}"));
    let mut worst_perpendicular = 0.0f64;
    let mut worst_chord = 0.0f64;
    let mut worst_spacing = 0.0f64;
    let span = controls[1].sub(controls[0]).length();
    let (mut worst_inner, mut worst_end) = (0.0f64, 0.0f64);
    for (i, s) in samples.iter().enumerate() {
        for v in [s.tangent, s.normal, s.binormal] {
            assert!((v.length() - 1.0).abs() < 1e-9);
        }
        for d in [
            s.tangent.dot(s.normal),
            s.tangent.dot(s.binormal),
            s.normal.dot(s.binormal),
        ] {
            worst_perpendicular = worst_perpendicular.max(d.abs());
        }
        let off = s.position.sub(at(s.position.z / 6.0)).length();
        if s.arc_length > span && s.arc_length < length - span {
            worst_inner = worst_inner.max(off);
        } else {
            worst_end = worst_end.max(off);
        }
        if i > 0 {
            let previous = &samples[i - 1];
            let arc = s.arc_length - previous.arc_length;
            if i + 1 < samples.len() {
                worst_spacing = worst_spacing.max((arc - step).abs());
            }
            let chord = s.position.sub(previous.position).length();
            worst_chord = worst_chord.max(arc - chord);
            assert!(chord <= arc + 1e-9);
            assert!(s.normal.dot(previous.normal) > 0.99, "a flip at {i}");
        }
    }
    println!("off the helix: {worst_inner:.4} mm inside, {worst_end:.4} mm in the end spans");
    assert!(worst_inner < 0.05, "{worst_inner}");
    assert!(worst_end < 0.5, "{worst_end}");
    assert!(worst_perpendicular < 1e-9, "{worst_perpendicular}");
    assert!(worst_spacing < 1e-6, "{worst_spacing}");
    assert!(worst_chord < 1e-3, "{worst_chord}");
    let vol = volume([4, 4, 4], [1.0, 1.0, 1.0], |_| 0.0);
    let shared = Arc::new(path.clone());
    for arc in [0.0, 37.5, length / 2.0, length] {
        let g = prepare_cpr_geometry(
            None,
            &CprRequest {
                mode: CprMode::TRANSVERSE,
                volume: Some(vol.clone()),
                path: Some(shared.clone()),
                width: 33,
                cross_spacing: 0.5,
                arc_length: arc,
                rotation_degrees: 30.0,
                ..CprRequest::default()
            },
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let plane = g.plane.unwrap_or_else(|| panic!("a plane"));
        let tangent = path.tangent_at(arc);
        assert!(plane.u.normalize().dot(tangent).abs() < 1e-9);
        assert!(plane.v.normalize().dot(tangent).abs() < 1e-9);
        assert!((plane.u.length() - 16.0).abs() < 1e-9);
        let centre = plane.origin.add(plane.u.scale(0.5)).add(plane.v.scale(0.5));
        assert!(centre.sub(path.point_at(arc)).length() < 1e-9);
    }
    let g = prepare_cpr_geometry(
        None,
        &CprRequest {
            mode: CprMode::STRAIGHTENED,
            volume: Some(vol),
            path: Some(shared),
            width: 33,
            arc_spacing: step,
            cross_spacing: 1.0,
            ..CprRequest::default()
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let scales = cpr_column_scale(&g);
    assert_eq!(scales.len(), g.columns.len() - 1);
    let last = scales.len() - 1;
    for s in &scales[..last] {
        assert!((s.centre - 1.0).abs() < 1e-3, "{s:?}");
    }
    let curvature = radius / (radius * radius + 36.0);
    let inner = &scales[(span / step).ceil() as usize..((length - span) / step) as usize];
    let most = inner.iter().map(|s| s.distortion()).fold(0.0, f64::max);
    let overall = scales.iter().map(|s| s.distortion()).fold(0.0, f64::max);
    println!(
        "edge-row distortion: {most:.3} inside, {overall:.3} overall, 16 k = {:.3}",
        16.0 * curvature
    );
    assert!(
        most > 0.5 * 16.0 * curvature && most < 1.5 * 16.0 * curvature,
        "{most} vs {}",
        16.0 * curvature
    );
}
#[test]
fn a_known_narrowing_is_read_by_area_and_by_diameter() {
    let narrow = |z: f64| (9.0..=11.0).contains(&z);
    let vol = volume([40, 40, 41], [0.25, 0.25, 0.5], |p| {
        let r = p.sub(Vec3::new(5.0, 5.0, p.z)).length();
        let lumen = if narrow(p.z) { 0.75 } else { 1.5 };
        if r <= lumen { 400.0 } else { 40.0 }
    });
    let path = path(&[Vec3::new(5.0, 5.0, 0.5), Vec3::new(5.0, 5.0, 19.5)]);
    let length = path.length();
    let opts = CprLumenOptions {
        threshold_min: 220.0,
        threshold_max: 1000.0,
        section_step_mm: 0.5,
        pixel_spacing_mm: 0.1,
        radius_mm: 4.0,
        reference_arc_mm: 2.0,
        rotation_degrees: 0.0,
    };
    let single = CprStenosisReference::Section { arc_mm: 2.0 };
    let (profile, stenosis) = analyze_cpr_stenosis(None, Some(&vol), Some(&path), opts, &single)
        .unwrap_or_else(|e| panic!("{e}"));
    let plain =
        analyze_cpr_lumen(None, Some(&vol), Some(&path), opts).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(profile, plain);
    assert!(
        (stenosis.diameter_stenosis_percent - 50.0).abs() < 6.0,
        "{stenosis:?}"
    );
    assert!((stenosis.area_stenosis_percent - 75.0).abs() < 8.0);
    let narrowest = stenosis.minimum_area_arc_mm + 0.5;
    assert!(narrow(narrowest), "{narrowest}");
    for (reference, name) in [
        (CprStenosisReference::distal_default(length), "distal"),
        (
            CprStenosisReference::proximal_distal_default(length),
            "proximal and distal",
        ),
    ] {
        let (profile, s) = analyze_cpr_stenosis(None, Some(&vol), Some(&path), opts, &reference)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            (s.diameter_stenosis_percent - 50.0).abs() < 6.0,
            "{name}: {}",
            s.diameter_stenosis_percent
        );
        assert!(
            (s.area_stenosis_percent - 75.0).abs() < 8.0,
            "{name}: {}",
            s.area_stenosis_percent
        );
        assert!((s.reference_diameter_mm - 3.0).abs() < 0.3, "{name}: {s:?}");
        assert!(
            (s.equivalent_diameter_mm - 1.5).abs() < 0.3,
            "{name}: {s:?}"
        );
        let r = &profile.sections[profile.reference_index as usize];
        assert!(s.distal.range.contains(r.arc_length_mm) && r.valid);
        let at = &profile.sections[s.minimum_area_index];
        assert_eq!(at.area_reduction_percent, s.area_stenosis_percent);
        assert_eq!(s.proximal.is_some(), name != "distal");
    }
    let beyond = CprStenosisReference::Distal {
        distal: CprReferenceRange::new(length - 2.0, length + 5.0),
    };
    assert!(analyze_cpr_stenosis(None, Some(&vol), Some(&path), opts, &beyond).is_err());
}
#[test]
fn the_assisted_route_keeps_to_a_tube_beside_a_cavity() {
    let centre = Vec3::new(16.0, 16.0, 16.0);
    let cavity = 9.0;
    let axis_radius = cavity + 2.0 + 1.5;
    let on_axis = |a: f64| centre.add(Vec3::new(axis_radius * a.cos(), axis_radius * a.sin(), 0.0));
    let axis: Vec<Vec3> = (-600..=600)
        .map(|i| on_axis(f64::from(i) / 10.0 * PI / 180.0))
        .collect();
    let vol = volume([64, 64, 64], [0.5, 0.5, 0.5], |p| {
        if p.sub(centre).length() <= cavity {
            450.0
        } else if arc_distance(centre, axis_radius, p) <= 1.5 {
            400.0
        } else {
            40.0
        }
    });
    let degrees = |d: f64| d * PI / 180.0;
    let waypoints = [
        on_axis(degrees(-55.0)),
        on_axis(0.0),
        on_axis(degrees(55.0)),
    ];
    for (vessel_guided, max_error, mean_error) in [(false, 1.0, 0.5), (true, 1.0, 0.5)] {
        let route = find_cpr_assisted_path(
            None,
            Some(&vol),
            &waypoints,
            &CprPathAssistantOptions {
                vessel_guided,
                ..CprPathAssistantOptions::default()
            },
        )
        .unwrap_or_else(|e| panic!("vessel_guided {vessel_guided}: {e}"));
        let errors: Vec<f64> = route.iter().map(|p| distance_to(&axis, *p)).collect();
        let worst = errors.iter().copied().fold(0.0, f64::max);
        let mean = errors.iter().sum::<f64>() / errors.len() as f64;
        let closest = route
            .iter()
            .map(|p| p.sub(centre).length())
            .fold(f64::INFINITY, f64::min);
        println!(
            "vessel_guided {vessel_guided}: {} points, error max {worst:.3} mm, mean {mean:.3} mm, nearest the cavity centre {closest:.3} mm",
            route.len()
        );
        assert!(worst < max_error, "vessel_guided {vessel_guided}: {worst}");
        assert!(mean < mean_error, "vessel_guided {vessel_guided}: {mean}");
        assert!(closest > cavity + 1.0, "entered the cavity: {closest}");
        let gaps = cpr_route_gaps(None, &vol, &waypoints, &route, CPR_ROUTE_GAP_MIN_MM)
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(gaps.is_empty(), "{gaps:?}");
    }
}
#[test]
fn a_route_across_an_occlusion_is_reported() {
    let centre = Vec3::new(16.0, 16.0, 16.0);
    let axis_radius = 12.5;
    let on_axis = |a: f64| centre.add(Vec3::new(axis_radius * a.cos(), axis_radius * a.sin(), 0.0));
    let occluded = |p: Vec3| {
        let d = p.sub(centre);
        d.y.atan2(d.x).abs() <= 8.0 * PI / 180.0
    };
    let vol = volume([64, 64, 64], [0.5, 0.5, 0.5], |p| {
        if arc_distance(centre, axis_radius, p) <= 1.5 && !occluded(p) {
            400.0
        } else {
            40.0
        }
    });
    let ends = [on_axis(-55.0 * PI / 180.0), on_axis(55.0 * PI / 180.0)];
    let route =
        find_cpr_assisted_path(None, Some(&vol), &ends, &CprPathAssistantOptions::default())
            .unwrap_or_else(|e| panic!("{e}"));
    let gaps = cpr_route_gaps(None, &vol, &ends, &route, CPR_ROUTE_GAP_MIN_MM)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(gaps.len(), 1, "{gaps:?}");
    let gap = gaps[0];
    println!("occlusion of 3.49 mm: gap of {:.2} mm", gap.length_mm());
    assert_eq!((gap.from_waypoint, gap.to_waypoint), (1, 2));
    assert!(gap.length_mm() >= 2.5 && gap.length_mm() <= 5.0, "{gap:?}");
    let mut total = 0.0;
    for w in route.windows(2) {
        total += w[1].sub(w[0]).length();
    }
    let middle = (gap.from_mm + gap.to_mm) / 2.0;
    assert!((middle - total / 2.0).abs() < 2.0, "{middle} of {total}");
    for misplaced in 0..2 {
        let mut off = ends;
        off[misplaced] = off[misplaced].add(Vec3::new(0., 0., 2.5));
        let route =
            find_cpr_assisted_path(None, Some(&vol), &off, &CprPathAssistantOptions::default())
                .unwrap();
        let gaps = cpr_route_gaps(None, &vol, &off, &route, CPR_ROUTE_GAP_MIN_MM).unwrap();
        let middle = route
            .windows(2)
            .map(|w| w[1].sub(w[0]).length())
            .sum::<f64>()
            / 2.;
        assert!(
            gaps.iter()
                .any(|g| g.from_mm <= middle && g.to_mm >= middle && g.length_mm() <= 5.),
            "{misplaced}: {gaps:?}"
        );
    }
    let healthy = volume([64, 64, 64], [0.5, 0.5, 0.5], |p| {
        if arc_distance(centre, axis_radius, p) <= 1.5 {
            400.0
        } else {
            40.0
        }
    });
    let route = find_cpr_assisted_path(
        None,
        Some(&healthy),
        &ends,
        &CprPathAssistantOptions::default(),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        cpr_route_gaps(None, &healthy, &ends, &route, CPR_ROUTE_GAP_MIN_MM)
            .unwrap_or_else(|e| panic!("{e}"))
            .is_empty()
    );
}
#[test]
fn proposed_side_ridges_at_a_y_and_a_crossing() {
    use dicom_rust::imagefilter::{self, VesselnessOptions};
    use dicom_rust::render::cpr_path_assistant::{
        CPR_VESSEL_MAX_SIGMA_MM, CPR_VESSEL_MIN_SIGMA_MM,
    };
    let v = Vec3::new;
    for (name, offset) in [("Y", None), ("crossing", Some(0.)), ("overpass", Some(5.))] {
        let trunk = [
            v(0., 0., -18.),
            Vec3::ZERO,
            if offset.is_none() {
                v(-13., 0., 13.)
            } else {
                v(0., 0., 18.)
            },
        ];
        let arm = match offset {
            None => [Vec3::ZERO, v(13., 0., 13.)],
            Some(y) => [v(-18., y, 0.), v(18., y, 0.)],
        };
        let mut input = imagefilter::Volume::new([41; 3], [1.; 3]);
        let point = |i: usize| {
            v(
                (i % 41) as f64 - 20.,
                (i / 41 % 41) as f64 - 20.,
                (i / 1681) as f64 - 20.,
            )
        };
        for (i, x) in input.data.iter_mut().enumerate() {
            let p = point(i);
            *x = if distance_to(&trunk, p).min(distance_to(&arm, p)) <= 2. {
                400.
            } else {
                0.
            };
        }
        let speed = imagefilter::vesselness(
            None,
            &input,
            &VesselnessOptions {
                sigma_min_mm: CPR_VESSEL_MIN_SIGMA_MM,
                sigma_max_mm: CPR_VESSEL_MAX_SIGMA_MM,
                sigma_steps: 6,
                gamma: -1.,
                max_working_bytes: 64 << 20,
                ..Default::default()
            },
        )
        .unwrap();
        let mut peaks = Vec::new();
        for (i, &score) in speed.response.data.iter().enumerate() {
            let p = point(i);
            if input.data[i] > 0.
                && (p.length() - 10.).abs() <= 0.6
                && distance_to(&trunk, p) > 4.
                && score >= 0.4
            {
                peaks.push((score, p));
            }
        }
        peaks.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut seeds = Vec::<Vec3>::new();
        for (_, p) in peaks {
            if seeds.iter().all(|q| q.sub(p).length() > 6.) {
                seeds.push(p);
            }
        }
        eprintln!("{name}: {seeds:?}");
        assert_eq!(seeds.len(), if offset.is_none() { 1 } else { 2 });
        assert!(seeds.iter().all(|&p| distance_to(&arm, p) <= 2.));
    }
}
