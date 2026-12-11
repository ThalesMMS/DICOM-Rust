use super::*;
use crate::registration::Matrix3;
use crate::registration::Transform;
use crate::registration::displacement::DisplacementFieldTransform;
fn field(size: [i64; 3], spacing: Vec3) -> DisplacementField {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut noise = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64 - 0.5
    };
    let count = (size[0] * size[1] * size[2]) as usize;
    let vectors = (0..count)
        .map(|i| {
            let x = (i as i64 % size[0]) as f64;
            let y = (i as i64 / size[0] % size[1]) as f64;
            let z = (i as i64 / (size[0] * size[1])) as f64;
            Vec3::new(
                0.2 * (0.7 * x).sin() + 0.05 * noise(),
                0.15 * (0.5 * y + 0.3 * z).cos() + 0.05 * noise(),
                0.1 * (0.4 * z - 0.2 * x).sin() + 0.05 * noise(),
            )
        })
        .collect();
    DisplacementField {
        size,
        origin: Vec3::new(-3.0, 4.0, 10.0),
        spacing,
        direction: Matrix3::identity(),
        vectors,
    }
}
#[test]
fn the_direct_certificate_is_the_general_one() {
    let ctx = Context::background();
    for (size, spacing) in [
        ([7, 6, 5], Vec3::new(1.0, 1.0, 1.0)),
        ([2, 2, 2], Vec3::new(0.7, 1.3, 2.5)),
        ([9, 2, 4], Vec3::new(0.4, 0.9, 3.0)),
    ] {
        for kind in 0..3 {
            let broken = kind == 1;
            let mut f = field(size, spacing);
            let n = f.vectors.len();
            if broken {
                f.vectors[n / 3].y = f64::NAN;
                f.vectors[n - 1].x = f64::INFINITY;
            }
            if kind == 2 {
                f.vectors[0].z = 1.7e308;
                f.vectors[1].z = -1.7e308;
            }
            let s = f.size.map(|n| n as usize);
            let sp = [spacing.x, spacing.y, spacing.z];
            let direct = certificate_cells(ctx, &f.vectors, s, sp).expect("direct");
            let general = certificate_any_size(ctx, &f.vectors, s, sp).expect("general");
            assert_eq!(direct.0.to_bits(), general.0.to_bits(), "{size:?}");
            assert_eq!(direct.1, general.1, "{size:?}");
            if !broken {
                assert!(direct.1 > 0 && direct.0 > 0.0);
            }
        }
    }
}
#[test]
fn the_jacobian_of_a_borrowed_field_is_the_transform_s() {
    let f = field([6, 5, 4], Vec3::new(0.8, 1.1, 2.0));
    let grid = f.grid().expect("grid");
    let transform = DisplacementFieldTransform::new(Some(&f)).expect("transform");
    for i in 0..f.vectors.len() {
        for shift in [0.0, 0.37, -40.0] {
            let p = syn_point(&grid, i).add(Vec3::new(shift, 0.5 * shift, -shift));
            assert_eq!(
                position_jacobian(&f, &grid, p),
                transform.jacobian_with_respect_to_position(p)
            );
        }
    }
}
#[test]
fn the_prepared_inverse_is_invert_point() {
    let f = field([6, 5, 4], Vec3::new(1.0, 1.0, 1.5));
    let grid = f.grid().expect("grid");
    let r = spatialreg::Registration {
        pre: spatialreg::Matrix::identity(),
        post: spatialreg::Matrix::identity(),
        grid: Some(f.spatial_grid().expect("spatial grid")),
        ..spatialreg::Registration::default()
    };
    let options = InverseOptions::default();
    let inverter = r.point_inverter(options);
    let mut points: Vec<Vec3> = (0..f.vectors.len())
        .map(|i| syn_point(&grid, i).add(Vec3::new(0.21, -0.13, 0.4)))
        .collect();
    points.push(Vec3::new(500.0, 0.0, 0.0));
    points.push(Vec3::new(f64::NAN, 0.0, 0.0));
    let (mut found, mut refused) = (0, 0);
    for p in points {
        let (a, ea) = r.invert_point(p, options);
        let (b, eb) = inverter.invert_point(p);
        assert_eq!(a.registered.x.to_bits(), b.registered.x.to_bits());
        assert_eq!(a.registered.y.to_bits(), b.registered.y.to_bits());
        assert_eq!(a.registered.z.to_bits(), b.registered.z.to_bits());
        assert_eq!(a.residual.to_bits(), b.residual.to_bits());
        assert_eq!(
            (a.iterations, a.jacobian_determinant.to_bits()),
            (b.iterations, b.jacobian_determinant.to_bits())
        );
        assert_eq!(
            ea.as_ref().map(|e| e.to_string()),
            eb.map(|e| e.to_string())
        );
        if ea.is_some() {
            refused += 1;
        } else {
            found += 1;
        }
    }
    assert!(
        found > 50 && refused >= 2,
        "{found} found, {refused} refused"
    );
}
fn blob(n: usize, shift: f64) -> Image {
    let mut data = vec![0f32; n * n * n];
    let c = n as f64 / 2.0;
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                let (dx, dy, dz) = (x as f64 - c - shift, y as f64 - c, z as f64 - c);
                let r2 = dx * dx + 1.3 * dy * dy + 0.8 * dz * dz;
                let texture = ((x * 7 + y * 13 + z * 5) % 11) as f64;
                data[(z * n + y) * n + x] = (100.0 * (-r2 / 9.0).exp() + texture) as f32;
            }
        }
    }
    Image::new(
        [n as i64; 3],
        data,
        Vec3::ZERO,
        Vec3::new(1.0, 1.0, 1.0),
        Matrix3::identity(),
    )
    .expect("image")
}
#[test]
fn a_weight_too_small_to_count_gives_the_fields_of_weight_zero() {
    let (fixed, moving) = (blob(12, 0.0), blob(12, 0.8));
    let run = |regularization: f64| {
        let mut o = SyNOptions {
            levels: vec![SyNLevel {
                shrink: 1,
                iterations: 3,
                smoothing_sigma_mm: 0.0,
            }],
            regularization,
            ..SyNOptions::default()
        };
        o.correlation.radius = [1, 1, 1];
        syn(Context::background(), Some(&fixed), Some(&moving), o).expect("syn")
    };
    let (zero, tiny) = (run(0.0), run(1e-300));
    let same = |a: &Option<DisplacementField>, b: &Option<DisplacementField>| {
        let (a, b) = (a.as_ref().expect("field"), b.as_ref().expect("field"));
        a.vectors.len() == b.vectors.len()
            && a.vectors
                .iter()
                .zip(&b.vectors)
                .all(|(u, v)| u.sub(*v).length() <= 1e-200)
    };
    assert!(same(&zero.middle_to_fixed, &tiny.middle_to_fixed));
    assert!(same(&zero.middle_to_moving, &tiny.middle_to_moving));
    assert!(same(&zero.fixed_to_moving, &tiny.fixed_to_moving));
    assert!(
        zero.middle_to_fixed
            .as_ref()
            .is_some_and(|f| f.vectors.iter().any(|v| v.length() > 1e-6)),
        "the run moved nothing"
    );
    assert_eq!(zero.levels.len(), 1);
    assert!((zero.levels[0].value - tiny.levels[0].value).abs() <= 1e-200);
    assert_eq!(zero.levels[0].iteration, tiny.levels[0].iteration);
}
