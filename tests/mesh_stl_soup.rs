#![cfg(feature = "render")]
use dicom_rust::mesh::locator::Locator;
use dicom_rust::mesh::{Mesh, ReadOptions, clean, read_stl, write_stl};
fn options() -> ReadOptions {
    ReadOptions {
        millimetres_per_unit: 1.0,
        ..ReadOptions::defaults()
    }
}
fn tetrahedron() -> Mesh {
    Mesh {
        vertices: vec![
            [0.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ],
        normals: None,
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    }
}
fn binary_stl(m: &Mesh, header: &str) -> Vec<u8> {
    let mut out = Vec::new();
    write_stl(&mut out, m, header).expect("write STL");
    out
}
fn soup() -> Mesh {
    read_stl(&binary_stl(&tetrahedron(), "soup"), options()).expect("read STL")
}
#[test]
fn an_stl_file_is_a_triangle_soup() {
    let m = soup();
    assert_eq!(m.vertices.len(), 12);
    assert_eq!(m.triangles.len(), 4);
}
#[test]
fn a_non_finite_facet_normal_is_ignored() {
    let good = binary_stl(&tetrahedron(), "normals");
    let expected = read_stl(&good, options()).expect("finite normals");
    for bits in [f32::NAN.to_bits(), f32::INFINITY.to_bits(), 0xffff_ffff] {
        let mut data = good.clone();
        for at in [84 + 50, 84 + 100 + 8] {
            data[at..at + 4].copy_from_slice(&bits.to_le_bytes());
        }
        let m = read_stl(&data, options()).expect("non-finite normal");
        assert_eq!(m, expected);
    }
    let mut data = good.clone();
    data[84 + 12..84 + 16].copy_from_slice(&f32::NAN.to_bits().to_le_bytes());
    let err = read_stl(&data, options()).expect_err("non-finite corner");
    assert_eq!(
        err.message,
        "mesh: invalid model input: non-finite STL coordinate"
    );
}
#[test]
fn an_ascii_facet_normal_that_is_not_finite_is_ignored() {
    let text = "solid t\n facet normal nan nan nan\n  outer loop\n   vertex 0 0 0\n   vertex 1 0 0\n   vertex 0 1 0\n  endloop\n endfacet\n facet normal 0 inf -inf\n  outer loop\n   vertex 0 0 0\n   vertex 0 1 0\n   vertex 0 0 1\n  endloop\n endfacet\nendsolid t\n";
    let m = read_stl(text.as_bytes(), options()).expect("ASCII STL");
    assert_eq!(m.triangles.len(), 2);
    let bad = text.replace("normal nan nan nan", "normal x 0 0");
    assert!(read_stl(bad.as_bytes(), options()).is_err());
}
#[test]
fn a_wrong_triangle_count_is_read_by_length() {
    let good = binary_stl(&tetrahedron(), "count");
    let expected = read_stl(&good, options()).expect("exact count");
    for count in [0u32, 1, 3, 5, 1000, u32::MAX] {
        let mut data = good.clone();
        data[80..84].copy_from_slice(&count.to_le_bytes());
        let m = read_stl(&data, options()).unwrap_or_else(|e| panic!("count {count}: {e}"));
        assert_eq!(m, expected, "count {count}");
    }
}
#[test]
fn a_binary_file_with_a_solid_header_and_a_wrong_count_is_read_by_length() {
    let good = binary_stl(&tetrahedron(), "solid exported by a CAD tool");
    let expected = read_stl(&good, options()).expect("exact count");
    let mut data = good.clone();
    data[80..84].copy_from_slice(&7u32.to_le_bytes());
    assert_eq!(read_stl(&data, options()).expect("solid header"), expected);
}
#[test]
fn an_ascii_file_whose_length_fits_whole_facets_stays_ascii() {
    let mut text = String::from(
        "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid t\n",
    );
    while text.len() < 84 + 50 || (text.len() - 84) % 50 != 0 {
        text.push('\n');
    }
    let m = read_stl(text.as_bytes(), options()).expect("ASCII STL");
    assert_eq!(
        m.vertices,
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
    );
    let mut broken = text.trim_end().to_string() + "\nsolid again";
    while !(broken.len() - 84).is_multiple_of(50) {
        broken.push(' ');
    }
    let err = read_stl(broken.as_bytes(), options()).expect_err("trailing content");
    assert_eq!(
        err.message,
        "mesh: invalid model input: trailing STL content"
    );
}
#[test]
fn a_length_of_partial_facets_is_still_refused() {
    let mut data = binary_stl(&tetrahedron(), "partial");
    data.truncate(data.len() - 7);
    assert!(read_stl(&data, options()).is_err());
    let mut data = vec![0u8; 84];
    data[80] = 2;
    assert!(read_stl(&data, options()).is_err());
}
fn grid() -> Vec<[f64; 3]> {
    let mut out = Vec::new();
    for i in -6..=50 {
        for j in -6..=14 {
            for k in -6..=14 {
                out.push([
                    f64::from(i) * 0.1 - 0.05,
                    f64::from(j) * 0.1 - 0.03,
                    f64::from(k) * 0.1 - 0.02,
                ]);
            }
        }
    }
    out
}
#[test]
fn signed_distance_to_a_soup_equals_the_welded_mesh() {
    let soup = soup();
    let (welded, report) = clean(&soup, 0.0);
    assert_eq!(welded.vertices.len(), 4);
    assert_eq!(report.merged_vertices, 8);
    let ls = Locator::new(&soup).expect("soup locator");
    let lw = Locator::new(&welded).expect("welded locator");
    let mut near_features = 0;
    for p in grid() {
        let (ds, s) = ls.signed_distance(p).expect("soup distance");
        let (dw, _) = lw.signed_distance(p).expect("welded distance");
        assert!((ds.abs() - dw.abs()).abs() <= 1e-12, "{p:?}: {ds} {dw}");
        assert_eq!(ds.signum(), dw.signum(), "{p:?}: soup {ds}, welded {dw}");
        if s.barycentric.contains(&0.0) && ds != 0.0 {
            near_features += 1;
        }
    }
    assert!(near_features > 1000, "{near_features}");
}
#[test]
fn points_outside_near_the_sharp_corner_are_outside() {
    let soup = soup();
    let l = Locator::new(&soup).expect("locator");
    for p in [
        [4.5, 0.0, 0.0],
        [4.2, 0.3, -0.1],
        [4.2, -0.1, 0.3],
        [4.1, 0.2, 0.2],
        [2.0, 0.6, 0.0],
        [2.0, 0.0, 0.6],
        [2.0, -0.2, -0.2],
        [2.0, 0.4, 0.4],
    ] {
        let (d, _) = l.signed_distance(p).expect("distance");
        assert!(d > 0.0, "{p:?}: {d}");
    }
    for p in [[3.5, 0.05, 0.05], [2.0, 0.2, 0.2], [2.0, 0.01, 0.4]] {
        let (d, _) = l.signed_distance(p).expect("distance");
        assert!(d < 0.0, "{p:?}: {d}");
    }
}
#[test]
fn a_welded_mesh_keeps_its_distances() {
    let m = tetrahedron();
    let l = Locator::new(&m).expect("locator");
    let (d, s) = l.signed_distance([5.0, 0.0, 0.0]).expect("distance");
    assert_eq!(d, 1.0);
    assert_eq!(s.point, [4.0, 0.0, 0.0]);
    let (d, _) = l.signed_distance([0.5, 0.2, 0.2]).expect("distance");
    assert!(d < 0.0);
}
