use std::sync::OnceLock;
pub(super) const EDGE_CORNERS: [[u8; 2]; 12] = edge_corners();
pub(super) struct Face {
    pub corners: [u8; 4],
    pub edges: [u8; 4],
}
pub(super) const FACES: [Face; 6] = faces();
const fn others(axis: usize) -> (usize, usize) {
    match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    }
}
const fn edge_corners() -> [[u8; 2]; 12] {
    let mut out = [[0u8; 2]; 12];
    let mut axis = 0;
    while axis < 3 {
        let (u, v) = others(axis);
        let mut n = 0;
        while n < 4 {
            let low = ((n & 1) << u) | ((n >> 1) << v);
            out[4 * axis + n] = [low as u8, (low | (1 << axis)) as u8];
            n += 1;
        }
        axis += 1;
    }
    out
}
const fn edge_at(along: usize, a: usize, sa: usize, sb: usize) -> u8 {
    let (p, _) = others(along);
    let (lo, hi) = if a == p { (sa, sb) } else { (sb, sa) };
    (4 * along + lo + 2 * hi) as u8
}
const fn faces() -> [Face; 6] {
    let mut out = [const {
        Face {
            corners: [0; 4],
            edges: [0; 4],
        }
    }; 6];
    let mut f = 0;
    while f < 6 {
        let (axis, side) = (f / 2, f % 2);
        let (u, v) = others(axis);
        let base = side << axis;
        let mut n = 0;
        while n < 4 {
            out[f].corners[n] = (base | ((n & 1) << u) | ((n >> 1) << v)) as u8;
            n += 1;
        }
        out[f].edges = [
            edge_at(u, axis, side, 0),
            edge_at(u, axis, side, 1),
            edge_at(v, axis, side, 0),
            edge_at(v, axis, side, 1),
        ];
        f += 1;
    }
    out
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct CellVertices {
    pub count: u8,
    pub assign: u32,
    pub suspect: u8,
}
impl CellVertices {
    pub fn of(self, e: usize) -> u32 {
        (self.assign >> (2 * e)) & 3
    }
}
pub(super) fn vertex_of(assign: u32, e: usize) -> u32 {
    (assign >> (2 * e)) & 3
}
pub(super) fn cell_vertices(
    corners: &[u32; 8],
    mut pair_first: impl FnMut(usize) -> bool,
) -> CellVertices {
    let mut crossed = [false; 12];
    for (e, c) in EDGE_CORNERS.iter().enumerate() {
        crossed[e] = corners[c[0] as usize] != corners[c[1] as usize];
    }
    let mut parent: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    fn root(parent: &[u8; 12], mut e: u8) -> u8 {
        while parent[e as usize] != e {
            e = parent[e as usize];
        }
        e
    }
    let mut join = |a: u8, b: u8| {
        let (ra, rb) = (root(&parent, a), root(&parent, b));
        if ra < rb {
            parent[rb as usize] = ra;
        } else {
            parent[ra as usize] = rb;
        }
    };
    let mut suspect = 0u8;
    for (f, face) in FACES.iter().enumerate() {
        let e = face.edges;
        let on = [
            crossed[e[0] as usize],
            crossed[e[1] as usize],
            crossed[e[2] as usize],
            crossed[e[3] as usize],
        ];
        let count = on.iter().filter(|c| **c).count();
        if count == 0 {
            continue;
        }
        if count == 4 {
            let l = face.corners.map(|c| corners[c as usize]);
            if l[0] == l[3] && l[1] == l[2] {
                suspect |= 1 << f;
                if pair_first(f) {
                    join(e[0], e[2]);
                    join(e[1], e[3]);
                } else {
                    join(e[0], e[3]);
                    join(e[1], e[2]);
                }
                continue;
            }
            if (l[0] == l[3] && l[0] != 0) || (l[1] == l[2] && l[1] != 0) {
                suspect |= 1 << f;
            }
        }
        let mut first = None;
        for k in 0..4 {
            if on[k] {
                match first {
                    None => first = Some(e[k]),
                    Some(a) => join(a, e[k]),
                }
            }
        }
    }
    let mut out = CellVertices {
        suspect,
        ..CellVertices::default()
    };
    let mut number = [u8::MAX; 12];
    for e in 0..12u8 {
        if !crossed[e as usize] {
            continue;
        }
        let r = root(&parent, e) as usize;
        if number[r] == u8::MAX {
            number[r] = out.count;
            out.count += 1;
        }
        out.assign |= u32::from(number[r] & 3) << (2 * e);
    }
    out
}
pub(super) fn plain(mask: u8) -> bool {
    static PLAIN: OnceLock<[bool; 256]> = OnceLock::new();
    PLAIN.get_or_init(|| {
        let mut table = [false; 256];
        for (mask, slot) in table.iter_mut().enumerate() {
            let corners: [u32; 8] = std::array::from_fn(|c| (mask >> c & 1) as u32);
            let cell = cell_vertices(&corners, |_| true);
            *slot = cell.count == 1 && cell.suspect == 0;
        }
        table
    })[mask as usize]
}
fn joined(corners: &[u32; 8], a: usize, b: usize) -> bool {
    let label = corners[a];
    let mut reached = 1u8 << a;
    loop {
        let mut next = reached;
        for c in 0..8 {
            if reached & (1 << c) == 0 {
                continue;
            }
            for bit in [1usize, 2, 4] {
                let n = c ^ bit;
                if corners[n] == label {
                    next |= 1 << n;
                }
            }
        }
        if next == reached {
            break;
        }
        reached = next;
    }
    reached & (1 << b) != 0
}
pub(super) fn pairing(corners: &[u32; 8], neighbor: &[u32; 8], f: usize) -> bool {
    let c = FACES[f].corners.map(usize::from);
    let flip = 1usize << (f / 2);
    let first_is_high = corners[c[0]] > corners[c[1]];
    let (a, b) = if first_is_high {
        (c[0], c[3])
    } else {
        (c[1], c[2])
    };
    let both = joined(corners, a, b) && joined(neighbor, a ^ flip, b ^ flip);
    first_is_high != both
}
pub(super) fn vertex_place(cell: CellVertices, v: u32, corners: &[u32; 8]) -> [f64; 3] {
    let mut sum = [0.0f64; 3];
    let mut count = 0.0;
    for (e, c) in EDGE_CORNERS.iter().enumerate() {
        if corners[c[0] as usize] == corners[c[1] as usize] || cell.of(e) != v {
            continue;
        }
        for (axis, slot) in sum.iter_mut().enumerate() {
            let (lo, hi) = ((c[0] >> axis) & 1, (c[1] >> axis) & 1);
            *slot += f64::from(lo + hi) * 0.5;
        }
        count += 1.0;
    }
    if count == 0.0 {
        return [0.5; 3];
    }
    [sum[0] / count, sum[1] / count, sum[2] / count]
}
