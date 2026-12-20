#![cfg(feature = "render")]
use dicom_rust::render::cpr::{CprPath, new_cpr_path_checked};
use dicom_rust::render::vec3::Vec3;
use dicom_rust::roi::cpr_lumen::CprLumenOptions;
use dicom_rust::roi::cpr_plaque::{
    CprPlaqueOptions, CprPlaqueProfile, analyze_cpr_plaque_with, remeasure_cpr_plaque_section_with,
};
use std::f64::consts::PI;
const PIXEL: f64 = 0.1;
const RADIUS: f64 = 8.0;
struct Section {
    side: usize,
    values: Vec<f64>,
}
impl Section {
    fn new(blur: f64, anatomy: &dyn Fn(f64, f64) -> f64) -> Section {
        let side = 2 * (RADIUS / PIXEL).round() as usize + 1;
        let c = (side / 2) as i64;
        let mut sharp = vec![0.0; side * side];
        for y in 0..side {
            for x in 0..side {
                sharp[y * side + x] =
                    anatomy((x as i64 - c) as f64 * PIXEL, (y as i64 - c) as f64 * PIXEL);
            }
        }
        let reach = (3.0 * blur / PIXEL).ceil() as i64;
        let kernel: Vec<f64> = (-reach..=reach)
            .map(|k| (-(k as f64 * PIXEL).powi(2) / (2.0 * blur * blur)).exp())
            .collect();
        let total: f64 = kernel.iter().sum();
        let pass = |input: &[f64], dx: i64, dy: i64| -> Vec<f64> {
            let mut output = input.to_vec();
            for y in 0..side as i64 {
                for x in 0..side as i64 {
                    let mut sum = 0.0;
                    for (k, weight) in kernel.iter().enumerate() {
                        let o = k as i64 - reach;
                        let xx = (x + o * dx).clamp(0, side as i64 - 1);
                        let yy = (y + o * dy).clamp(0, side as i64 - 1);
                        sum += weight * input[(yy as usize) * side + xx as usize];
                    }
                    output[y as usize * side + x as usize] = sum / total;
                }
            }
            output
        };
        let values = pass(&pass(&sharp, 1, 0), 0, 1);
        Section { side, values }
    }
    fn add_noise(&mut self, sd: f64, seed: u64) {
        let voxel = 0.4;
        let mut state = seed;
        let mut gaussian = || {
            let mut sum = 0.0;
            for _ in 0..12 {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                sum += (state >> 11) as f64 / (1u64 << 53) as f64;
            }
            sum - 6.0
        };
        let n = (self.side as f64 * PIXEL / voxel).ceil() as usize + 2;
        let grid: Vec<f64> = (0..n * n).map(|_| gaussian() * sd).collect();
        for y in 0..self.side {
            for x in 0..self.side {
                let (gx, gy) = (x as f64 * PIXEL / voxel, y as f64 * PIXEL / voxel);
                let (x0, y0) = (gx as usize, gy as usize);
                let (fx, fy) = (gx - x0 as f64, gy - y0 as f64);
                let top = grid[y0 * n + x0] * (1.0 - fx) + grid[y0 * n + x0 + 1] * fx;
                let bottom =
                    grid[(y0 + 1) * n + x0] * (1.0 - fx) + grid[(y0 + 1) * n + x0 + 1] * fx;
                self.values[y * self.side + x] += top * (1.0 - fy) + bottom * fy;
            }
        }
    }
    fn sample(&self, p: Vec3) -> f64 {
        let c = (self.side / 2) as f64;
        let (x, y) = ((p.x / PIXEL + c).round(), (p.y / PIXEL + c).round());
        if x < 0.0 || y < 0.0 || x >= self.side as f64 || y >= self.side as f64 {
            50.0
        } else {
            self.values[y as usize * self.side + x as usize]
        }
    }
}
fn stent(radius: f64, inner: f64, blur: f64, extra: &dyn Fn(f64, f64) -> Option<f64>) -> Section {
    let axis = radius - 0.15 - inner;
    Section::new(blur, &|x, y| {
        if let Some(v) = extra(x, y) {
            return v;
        }
        if x.hypot(y) <= inner {
            400.0
        } else if ((x + axis).hypot(y) - radius).abs() <= 0.15 {
            1500.0
        } else {
            50.0
        }
    })
}
fn path() -> CprPath {
    new_cpr_path_checked(&[Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 2.0)])
        .unwrap_or_else(|e| panic!("{e}"))
}
fn options() -> CprLumenOptions {
    CprLumenOptions {
        threshold_min: 200.0,
        threshold_max: 640.0,
        section_step_mm: 0.5,
        pixel_spacing_mm: PIXEL,
        radius_mm: RADIUS,
        ..Default::default()
    }
}
fn measure<'a>(
    sections: &dyn Fn(f64) -> &'a Section,
    plaque: CprPlaqueOptions,
) -> CprPlaqueProfile {
    let sample = |p: Vec3| Some(sections(p.z).sample(p));
    analyze_cpr_plaque_with(
        None,
        &sample,
        0.4,
        Some(&path()),
        options(),
        plaque,
        Some((0.0, 2.0)),
        &[],
    )
    .unwrap_or_else(|e| panic!("{e}"))
}
fn plain() -> Section {
    Section::new(0.4, &|x, y| if x.hypot(y) <= 2.0 { 400.0 } else { 50.0 })
}
fn stretch_of(section: &Section) -> CprPlaqueProfile {
    measure(&|_| section, CprPlaqueOptions::default())
}
fn frozen(section: &Section) -> CprPlaqueProfile {
    measure(
        &|_| section,
        CprPlaqueOptions {
            ignore_calcium: true,
            ..Default::default()
        },
    )
}
#[test]
fn a_patent_stent_measures_the_lumen_inside_its_struts() {
    for (radius, blur) in [
        (1.5, 0.4),
        (2.0, 0.35),
        (2.0, 0.4),
        (2.0, 0.45),
        (3.0, 0.35),
        (3.0, 0.4),
        (3.0, 0.45),
    ] {
        let section = stent(radius, radius - 0.15, blur, &|_, _| None);
        let got = stretch_of(&section);
        let threshold = frozen(&section);
        let truth = PI * (radius - 0.15) * (radius - 0.15);
        assert!(got.holds_stent);
        for (i, s) in got.profile.sections.iter().enumerate() {
            let q = got.quality[i];
            let alone = threshold.profile.sections[i].area_mm2;
            println!(
                "stent of {radius} mm, blur {blur} mm at {} mm: {:.3} mm2 for {truth:.3}, threshold alone {alone:.3}",
                s.arc_length_mm, s.area_mm2
            );
            assert!(q.struts && q.limited(), "{q:?}");
            assert!(s.valid && (s.area_mm2 - truth).abs() < 0.15 * truth);
            assert!(blur < 0.4 || alone > 1.5 * truth);
            assert!(s.max_diameter_mm <= 2.0 * radius);
        }
    }
}
#[test]
fn a_restenosis_inside_a_stent_measures_the_lumen_left() {
    for blur in [0.35, 0.4, 0.45] {
        for (radius, inner) in [(2.0, 0.75), (2.0, 1.0), (2.0, 1.3), (3.0, 0.75), (3.0, 1.2)] {
            for noise in [0.0, 12.0] {
                let mut section = stent(radius, inner, blur, &|_, _| None);
                if noise > 0.0 {
                    section.add_noise(
                        noise,
                        0x57E7u64 + (blur * 100.0) as u64 + (inner * 100.0) as u64,
                    );
                }
                let got = stretch_of(&section);
                let threshold = frozen(&section);
                let truth = PI * inner * inner;
                let (s, q) = (&got.profile.sections[2], got.quality[2]);
                let alone = threshold.profile.sections[2].area_mm2;
                println!(
                    "stent of {radius} mm, lumen left of {inner} mm, blur {blur} mm, noise {noise}: {:.3} mm2 for {truth:.3}, threshold alone {alone:.3}",
                    s.area_mm2
                );
                assert!(q.struts, "{q:?}");
                assert!((s.area_mm2 - truth).abs() < 0.3 * truth);
                assert!(blur < 0.4 || alone > 2.0 * truth);
                assert!(s.max_diameter_mm < 2.0 * (inner + 0.6));
            }
        }
    }
}
#[test]
fn an_oval_stent_tells_its_ring() {
    for ratio in [1.3, 1.4, 1.5] {
        for radius in [2.0, 3.0] {
            for (inner, toward) in [(None, 0.0f64), (Some(1.0), 0.0), (Some(1.0), 90.0)] {
                let (ax, ay) = (radius * ratio, radius);
                let direction = (toward.to_radians().cos(), toward.to_radians().sin());
                let reach = 1.0 / (direction.0 / ax).hypot(direction.1 / ay);
                let axis = inner.map_or((0.0, 0.0), |i: f64| {
                    (
                        direction.0 * (reach - 0.15 - i),
                        direction.1 * (reach - 0.15 - i),
                    )
                });
                let lumen = move |x: f64, y: f64| {
                    let (u, v) = (x + axis.0, y + axis.1);
                    let rho = (u / ax).hypot(v / ay);
                    let held = inner.map_or(rho < 1.0, |i| x.hypot(y) <= i);
                    ((rho - 1.0).abs() * radius <= 0.15, held)
                };
                let section = Section::new(0.4, &|x, y| match lumen(x, y) {
                    (true, _) => 1500.0,
                    (false, true) => 400.0,
                    _ => 50.0,
                });
                let c = (section.side / 2) as i64;
                let truth = (0..section.side * section.side)
                    .filter(|i| {
                        let x = ((*i % section.side) as i64 - c) as f64 * PIXEL;
                        let y = ((*i / section.side) as i64 - c) as f64 * PIXEL;
                        let (ring, held) = lumen(x, y);
                        held && !ring
                    })
                    .count() as f64
                    * PIXEL
                    * PIXEL;
                let got = stretch_of(&section);
                let (s, q) = (&got.profile.sections[2], got.quality[2]);
                println!(
                    "stent of {radius} mm, {ratio} to 1, {}: {:.3} mm2 for {truth:.3}",
                    inner.map_or("patent".to_string(), |i| format!(
                        "lumen left of {i} mm toward {toward} degrees"
                    )),
                    s.area_mm2
                );
                assert!(q.struts, "no ring: {q:?}");
                assert!((s.area_mm2 - truth).abs() < 0.3 * truth);
            }
        }
    }
}
#[test]
fn a_ring_that_one_section_alone_shows_is_no_stent() {
    let healthy = Section::new(0.4, &|x, y| if x.hypot(y) <= 1.85 { 400.0 } else { 50.0 });
    let ring = stent(2.0, 1.85, 0.4, &|_, _| None);
    let one = measure(
        &|z| {
            if (z - 1.0).abs() < 0.1 {
                &ring
            } else {
                &healthy
            }
        },
        CprPlaqueOptions::default(),
    );
    let threshold = frozen(&ring);
    assert!(
        one.holds_stent,
        "a sharp ring makes the stretch hold a stent"
    );
    assert!(!one.quality[2].struts);
    assert_eq!(
        one.profile.sections[2].area_mm2,
        threshold.profile.sections[2].area_mm2
    );
    for i in [0, 1, 3, 4] {
        assert!(!one.quality[i].struts);
    }
    let along = stretch_of(&ring);
    assert!(along.quality.iter().all(|q| q.struts));
}
#[test]
fn calcium_inside_a_stent_is_calcium_and_the_struts_are_not() {
    let plain_stent = stent(3.0, 1.5, 0.4, &|_, _| None);
    let nodule = |x: f64, y: f64| (x + 2.3).hypot(y) <= 0.6;
    let with_nodule = stent(3.0, 1.5, 0.4, &|x, y| nodule(x, y).then_some(2500.0));
    let plain = stretch_of(&plain_stent);
    let got = stretch_of(&with_nodule);
    let (q0, q) = (plain.quality[2], got.quality[2]);
    println!(
        "plain stent: {:.3} mm2, calcium {:.3}; with a nodule: {:.3} mm2, calcium {:.3}",
        plain.profile.sections[2].area_mm2,
        q0.calcium_area_mm2,
        got.profile.sections[2].area_mm2,
        q.calcium_area_mm2
    );
    assert!(q0.struts && q.struts);
    assert_eq!(q0.calcium_area_mm2, 0.0);
    assert!(!q0.calcium_beside);
    assert!(q.calcium_area_mm2 > 0.5, "{q:?}");
    let a = got.profile.sections[2].area_mm2;
    let b = plain.profile.sections[2].area_mm2;
    assert!((a - b).abs() < 0.15 * b, "{a} for {b}");
    let mut again = got.clone();
    let sample = |p: Vec3| Some(with_nodule.sample(p));
    remeasure_cpr_plaque_section_with(None, &sample, Some(&path()), &mut again, 2, &[], &[], &[])
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(again, got);
}
#[test]
fn the_reference_contrast_is_the_lumen() {
    let p = plain();
    let got = stretch_of(&p);
    assert_eq!(got.contrast.map(f64::round), Some(400.0));
    assert!(
        !got.holds_stent
            && got
                .quality
                .iter()
                .all(|q| !q.struts && !q.strut_ring_missed)
    );
}
#[test]
fn the_report_lists_the_sections_with_struts_told_and_missed() {
    use dicom_rust::object;
    use dicom_rust::object::writer;
    use dicom_rust::roi::cpr_plaque::{CprStrokeCounts, plaque_measurement_groups};
    use dicom_rust::sr::{self, ImageReference};
    use sr::measurement_export::{
        MeasurementExportOptions, ViewerMeasurement, from_measurements, long_axis_concept,
        millimeter_unit,
    };
    let ring = stent(2.0, 1.85, 0.4, &|_, _| None);
    let healthy = Section::new(0.4, &|x, y| if x.hypot(y) <= 1.85 { 400.0 } else { 50.0 });
    let got = measure(
        &|z| {
            if (z - 1.0).abs() < 0.1 {
                &healthy
            } else {
                &ring
            }
        },
        CprPlaqueOptions::default(),
    );
    let told: Vec<bool> = got.quality.iter().map(|q| q.struts).collect();
    let missed: Vec<bool> = got.quality.iter().map(|q| q.strut_ring_missed).collect();
    assert_eq!(told, [false, true, false, true, false]);
    assert_eq!(missed, [false, false, true, false, false]);
    assert_eq!(
        (got.strut_sections(), got.strut_ring_missed_sections()),
        (2, 1)
    );
    let uid = "1.2.826.0.1.3680043.10.5.20";
    let groups = plaque_measurement_groups(
        &got,
        CprStrokeCounts::default(),
        uid,
        &sr::CodedEntry::new("[hnsf'U]", "UCUM", "Hounsfield unit"),
    );
    let mut report = from_measurements(&MeasurementExportOptions {
        sop_instance_uid: uid.into(),
        study_instance_uid: "1.2.826.0.1.3680043.10.5.1".into(),
        series_instance_uid: "1.2.826.0.1.3680043.10.5.3".into(),
        content_date: "20240102".into(),
        content_time: "030405".into(),
        measurements: vec![ViewerMeasurement {
            kind: "length".into(),
            value: 1.0,
            concept_name: long_axis_concept(),
            units: millimeter_unit(),
            source_image: ImageReference {
                study_instance_uid: "1.2.826.0.1.3680043.10.5.1".into(),
                series_instance_uid: "1.2.826.0.1.3680043.10.5.1.1".into(),
                sop_class_uid: "1.2.840.10008.5.1.4.1.1.2".into(),
                sop_instance_uid: "1.2.826.0.1.3680043.10.5.1.1.1".into(),
                frames: Vec::new(),
            },
            ..Default::default()
        }],
        ..Default::default()
    })
    .unwrap_or_else(|e| panic!("{e}"));
    report.groups.extend(groups);
    let file = sr::measurement_report::write_measurement_report(Some(&report))
        .unwrap_or_else(|e| panic!("{e}"));
    let bytes = writer::write_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let back = object::read_file(&bytes).unwrap_or_else(|(_, e)| panic!("{e}"));
    let read = sr::measurement_report::read_measurement_report(Some(&back.dataset))
        .unwrap_or_else(|e| panic!("{e}"));
    let value = |group: &str, code: &str| {
        read.groups
            .iter()
            .find(|g| g.tracking.identifier.starts_with(group))
            .and_then(|g| {
                g.measurements
                    .iter()
                    .find(|m| m.concept_name.code_value == code)
            })
            .map(|m| (m.value, m.concept_name.coding_scheme_designator.clone()))
    };
    let private = |v: f64| Some((v, "99DCMRUST".to_string()));
    assert_eq!(
        value("CPR lumen qualification", "StrutSections"),
        private(2.0)
    );
    assert_eq!(
        value("CPR lumen qualification", "StrutRingMissedSections"),
        private(1.0)
    );
    let stretches = got.limited_stretches();
    let middle = got.profile.sections[2].arc_length_mm;
    let held = stretches
        .iter()
        .find(|s| s.from_mm <= middle && middle <= s.to_mm)
        .unwrap_or_else(|| panic!("the middle is limited: {stretches:?}"));
    let stretch = format!(
        "Not a quantitative measure from {:.1} to {:.1} mm",
        held.from_mm, held.to_mm
    );
    assert_eq!(
        value(&stretch, "StrutSections"),
        private(held.struts as f64)
    );
    assert!(held.struts >= 2, "{held:?}");
    assert_eq!(value(&stretch, "StrutRingMissedSections"), private(1.0));
    assert_eq!(value(&stretch, "LimitedByRing"), private(1.0));
}
#[test]
fn bright_struts_do_not_define_the_patent_area() {
    let mut areas = Vec::new();
    for inner in [1.85_f64, 1.0] {
        let section = Section::new(0.25, &|x, y| {
            let r = x.hypot(y);
            if r <= inner {
                400.0
            } else if (r - 2.0).abs() <= 0.15 {
                2500.0
            } else {
                50.0
            }
        });
        let got = stretch_of(&section);
        let truth = PI * inner.powi(2);
        println!(
            "bright {inner} {:?} {:?}",
            got.holds_stent, got.profile.sections[0].area_mm2
        );
        assert!(got.holds_stent);
        for (q, s) in got.quality.iter().zip(&got.profile.sections) {
            assert!(q.struts && q.limited() && s.valid);
            assert!((s.area_mm2 - truth).abs() < 0.30 * truth);
        }
        areas.push(got.profile.sections[0].area_mm2);
    }
    assert!(areas[1] < 0.6 * areas[0]);
}
