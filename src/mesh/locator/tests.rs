use super::*;
fn tetrahedron() -> Mesh {
    Mesh {
        vertices: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ],
        normals: None,
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    }
}
#[test]
fn a_near_query_is_unchanged() {
    let m = tetrahedron();
    let l = Locator::new(&m).expect("locator");
    let s = l.closest_point([3.0, 0.0, 0.0]).expect("nearest");
    assert_eq!(s.point, [1.0, 0.0, 0.0]);
    assert_eq!(s.distance, 2.0);
}
#[test]
fn a_far_query_finds_the_nearest_corner() {
    let m = tetrahedron();
    let l = Locator::new(&m).expect("locator");
    for (p, corner) in [
        ([1e200, 0.0, 0.0], 1u32),
        ([0.0, -1e200, 3.0], 3),
        ([0.0, -1e200, -3.0], 0),
        ([1e160, 1e170, 1e165], 2),
        ([0.0, 0.0, f64::MAX], 3),
    ] {
        assert!(l.closest(p, f64::INFINITY).is_none(), "{p:?}");
        let s = l.closest_point(p).expect("nearest");
        assert_eq!(s.nearest_vertex(&m), corner, "{p:?}");
        assert_eq!(s.point, m.point(corner), "{p:?}");
        assert!(s.distance.is_finite() && s.distance > 1e150, "{p:?}");
        let (signed, _) = l.signed_distance(p).expect("signed");
        assert_eq!(signed, s.distance, "{p:?}");
    }
    let s = l.closest_point([2e200, 0.0, 0.0]).expect("nearest");
    assert_eq!(s.distance, 2e200);
    let s = l
        .closest_point([f64::MAX, f64::MAX, f64::MAX])
        .expect("nearest");
    assert_eq!(s.distance, f64::INFINITY);
}
#[test]
fn a_query_that_is_not_finite_is_refused() {
    let m = tetrahedron();
    let l = Locator::new(&m).expect("locator");
    for p in [
        [f64::NAN, 0.0, 0.0],
        [0.0, f64::INFINITY, 0.0],
        [0.0, 0.0, f64::NEG_INFINITY],
    ] {
        assert!(l.closest_point(p).is_none(), "{p:?}");
        assert!(l.signed_distance(p).is_none(), "{p:?}");
    }
}
