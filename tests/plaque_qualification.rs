#![cfg(feature = "render")]
use dicom_rust::render::cpr::{CprPath, new_cpr_path_checked};
use dicom_rust::render::vec3::Vec3;
use dicom_rust::roi::cpr_lumen::CprLumenOptions;
use dicom_rust::roi::cpr_plaque::{
    CprLumenErasure, CprPlaqueOptions, CprPlaqueProfile, analyze_cpr_plaque_with,
    remeasure_cpr_plaque_section_with,
};
use dicom_rust::roi::cpr_wall::CprWallOptions;
use std::f64::consts::PI;
const PIXEL: f64 = 0.1;
const RADIUS: f64 = 4.0;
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
            0.0
        } else {
            self.values[y as usize * self.side + x as usize]
        }
    }
}
fn anatomy(x: f64, y: f64) -> f64 {
    let r = x.hypot(y);
    if (x - 2.4).hypot(y) <= 0.5 {
        900.0
    } else if r <= 1.5 {
        400.0
    } else if r <= 2.1 {
        150.0
    } else if r <= 2.7 {
        80.0
    } else if r <= 3.3 {
        0.0
    } else {
        -90.0
    }
}
fn path() -> CprPath {
    new_cpr_path_checked(&[
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(0.0, 0.0, 5.0),
        Vec3::new(0.0, 0.0, 10.0),
    ])
    .unwrap_or_else(|e| panic!("{e}"))
}
fn options() -> CprLumenOptions {
    CprLumenOptions {
        threshold_min: 200.0,
        threshold_max: 640.0,
        section_step_mm: 1.0,
        pixel_spacing_mm: PIXEL,
        radius_mm: RADIUS,
        ..Default::default()
    }
}
fn walls(bands: [f64; 3]) -> CprPlaqueOptions {
    CprPlaqueOptions {
        wall: Some(CprWallOptions {
            bands,
            ..CprWallOptions::default()
        }),
        ..CprPlaqueOptions::default()
    }
}
fn measure(sections: &[Section], plaque: CprPlaqueOptions) -> CprPlaqueProfile {
    let sample = |p: Vec3| Some(sections[(p.z.round().clamp(0.0, 10.0)) as usize].sample(p));
    analyze_cpr_plaque_with(
        None,
        &sample,
        0.4,
        Some(&path()),
        options(),
        plaque,
        Some((8.0, 10.0)),
        &[],
    )
    .unwrap_or_else(|e| panic!("{e}"))
}
fn phantom(blur: f64) -> Vec<Section> {
    (0..=10u64)
        .map(|i| {
            let mut s = Section::new(blur, &anatomy);
            s.add_noise(8.0, 0xFA7u64.wrapping_add(i));
            s
        })
        .collect()
}
#[test]
fn the_plaque_of_a_coronary_artery_is_its_volume_and_its_bands() {
    for (blur, whole, band) in [(0.1, 0.12, 0.25), (0.3, 0.25, 0.45)] {
        let profile = measure(&phantom(blur), walls([30.0, 130.0, 350.0]));
        let plaque = profile
            .plaque_volume()
            .unwrap_or_else(|| panic!("no plaque"));
        assert_eq!((plaque.section_count, plaque.without_wall_count), (11, 0));
        let nodule = PI * 0.25;
        let rings = [
            PI * (3.3 * 3.3 - 2.7 * 2.7),
            PI * (2.7 * 2.7 - 2.1 * 2.1) - nodule,
            PI * (2.1 * 2.1 - 1.5 * 1.5),
            nodule,
        ];
        let truth = rings.map(|r| r * 11.0);
        let total: f64 = truth.iter().sum();
        let vessel = PI * 3.3 * 3.3 * 11.0;
        println!(
            "blur {blur}: plaque {:.2} of {total:.2} mm3, vessel {:.2} of {vessel:.2} mm3, bands {:?} of {:?}, burden {:.1} %",
            plaque.plaque_volume_mm3,
            plaque.vessel_volume_mm3,
            plaque.band_volumes_mm3.map(|v| (v * 100.0).round() / 100.0),
            truth.map(|v| (v * 100.0).round() / 100.0),
            plaque.burden_percent()
        );
        assert!((plaque.plaque_volume_mm3 - total).abs() < whole * total);
        assert!((plaque.vessel_volume_mm3 - vessel).abs() < whole * vessel);
        for (i, put) in truth.into_iter().take(3).enumerate() {
            let got = plaque.band_volumes_mm3[i];
            assert!(
                (got - put).abs() < band * put,
                "blur {blur}, band {i}: {got} of {put}"
            );
        }
        assert!(
            (plaque.band_volumes_mm3[3] - truth[3]).abs() < 5.5,
            "calcium {}",
            plaque.band_volumes_mm3[3]
        );
        let shares: f64 = plaque.band_shares_percent().iter().sum();
        assert!((shares - 100.0).abs() < 1e-6);
        let burden = (1.0 - 1.5 * 1.5 / (3.3 * 3.3)) * 100.0;
        assert!((plaque.burden_percent() - burden).abs() < 100.0 * whole);
        let counted: f64 = profile
            .walls
            .iter()
            .flatten()
            .map(|w| w.band_areas_mm2.iter().sum::<f64>())
            .sum();
        assert!((counted - plaque.plaque_volume_mm3).abs() < 1e-9);
        for wall in profile.walls.iter().flatten() {
            for area in wall.band_areas_mm2 {
                let samples = area / (PIXEL * PIXEL);
                assert!((samples - samples.round()).abs() < 1e-6);
            }
        }
    }
}
#[test]
fn changing_a_band_limit_moves_samples_between_bands_only() {
    let sections = phantom(0.3);
    let first = measure(&sections, walls([30.0, 130.0, 350.0]))
        .plaque_volume()
        .unwrap_or_else(|| panic!("no plaque"));
    let second = measure(&sections, walls([20.0, 100.0, 400.0]))
        .plaque_volume()
        .unwrap_or_else(|| panic!("no plaque"));
    println!(
        "bands 30/130/350: {:?}; 20/100/400: {:?}",
        first.band_volumes_mm3, second.band_volumes_mm3
    );
    assert!((first.plaque_volume_mm3 - second.plaque_volume_mm3).abs() < 1e-9);
    assert!((first.vessel_volume_mm3 - second.vessel_volume_mm3).abs() < 1e-9);
    assert_ne!(first.band_volumes_mm3, second.band_volumes_mm3);
    assert!(second.band_volumes_mm3[0] <= first.band_volumes_mm3[0]);
    let shares: f64 = second.band_shares_percent().iter().sum();
    assert!((shares - 100.0).abs() < 1e-6);
    let refused = analyze_cpr_plaque_with(
        None,
        &|_| Some(0.0),
        0.4,
        Some(&path()),
        options(),
        walls([100.0, 20.0, 400.0]),
        None,
        &[],
    );
    assert!(refused.is_err());
}
#[test]
fn a_vessel_without_fat_around_has_no_wall_until_trimmed_by_hand() {
    let on_muscle = Section::new(0.2, &|x, y| if x < -2.5 { 100.0 } else { anatomy(x, y) });
    let mut sections = phantom(0.3);
    sections[0] = on_muscle;
    let mut profile = measure(&sections, walls([30.0, 130.0, 350.0]));
    assert!(profile.profile.sections[0].valid);
    assert!(profile.walls[0].is_none());
    let plaque = profile
        .plaque_volume()
        .unwrap_or_else(|| panic!("no plaque"));
    assert_eq!((plaque.section_count, plaque.without_wall_count), (10, 1));
    let before = profile.clone();
    let s = &profile.profile.sections[0];
    let (u, v) = (s.normal, s.binormal);
    let at = |x: f64, y: f64| -> Vec3 {
        let target = Vec3::new(x, y, 0.0);
        let d = target.sub(s.center);
        s.center.add(u.scale(d.dot(u))).add(v.scale(d.dot(v)))
    };
    let stroke = CprLumenErasure {
        points: vec![at(-2.6, -4.5), at(-2.6, 4.5)],
        radius_mm: 0.1,
    };
    let sample = |p: Vec3| Some(sections[(p.z.round().clamp(0.0, 10.0)) as usize].sample(p));
    remeasure_cpr_plaque_section_with(
        None,
        &sample,
        Some(&path()),
        &mut profile,
        0,
        &[],
        std::slice::from_ref(&stroke),
        &[],
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let trimmed = profile.walls[0]
        .clone()
        .unwrap_or_else(|| panic!("the trimmed wall was not found"));
    assert!(trimmed.trimmed);
    assert_eq!(profile.profile.sections[0], before.profile.sections[0]);
    let after = profile
        .plaque_volume()
        .unwrap_or_else(|| panic!("no plaque"));
    assert_eq!((after.section_count, after.without_wall_count), (11, 0));
    assert_eq!(after.trimmed_count, 1);
    println!(
        "trimmed section: vessel {:.2} mm2, plaque {:.2} mm2; plaque volume {:.2} -> {:.2} mm3",
        trimmed.vessel_area_mm2,
        trimmed.plaque_area_mm2,
        plaque.plaque_volume_mm3,
        after.plaque_volume_mm3
    );
    assert!(after.plaque_volume_mm3 > plaque.plaque_volume_mm3);
    remeasure_cpr_plaque_section_with(None, &sample, Some(&path()), &mut profile, 0, &[], &[], &[])
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(profile, before);
    let plain = measure(&sections, CprPlaqueOptions::default());
    assert!(plain.walls.iter().all(Option::is_none));
    assert!(plain.plaque_volume().is_none());
}
