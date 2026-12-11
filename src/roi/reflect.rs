use super::advanced_geometry::Point2D;
use super::roimask::RasterMask;
use crate::render::vec3::Vec3;
use std::fmt;
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PixelGrid {
    pub origin: Vec3,
    pub column: Vec3,
    pub row: Vec3,
    pub columns: i64,
    pub rows: i64,
}
impl PixelGrid {
    pub fn point(&self, x: f64, y: f64) -> Vec3 {
        self.origin.add(self.column.scale(x)).add(self.row.scale(y))
    }
    pub fn normal(&self) -> Option<Vec3> {
        let n = self.column.cross(self.row);
        let length = n.length();
        (self.valid_steps() && length.is_finite() && length > 0.0).then(|| n.scale(1.0 / length))
    }
    fn valid_steps(&self) -> bool {
        self.origin.finite()
            && self.column.finite()
            && self.row.finite()
            && self.column.length() > 0.0
            && self.row.length() > 0.0
            && self.columns > 0
            && self.rows > 0
    }
    pub fn project(&self, p: Vec3) -> Option<(Point2D, f64)> {
        let n = self.normal()?;
        let d = p.sub(self.origin);
        let (cc, cr, rr) = (
            self.column.dot(self.column),
            self.column.dot(self.row),
            self.row.dot(self.row),
        );
        let det = cc * rr - cr * cr;
        if det == 0.0 || !det.is_finite() {
            return None;
        }
        let (dc, dr) = (d.dot(self.column), d.dot(self.row));
        let x = (dc * rr - dr * cr) / det;
        let y = (dr * cc - dc * cr) / det;
        (x.is_finite() && y.is_finite()).then(|| (Point2D { x, y }, d.dot(n).abs()))
    }
    pub fn contains(&self, p: Point2D) -> bool {
        p.x >= -0.5
            && p.x < self.columns as f64 - 0.5
            && p.y >= -0.5
            && p.y < self.rows as f64 - 0.5
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MirrorPlane {
    pub point: Vec3,
    pub normal: Vec3,
}
impl MirrorPlane {
    pub fn new(point: Vec3, normal: Vec3) -> Option<MirrorPlane> {
        let length = normal.length();
        if !point.finite() || !normal.finite() || !length.is_finite() || length <= 0.0 {
            return None;
        }
        Some(MirrorPlane {
            point,
            normal: normal.scale(1.0 / length),
        })
    }
    pub fn signed_distance(&self, p: Vec3) -> f64 {
        p.sub(self.point).dot(self.normal)
    }
    pub fn reflect_point(&self, p: Vec3) -> Vec3 {
        p.sub(self.normal.scale(2.0 * self.signed_distance(p)))
    }
    pub fn reflect_vector(&self, v: Vec3) -> Vec3 {
        v.sub(self.normal.scale(2.0 * v.dot(self.normal)))
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirrorRelation {
    SameImage,
    OppositeImage,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReflectError {
    InvalidGrid,
    Oblique { degrees: f64 },
    OffDestination { distance_mm: f64 },
    OutsideImage,
    Empty,
}
impl fmt::Display for ReflectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReflectError::InvalidGrid => write!(f, "roi: reflect: invalid pixel grid"),
            ReflectError::Oblique { degrees } => write!(
                f,
                "roi: reflect: image oblique to the mirror plane by {degrees:.1} degrees"
            ),
            ReflectError::OffDestination { distance_mm } => write!(
                f,
                "roi: reflect: mirror image {distance_mm:.2} mm off the destination image"
            ),
            ReflectError::OutsideImage => {
                write!(
                    f,
                    "roi: reflect: mirror image outside the destination image"
                )
            }
            ReflectError::Empty => write!(f, "roi: reflect: nothing to reflect"),
        }
    }
}
impl std::error::Error for ReflectError {}
pub fn relation(
    grid: &PixelGrid,
    plane: &MirrorPlane,
    tolerance_degrees: f64,
) -> Result<MirrorRelation, ReflectError> {
    let n = grid.normal().ok_or(ReflectError::InvalidGrid)?;
    let c = n.dot(plane.normal).abs().clamp(0.0, 1.0);
    let between = c.acos().to_degrees();
    let (to_parallel, to_perpendicular) = (between, 90.0 - between);
    if to_perpendicular <= tolerance_degrees {
        Ok(MirrorRelation::SameImage)
    } else if to_parallel <= tolerance_degrees {
        Ok(MirrorRelation::OppositeImage)
    } else {
        Err(ReflectError::Oblique {
            degrees: to_parallel.min(to_perpendicular),
        })
    }
}
pub fn reflected_center(grid: &PixelGrid, plane: &MirrorPlane) -> Vec3 {
    plane.reflect_point(grid.point(
        (grid.columns - 1) as f64 / 2.0,
        (grid.rows - 1) as f64 / 2.0,
    ))
}
pub fn reflect_points(
    points: &[Point2D],
    source: &PixelGrid,
    plane: &MirrorPlane,
    destination: &PixelGrid,
    tolerance_mm: f64,
) -> Result<Vec<Point2D>, ReflectError> {
    if points.is_empty() {
        return Err(ReflectError::Empty);
    }
    if source.normal().is_none() || destination.normal().is_none() {
        return Err(ReflectError::InvalidGrid);
    }
    let mut out = Vec::with_capacity(points.len());
    let mut worst = 0.0f64;
    let mut outside = false;
    for p in points {
        let mirrored = plane.reflect_point(source.point(p.x, p.y));
        let (q, distance) = destination
            .project(mirrored)
            .ok_or(ReflectError::InvalidGrid)?;
        worst = worst.max(distance);
        outside |= !destination.contains(q);
        out.push(q);
    }
    if worst > tolerance_mm {
        return Err(ReflectError::OffDestination { distance_mm: worst });
    }
    if outside {
        return Err(ReflectError::OutsideImage);
    }
    Ok(out)
}
pub fn reflect_mask(
    mask: &RasterMask,
    source: &PixelGrid,
    plane: &MirrorPlane,
    destination: &PixelGrid,
    tolerance_mm: f64,
) -> Result<RasterMask, ReflectError> {
    let mut bounds: Option<(i64, i64, i64, i64)> = None;
    mask.for_each_run(|y, run| {
        let b = bounds.get_or_insert((run.start, y, run.end - 1, y));
        b.0 = b.0.min(run.start);
        b.2 = b.2.max(run.end - 1);
        b.1 = b.1.min(y);
        b.3 = b.3.max(y);
    });
    let Some((x0, y0, x1, y1)) = bounds else {
        return Err(ReflectError::Empty);
    };
    let corners = [
        Point2D {
            x: x0 as f64 - 0.5,
            y: y0 as f64 - 0.5,
        },
        Point2D {
            x: x1 as f64 + 0.5,
            y: y0 as f64 - 0.5,
        },
        Point2D {
            x: x1 as f64 + 0.5,
            y: y1 as f64 + 0.5,
        },
        Point2D {
            x: x0 as f64 - 0.5,
            y: y1 as f64 + 0.5,
        },
    ];
    if source.normal().is_none() || destination.normal().is_none() {
        return Err(ReflectError::InvalidGrid);
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let mut worst = 0.0f64;
    for c in corners {
        let (q, distance) = destination
            .project(plane.reflect_point(source.point(c.x, c.y)))
            .ok_or(ReflectError::InvalidGrid)?;
        worst = worst.max(distance);
        min_x = min_x.min(q.x);
        max_x = max_x.max(q.x);
        min_y = min_y.min(q.y);
        max_y = max_y.max(q.y);
    }
    if worst > tolerance_mm {
        return Err(ReflectError::OffDestination { distance_mm: worst });
    }
    if min_x < -0.5 - 1e-6
        || min_y < -0.5 - 1e-6
        || max_x > destination.columns as f64 - 0.5 + 1e-6
        || max_y > destination.rows as f64 - 0.5 + 1e-6
    {
        return Err(ReflectError::OutsideImage);
    }
    let mut out = RasterMask::new(destination.columns, destination.rows);
    let (tx0, tx1) = (
        (min_x.floor() as i64).max(0),
        (max_x.ceil() as i64).min(destination.columns - 1),
    );
    let (ty0, ty1) = (
        (min_y.floor() as i64).max(0),
        (max_y.ceil() as i64).min(destination.rows - 1),
    );
    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            let back = plane.reflect_point(destination.point(tx as f64, ty as f64));
            let Some((s, _)) = source.project(back) else {
                continue;
            };
            let (sx, sy) = ((s.x + 0.5).floor() as i64, (s.y + 0.5).floor() as i64);
            if mask.get(sx, sy) {
                out.set(tx, ty, true);
            }
        }
    }
    if out.is_empty() {
        return Err(ReflectError::Empty);
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }
    fn axial() -> PixelGrid {
        PixelGrid {
            origin: v(-50.0, -25.0, 10.0),
            column: v(0.5, 0.0, 0.0),
            row: v(0.0, 0.5, 0.0),
            columns: 200,
            rows: 100,
        }
    }
    fn sagittal(x: f64) -> PixelGrid {
        PixelGrid {
            origin: v(x, -25.0, 40.0),
            column: v(0.0, 0.5, 0.0),
            row: v(0.0, 0.0, -0.5),
            columns: 100,
            rows: 160,
        }
    }
    fn midsagittal(x: f64) -> MirrorPlane {
        MirrorPlane::new(v(x, 0.0, 0.0), v(2.0, 0.0, 0.0)).expect("plane")
    }
    #[test]
    fn a_plane_needs_a_normal() {
        assert!(MirrorPlane::new(v(0.0, 0.0, 0.0), v(0.0, 0.0, 0.0)).is_none());
        assert!(MirrorPlane::new(v(f64::NAN, 0.0, 0.0), v(1.0, 0.0, 0.0)).is_none());
        let p = midsagittal(3.0);
        assert_eq!(p.normal, v(1.0, 0.0, 0.0));
        assert_eq!(p.reflect_point(v(5.0, 7.0, -2.0)), v(1.0, 7.0, -2.0));
        assert_eq!(p.reflect_vector(v(1.0, 2.0, 3.0)), v(-1.0, 2.0, 3.0));
        let q = v(-12.25, 4.0, 9.5);
        assert_eq!(p.reflect_point(p.reflect_point(q)), q);
    }
    #[test]
    fn axial_and_coronal_mirror_in_place_sagittal_on_the_other_side() {
        let plane = midsagittal(0.0);
        assert_eq!(
            relation(&axial(), &plane, 0.5),
            Ok(MirrorRelation::SameImage)
        );
        let coronal = PixelGrid {
            origin: v(-50.0, 3.0, 40.0),
            column: v(0.5, 0.0, 0.0),
            row: v(0.0, 0.0, -0.5),
            columns: 200,
            rows: 160,
        };
        assert_eq!(
            relation(&coronal, &plane, 0.5),
            Ok(MirrorRelation::SameImage)
        );
        assert_eq!(
            relation(&sagittal(12.0), &plane, 0.5),
            Ok(MirrorRelation::OppositeImage)
        );
    }
    #[test]
    fn an_oblique_image_is_refused_with_its_angle() {
        let a = 20f64.to_radians();
        let grid = PixelGrid {
            origin: v(10.0, -25.0, 40.0),
            column: v(0.5 * a.sin(), 0.5 * a.cos(), 0.0),
            row: v(0.0, 0.0, -0.5),
            columns: 100,
            rows: 160,
        };
        match relation(&grid, &midsagittal(0.0), 0.5) {
            Err(ReflectError::Oblique { degrees }) => assert!((degrees - 20.0).abs() < 1e-9),
            other => panic!("{other:?}"),
        }
        let tilted = PixelGrid {
            origin: v(-50.0, -25.0, 10.0),
            column: v(0.5, 0.0, 0.0),
            row: v(0.0, 0.5 * a.cos(), 0.5 * a.sin()),
            columns: 200,
            rows: 100,
        };
        assert_eq!(
            relation(&tilted, &midsagittal(0.0), 0.5),
            Ok(MirrorRelation::SameImage)
        );
    }
    #[test]
    fn a_contour_mirrors_about_a_known_axis_with_the_same_area() {
        let (grid, plane) = (axial(), midsagittal(4.0));
        let contour = [
            Point2D { x: 120.0, y: 30.0 },
            Point2D { x: 140.0, y: 30.0 },
            Point2D { x: 140.0, y: 45.0 },
            Point2D { x: 125.5, y: 52.25 },
        ];
        let out = reflect_points(&contour, &grid, &plane, &grid, 0.01).expect("mirrored");
        for (p, q) in contour.iter().zip(&out) {
            assert!((q.x - (216.0 - p.x)).abs() < 1e-9, "{q:?}");
            assert!((q.y - p.y).abs() < 1e-9);
        }
        let area = |pts: &[Point2D]| {
            let mut s = 0.0;
            for i in 0..pts.len() {
                let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                s += a.x * b.y - b.x * a.y;
            }
            s.abs() / 2.0
        };
        assert!((area(&contour) - area(&out)).abs() < 1e-9);
    }
    #[test]
    fn a_tilted_axis_mirrors_about_the_marked_line() {
        let a = 10f64.to_radians();
        let plane = MirrorPlane::new(v(0.0, 0.0, 0.0), v(a.cos(), a.sin(), 0.0)).expect("plane");
        let grid = axial();
        assert_eq!(relation(&grid, &plane, 0.5), Ok(MirrorRelation::SameImage));
        let p = Point2D { x: 150.0, y: 40.0 };
        let out = reflect_points(&[p], &grid, &plane, &grid, 0.01).expect("mirrored");
        let (a_mm, b_mm) = (grid.point(p.x, p.y), grid.point(out[0].x, out[0].y));
        assert!((plane.signed_distance(a_mm) + plane.signed_distance(b_mm)).abs() < 1e-9);
        let mid = a_mm.add(b_mm).scale(0.5);
        assert!(plane.signed_distance(mid).abs() < 1e-9);
    }
    #[test]
    fn a_sagittal_contour_goes_to_the_image_on_the_other_side() {
        let plane = midsagittal(2.0);
        let source = sagittal(12.0);
        let center = reflected_center(&source, &plane);
        assert!((center.x - -8.0).abs() < 1e-12);
        let contour = [
            Point2D { x: 10.0, y: 20.0 },
            Point2D { x: 30.0, y: 20.0 },
            Point2D { x: 30.0, y: 60.0 },
        ];
        let out = reflect_points(&contour, &source, &plane, &sagittal(-8.0), 0.25).expect("ok");
        for (p, q) in contour.iter().zip(&out) {
            assert!((p.x - q.x).abs() < 1e-9 && (p.y - q.y).abs() < 1e-9);
        }
        match reflect_points(&contour, &source, &plane, &sagittal(-6.0), 0.25) {
            Err(ReflectError::OffDestination { distance_mm }) => {
                assert!((distance_mm - 2.0).abs() < 1e-9)
            }
            other => panic!("{other:?}"),
        }
    }
    #[test]
    fn a_mirror_image_outside_the_image_is_refused() {
        let (grid, plane) = (axial(), midsagittal(-45.0));
        let contour = [Point2D { x: 150.0, y: 30.0 }, Point2D { x: 160.0, y: 40.0 }];
        assert_eq!(
            reflect_points(&contour, &grid, &plane, &grid, 0.01),
            Err(ReflectError::OutsideImage)
        );
        assert_eq!(
            reflect_points(&[], &grid, &plane, &grid, 0.01),
            Err(ReflectError::Empty)
        );
    }
    #[test]
    fn a_mask_is_resampled_with_the_same_pixel_count() {
        let (grid, plane) = (axial(), midsagittal(4.0));
        let mut mask = RasterMask::new(200, 100);
        mask.set_run(30, 120, 141);
        mask.set_run(31, 122, 139);
        mask.set_run(32, 125, 130);
        let out = reflect_mask(&mask, &grid, &plane, &grid, 0.01).expect("mirrored");
        assert_eq!(out.count(), mask.count());
        mask.for_each_pixel(|x, y| assert!(out.get(216 - x, y), "{x},{y}"));
        assert_eq!(
            reflect_mask(&RasterMask::new(200, 100), &grid, &plane, &grid, 0.01),
            Err(ReflectError::Empty)
        );
    }
    #[test]
    fn a_mask_is_resampled_on_a_finer_destination() {
        let source = axial();
        let fine = PixelGrid {
            origin: v(-50.125, -25.125, 10.0),
            column: v(0.25, 0.0, 0.0),
            row: v(0.0, 0.25, 0.0),
            columns: 400,
            rows: 200,
        };
        let mut mask = RasterMask::new(200, 100);
        for y in 20..30 {
            mask.set_run(y, 150, 160);
        }
        let out = reflect_mask(&mask, &source, &midsagittal(0.0), &fine, 0.01).expect("mirrored");
        assert_eq!(out.count(), 4 * mask.count());
    }
}
