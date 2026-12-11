use super::extract::{Options, check_output_budget, validate_field_dimensions};
use super::field::AffineFrame;
use super::{Mesh, MeshError, dims_v, face_normals, mesh_bytes};
use crate::fmath;
use crate::render::GeometryAffine;
use crate::textfmt::float_v;
use std::collections::BTreeSet;
mod split;
#[cfg(test)]
mod tests;
pub trait LabelField {
    fn dims(&self) -> [i64; 3];
    fn index_to_patient(&self) -> GeometryAffine;
    fn read_labels(&self, z: i64, dst: &mut [u32]) -> Result<(), MeshError>;
}
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DenseLabelField {
    pub size: [i64; 3],
    pub affine: GeometryAffine,
    pub labels: Vec<u32>,
}
impl LabelField for DenseLabelField {
    fn dims(&self) -> [i64; 3] {
        self.size
    }
    fn index_to_patient(&self) -> GeometryAffine {
        self.affine
    }
    fn read_labels(&self, z: i64, dst: &mut [u32]) -> Result<(), MeshError> {
        let n = self.size[0] * self.size[1];
        if z < 0
            || z >= self.size[2]
            || (dst.len() as i64) < n
            || (self.labels.len() as i64) < (z + 1) * n
        {
            return Err(MeshError::invalid(format!(
                "label slice {z} of {}",
                dims_v(self.size)
            )));
        }
        let (n, z) = (n as usize, z as usize);
        dst[..n].copy_from_slice(&self.labels[z * n..(z + 1) * n]);
        Ok(())
    }
}
pub const DEFAULT_SURFACE_NETS_ITERATIONS: i64 = 16;
const TAUBIN_PASS_BAND: f64 = 0.1;
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SurfaceNetsOptions {
    pub labels: Vec<u32>,
    pub iterations: i64,
    pub relaxation: f64,
    pub max_triangles: i64,
    pub max_bytes: i64,
}
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LabelSurface {
    pub mesh: Mesh,
    pub pairs: Vec<[u32; 2]>,
    pub labels: Vec<u32>,
    pub unresolved_cells: i64,
}
impl LabelSurface {
    pub fn label_mesh(&self, label: u32) -> Option<Mesh> {
        if label == 0 {
            return None;
        }
        let mut remap = vec![-1i32; self.mesh.vertices.len()];
        let mut out = Mesh::default();
        let mut vertex = |out: &mut Mesh, i: u32| -> u32 {
            let slot = &mut remap[i as usize];
            if *slot < 0 {
                *slot = out.vertices.len() as i32;
                out.vertices.push(self.mesh.vertices[i as usize]);
            }
            *slot as u32
        };
        for (pair, t) in self.pairs.iter().zip(&self.mesh.triangles) {
            if label == pair[1] {
                let tri = [
                    vertex(&mut out, t[0]),
                    vertex(&mut out, t[1]),
                    vertex(&mut out, t[2]),
                ];
                out.triangles.push(tri);
            } else if label == pair[0] {
                let tri = [
                    vertex(&mut out, t[0]),
                    vertex(&mut out, t[2]),
                    vertex(&mut out, t[1]),
                ];
                out.triangles.push(tri);
            }
        }
        if out.triangles.is_empty() {
            return None;
        }
        face_normals(&mut out, None);
        Some(out)
    }
}
pub fn extract_labels(
    field: &dyn LabelField,
    opts: &SurfaceNetsOptions,
) -> Result<LabelSurface, MeshError> {
    let dims = field.dims();
    validate_field_dimensions(dims)?;
    let frame = AffineFrame::new(field.index_to_patient())?;
    let relaxation = if opts.relaxation == 0.0 {
        0.5
    } else {
        opts.relaxation
    };
    if !(relaxation > 0.0 && relaxation <= 1.0) {
        return Err(MeshError::invalid(format!(
            "relaxation {}",
            float_v(opts.relaxation)
        )));
    }
    let iterations = if opts.iterations == 0 {
        DEFAULT_SURFACE_NETS_ITERATIONS
    } else {
        opts.iterations
    };
    let mut nets = SurfaceNets {
        nx: dims[0] as usize,
        ny: dims[1] as usize,
        nz: dims[2],
        keep: (!opts.labels.is_empty()).then(|| opts.labels.iter().copied().collect()),
        ..SurfaceNets::default()
    };
    nets.build(field, opts)?;
    nets.smooth(iterations.max(0), relaxation);
    let mut surface = LabelSurface {
        mesh: Mesh {
            vertices: nets
                .position
                .iter()
                .map(|p| frame.point(p[0], p[1], p[2]))
                .collect(),
            normals: None,
            triangles: nets.triangles,
        },
        pairs: nets.pairs,
        labels: nets.seen.into_iter().collect(),
        unresolved_cells: nets.unresolved,
    };
    if frame.det < 0.0 {
        for t in surface.mesh.triangles.iter_mut() {
            t.swap(1, 2);
        }
    }
    Ok(surface)
}
#[derive(Default)]
struct SurfaceNets {
    nx: usize,
    ny: usize,
    nz: i64,
    keep: Option<BTreeSet<u32>>,
    position: Vec<[f64; 3]>,
    cell: Vec<[i32; 3]>,
    kind: Vec<u8>,
    quads: Vec<[u32; 4]>,
    triangles: Vec<[u32; 3]>,
    pairs: Vec<[u32; 2]>,
    seen: BTreeSet<u32>,
    unresolved: i64,
}
fn distinct_labels(corners: [u32; 8]) -> usize {
    (0..8)
        .filter(|i| !corners[..*i].contains(&corners[*i]))
        .count()
}
const NONE: u32 = u32::MAX;
const COUNTED: u32 = 1 << 31;
struct Slice {
    z: i64,
    labels: Vec<u32>,
    first: Vec<usize>,
    last: Vec<usize>,
    seen: Vec<u32>,
    error: Option<MeshError>,
    reached: bool,
}
impl Slice {
    fn new(px: usize, py: usize) -> Slice {
        Slice {
            z: i64::MIN,
            labels: vec![0; px * py],
            first: vec![usize::MAX; py],
            last: vec![0; py],
            seen: Vec::new(),
            error: None,
            reached: false,
        }
    }
    fn widen(&self, y: usize, range: (usize, usize)) -> (usize, usize) {
        (
            range.0.min(self.first[y]).min(self.first[y + 1]),
            range.1.max(self.last[y]).max(self.last[y + 1]),
        )
    }
}
struct CellPlane {
    base: Vec<u32>,
    assign: Vec<u32>,
    written: Vec<(usize, usize)>,
}
impl SurfaceNets {
    fn load(&self, field: &dyn LabelField, raw: &mut [u32], slice: &mut Slice, z: i64) {
        let (nx, ny) = (self.nx, self.ny);
        let px = nx + 2;
        slice.z = z;
        slice.seen.clear();
        slice.error = None;
        slice.reached = false;
        slice.first.fill(usize::MAX);
        slice.last.fill(0);
        if z < 0 || z >= self.nz {
            slice.labels.fill(0);
            return;
        }
        if let Err(e) = field.read_labels(z, raw) {
            slice.labels.fill(0);
            slice.error = Some(e);
            return;
        }
        let keep = self.keep.as_ref();
        let mut newest = 0u32;
        for y in 0..ny {
            let row = &mut slice.labels[(y + 1) * px + 1..(y + 1) * px + 1 + nx];
            let (mut first, mut last) = (usize::MAX, 0usize);
            let (mut read, mut before) = (0u32, 0u32);
            for (x, label) in raw[y * nx..(y + 1) * nx].iter().enumerate() {
                if *label != read {
                    read = *label;
                    let kept = if keep.is_some_and(|keep| !keep.contains(&read)) {
                        0
                    } else {
                        read
                    };
                    if kept != before {
                        first = first.min(x);
                        last = x + 1;
                        before = kept;
                        if kept != 0 && kept != newest {
                            slice.seen.push(kept);
                            newest = kept;
                        }
                    }
                }
                row[x] = before;
            }
            if before != 0 {
                first = first.min(nx);
                last = nx + 1;
            }
            slice.first[y + 1] = first;
            slice.last[y + 1] = last;
        }
        slice.seen.sort_unstable();
        slice.seen.dedup();
    }
    fn build(
        &mut self,
        field: &dyn LabelField,
        opts: &SurfaceNetsOptions,
    ) -> Result<(), MeshError> {
        let (nx, ny) = (self.nx, self.ny);
        let (px, py) = (nx + 2, ny + 2);
        let mut slices: [Slice; 4] = std::array::from_fn(|_| Slice::new(px, py));
        let mut raw = vec![0u32; nx * ny];
        let (cx, cy) = (nx + 1, ny + 1);
        let mut planes: [CellPlane; 2] = std::array::from_fn(|_| CellPlane {
            base: vec![NONE; cx * cy],
            assign: vec![0; cx * cy],
            written: vec![(0, 0); cy],
        });
        let budget_options = Options {
            max_triangles: opts.max_triangles,
            max_bytes: opts.max_bytes,
            ..Options::default()
        };
        let slot = |z: i64| z.rem_euclid(4) as usize;
        for k in -1..self.nz {
            for z in k - 1..=k + 2 {
                if slices[slot(z)].z != z {
                    self.load(field, &mut raw, &mut slices[slot(z)], z);
                }
                let slice = &mut slices[slot(z)];
                if (z == k || z == k + 1) && !slice.reached {
                    slice.reached = true;
                    if let Some(e) = slice.error.take() {
                        return Err(e);
                    }
                    self.seen.extend(slice.seen.iter().copied());
                }
            }
            let (lo, hi) = (&slices[slot(k)], &slices[slot(k + 1)]);
            let corners_of = |plane: i64, i: usize, j: usize| -> [u32; 8] {
                let (a, b) = (&slices[slot(plane)].labels, &slices[slot(plane + 1)].labels);
                let o = j * px + i;
                [
                    a[o],
                    a[o + 1],
                    a[o + px],
                    a[o + px + 1],
                    b[o],
                    b[o + 1],
                    b[o + px],
                    b[o + px + 1],
                ]
            };
            let (plane_slot, previous_slot) = (((k + 1) & 1) as usize, (k & 1) as usize);
            let (head, tail) = planes.split_at_mut(1);
            let (plane, previous) = if plane_slot == 0 {
                (&mut head[0], &mut tail[0])
            } else {
                (&mut tail[0], &mut head[0])
            };
            debug_assert_ne!(plane_slot, previous_slot);
            for j in 0..cy {
                let (w0, w1) = plane.written[j];
                plane.base[j * cx + w0..j * cx + w1].fill(NONE);
                let (first, last) = hi.widen(j, lo.widen(j, (usize::MAX, 0)));
                if first >= last {
                    plane.written[j] = (0, 0);
                    continue;
                }
                plane.written[j] = (first, last);
                for i in first..last {
                    let at = j * cx + i;
                    let corners = corners_of(k, i, j);
                    if corners == [corners[0]; 8] {
                        continue;
                    }
                    let distinct = distinct_labels(corners);
                    let mut mask = 0u8;
                    for (c, label) in corners.iter().enumerate() {
                        mask |= u8::from(*label != corners[0]) << c;
                    }
                    if distinct == 2 && split::plain(mask) {
                        plane.base[at] = self.position.len() as u32;
                        plane.assign[at] = 0;
                        self.position
                            .push([i as f64 - 0.5, j as f64 - 0.5, k as f64 + 0.5]);
                        self.cell.push([i as i32 - 1, j as i32 - 1, k as i32]);
                        self.kind.push(2);
                        continue;
                    }
                    let vertices = split::cell_vertices(&corners, |f| {
                        let (axis, side) = (f / 2, f % 2);
                        let mut n = [i as i64, j as i64, k];
                        n[axis] += if side == 1 { 1 } else { -1 };
                        if n[0] < 0 || n[0] >= cx as i64 || n[1] < 0 || n[1] >= cy as i64 {
                            return true;
                        }
                        let neighbor = corners_of(n[2], n[0] as usize, n[1] as usize);
                        split::pairing(&corners, &neighbor, f)
                    });
                    let id = self.position.len() as u32;
                    plane.base[at] = id;
                    plane.assign[at] = vertices.assign;
                    let low = [i as i32 - 1, j as i32 - 1, k as i32];
                    for v in 0..u32::from(vertices.count) {
                        let place = if vertices.count == 1 {
                            [0.5; 3]
                        } else {
                            split::vertex_place(vertices, v, &corners)
                        };
                        self.position.push([
                            f64::from(low[0]) + place[0],
                            f64::from(low[1]) + place[1],
                            f64::from(low[2]) + place[2],
                        ]);
                        self.cell.push(low);
                        self.kind.push(distinct as u8);
                    }
                    for f in [0usize, 2, 4] {
                        if vertices.suspect & (1 << f) == 0 {
                            continue;
                        }
                        let other = match f {
                            0 if i > 0 => Some((false, at - 1)),
                            2 if j > 0 => Some((false, at - cx)),
                            4 => Some((true, at)),
                            _ => None,
                        };
                        let Some((below, n)) = other else { continue };
                        let (n_base, n_assign) = if below {
                            (previous.base[n], previous.assign[n])
                        } else {
                            (plane.base[n], plane.assign[n])
                        };
                        if n_base == NONE {
                            continue;
                        }
                        let here = split::FACES[f].edges.map(|e| vertices.of(e as usize));
                        let there = split::FACES[f ^ 1]
                            .edges
                            .map(|e| split::vertex_of(n_assign, e as usize));
                        if here != [here[0]; 4] || there != [there[0]; 4] {
                            continue;
                        }
                        if plane.assign[at] & COUNTED == 0 {
                            plane.assign[at] |= COUNTED;
                            self.unresolved += 1;
                        }
                        let mark = if below {
                            &mut previous.assign[n]
                        } else {
                            &mut plane.assign[n]
                        };
                        if *mark & COUNTED == 0 {
                            *mark |= COUNTED;
                            self.unresolved += 1;
                        }
                    }
                }
            }
            let (plane, previous) = (&*plane, &*previous);
            let at = |cells: &CellPlane, i: i64, j: i64, e: usize| {
                let c = ((j + 1) as usize) * cx + (i + 1) as usize;
                cells.base[c] + split::vertex_of(cells.assign[c], e)
            };
            let label =
                |buffer: &[u32], x: i64, y: i64| buffer[((y + 1) as usize) * px + (x + 1) as usize];
            let wy = ny as i64;
            let (lo_labels, hi_labels) = (&lo.labels[..], &hi.labels[..]);
            for y in 0..wy {
                let row = y as usize + 1;
                let first = lo.first[row].min(hi.first[row]);
                let last = lo.last[row].max(hi.last[row]);
                if first >= last {
                    continue;
                }
                for x in first as i64..last as i64 - 1 {
                    let (a, b) = (label(lo_labels, x, y), label(hi_labels, x, y));
                    if a != b {
                        self.quad(
                            a,
                            b,
                            [
                                at(plane, x - 1, y - 1, 11),
                                at(plane, x, y - 1, 10),
                                at(plane, x, y, 8),
                                at(plane, x - 1, y, 9),
                            ],
                        );
                    }
                }
            }
            if k >= 0 {
                for y in 0..wy {
                    let row = y as usize + 1;
                    if lo.first[row] >= lo.last[row] {
                        continue;
                    }
                    for x in lo.first[row] as i64 - 1..lo.last[row] as i64 - 1 {
                        let (a, b) = (label(lo_labels, x, y), label(lo_labels, x + 1, y));
                        if a != b {
                            self.quad(
                                a,
                                b,
                                [
                                    at(previous, x, y - 1, 3),
                                    at(previous, x, y, 2),
                                    at(plane, x, y, 0),
                                    at(plane, x, y - 1, 1),
                                ],
                            );
                        }
                    }
                }
                for y in -1..wy {
                    let row = (y + 1) as usize;
                    let first = lo.first[row].min(lo.first[row + 1]);
                    let last = lo.last[row].max(lo.last[row + 1]);
                    if first >= last {
                        continue;
                    }
                    for x in first as i64..last as i64 - 1 {
                        let (a, b) = (label(lo_labels, x, y), label(lo_labels, x, y + 1));
                        if a != b {
                            self.quad(
                                a,
                                b,
                                [
                                    at(previous, x - 1, y, 7),
                                    at(plane, x - 1, y, 5),
                                    at(plane, x, y, 4),
                                    at(previous, x, y, 6),
                                ],
                            );
                        }
                    }
                }
            }
            let (vertices, triangles) = (self.position.len() as i64, self.triangles.len() as i64);
            let bytes = mesh_bytes(vertices, triangles, false)
                + 8 * self.pairs.len() as i64
                + 4 * self.seen.len() as i64;
            check_output_budget(&budget_options, vertices, triangles, bytes)?;
        }
        Ok(())
    }
    fn quad(&mut self, a: u32, b: u32, mut v: [u32; 4]) {
        let pair = [a.min(b), a.max(b)];
        if a < b {
            v.swap(1, 3);
        }
        self.quads.push(v);
        self.triangles.push([v[0], v[1], v[2]]);
        self.triangles.push([v[0], v[2], v[3]]);
        self.pairs.push(pair);
        self.pairs.push(pair);
    }
    fn smooth(&mut self, iterations: i64, relaxation: f64) {
        if iterations == 0 || self.position.is_empty() {
            return;
        }
        let mut edges: Vec<u64> = Vec::with_capacity(4 * self.quads.len());
        for q in &self.quads {
            for i in 0..4 {
                let (a, b) = (q[i], q[(i + 1) % 4]);
                edges.push(u64::from(a.min(b)) << 32 | u64::from(a.max(b)));
            }
        }
        edges.sort_unstable();
        edges.dedup();
        let count = self.position.len();
        let mut start = vec![0usize; count + 1];
        for e in &edges {
            start[(e >> 32) as usize + 1] += 1;
            start[(*e as u32) as usize + 1] += 1;
        }
        for i in 1..start.len() {
            start[i] += start[i - 1];
        }
        let mut neighbours = vec![0u32; start[count]];
        let mut fill: Vec<usize> = start[..count].to_vec();
        for e in &edges {
            let (a, b) = ((e >> 32) as usize, (*e as u32) as usize);
            if self.kind[b] >= self.kind[a] {
                neighbours[fill[a]] = b as u32;
                fill[a] += 1;
            }
            if self.kind[a] >= self.kind[b] {
                neighbours[fill[b]] = a as u32;
                fill[b] += 1;
            }
        }
        let mut next = vec![[0.0f64; 3]; count];
        for step in 0..2 * iterations {
            let factor = if step % 2 == 1 {
                -relaxation - TAUBIN_PASS_BAND * relaxation * relaxation
            } else {
                relaxation
            };
            for v in 0..count {
                let p = self.position[v];
                let list = &neighbours[start[v]..fill[v]];
                if list.is_empty() {
                    next[v] = p;
                    continue;
                }
                let mut mean = [0.0f64; 3];
                for u in list {
                    let q = self.position[*u as usize];
                    mean[0] += q[0];
                    mean[1] += q[1];
                    mean[2] += q[2];
                }
                let c = self.cell[v];
                for axis in 0..3 {
                    let moved = p[axis] + factor * (mean[axis] / list.len() as f64 - p[axis]);
                    let low = f64::from(c[axis]);
                    next[v][axis] = fmath::min(fmath::max(moved, low), low + 1.0);
                }
            }
            std::mem::swap(&mut self.position, &mut next);
        }
    }
}
