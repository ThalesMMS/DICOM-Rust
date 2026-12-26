#![allow(clippy::neg_cmp_op_on_partial_ord)]
use super::Error;
pub const ERR_MASK_SECTION: &str = "roi: invalid mask section";
pub const MAX_SECTION_GRID_SIDE: usize = 2049;
pub type Point3 = [f64; 3];
fn sub(a: Point3, b: Point3) -> Point3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: Point3, b: Point3) -> Point3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: Point3, k: f64) -> Point3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: Point3, b: Point3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: Point3, b: Point3) -> Point3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn length(a: Point3) -> f64 {
    dot(a, a).sqrt()
}
fn unit(a: Point3) -> Option<Point3> {
    let l = length(a);
    (l.is_finite() && l > 1e-12).then(|| scale(a, 1.0 / l))
}
fn finite(a: Point3) -> bool {
    a.iter().all(|v| v.is_finite())
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SectionOptions {
    pub step_mm: f64,
    pub half_extent_mm: f64,
}
impl Default for SectionOptions {
    fn default() -> SectionOptions {
        SectionOptions {
            step_mm: 0.25,
            half_extent_mm: 30.0,
        }
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub center: Point3,
    pub normal: Point3,
    pub ap_axis: Point3,
    pub transverse_axis: Point3,
    pub area_mm2: f64,
    pub ap_mm: f64,
    pub transverse_mm: f64,
    pub centroid: Point3,
    pub step_mm: f64,
    pub side: usize,
    pub cells: Vec<bool>,
    pub touches_border: bool,
}
pub fn mask_section(
    inside: impl Fn(Point3) -> bool,
    center: Point3,
    tangent: Point3,
    ap_hint: Point3,
    options: SectionOptions,
) -> Result<Section, Error> {
    let refuse = |detail: &str| Error::wrap(ERR_MASK_SECTION, detail);
    if !finite(center) {
        return Err(refuse("the centre is not finite"));
    }
    let normal = unit(tangent).ok_or_else(|| refuse("the direction is null"))?;
    let ap = unit(sub(ap_hint, scale(normal, dot(ap_hint, normal))))
        .ok_or_else(|| refuse("the antero-posterior direction is parallel to the centreline"))?;
    let transverse = cross(normal, ap);
    let step = options.step_mm;
    if !(step > 0.0) || !step.is_finite() || !(options.half_extent_mm >= step) {
        return Err(refuse("the sampling step and extent must be positive"));
    }
    let half = (options.half_extent_mm / step).ceil();
    if !(half < (MAX_SECTION_GRID_SIDE / 2) as f64) {
        return Err(refuse("the sampling grid is too large"));
    }
    let half = half as usize;
    let side = 2 * half + 1;
    let at = |i: usize, j: usize| {
        add(
            center,
            add(
                scale(transverse, (i as f64 - half as f64) * step),
                scale(ap, (j as f64 - half as f64) * step),
            ),
        )
    };
    let mut sampled = vec![false; side * side];
    let mut seed: Option<(usize, usize, usize)> = None;
    for j in 0..side {
        for i in 0..side {
            if inside(at(i, j)) {
                sampled[j * side + i] = true;
                let d = i.abs_diff(half).pow(2) + j.abs_diff(half).pow(2);
                if seed.is_none_or(|(best, _, _)| d < best) {
                    seed = Some((d, i, j));
                }
            }
        }
    }
    let Some((_, seed_i, seed_j)) = seed else {
        return Err(refuse("the plane meets no mask"));
    };
    let mut cells = vec![false; side * side];
    let mut stack = vec![(seed_i, seed_j)];
    cells[seed_j * side + seed_i] = true;
    let (mut count, mut sum_i, mut sum_j) = (0usize, 0.0f64, 0.0f64);
    let mut touches_border = false;
    while let Some((i, j)) = stack.pop() {
        count += 1;
        sum_i += i as f64;
        sum_j += j as f64;
        if i == 0 || j == 0 || i + 1 == side || j + 1 == side {
            touches_border = true;
        }
        let mut visit = |ni: usize, nj: usize| {
            let index = nj * side + ni;
            if sampled[index] && !cells[index] {
                cells[index] = true;
                stack.push((ni, nj));
            }
        };
        if i > 0 {
            visit(i - 1, j);
        }
        if i + 1 < side {
            visit(i + 1, j);
        }
        if j > 0 {
            visit(i, j - 1);
        }
        if j + 1 < side {
            visit(i, j + 1);
        }
    }
    let (mean_i, mean_j) = (sum_i / count as f64, sum_j / count as f64);
    let (ci, cj) = (mean_i.round() as usize, mean_j.round() as usize);
    let extent = |on: &dyn Fn(usize) -> bool| -> f64 {
        let first = (0..side).find(|&k| on(k));
        let last = (0..side).rev().find(|&k| on(k));
        match (first, last) {
            (Some(first), Some(last)) => (last - first + 1) as f64 * step,
            _ => 0.0,
        }
    };
    let ap_mm = extent(&|j| cells[j * side + ci]);
    let transverse_mm = extent(&|i| cells[cj * side + i]);
    let centroid = add(
        center,
        add(
            scale(transverse, (mean_i - half as f64) * step),
            scale(ap, (mean_j - half as f64) * step),
        ),
    );
    Ok(Section {
        center,
        normal,
        ap_axis: ap,
        transverse_axis: transverse,
        area_mm2: count as f64 * step * step,
        ap_mm,
        transverse_mm,
        centroid,
        step_mm: step,
        side,
        cells,
        touches_border,
    })
}
pub fn slab_centerline(
    points: impl Iterator<Item = Point3> + Clone,
    slab_mm: f64,
    smooth: usize,
) -> Result<Vec<Point3>, Error> {
    let refuse = |detail: &str| Error::wrap(ERR_MASK_SECTION, detail);
    if !(slab_mm > 0.0) || !slab_mm.is_finite() {
        return Err(refuse("the slab thickness must be positive"));
    }
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    let mut any = false;
    for p in points.clone() {
        if !finite(p) {
            return Err(refuse("a point is not finite"));
        }
        any = true;
        for a in 0..3 {
            low[a] = low[a].min(p[a]);
            high[a] = high[a].max(p[a]);
        }
    }
    if !any {
        return Err(refuse("the mask is empty"));
    }
    let axis = (0..3)
        .max_by(|&a, &b| (high[a] - low[a]).total_cmp(&(high[b] - low[b])))
        .unwrap_or(2);
    let slabs = (((high[axis] - low[axis]) / slab_mm).floor() as usize).saturating_add(1);
    if slabs > 1 << 20 {
        return Err(refuse("too many slabs"));
    }
    let mut sums = vec![([0.0f64; 3], 0usize); slabs];
    for p in points {
        let k = (((p[axis] - low[axis]) / slab_mm).floor() as usize).min(slabs - 1);
        for (sum, coord) in sums[k].0.iter_mut().zip(p) {
            *sum += coord;
        }
        sums[k].1 += 1;
    }
    let centroids: Vec<Point3> = sums
        .iter()
        .filter(|(_, n)| *n > 0)
        .map(|(s, n)| scale(*s, 1.0 / *n as f64))
        .collect();
    if centroids.len() < 2 {
        return Err(refuse("the mask spans fewer than two slabs"));
    }
    let n = centroids.len();
    Ok((0..n)
        .map(|k| {
            let reach = smooth.min(k).min(n - 1 - k);
            let window = &centroids[k - reach..=k + reach];
            scale(
                window.iter().fold([0.0; 3], |acc, p| add(acc, *p)),
                1.0 / window.len() as f64,
            )
        })
        .collect())
}
fn point_at(line: &[Point3], cumulative: &[f64], arc: f64) -> Point3 {
    let total = cumulative[cumulative.len() - 1];
    let arc = arc.clamp(0.0, total);
    let k = cumulative
        .partition_point(|&c| c <= arc)
        .clamp(1, line.len() - 1);
    let (a, b) = (cumulative[k - 1], cumulative[k]);
    let t = if b > a { (arc - a) / (b - a) } else { 0.0 };
    add(line[k - 1], scale(sub(line[k], line[k - 1]), t))
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CenterlineFrame {
    pub point: Point3,
    pub tangent: Point3,
    pub arc_mm: f64,
    pub distance_mm: f64,
}
pub fn frame_on_centerline(
    line: &[Point3],
    position: Point3,
    half_window_mm: f64,
) -> Option<CenterlineFrame> {
    if line.len() < 2 || !finite(position) || line.iter().any(|p| !finite(*p)) {
        return None;
    }
    let mut cumulative = Vec::with_capacity(line.len());
    cumulative.push(0.0);
    for pair in line.windows(2) {
        let last = cumulative[cumulative.len() - 1];
        cumulative.push(last + length(sub(pair[1], pair[0])));
    }
    let total = cumulative[cumulative.len() - 1];
    if !(total > 0.0) {
        return None;
    }
    let mut best: Option<(f64, f64, Point3)> = None;
    for (k, pair) in line.windows(2).enumerate() {
        let segment = sub(pair[1], pair[0]);
        let l2 = dot(segment, segment);
        let t = if l2 > 0.0 {
            (dot(sub(position, pair[0]), segment) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let point = add(pair[0], scale(segment, t));
        let distance = length(sub(position, point));
        if best.is_none_or(|(d, _, _)| distance < d) {
            best = Some((distance, cumulative[k] + t * l2.sqrt(), point));
        }
    }
    let (distance_mm, arc_mm, point) = best?;
    let window = if half_window_mm.is_finite() && half_window_mm > 0.0 {
        half_window_mm
    } else {
        total
    };
    let before = point_at(line, &cumulative, arc_mm - window);
    let after = point_at(line, &cumulative, arc_mm + window);
    let tangent = unit(sub(after, before))?;
    Some(CenterlineFrame {
        point,
        tangent,
        arc_mm,
        distance_mm,
    })
}
pub fn point_on_centerline(line: &[Point3], arc_mm: f64) -> Option<Point3> {
    if line.len() < 2 || !arc_mm.is_finite() {
        return None;
    }
    let mut cumulative = Vec::with_capacity(line.len());
    cumulative.push(0.0);
    for pair in line.windows(2) {
        let last = cumulative[cumulative.len() - 1];
        cumulative.push(last + length(sub(pair[1], pair[0])));
    }
    Some(point_at(line, &cumulative, arc_mm))
}
pub fn compression_index_percent(d_mm: f64, d_above_mm: f64, d_below_mm: f64) -> Option<f64> {
    let positive = |v: f64| v.is_finite() && v > 0.0;
    (d_mm.is_finite() && d_mm >= 0.0 && positive(d_above_mm) && positive(d_below_mm))
        .then(|| (1.0 - d_mm / ((d_above_mm + d_below_mm) / 2.0)) * 100.0)
}
pub fn compression_ratio(ap_mm: f64, transverse_mm: f64) -> Option<f64> {
    (ap_mm.is_finite() && ap_mm >= 0.0 && transverse_mm.is_finite() && transverse_mm > 0.0)
        .then(|| ap_mm / transverse_mm)
}
pub fn occupation_ratio(cord_area_mm2: f64, canal_area_mm2: f64) -> Option<f64> {
    (cord_area_mm2.is_finite()
        && cord_area_mm2 >= 0.0
        && canal_area_mm2.is_finite()
        && canal_area_mm2 > 0.0)
        .then(|| cord_area_mm2 / canal_area_mm2)
}
#[cfg(test)]
mod tests {
    use super::*;
    const RADIUS: f64 = 200.0;
    const LEVEL_ARC: f64 = 40.0;
    fn arc_point(arc: f64) -> Point3 {
        let t = arc / RADIUS;
        [0.0, RADIUS - RADIUS * t.cos(), RADIUS * t.sin()]
    }
    fn local(p: Point3) -> (f64, f64, f64) {
        let (dy, dz) = (p[1] - RADIUS, p[2]);
        let rho = (dy * dy + dz * dz).sqrt();
        let theta = dz.atan2(-dy);
        (RADIUS * theta, RADIUS - rho, p[0])
    }
    fn half_ap(arc: f64, normal: f64, narrowed: f64) -> f64 {
        normal - (normal - narrowed) * (-((arc - LEVEL_ARC) / 4.0).powi(2)).exp()
    }
    fn cord(p: Point3) -> bool {
        let (arc, ap, across) = local(p);
        let a = half_ap(arc, 3.5, 2.1);
        (0.0..=80.0).contains(&arc) && (ap / a).powi(2) + (across / 6.5).powi(2) <= 1.0
    }
    fn canal(p: Point3) -> bool {
        let (arc, ap, across) = local(p);
        let a = half_ap(arc, 7.0, 4.9);
        (0.0..=80.0).contains(&arc) && (ap / a).powi(2) + (across / 9.0).powi(2) <= 1.0
    }
    fn tangent(arc: f64) -> Point3 {
        let t = arc / RADIUS;
        [0.0, t.sin(), t.cos()]
    }
    const AP: Point3 = [0.0, 1.0, 0.0];
    #[test]
    fn the_curved_phantom_gives_its_section_and_index() {
        let options = SectionOptions {
            step_mm: 0.05,
            half_extent_mm: 20.0,
        };
        let at = |arc: f64, inside: fn(Point3) -> bool| {
            mask_section(inside, arc_point(arc), tangent(arc), AP, options).unwrap()
        };
        let level = at(LEVEL_ARC, cord);
        let expected_area = std::f64::consts::PI * 2.1 * 6.5;
        assert!(
            (level.area_mm2 - expected_area).abs() < 0.01 * expected_area,
            "{}",
            level.area_mm2
        );
        assert!((level.ap_mm - 4.2).abs() <= 0.1, "{}", level.ap_mm);
        assert!(
            (level.transverse_mm - 13.0).abs() <= 0.1,
            "{}",
            level.transverse_mm
        );
        assert!(!level.touches_border);
        assert!(length(sub(level.centroid, arc_point(LEVEL_ARC))) < 0.1);
        let above = at(LEVEL_ARC - 15.0, cord);
        let below = at(LEVEL_ARC + 15.0, cord);
        assert!((above.ap_mm - 7.0).abs() <= 0.1);
        assert!((below.ap_mm - 7.0).abs() <= 0.1);
        let mscc = compression_index_percent(level.ap_mm, above.ap_mm, below.ap_mm).unwrap();
        assert!((mscc - 40.0).abs() < 2.0, "{mscc}");
        let (c, ca, cb) = (
            at(LEVEL_ARC, canal),
            at(LEVEL_ARC - 15.0, canal),
            at(LEVEL_ARC + 15.0, canal),
        );
        let mcc = compression_index_percent(c.ap_mm, ca.ap_mm, cb.ap_mm).unwrap();
        assert!((mcc - 30.0).abs() < 2.0, "{mcc}");
        let ratio = compression_ratio(level.ap_mm, level.transverse_mm).unwrap();
        assert!((ratio - 4.2 / 13.0).abs() < 0.02, "{ratio}");
        let occupied = occupation_ratio(level.area_mm2, c.area_mm2).unwrap();
        let expected = (2.1 * 6.5) / (4.9 * 9.0);
        assert!((occupied - expected).abs() < 0.01, "{occupied}");
        let axial = mask_section(cord, arc_point(LEVEL_ARC), [0.0, 0.0, 1.0], AP, options).unwrap();
        assert!(axial.ap_mm > level.ap_mm);
    }
    #[test]
    fn a_voxel_phantom_is_measured_from_its_own_centerline() {
        let spacing = 0.5;
        let (nx, ny, nz) = (40usize, 80usize, 170usize);
        let origin = [-10.0, -12.0, -2.0];
        let center = |i: usize, j: usize, k: usize| {
            [
                origin[0] + i as f64 * spacing,
                origin[1] + j as f64 * spacing,
                origin[2] + k as f64 * spacing,
            ]
        };
        let mut voxels = vec![false; nx * ny * nz];
        let mut points = Vec::new();
        for k in 0..nz {
            for j in 0..ny {
                for i in 0..nx {
                    if cord(center(i, j, k)) {
                        voxels[(k * ny + j) * nx + i] = true;
                        points.push(center(i, j, k));
                    }
                }
            }
        }
        let inside = |p: Point3| {
            let index = |v: f64, o: f64, n: usize| {
                let i = ((v - o) / spacing).round();
                (i >= 0.0 && (i as usize) < n).then_some(i as usize)
            };
            match (
                index(p[0], origin[0], nx),
                index(p[1], origin[1], ny),
                index(p[2], origin[2], nz),
            ) {
                (Some(i), Some(j), Some(k)) => voxels[(k * ny + j) * nx + i],
                _ => false,
            }
        };
        let line = slab_centerline(points.iter().copied(), 1.0, 2).unwrap();
        assert!(line.first().unwrap()[2] < line.last().unwrap()[2]);
        let measure = |arc: f64| {
            let frame = frame_on_centerline(&line, arc_point(arc), 5.0).unwrap();
            assert!(frame.distance_mm < 0.5, "{}", frame.distance_mm);
            assert!(dot(frame.tangent, tangent(arc)) > 0.995);
            mask_section(
                inside,
                frame.point,
                frame.tangent,
                AP,
                SectionOptions::default(),
            )
            .unwrap()
        };
        let level = measure(LEVEL_ARC);
        let expected_area = std::f64::consts::PI * 2.1 * 6.5;
        assert!(
            (level.area_mm2 - expected_area).abs() < 0.10 * expected_area,
            "{}",
            level.area_mm2
        );
        assert!((level.ap_mm - 4.2).abs() <= 0.75, "{}", level.ap_mm);
        assert!((level.transverse_mm - 13.0).abs() <= 0.75);
        let (above, below) = (measure(LEVEL_ARC - 15.0), measure(LEVEL_ARC + 15.0));
        let mscc = compression_index_percent(level.ap_mm, above.ap_mm, below.ap_mm).unwrap();
        assert!((mscc - 40.0).abs() < 11.0, "{mscc}");
        let mid = point_on_centerline(&line, 0.0).unwrap();
        assert_eq!(mid, line[0]);
    }
    #[test]
    fn only_the_part_nearest_to_the_centre_is_measured() {
        let two = |p: Point3| {
            let d = |cx: f64| ((p[0] - cx).powi(2) + p[1].powi(2)).sqrt() <= 3.0;
            d(0.0) || d(10.0)
        };
        let s = mask_section(
            two,
            [0.5, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            AP,
            SectionOptions::default(),
        )
        .unwrap();
        let disc = std::f64::consts::PI * 9.0;
        assert!((s.area_mm2 - disc).abs() < 0.03 * disc, "{}", s.area_mm2);
        assert!((s.transverse_mm - 6.0).abs() <= 0.5);
        assert_eq!(s.cells.len(), s.side * s.side);
        let everything = mask_section(
            |_| true,
            [0.0; 3],
            [0.0, 0.0, 1.0],
            AP,
            SectionOptions {
                step_mm: 1.0,
                half_extent_mm: 5.0,
            },
        )
        .unwrap();
        assert!(everything.touches_border);
        assert_eq!(everything.area_mm2, 121.0);
    }
    #[test]
    fn unusable_input_is_refused() {
        let all = |_: Point3| true;
        let none = |_: Point3| false;
        let o = SectionOptions::default();
        let z = [0.0, 0.0, 1.0];
        for result in [
            mask_section(all, [0.0; 3], [0.0; 3], AP, o),
            mask_section(all, [0.0; 3], AP, AP, o),
            mask_section(none, [0.0; 3], z, AP, o),
            mask_section(all, [f64::NAN, 0.0, 0.0], z, AP, o),
            mask_section(
                all,
                [0.0; 3],
                z,
                AP,
                SectionOptions {
                    step_mm: 0.0,
                    half_extent_mm: 10.0,
                },
            ),
            mask_section(
                all,
                [0.0; 3],
                z,
                AP,
                SectionOptions {
                    step_mm: 0.01,
                    half_extent_mm: 100.0,
                },
            ),
        ] {
            assert!(result.unwrap_err().is(ERR_MASK_SECTION));
        }
        assert!(slab_centerline(std::iter::empty(), 1.0, 0).is_err());
        assert!(slab_centerline([[0.0; 3]].into_iter(), 1.0, 0).is_err());
        assert!(slab_centerline([[0.0; 3], [0.0, 0.0, 5.0]].into_iter(), 0.0, 0).is_err());
        assert!(frame_on_centerline(&[[0.0; 3]], [0.0; 3], 1.0).is_none());
        assert!(frame_on_centerline(&[[0.0; 3], [0.0; 3]], [0.0; 3], 1.0).is_none());
        assert_eq!(compression_index_percent(4.0, 0.0, 7.0), None);
        assert_eq!(compression_index_percent(f64::NAN, 7.0, 7.0), None);
        assert_eq!(compression_index_percent(7.0, 7.0, 7.0), Some(0.0));
        assert_eq!(compression_ratio(4.0, 0.0), None);
        assert_eq!(occupation_ratio(4.0, 0.0), None);
    }
}
