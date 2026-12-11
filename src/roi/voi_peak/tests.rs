use super::*;
use crate::roi::voi::{VoiBox, VoxelGrid, rasterize_voi};
use std::sync::Arc;
const COLUMNS: i64 = 40;
const ROWS: i64 = 40;
const SLICES: i64 = 16;
const DZ: f64 = 2.5;
fn grid() -> VoxelGrid {
    VoxelGrid {
        columns: COLUMNS,
        rows: ROWS,
        slices: SLICES,
        origin: Vec3::new(0.0, 0.0, 0.0),
        column_step: Vec3::new(1.0, 0.0, 0.0),
        row_step: Vec3::new(0.0, 1.0, 0.0),
        slice_step: Vec3::new(0.0, 0.0, DZ),
    }
}
fn in_voi(i: i64, j: i64, k: i64) -> bool {
    (8..=27).contains(&i) && (8..=27).contains(&j) && (3..=12).contains(&k)
}
fn voi_box() -> VoiBox {
    VoiBox {
        center: Vec3::new(17.5, 17.5, 7.5 * DZ),
        size_mm: [20.0, 20.0, 10.0 * DZ],
        axes: [Vec3::default(); 3],
    }
}
fn mask(primitive: VoiBox) -> VoiMask {
    rasterize_voi(
        None,
        grid(),
        Some(Arc::new(primitive)),
        VoiRasterOptions {
            weighting: VoiWeighting::CENTRE_INSIDE,
            supersampling: 0,
        },
    )
    .expect("mask")
}
fn kernel() -> Vec<[i64; 3]> {
    let r = sphere_radius_for_volume(1000.0);
    let mut out = Vec::new();
    for dk in -3i64..=3 {
        for dj in -7i64..=7 {
            for di in -7i64..=7 {
                let d2 = (di * di + dj * dj) as f64 + (DZ * dk as f64).powi(2);
                if d2 < r * r {
                    out.push([di, dj, dk]);
                }
            }
        }
    }
    out
}
fn value(hot: &[[i64; 3]], i: i64, j: i64, k: i64) -> f64 {
    if hot.contains(&[i, j, k]) {
        50.0
    } else if in_voi(i, j, k) {
        10.0
    } else {
        1.0
    }
}
fn expected_mean(hot: &[[i64; 3]], c: [i64; 3]) -> f64 {
    let k = kernel();
    k.iter()
        .map(|d| value(hot, c[0] + d[0], c[1] + d[1], c[2] + d[2]))
        .sum::<f64>()
        / k.len() as f64
}
fn peak(m: &VoiMask, hot: &[[i64; 3]], search: PeakSearch) -> (PeakResult, Option<Error>) {
    let mut at = |i: i64, j: i64, k: i64| -> Option<f64> {
        (i >= 0 && j >= 0 && k >= 0 && i < COLUMNS && j < ROWS && k < SLICES)
            .then(|| value(hot, i, j, k))
    };
    m.peak(
        None,
        Some(&mut at),
        PeakOptions {
            centre_inside_kernel: true,
            search,
            ..PeakOptions::default()
        },
    )
}
fn close(a: f64, b: f64) {
    assert!((a - b).abs() <= 1e-9 * b.abs().max(1.0), "{a} != {b}");
}
#[test]
fn the_kernel_is_the_enumerated_sphere() {
    let m = mask(voi_box());
    let (r, err) = peak(&m, &[], PeakSearch::CONTAINED);
    assert!(err.is_none(), "{err:?}");
    let n = kernel().len() as i64;
    assert_eq!(r.kernel_voxels, n);
    close(r.kernel_volume_mm3, n as f64 * 2.5);
    close(r.radius_mm, 6.203504908994);
}
#[test]
fn partial_volume_kernel_is_one_cubic_centimetre() {
    let m = mask(voi_box());
    let mut at = |i: i64, j: i64, k: i64| Some(value(&[], i, j, k));
    let (r, err) = m.peak(
        None,
        Some(&mut at),
        PeakOptions {
            search: PeakSearch::CONTAINED,
            ..PeakOptions::default()
        },
    );
    assert!(err.is_none(), "{err:?}");
    assert!(
        (r.kernel_volume_mm3 - 1000.0).abs() < 10.0,
        "{} mm³",
        r.kernel_volume_mm3
    );
    close(r.mean, 10.0);
}
#[test]
fn max_reaches_outside_and_ncc_stays_inside() {
    let corner = [8, 8, 3];
    let hot = [corner];
    let m = mask(voi_box());
    let (max, err) = peak(&m, &hot, PeakSearch::AT_MAXIMUM);
    assert!(err.is_none(), "{err:?}");
    assert_eq!(max.maximum, 50.0);
    assert_eq!(max.maximum_voxel, corner);
    assert_eq!(max.center_voxel, corner);
    assert_eq!(max.center, Vec3::new(8.0, 8.0, 7.5));
    assert_eq!(max.maximum_point, Vec3::new(8.0, 8.0, 7.5));
    assert_eq!(max.tied_maxima, 1);
    close(max.mean, expected_mean(&hot, corner));
    let outside = kernel()
        .iter()
        .filter(|d| !in_voi(corner[0] + d[0], corner[1] + d[1], corner[2] + d[2]))
        .count();
    assert!(outside > 0);
    close(max.outside_voi_volume_mm3, outside as f64 * 2.5);
    let (ncc, err) = peak(&m, &hot, PeakSearch::CONTAINED);
    assert!(err.is_none(), "{err:?}");
    close(ncc.mean, 10.0);
    assert_eq!(ncc.outside_voi_volume_mm3, 0.0);
    assert_eq!(ncc.maximum_voxel, corner, "SUVmax is reported either way");
    assert_eq!(ncc.center_voxel, [14, 14, 5]);
    let (voi, err) = peak(&m, &hot, PeakSearch::VOI);
    assert!(err.is_none(), "{err:?}");
    let mut best = (f64::MIN, [0i64; 3]);
    for k in 3..=12 {
        for j in 8..=27 {
            for i in 8..=27 {
                let mean = expected_mean(&hot, [i, j, k]);
                if mean > best.0 {
                    best = (mean, [i, j, k]);
                }
            }
        }
    }
    close(voi.mean, best.0);
    assert_eq!(voi.center_voxel, best.1);
}
#[test]
fn tied_maxima_keep_the_higher_sphere() {
    let corner = [8, 8, 3];
    let interior = [17, 17, 7];
    let hot = [corner, interior];
    let m = mask(voi_box());
    let (max, err) = peak(&m, &hot, PeakSearch::AT_MAXIMUM);
    assert!(err.is_none(), "{err:?}");
    assert_eq!(max.tied_maxima, 2);
    assert_eq!(max.maximum_voxel, corner, "first maximum in voxel order");
    assert_eq!(max.center_voxel, interior);
    let n = kernel().len() as f64;
    close(max.mean, (50.0 + 10.0 * (n - 1.0)) / n);
    assert_eq!(max.outside_voi_volume_mm3, 0.0);
}
#[test]
fn equal_spheres_take_the_first_in_voxel_order() {
    let a = [14, 17, 7];
    let b = [21, 17, 7];
    let m = mask(voi_box());
    let k = kernel();
    let n = k.len() as f64;
    for hot in [[a, b], [b, a]] {
        let (r, err) = peak(&m, &hot, PeakSearch::AT_MAXIMUM);
        assert!(err.is_none(), "{err:?}");
        assert_eq!(r.tied_maxima, 2);
        assert_eq!(r.maximum_voxel, a);
        assert_eq!(r.center_voxel, a);
        close(r.mean, (50.0 + 10.0 * (n - 1.0)) / n);
        for search in [PeakSearch::CONTAINED, PeakSearch::VOI] {
            let contained = |c: [i64; 3]| {
                k.iter()
                    .all(|d| in_voi(c[0] + d[0], c[1] + d[1], c[2] + d[2]))
            };
            let mut best = (f64::MIN, [0i64; 3]);
            for z in 3..=12 {
                for y in 8..=27 {
                    for x in 8..=27 {
                        if search == PeakSearch::CONTAINED && !contained([x, y, z]) {
                            continue;
                        }
                        let mean = expected_mean(&hot, [x, y, z]);
                        if mean > best.0 {
                            best = (mean, [x, y, z]);
                        }
                    }
                }
            }
            let (r, err) = peak(&m, &hot, search);
            assert!(err.is_none(), "{err:?}");
            assert_eq!(r.maximum_voxel, a, "{search}");
            assert_eq!(r.center_voxel, best.1, "{search}");
            close(r.mean, best.0);
        }
    }
}
#[test]
fn ncc_refuses_a_voi_too_small() {
    let small = VoiBox {
        center: Vec3::new(17.5, 17.5, 7.5 * DZ),
        size_mm: [8.0, 8.0, 3.0 * DZ],
        axes: [Vec3::default(); 3],
    };
    let m = mask(small);
    let (_, err) = peak(&m, &[], PeakSearch::CONTAINED);
    assert!(err.is_some_and(|e| e.is(ERR_NO_CONTAINED_PEAK)));
    let (max, err) = peak(&m, &[], PeakSearch::AT_MAXIMUM);
    assert!(err.is_none(), "{err:?}");
    assert!(max.outside_voi_volume_mm3 > 0.0);
    assert_eq!(PeakSearch::CONTAINED.to_string(), "contained in the VOI");
}
