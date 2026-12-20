#![forbid(unsafe_code)]
use super::cpr_render::CprGeometry;
use super::error::RenderError;
use super::parallel::Cancellation;
use super::vec3::Vec3;
use super::volume::Volume;
use std::sync::Arc;
pub const CPR_ROUTE_GAP_MIN_MM: f64 = 2.0;
pub const CPR_ROUTE_CHECK_STEP_MM: f64 = 0.5;
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CprRouteGap {
    pub from_waypoint: usize,
    pub to_waypoint: usize,
    pub from_mm: f64,
    pub to_mm: f64,
    pub lumen_value: f64,
}
impl CprRouteGap {
    pub fn length_mm(&self) -> f64 {
        self.to_mm - self.from_mm
    }
}
fn outside(value: Option<f64>, level: f64) -> bool {
    match value {
        None => true,
        Some(v) if level >= 0.0 => v < level / 2.0,
        Some(v) => v > level / 2.0,
    }
}
fn supported_end(
    points: &[Vec3],
    reverse: bool,
    sample: impl Fn(Vec3) -> Option<f64>,
) -> Option<f64> {
    let at = |i| points[if reverse { points.len() - 1 - i } else { i }];
    let end = sample(at(0))?;
    let mut values = [0.; 11];
    let mut n = 0;
    let mut next = CPR_ROUTE_CHECK_STEP_MM;
    for i in 1..points.len() {
        let start = at(i - 1);
        let d = at(i).sub(start);
        let len = d.length();
        if len <= 0. {
            continue;
        }
        while next <= len {
            let Some(v) = sample(start.add(d.scale(next / len))) else {
                return Some(end);
            };
            values[n] = v;
            n += 1;
            if n == values.len() {
                values.sort_by(f64::total_cmp);
                let median = values[n / 2];
                return Some(if end.abs() < median.abs() / 2. {
                    median
                } else {
                    end
                });
            }
            next += CPR_ROUTE_CHECK_STEP_MM;
        }
        next -= len;
    }
    Some(end)
}
pub fn cpr_route_gaps(
    ctx: Option<&dyn Cancellation>,
    volume: &Arc<Volume>,
    waypoints: &[Vec3],
    route: &[Vec3],
    min_gap_mm: f64,
) -> Result<Vec<CprRouteGap>, RenderError> {
    let _lease = volume.acquire_snapshot_context(ctx)?;
    let reader = volume.acquire_reader()?;
    let sample = |p: Vec3| reader.sample_patient(p).filter(|v| v.is_finite());
    if route.len() < 2 || waypoints.len() < 2 {
        return Ok(Vec::new());
    }
    let mut marks = Vec::with_capacity(waypoints.len());
    let mut next = 0;
    for w in waypoints {
        match route[next..]
            .iter()
            .position(|p| p.sub(*w).length() <= 1e-6)
        {
            Some(at) => {
                marks.push(next + at);
                next += at + 1;
            }
            None => {
                marks = vec![0, route.len() - 1];
                break;
            }
        }
    }
    let single = marks.len() == 2 && waypoints.len() > 2;
    let mut gaps = Vec::new();
    let mut arc = 0.0;
    for (k, pair) in marks.windows(2).enumerate() {
        let (from_waypoint, to_waypoint) = if single {
            (1, waypoints.len())
        } else {
            (k + 1, k + 2)
        };
        let segment = &route[pair[0]..=pair[1]];
        let ends = [
            supported_end(segment, false, sample),
            supported_end(segment, true, sample),
        ];
        let level = match ends {
            [Some(a), Some(b)] if a >= 0.0 && b >= 0.0 => a.min(b),
            [Some(a), Some(b)] if a < 0.0 && b < 0.0 => a.max(b),
            _ => {
                for w in route[pair[0]..=pair[1]].windows(2) {
                    arc += w[1].sub(w[0]).length();
                }
                continue;
            }
        };
        let mut open: Option<f64> = None;
        let close = |open: &mut Option<f64>, at: f64, gaps: &mut Vec<CprRouteGap>| {
            if let Some(start) = open.take()
                && at - start >= min_gap_mm
            {
                gaps.push(CprRouteGap {
                    from_waypoint,
                    to_waypoint,
                    from_mm: start,
                    to_mm: at,
                    lumen_value: level,
                });
            }
        };
        for (i, w) in route[pair[0]..=pair[1]].windows(2).enumerate() {
            if i & 255 == 0
                && let Some(e) = super::parallel::ctx_err(ctx)
            {
                return Err(e);
            }
            let d = w[1].sub(w[0]);
            let length = d.length();
            let steps = (length / CPR_ROUTE_CHECK_STEP_MM).ceil().max(1.0) as usize;
            for s in 0..steps {
                let t = s as f64 / steps as f64;
                let at = arc + t * length;
                if outside(sample(w[0].add(d.scale(t))), level) {
                    open.get_or_insert(at);
                } else {
                    close(&mut open, at, &mut gaps);
                }
            }
            arc += length;
        }
        close(&mut open, arc, &mut gaps);
    }
    Ok(gaps)
}
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CprColumnScale {
    pub centre: f64,
    pub edge_min: f64,
    pub edge_max: f64,
}
impl CprColumnScale {
    pub fn distortion(&self) -> f64 {
        [self.centre, self.edge_min, self.edge_max]
            .iter()
            .map(|s| (s - 1.0).abs())
            .fold(0.0, f64::max)
    }
}
pub fn cpr_column_scale(geometry: &CprGeometry) -> Vec<CprColumnScale> {
    let spacing = geometry.column_spacing_mm;
    if geometry.plane.is_some()
        || geometry.columns.len() < 2
        || geometry.height < 1
        || !(spacing > 0.0 && spacing.is_finite())
    {
        return Vec::new();
    }
    let last = (geometry.height - 1) as f64;
    let at = |c: &super::cpr_render::CprColumn, row: f64| {
        Vec3::new(
            c.origin_lps[0] + row * c.step_v_lps[0],
            c.origin_lps[1] + row * c.step_v_lps[1],
            c.origin_lps[2] + row * c.step_v_lps[2],
        )
    };
    geometry
        .columns
        .windows(2)
        .map(|w| {
            let scale = |row: f64| at(&w[1], row).sub(at(&w[0], row)).length() / spacing;
            let (top, bottom) = (scale(0.0), scale(last));
            CprColumnScale {
                centre: scale(last / 2.0),
                edge_min: top.min(bottom),
                edge_max: top.max(bottom),
            }
        })
        .collect()
}
