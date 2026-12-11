use super::*;
fn field(size: [i64; 3], voxels: &[([i64; 3], u32)]) -> DenseLabelField {
    let mut labels = vec![0u32; (size[0] * size[1] * size[2]) as usize];
    for (p, label) in voxels {
        labels[(p[0] + size[0] * (p[1] + size[1] * p[2])) as usize] = *label;
    }
    DenseLabelField {
        size,
        affine: GeometryAffine([
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ]),
        labels,
    }
}
fn surface(f: &DenseLabelField, iterations: i64) -> LabelSurface {
    let opts = SurfaceNetsOptions {
        iterations,
        ..SurfaceNetsOptions::default()
    };
    extract_labels(f, &opts).expect("label surface")
}
fn closed(s: &LabelSurface) -> bool {
    s.labels.iter().all(|label| {
        s.label_mesh(*label)
            .is_some_and(|m| m.check_closure().closed())
    })
}
#[test]
fn voxels_touching_along_an_edge_give_a_manifold_surface() {
    let f = field([4, 4, 3], &[([1, 1, 1], 1), ([2, 2, 1], 1)]);
    for iterations in [-1, 0] {
        let s = surface(&f, iterations);
        let m = s.label_mesh(1).expect("label 1");
        let c = m.check_closure();
        assert_eq!(
            (c.boundary_edges, c.non_manifold_edges, c.inconsistent_edges),
            (0, 0, 0),
            "iterations {iterations}"
        );
        assert_eq!((m.vertices.len(), m.triangles.len()), (16, 24));
    }
}
#[test]
fn voxels_touching_at_a_corner_give_a_manifold_surface() {
    let f = field([4, 4, 4], &[([1, 1, 1], 1), ([2, 2, 2], 1)]);
    let s = surface(&f, -1);
    let m = s.label_mesh(1).expect("label 1");
    assert!(m.check_closure().closed());
    assert_eq!((m.vertices.len(), m.triangles.len()), (16, 24));
}
#[test]
fn holes_touching_along_an_edge_give_a_manifold_surface() {
    let mut voxels = Vec::new();
    for z in 0..5 {
        for y in 0..6 {
            for x in 0..6 {
                let hole = z == 2 && ((x, y) == (2, 2) || (x, y) == (3, 3));
                if !hole {
                    voxels.push(([x, y, z], 1));
                }
            }
        }
    }
    let s = surface(&field([6, 6, 5], &voxels), -1);
    assert_eq!(s.unresolved_cells, 0);
    assert!(closed(&s));
}
#[test]
fn checkerboard_columns_give_a_manifold_surface() {
    let mut voxels = Vec::new();
    for z in 0..3 {
        for y in 0..4 {
            for x in 0..4 {
                voxels.push(([x, y, z], 1 + ((x + y) % 2) as u32));
            }
        }
    }
    let s = surface(&field([4, 4, 3], &voxels), 0);
    assert_eq!(s.unresolved_cells, 0);
    assert!(closed(&s));
}
#[test]
fn a_third_label_between_two_voxels_is_counted() {
    let f = field(
        [4, 4, 3],
        &[
            ([1, 1, 1], 1),
            ([2, 2, 1], 1),
            ([2, 1, 1], 2),
            ([1, 2, 1], 3),
        ],
    );
    let s = surface(&f, -1);
    assert_eq!(s.unresolved_cells, 2);
    let one = s.label_mesh(1).expect("label 1").check_closure();
    assert_eq!((one.boundary_edges, one.non_manifold_edges), (0, 1));
    for label in [2, 3] {
        assert!(s.label_mesh(label).expect("label").check_closure().closed());
    }
}
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: u32) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % u64::from(n)) as u32
    }
}
fn random_field(rng: &mut Lcg, size: [i64; 3], labels: u32, fill: u32) -> DenseLabelField {
    let mut f = field(size, &[]);
    for v in f.labels.iter_mut() {
        if rng.next(100) < fill {
            *v = 1 + rng.next(labels);
        }
    }
    f
}
#[test]
fn random_two_label_volumes_are_manifold() {
    let mut rng = Lcg(7);
    let mut unresolved = 0;
    for case in 0..4000 {
        let fill = [8, 20, 50, 80, 92][case % 5];
        let f = random_field(&mut rng, [5, 4, 4], 1, fill);
        if f.labels.iter().all(|v| *v == 0) {
            continue;
        }
        let s = surface(&f, if case % 2 == 0 { -1 } else { 2 });
        let m = s.label_mesh(1).expect("label 1");
        let c = m.check_closure();
        assert_eq!(
            (c.boundary_edges, c.inconsistent_edges),
            (0, 0),
            "case {case}"
        );
        assert_eq!(
            c.non_manifold_edges == 0,
            s.unresolved_cells == 0,
            "case {case}: {c:?}, {} unresolved",
            s.unresolved_cells
        );
        unresolved += i64::from(s.unresolved_cells != 0);
    }
    assert_eq!(unresolved, 0, "volumes with unresolved cells");
}
#[test]
fn random_multi_label_volumes_are_closed_and_counted() {
    let mut rng = Lcg(11);
    for case in 0..3000 {
        let f = random_field(&mut rng, [4, 4, 4], 3, [15, 40, 85][case % 3]);
        let s = surface(&f, -1);
        let mut edges = 0;
        for label in &s.labels {
            let c = s.label_mesh(*label).expect("label").check_closure();
            assert_eq!(
                (c.boundary_edges, c.inconsistent_edges),
                (0, 0),
                "case {case}"
            );
            edges += c.non_manifold_edges;
        }
        assert_eq!(edges == 0, s.unresolved_cells == 0, "case {case}");
    }
}
fn every_cell(f: &DenseLabelField) -> (Vec<[f32; 3]>, usize) {
    let [nx, ny, nz] = f.size;
    let at = |x: i64, y: i64, z: i64| {
        if x < 0 || y < 0 || z < 0 || x >= nx || y >= ny || z >= nz {
            0
        } else {
            f.labels[(x + nx * (y + ny * z)) as usize]
        }
    };
    let mut vertices = Vec::new();
    let mut faces = 0;
    for k in -1..nz {
        for j in -1..ny {
            for i in -1..nx {
                let first = at(i, j, k);
                let mut mixed = false;
                for c in 1..8 {
                    mixed |= at(i + (c & 1), j + (c >> 1 & 1), k + (c >> 2)) != first;
                }
                if mixed {
                    vertices.push([i as f32 + 0.5, j as f32 + 0.5, k as f32 + 0.5]);
                }
            }
        }
    }
    for z in -1..nz {
        for y in -1..ny {
            for x in -1..nx {
                let a = at(x, y, z);
                faces += usize::from(a != at(x + 1, y, z))
                    + usize::from(a != at(x, y + 1, z))
                    + usize::from(a != at(x, y, z + 1));
            }
        }
    }
    (vertices, faces)
}
#[test]
fn trimmed_rows_visit_every_cell_with_a_vertex() {
    let mut rng = Lcg(3);
    let mut compared = 0;
    for case in 0..600 {
        let size = [
            1 + i64::from(rng.next(7)),
            1 + i64::from(rng.next(6)),
            1 + i64::from(rng.next(5)),
        ];
        let f = random_field(&mut rng, size, 2, [3, 10, 30][case % 3]);
        let s = surface(&f, -1);
        let (vertices, faces) = every_cell(&f);
        assert_eq!(s.mesh.triangles.len(), 2 * faces, "case {case}");
        if s.mesh.vertices.len() == vertices.len() {
            assert_eq!(s.mesh.vertices, vertices, "case {case}");
            compared += 1;
        } else {
            assert!(s.mesh.vertices.len() > vertices.len(), "case {case}");
        }
    }
    assert!(compared > 100);
}
#[test]
fn kept_labels_read_the_others_as_background() {
    let f = field([3, 3, 3], &[([0, 0, 0], 4), ([1, 1, 1], 2), ([2, 1, 1], 9)]);
    let opts = SurfaceNetsOptions {
        labels: vec![2],
        iterations: -1,
        ..SurfaceNetsOptions::default()
    };
    let s = extract_labels(&f, &opts).expect("label surface");
    assert_eq!(s.labels, vec![2]);
    let m = s.label_mesh(2).expect("label 2");
    assert!(m.check_closure().closed());
    assert_eq!((m.vertices.len(), m.triangles.len()), (8, 12));
}
