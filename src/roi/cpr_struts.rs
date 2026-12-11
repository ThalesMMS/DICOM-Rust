#![allow(clippy::too_many_arguments, clippy::needless_range_loop)]
use std::collections::HashSet;
use std::f64::consts::PI;
pub const RAYS: usize = 180;
const BRIGHTER: f64 = 0.15;
const BRIGHTER_RING: f64 = 0.25;
const RUNNING_INTO: f64 = 0.9;
const LUMEN_MM: f64 = 1.0;
const DIP: f64 = 0.75;
const THIN: f64 = 1.0;
const RIDGE: f64 = 2.0;
const BLURRED_THIN: f64 = 1.2;
const SHALLOW_DIP: f64 = 0.82;
const STEEPER_RISE: f64 = 0.2;
const BLURRED_HALF: f64 = 2.0;
const WEAK_COVERAGE: f64 = 0.45;
const WEAK_RISE: f64 = 0.15;
const QUIET: f64 = 0.062;
const TOLERANCE: f64 = 0.3;
const COVERAGE: f64 = 0.65;
const OVAL: f64 = 1.6;
const OVAL_GAIN: f64 = 0.1;
const PARTIAL_COVERAGE: f64 = 0.3;
const OFF_CENTER: f64 = 0.2;
const BRIGHTENED_CENTERLINE: f64 = 0.25;
const AWAY_FROM_STRUTS: f64 = 0.75;
const SMALLEST_LUMEN: f64 = 0.3;
const BRIGHTER_THAN_THE_LUMEN: f64 = 0.05;
const GAP_FROM_MIDDLE: f64 = 50.0;
const INSET: f64 = 0.3;
const INSET_FROM_MIDDLE: f64 = 0.15;
const SMALLEST: f64 = 0.75;
const FURTHER_IN: f64 = 1.0;
const BRIGHTER_THAN_FURTHER_IN: f64 = 0.05;
const DIP_WITHIN: f64 = 1.0;
pub const ALONG_THE_VESSEL: usize = 3;
pub const STENT_LENGTH_MM: f64 = 8.0;
const ALONG_A_STENT: f64 = 0.5;
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrutSettings {
    pub pixel_mm: f64,
    pub max_radius_mm: f64,
    pub minimum_lumen: f64,
    pub edge: f64,
    pub upper_fraction: f64,
    pub step_mm: f64,
}
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StrutRing {
    pub beyond: Option<Vec<bool>>,
    pub seen: bool,
}
#[derive(Debug, Clone, PartialEq, Default)]
pub enum StrutVerdict {
    #[default]
    None,
    Told(Vec<bool>),
    Missed,
}
fn directions() -> &'static [(f64, f64); RAYS] {
    static DIRECTIONS: std::sync::OnceLock<[(f64, f64); RAYS]> = std::sync::OnceLock::new();
    DIRECTIONS.get_or_init(|| {
        let mut d = [(0.0, 0.0); RAYS];
        for (r, v) in d.iter_mut().enumerate() {
            let angle = r as f64 * 2.0 * PI / RAYS as f64;
            *v = (angle.cos(), angle.sin());
        }
        d
    })
}
pub fn reach(step_mm: f64) -> f64 {
    (ALONG_THE_VESSEL as f64 * step_mm).max(1.0) + 1e-6
}
pub fn verdict(
    index: usize,
    positions: &[f64],
    rings: &[Option<Vec<bool>>],
    step_mm: f64,
) -> StrutVerdict {
    let reach = reach(step_mm);
    let around = (0..positions.len())
        .filter(|&j| {
            j != index && rings[j].is_some() && (positions[j] - positions[index]).abs() <= reach
        })
        .count();
    if around < ALONG_THE_VESSEL {
        return StrutVerdict::None;
    }
    match &rings[index] {
        Some(beyond) => StrutVerdict::Told(beyond.clone()),
        None => StrutVerdict::Missed,
    }
}
pub fn holds_stent(
    sharp: &[StrutRing],
    positions: &[f64],
    blurred: &mut dyn FnMut(usize) -> Option<Vec<bool>>,
) -> bool {
    if sharp.iter().any(|s| s.beyond.is_some()) {
        return true;
    }
    let (Some(first), Some(last)) = (positions.first(), positions.last()) else {
        return false;
    };
    if last - first < STENT_LENGTH_MM - 1e-6 {
        return false;
    }
    let shows: Vec<bool> = (0..sharp.len())
        .map(|i| sharp[i].seen && blurred(i).is_some())
        .collect();
    let n = positions.len();
    let (mut end, mut count) = (0usize, 0usize);
    for start in 0..n {
        while end < n && positions[end] - positions[start] <= STENT_LENGTH_MM + 1e-6 {
            if shows[end] {
                count += 1;
            }
            end += 1;
        }
        if !(end < n || positions[end - 1] - positions[start] >= STENT_LENGTH_MM - 1e-6) {
            break;
        }
        if count as f64 >= ALONG_A_STENT * (end - start) as f64 {
            return true;
        }
        if shows[start] {
            count -= 1;
        }
    }
    false
}
pub fn candidates(
    sharp: &[StrutRing],
    stented: bool,
    blurred: &mut dyn FnMut(usize) -> Option<Vec<bool>>,
) -> Vec<Option<Vec<bool>>> {
    (0..sharp.len())
        .map(|i| match &sharp[i].beyond {
            Some(b) => Some(b.clone()),
            None if stented && sharp[i].seen => blurred(i),
            None => None,
        })
        .collect()
}
type V2 = (f64, f64);
fn sub(a: V2, b: V2) -> V2 {
    (a.0 - b.0, a.1 - b.1)
}
fn add(a: V2, b: V2) -> V2 {
    (a.0 + b.0, a.1 + b.1)
}
fn scale(a: V2, s: f64) -> V2 {
    (a.0 * s, a.1 * s)
}
fn dot(a: V2, b: V2) -> f64 {
    a.0 * b.0 + a.1 * b.1
}
fn length(a: V2) -> f64 {
    dot(a, a).sqrt()
}
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shape {
    center: V2,
    axes: V2,
    direction: V2,
}
impl Shape {
    fn circle(center: V2, radius: f64) -> Shape {
        Shape {
            center,
            axes: (radius, radius),
            direction: (1.0, 0.0),
        }
    }
    fn is_circle(&self) -> bool {
        self.axes.0 == self.axes.1
    }
    fn radius(&self) -> f64 {
        if self.is_circle() {
            self.axes.0
        } else {
            (self.axes.0 * self.axes.1).sqrt()
        }
    }
    fn shortest(&self) -> f64 {
        self.axes.0.min(self.axes.1)
    }
    fn ratio(&self) -> f64 {
        self.axes.0.max(self.axes.1) / self.axes.0.min(self.axes.1)
    }
    fn local(&self, v: V2) -> V2 {
        let d = self.direction;
        (dot(v, d), d.0 * v.1 - d.1 * v.0)
    }
    fn reach(&self, u: V2) -> f64 {
        if self.is_circle() {
            return self.axes.0;
        }
        let l = self.local(u);
        1.0 / length((l.0 / self.axes.0, l.1 / self.axes.1))
    }
    fn distance(&self, p: V2) -> f64 {
        if self.is_circle() {
            return (length(sub(p, self.center)) - self.axes.0).abs();
        }
        let d = sub(p, self.center);
        let l = length(d);
        if l > 0.0 {
            (l - self.reach(scale(d, 1.0 / l))).abs()
        } else {
            self.shortest()
        }
    }
    fn crossing(&self, d: V2) -> Option<f64> {
        if self.is_circle() {
            let along = dot(d, self.center);
            let discriminant =
                along * along - dot(self.center, self.center) + self.axes.0 * self.axes.0;
            return (discriminant > 0.0).then(|| along + discriminant.sqrt());
        }
        let ld = self.local(d);
        let lc = self.local(self.center);
        let q = (ld.0 / self.axes.0, ld.1 / self.axes.1);
        let w = (lc.0 / self.axes.0, lc.1 / self.axes.1);
        let a = dot(q, q);
        let b = dot(q, w);
        let discriminant = b * b - a * (dot(w, w) - 1.0);
        (discriminant > 0.0).then(|| (b + discriminant.sqrt()) / a)
    }
    fn holds(&self, p: V2, inset: f64) -> bool {
        if self.is_circle() {
            return length(sub(p, self.center)) <= self.axes.0 - inset;
        }
        let d = sub(p, self.center);
        let l = length(d);
        if l > 0.0 {
            l <= self.reach(scale(d, 1.0 / l)) - inset
        } else {
            self.shortest() >= inset
        }
    }
    fn moved(&self, offset: V2) -> Shape {
        Shape {
            center: add(self.center, offset),
            ..*self
        }
    }
}
fn interpolated(values: &[f64], size: usize, at: V2) -> f64 {
    let fx = at.0.clamp(0.0, (size - 1) as f64);
    let fy = at.1.clamp(0.0, (size - 1) as f64);
    let x0 = (fx as usize).min(size - 2);
    let y0 = (fy as usize).min(size - 2);
    let (ax, ay) = (fx - x0 as f64, fy - y0 as f64);
    let top = values[y0 * size + x0] * (1.0 - ax) + values[y0 * size + x0 + 1] * ax;
    let bottom = values[(y0 + 1) * size + x0] * (1.0 - ax) + values[(y0 + 1) * size + x0 + 1] * ax;
    top * (1.0 - ay) + bottom * ay
}
fn median_of(values: &mut [f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    Some(values[values.len() / 2])
}
fn median_around(values: &[f64], size: usize, pixel: usize) -> f64 {
    let (px, py) = (pixel % size, pixel / size);
    let mut around = Vec::with_capacity(25);
    for y in py.saturating_sub(2)..=(py + 2).min(size - 1) {
        for x in px.saturating_sub(2)..=(px + 2).min(size - 1) {
            around.push(values[y * size + x]);
        }
    }
    median_of(&mut around).unwrap_or(0.0)
}
pub fn center_value(values: &[f64], size: usize) -> f64 {
    median_around(values, size, (size / 2) * size + size / 2)
}
fn lumen_level(values: &[f64], size: usize, settings: &StrutSettings, center: f64) -> f64 {
    let c = (size / 2) as f64;
    let per_mm = 1.0 / settings.pixel_mm;
    let within = ((LUMEN_MM * per_mm).round() as i64)
        .min((settings.max_radius_mm * per_mm).floor() as i64)
        .max(0) as usize;
    let mut near = Vec::with_capacity(RAYS * (within + 1));
    for d in directions() {
        for k in 0..=within {
            near.push(interpolated(
                values,
                size,
                (c + k as f64 * d.0, c + k as f64 * d.1),
            ));
        }
    }
    center.max(median_of(&mut near).unwrap_or(center))
}
fn noise(values: &[f64], size: usize, settings: &StrutSettings) -> f64 {
    let c = (size / 2) as i64;
    let step = ((0.5 / settings.pixel_mm).round() as i64).max(1);
    let inner = 3.0 / settings.pixel_mm;
    let outer = 7.0f64.min(settings.max_radius_mm - 0.5) / settings.pixel_mm;
    let in_ring = |x: i64, y: i64| {
        let d = (((x - c) * (x - c) + (y - c) * (y - c)) as f64).sqrt();
        d >= inner && d <= outer
    };
    let s = size as i64;
    let mut differences = Vec::new();
    let mut y = c % step;
    while y < s - step {
        let mut x = c % step;
        while x < s - step {
            if in_ring(x, y) {
                let v = values[(y * s + x) as usize];
                if in_ring(x + step, y) {
                    differences.push((values[(y * s + x + step) as usize] - v).abs());
                }
                if in_ring(x, y + step) {
                    differences.push((values[((y + step) * s + x) as usize] - v).abs());
                }
            }
            x += step;
        }
        y += step;
    }
    median_of(&mut differences).map_or(0.0, |m| m / 0.954)
}
#[derive(Debug, Clone, Copy)]
struct Levels {
    center: f64,
    lumen: f64,
    runs_into: f64,
}
#[derive(Debug, Clone, Copy)]
struct Again {
    centerline: Levels,
    contrast: f64,
}
#[derive(Debug, Clone, Copy)]
struct Hidden {
    limit: f64,
    within: Option<i64>,
}
#[derive(Debug, Clone, Copy)]
struct Reading {
    thin: f64,
    dip: f64,
    rise: f64,
    weak: bool,
}
const SHARP: Reading = Reading {
    thin: THIN,
    dip: DIP,
    rise: BRIGHTER,
    weak: false,
};
const BLURRED: Reading = Reading {
    thin: BLURRED_THIN,
    dip: SHALLOW_DIP,
    rise: STEEPER_RISE,
    weak: true,
};
enum Outcome {
    Told(Vec<bool>),
    Around(V2, f64),
    Seen,
    None,
}
pub fn sharp_strut_ring(
    values: &[f64],
    size: usize,
    settings: &StrutSettings,
    contrast: Option<f64>,
) -> StrutRing {
    let center = center_value(values, size);
    if center < settings.minimum_lumen || center <= 0.0 {
        return StrutRing::default();
    }
    strut_ring(values, size, settings, center, contrast, SHARP)
}
pub fn blurred_strut_ring(
    values: &[f64],
    size: usize,
    settings: &StrutSettings,
    contrast: Option<f64>,
) -> Option<Vec<bool>> {
    let center = center_value(values, size);
    if center < settings.minimum_lumen || center <= 0.0 {
        return None;
    }
    let lumen = lumen_level(values, size, settings, center);
    if noise(values, size, settings) > QUIET * lumen {
        return None;
    }
    strut_ring(values, size, settings, center, contrast, BLURRED).beyond
}
fn strut_ring(
    values: &[f64],
    size: usize,
    settings: &StrutSettings,
    center: f64,
    contrast: Option<f64>,
    reading: Reading,
) -> StrutRing {
    let c = (size / 2) as f64;
    let per_mm = 1.0 / settings.pixel_mm;
    let lumen = lumen_level(values, size, settings, center);
    let levels = Levels {
        center,
        lumen,
        runs_into: lumen.max(contrast.unwrap_or(0.0)),
    };
    let hidden = Hidden {
        limit: settings.upper_fraction * center.max(contrast.unwrap_or(center)),
        within: None,
    };
    let origin = (c, c);
    let mut first = ring(
        values, size, settings, levels, origin, hidden, reading, None,
    );
    let mut seen = matches!(first, Outcome::Seen);
    let saw_nothing = matches!(first, Outcome::None);
    if (seen || saw_nothing)
        && let Some(contrast) = contrast
        && lumen > (1.0 + BRIGHTENED_CENTERLINE) * contrast
    {
        let against = Levels {
            center: contrast,
            lumen: contrast,
            runs_into: contrast,
        };
        match ring(
            values, size, settings, against, origin, hidden, reading, None,
        ) {
            Outcome::Around(center, radius) => first = Outcome::Around(center, radius),
            Outcome::Seen => seen = true,
            _ => {}
        }
    }
    match first {
        Outcome::Told(beyond) => StrutRing {
            beyond: Some(beyond),
            seen: true,
        },
        Outcome::Around(circle_center, circle_radius) => {
            let Some(contrast) = contrast else {
                return StrutRing {
                    beyond: None,
                    seen: true,
                };
            };
            let reach = circle_radius - AWAY_FROM_STRUTS * per_mm;
            let mut inside = Vec::new();
            let mut room = 0usize;
            if reach > 0.0 {
                let x0 = ((circle_center.0 - reach).floor().max(0.0)) as usize;
                let x1 = ((circle_center.0 + reach).ceil() as i64).min(size as i64 - 1);
                let y0 = ((circle_center.1 - reach).floor().max(0.0)) as usize;
                let y1 = ((circle_center.1 + reach).ceil() as i64).min(size as i64 - 1);
                if x1 >= 0 && y1 >= 0 {
                    for y in y0..=y1 as usize {
                        for x in x0..=x1 as usize {
                            if length(sub((x as f64, y as f64), circle_center)) <= reach {
                                room += 1;
                                if values[y * size + x] >= lumen / 2.0 {
                                    inside.push(values[y * size + x]);
                                }
                            }
                        }
                    }
                }
            }
            let smallest = (SMALLEST_LUMEN * per_mm * per_mm) as usize;
            let mut own = Levels {
                center: center.min(contrast),
                lumen: lumen.min(contrast),
                runs_into: levels.runs_into,
            };
            let count = inside.len();
            if count >= smallest
                && let Some(middle) = median_of(&mut inside)
            {
                own = Levels {
                    center: center.min(middle).min(contrast),
                    lumen: lumen.min(middle).min(contrast),
                    runs_into: lumen.min(middle).max(contrast),
                };
            } else if room >= smallest {
                own.runs_into = contrast;
            }
            let again = Again {
                centerline: levels,
                contrast,
            };
            let behind = Hidden {
                limit: settings.upper_fraction * center.max(contrast),
                within: Some((circle_radius - 2.0 * TOLERANCE * per_mm).floor() as i64),
            };
            match ring(
                values,
                size,
                settings,
                own,
                circle_center,
                behind,
                reading,
                Some(again),
            ) {
                Outcome::Told(beyond) => StrutRing {
                    beyond: Some(beyond),
                    seen: true,
                },
                _ => StrutRing {
                    beyond: None,
                    seen: true,
                },
            }
        }
        Outcome::Seen | Outcome::None => StrutRing { beyond: None, seen },
    }
}
fn first_index(p: &[f64], from: usize, to: usize, pred: impl Fn(f64) -> bool) -> Option<usize> {
    (from..to.min(p.len())).find(|&k| pred(p[k]))
}
fn max_in(p: &[f64], from: usize, to_inclusive: usize) -> Option<f64> {
    (from <= to_inclusive && to_inclusive < p.len()).then(|| {
        p[from..=to_inclusive]
            .iter()
            .copied()
            .fold(f64::MIN, f64::max)
    })
}
fn min_in(p: &[f64], from: usize, to_inclusive: usize) -> Option<f64> {
    (from <= to_inclusive && to_inclusive < p.len()).then(|| {
        p[from..=to_inclusive]
            .iter()
            .copied()
            .fold(f64::MAX, f64::min)
    })
}
fn ring_crests(
    p: &[f64],
    lumen: f64,
    runs_into: f64,
    thin: i64,
    ridge: i64,
    past_tissue: bool,
    reading: Reading,
) -> Vec<usize> {
    let tissue = lumen / 2.0;
    let dip = DIP * lumen;
    let rise = BRIGHTER * lumen;
    let shallow = reading.dip.max(DIP) * lumen;
    let steeper = reading.rise * lumen;
    let mut crests = Vec::new();
    let Some(end) = first_index(p, 0, p.len(), |v| v < tissue) else {
        return crests;
    };
    let mut from = 0usize;
    if let Some(start) = first_index(p, 0, end, |v| v >= (1.0 + BRIGHTER) * runs_into) {
        let mut crest = start;
        for k in start..end {
            if p[k] > p[crest] {
                crest = k;
            }
        }
        if (end - crest) as i64 <= thin {
            crests.push(crest);
        }
        from = end;
    }
    while from < p.len() {
        let Some(down) = first_index(p, from, p.len(), |v| v < shallow) else {
            break;
        };
        let mut lowest = p[down];
        let mut start = None;
        for k in down..p.len() {
            lowest = lowest.min(p[k]);
            let deep = lowest < dip;
            if p[k] >= if deep { dip } else { lumen }
                && p[k] >= lowest + if deep { rise } else { steeper }
            {
                start = Some(k);
                break;
            }
        }
        let Some(start) = start else { break };
        let Some(stop) = first_index(p, start, p.len(), |v| v < tissue) else {
            break;
        };
        let mut crest = start;
        for k in start..stop {
            if p[k] > p[crest] {
                crest = k;
            }
        }
        let above_tissue = (down..crest).rev().find(|&k| p[k] < tissue).map(|k| k + 1);
        let mut narrow = above_tissue.is_none_or(|a| (stop - a) as i64 <= ridge);
        if !narrow
            && reading.weak
            && down < crest
            && let Some(floor) = min_in(p, down, crest - 1)
        {
            let level = (p[crest] + floor) / 2.0;
            let left = (down..crest)
                .rev()
                .find(|&k| p[k] < level)
                .map_or(down, |k| k + 1);
            let right = first_index(p, crest, p.len(), |v| v < level).unwrap_or(p.len());
            narrow = level >= tissue
                && (right as f64 - left as f64) <= BLURRED_HALF / RIDGE * ridge as f64;
        }
        if (stop - crest) as i64 <= thin
            && (narrow || (past_tissue && p[crest] >= (1.0 + BRIGHTER) * runs_into))
        {
            crests.push(crest);
        }
        from = stop;
    }
    crests
}
fn circle(points: &[V2]) -> Option<(V2, f64)> {
    if points.len() < 3 {
        return None;
    }
    let mut normal = [0.0f64; 9];
    let mut right = [0.0f64; 3];
    for p in points {
        let row = [p.0, p.1, 1.0];
        for i in 0..3 {
            for j in 0..3 {
                normal[i * 3 + j] += row[i] * row[j];
            }
            right[i] -= row[i] * (p.0 * p.0 + p.1 * p.1);
        }
    }
    let m = &normal;
    let det = m[0] * (m[4] * m[8] - m[5] * m[7]) - m[1] * (m[3] * m[8] - m[5] * m[6])
        + m[2] * (m[3] * m[7] - m[4] * m[6]);
    if det.abs() <= 1e-9 {
        return None;
    }
    let s = solve(&normal, &right)?;
    let center = (-s[0] / 2.0, -s[1] / 2.0);
    let squared = dot(center, center) - s[2];
    (squared > 0.0).then(|| (center, squared.sqrt()))
}
fn ellipse(points: &[V2]) -> Option<Shape> {
    if points.len() < 6 {
        return None;
    }
    let n = points.len() as f64;
    let mean = scale(points.iter().fold((0.0, 0.0), |a, p| add(a, *p)), 1.0 / n);
    let spread = (points
        .iter()
        .map(|p| {
            let d = sub(*p, mean);
            dot(d, d)
        })
        .sum::<f64>()
        / n)
        .sqrt();
    if spread <= 1e-9 {
        return None;
    }
    let mut normal = [0.0f64; 25];
    let mut right = [0.0f64; 5];
    for p in points {
        let q = scale(sub(*p, mean), 1.0 / spread);
        let row = [q.0 * q.0 - q.1 * q.1, q.0 * q.1, q.0, q.1, 1.0];
        let value = -(q.0 * q.0 + q.1 * q.1) / 2.0;
        for i in 0..5 {
            right[i] += row[i] * value;
            for j in 0..5 {
                normal[i * 5 + j] += row[i] * row[j];
            }
        }
    }
    let s = solve(&normal, &right)?;
    let (a, b, c, d, e, f) = (0.5 + s[0], s[1], 0.5 - s[0], s[2], s[3], s[4]);
    let determinant = 4.0 * a * c - b * b;
    if determinant <= 1e-12 {
        return None;
    }
    let (x0, y0) = (
        (b * e - 2.0 * c * d) / determinant,
        (b * d - 2.0 * a * e) / determinant,
    );
    let level = -(f + (d * x0 + e * y0) / 2.0);
    let half = ((a - c) * (a - c) + b * b).sqrt() / 2.0;
    let (large, small) = ((a + c) / 2.0 + half, (a + c) / 2.0 - half);
    if level <= 0.0 || small <= 0.0 {
        return None;
    }
    let angle = b.atan2(a - c) / 2.0;
    Some(Shape {
        center: add(mean, scale((x0, y0), spread)),
        axes: (
            spread * (level / large).sqrt(),
            spread * (level / small).sqrt(),
        ),
        direction: (angle.cos(), angle.sin()),
    })
}
fn solve(matrix: &[f64], vector: &[f64]) -> Option<Vec<f64>> {
    let n = vector.len();
    let mut a = matrix.to_vec();
    let mut b = vector.to_vec();
    for k in 0..n {
        let mut pivot = k;
        for i in k + 1..n {
            if a[i * n + k].abs() > a[pivot * n + k].abs() {
                pivot = i;
            }
        }
        if a[pivot * n + k].abs() <= 1e-12 {
            return None;
        }
        if pivot != k {
            for j in 0..n {
                a.swap(k * n + j, pivot * n + j);
            }
            b.swap(k, pivot);
        }
        for i in k + 1..n {
            let factor = a[i * n + k] / a[k * n + k];
            for j in k..n {
                a[i * n + j] -= factor * a[k * n + j];
            }
            b[i] -= factor * b[k];
        }
    }
    let mut x = vec![0.0; n];
    for k in (0..n).rev() {
        let mut sum = b[k];
        for j in k + 1..n {
            sum -= a[k * n + j] * x[j];
        }
        x[k] = sum / a[k * n + k];
    }
    Some(x)
}
struct Fit {
    ring: Shape,
    crests: Vec<Option<usize>>,
    on: Vec<usize>,
}
fn ring(
    values: &[f64],
    size: usize,
    settings: &StrutSettings,
    levels: Levels,
    origin: V2,
    hidden: Hidden,
    reading: Reading,
    again: Option<Again>,
) -> Outcome {
    let directions = directions();
    let c = (size / 2) as f64;
    let per_mm = 1.0 / settings.pixel_mm;
    let centerline = sub((c, c), origin);
    let from_middle = again.is_some();
    let steps = (settings.max_radius_mm * per_mm - length(centerline)).floor() as i64;
    if steps <= 0 {
        return Outcome::None;
    }
    let steps = steps as usize;
    let (center, lumen, runs_into) = (levels.center, levels.lumen, levels.runs_into);
    let pixels = |mm: f64| (mm * per_mm).round() as i64;
    let sample = |r: usize, k: usize| {
        interpolated(values, size, add(origin, scale(directions[r], k as f64)))
    };
    let some = (PARTIAL_COVERAGE * RAYS as f64).ceil() as usize;
    let tissue = lumen / 2.0;
    let mut profiles: Vec<Vec<f64>> = Vec::with_capacity(RAYS);
    let mut options: Vec<Vec<usize>> = Vec::with_capacity(RAYS);
    let (mut missed, mut blocked) = (0usize, 0usize);
    let mut is_blocked = [false; RAYS];
    for r in 0..RAYS {
        let p: Vec<f64> = (0..=steps).map(|k| sample(r, k)).collect();
        let found = ring_crests(
            &p,
            lumen,
            runs_into,
            pixels(reading.thin),
            pixels(RIDGE),
            from_middle,
            reading,
        );
        if found.is_empty() {
            let within = match hidden.within {
                Some(w) => w,
                None => first_index(&p, 0, p.len(), |v| v < tissue).unwrap_or(steps) as i64,
            };
            let last = within.min(steps as i64);
            let hides = last >= 0 && p[0..=last as usize].iter().any(|v| *v > hidden.limit);
            if hides {
                blocked += 1;
                is_blocked[r] = true;
            } else {
                missed += 1;
                if !from_middle && missed > RAYS - some {
                    return Outcome::None;
                }
            }
        }
        profiles.push(p);
        options.push(found);
    }
    if blocked > RAYS / 2 {
        return Outcome::None;
    }
    let needed = (COVERAGE * (RAYS - blocked) as f64).ceil() as usize;
    let point = |crest: Option<usize>, r: usize| scale(directions[r], crest.unwrap_or(0) as f64);
    let tolerance = TOLERANCE * per_mm;
    let fit = |count: usize, oval: bool| -> Option<Fit> {
        let mut crests: Vec<Option<usize>> = options.iter().map(|o| o.first().copied()).collect();
        let on_ring = |ring: &Shape, crests: &[Option<usize>]| -> Vec<usize> {
            (0..RAYS)
                .filter(|&r| {
                    crests[r].is_some_and(|k| ring.distance(point(Some(k), r)) <= tolerance)
                })
                .collect()
        };
        let through = |points: &[V2]| -> Option<Shape> {
            if oval {
                ellipse(points).filter(|e| e.ratio() <= OVAL)
            } else {
                circle(points).map(|(c, r)| Shape::circle(c, r))
            }
        };
        let mut told: Vec<usize> = (0..RAYS).filter(|&r| crests[r].is_some()).collect();
        if told.len() < count {
            return None;
        }
        let all: Vec<V2> = told.iter().map(|&r| point(crests[r], r)).collect();
        let first = circle(&all).map(|(c, r)| Shape::circle(c, r))?;
        told.sort_by(|&a, &b| {
            first
                .distance(point(crests[a], a))
                .total_cmp(&first.distance(point(crests[b], b)))
        });
        let nearest: Vec<V2> = told[..count].iter().map(|&r| point(crests[r], r)).collect();
        let mut ring = through(&nearest)?;
        for _ in 0..3 {
            for r in 0..RAYS {
                if options[r].len() > 1 {
                    crests[r] = options[r].iter().copied().min_by(|&a, &b| {
                        ring.distance(point(Some(a), r))
                            .total_cmp(&ring.distance(point(Some(b), r)))
                    });
                }
            }
            let on = on_ring(&ring, &crests);
            if on.len() < count {
                return None;
            }
            let points: Vec<V2> = on.iter().map(|&r| point(crests[r], r)).collect();
            ring = through(&points)?;
        }
        let on = on_ring(&ring, &crests);
        (on.len() >= count).then_some(Fit { ring, crests, on })
    };
    let around = |ring: Option<Shape>, off_center: bool| -> Outcome {
        let Some(ring) = ring.filter(|_| !from_middle) else {
            return Outcome::None;
        };
        if !(ring.shortest() >= SMALLEST * per_mm
            && ring.holds((0.0, 0.0), INSET_FROM_MIDDLE * per_mm)
            && (!off_center || length(ring.center) >= OFF_CENTER * per_mm))
        {
            return Outcome::Seen;
        }
        Outcome::Around(add(origin, ring.center), ring.radius())
    };
    let enough = missed as i64 <= RAYS as i64 - blocked as i64 - needed as i64;
    let mut chosen = if enough { fit(needed, false) } else { None };
    if enough
        && let Some(oval) = fit(needed, true)
        && chosen
            .as_ref()
            .is_none_or(|c| oval.on.len() >= c.on.len() + (OVAL_GAIN * RAYS as f64) as usize)
    {
        chosen = Some(oval);
    }
    if chosen.is_none()
        && reading.weak
        && let Some(partial) = fit(
            (WEAK_COVERAGE * (RAYS - blocked) as f64).ceil() as usize,
            false,
        )
    {
        let shown: HashSet<usize> = partial.on.iter().copied().collect();
        let w = tolerance.round() as i64;
        let before = pixels(FURTHER_IN);
        let weak = (0..RAYS)
            .filter(|&r| {
                if shown.contains(&r) || is_blocked[r] {
                    return false;
                }
                let Some(x) = partial.ring.crossing(directions[r]) else {
                    return false;
                };
                let at = x.round() as i64;
                if at - before < 0 || at + w > steps as i64 {
                    return false;
                }
                let (Some(top), Some(low)) = (
                    max_in(&profiles[r], (at - w).max(0) as usize, (at + w) as usize),
                    min_in(&profiles[r], (at - before) as usize, at as usize),
                ) else {
                    return false;
                };
                top - low >= WEAK_RISE * lumen
            })
            .count();
        if partial.on.len() + weak >= needed {
            chosen = Some(partial);
        }
    }
    let Some(Fit {
        ring: shape,
        crests,
        on,
    }) = chosen
    else {
        return around(fit(some, false).map(|f| f.ring), true);
    };
    let is_on: HashSet<usize> = on.iter().copied().collect();
    if from_middle || !shape.is_circle() {
        let (mut longest, mut run) = (0usize, 0usize);
        for k in 0..2 * RAYS {
            if is_on.contains(&(k % RAYS)) || is_blocked[k % RAYS] {
                run = 0;
            } else {
                run += 1;
                longest = longest.max(run.min(RAYS));
            }
        }
        if longest as f64 > GAP_FROM_MIDDLE / 360.0 * RAYS as f64 {
            return Outcome::None;
        }
    }
    let inset = if from_middle {
        INSET_FROM_MIDDLE
    } else {
        INSET
    };
    if !(shape.holds(centerline, inset * per_mm) && shape.shortest() >= SMALLEST * per_mm) {
        return around(Some(shape), true);
    }
    let window = tolerance.round() as i64;
    let further_in = pixels(FURTHER_IN);
    let brighter_than_further_in = |held: &dyn Fn(usize) -> bool| -> Option<f64> {
        let others: Vec<V2> = on
            .iter()
            .filter(|&&r| !held(r))
            .map(|&r| point(crests[r], r))
            .collect();
        let fitted = if shape.is_circle() {
            circle(&others).map(|(c, r)| Shape::circle(c, r))
        } else {
            ellipse(&others)
        }?;
        let mut differences = Vec::new();
        for r in 0..RAYS {
            if !held(r) || is_blocked[r] {
                continue;
            }
            let Some(x) = fitted.crossing(directions[r]) else {
                continue;
            };
            let at = x.round() as i64;
            let w = window.min(at / 4).max(1);
            let inside = (at - further_in).max(w);
            if !(at + w <= steps as i64 && inside + w < at - w) {
                continue;
            }
            let (Some(on_circle), Some(further)) = (
                max_in(&profiles[r], (at - w) as usize, (at + w) as usize),
                max_in(&profiles[r], (inside - w) as usize, (inside + w) as usize),
            ) else {
                continue;
            };
            differences.push((on_circle - further) / lumen);
        }
        let open = (0..RAYS).filter(|&r| held(r) && !is_blocked[r]).count();
        if differences.len() < (open / 2).max(RAYS / 8) {
            return None;
        }
        median_of(&mut differences)
    };
    if from_middle || !shape.is_circle() || reading.weak {
        let quarters: Vec<f64> = (0..4)
            .filter_map(|q| brighter_than_further_in(&move |r: usize| r * 4 / RAYS == q))
            .collect();
        let least = quarters.iter().copied().fold(f64::INFINITY, f64::min);
        if !(quarters.len() >= 2 && least >= BRIGHTER_THAN_FURTHER_IN) {
            return if from_middle {
                Outcome::None
            } else {
                around(Some(shape), false)
            };
        }
    } else {
        let one = brighter_than_further_in(&|r: usize| r >= RAYS / 2);
        let other = brighter_than_further_in(&|r: usize| r < RAYS / 2);
        match (one, other) {
            (Some(a), Some(b)) if a.min(b) >= BRIGHTER_THAN_FURTHER_IN => {}
            _ => return around(Some(shape), false),
        }
    }
    let dip_level = DIP * lumen;
    let mut run_into: Vec<f64> = on
        .iter()
        .filter_map(|&r| {
            let p = &profiles[r];
            let k = crests[r]?;
            if Some(k) != options[r].first().copied() {
                return None;
            }
            let reached = if from_middle {
                0
            } else {
                first_index(p, 0, k + 1, |v| v >= dip_level)?
            };
            (!p[reached..=k].iter().any(|v| *v < dip_level)).then_some(p[k])
        })
        .collect();
    let middle = (origin.1.round() as usize) * size + origin.0.round() as usize;
    let patent = run_into.len() as f64 > RUNNING_INTO * on.len() as f64
        && (!from_middle || median_around(values, size, middle) >= dip_level);
    if patent {
        let median = median_of(&mut run_into).unwrap_or(0.0);
        let against = runs_into.max(again.map_or(0.0, |a| a.centerline.runs_into));
        if median < (1.0 + BRIGHTER_RING) * against {
            return Outcome::None;
        }
    }
    if let Some(again) = again {
        let mut tops: Vec<f64> = on
            .iter()
            .filter_map(|&r| crests[r].map(|k| profiles[r][k]))
            .collect();
        let top = median_of(&mut tops).unwrap_or(0.0);
        if top < (1.0 + BRIGHTER_THAN_THE_LUMEN) * lumen.max(again.contrast) {
            return Outcome::None;
        }
    }
    let mut cut_profiles = profiles;
    let mut cut_crests: Vec<Option<usize>> = (0..RAYS)
        .map(|r| if is_on.contains(&r) { crests[r] } else { None })
        .collect();
    let mut cut_ring = shape;
    if from_middle {
        cut_ring = shape.moved(scale(centerline, -1.0));
        let cut_steps = (settings.max_radius_mm * per_mm).floor().max(0.0) as usize;
        cut_profiles = (0..RAYS)
            .map(|r| {
                (0..=cut_steps)
                    .map(|k| {
                        interpolated(values, size, add((c, c), scale(directions[r], k as f64)))
                    })
                    .collect()
            })
            .collect();
        cut_crests = (0..RAYS)
            .map(|r| {
                ring_crests(
                    &cut_profiles[r],
                    lumen,
                    runs_into,
                    pixels(reading.thin),
                    pixels(RIDGE),
                    false,
                    reading,
                )
                .into_iter()
                .filter(|&k| cut_ring.distance(point(Some(k), r)) <= tolerance)
                .min_by(|&a, &b| {
                    cut_ring
                        .distance(point(Some(a), r))
                        .total_cmp(&cut_ring.distance(point(Some(b), r)))
                })
            })
            .collect();
    }
    let center_level = again.map_or(center, |a| a.centerline.center);
    match cut(
        size,
        settings,
        &cut_ring,
        &cut_crests,
        &cut_profiles,
        center_level,
        patent,
    ) {
        Some(beyond) => Outcome::Told(beyond),
        None => Outcome::None,
    }
}
fn cut(
    size: usize,
    settings: &StrutSettings,
    ring: &Shape,
    crests: &[Option<usize>],
    profiles: &[Vec<f64>],
    center: f64,
    patent: bool,
) -> Option<Vec<bool>> {
    let directions = directions();
    let c = (size / 2) as f64;
    let origin = (c, c);
    let steps = profiles[0].len() - 1;
    let smoothed = |cut: &[f64]| -> Vec<f64> {
        (0..RAYS)
            .map(|r| {
                let mut five: Vec<f64> = (0..5).map(|o| cut[(r + RAYS + o - 2) % RAYS]).collect();
                five.sort_by(f64::total_cmp);
                five[2]
            })
            .collect()
    };
    let raw: Vec<f64> = (0..RAYS)
        .map(|r| {
            crests[r]
                .map(|k| k as f64)
                .or_else(|| ring.crossing(directions[r]))
                .unwrap_or(steps as f64)
                + if patent { 0.5 } else { 0.0 }
        })
        .collect();
    let mut cut = smoothed(&raw);
    let dip = DIP * center;
    let rise = BRIGHTER * center;
    let lower_fraction = if center > 0.0 {
        settings.edge / center
    } else {
        0.5
    };
    let dip_within = (DIP_WITHIN / settings.pixel_mm).round() as i64;
    for r in 0..RAYS {
        let p = &profiles[r];
        let from = (cut[r].floor() as i64).min(steps as i64);
        let lower = (from - dip_within).max(0);
        let upper = from.max(0);
        if lower >= upper {
            continue;
        }
        let mut k = (lower..upper)
            .min_by(|&a, &b| p[a as usize].total_cmp(&p[b as usize]))
            .unwrap_or(lower);
        if p[k as usize].is_nan() || p[k as usize] >= dip {
            continue;
        }
        let Some(after) = max_in(p, k as usize, from as usize) else {
            continue;
        };
        if after - p[k as usize] < rise {
            continue;
        }
        let edge = p[k as usize] + lower_fraction * (center - p[k as usize]);
        while k > lower && p[k as usize - 1] < edge {
            k -= 1;
        }
        cut[r] = k as f64;
    }
    let cut = smoothed(&cut);
    let mut beyond = vec![true; size * size];
    let step = 2.0 * PI / RAYS as f64;
    let farthest = cut.iter().copied().fold(0.0, f64::max) + 1.0;
    let x0 = (origin.0 - farthest).floor().max(0.0) as usize;
    let x1 = ((origin.0 + farthest).ceil() as usize).min(size - 1);
    let y0 = (origin.1 - farthest).floor().max(0.0) as usize;
    let y1 = ((origin.1 + farthest).ceil() as usize).min(size - 1);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let d = sub((x as f64, y as f64), origin);
            let mut angle = d.1.atan2(d.0);
            if angle < 0.0 {
                angle += 2.0 * PI;
            }
            let f = angle / step;
            let r = (f as usize) % RAYS;
            let w = f - f.trunc();
            beyond[y * size + x] = length(d) >= cut[r] * (1.0 - w) + cut[(r + 1) % RAYS] * w;
        }
    }
    let centre = (size / 2) * size + size / 2;
    (!beyond[centre]).then_some(beyond)
}
#[cfg(test)]
mod tests {
    use super::*;
    const PIXEL: f64 = 0.1;
    fn settings() -> StrutSettings {
        StrutSettings {
            pixel_mm: PIXEL,
            max_radius_mm: 8.0,
            minimum_lumen: 150.0,
            edge: 200.0,
            upper_fraction: 1.6,
            step_mm: 0.5,
        }
    }
    fn section(
        blur: f64,
        sd: f64,
        seed: u64,
        anatomy: &dyn Fn(f64, f64) -> f64,
    ) -> (Vec<f64>, usize) {
        let side = 161usize;
        let c = 80i64;
        let mut sharp = vec![0.0; side * side];
        for y in 0..side {
            for x in 0..side {
                sharp[y * side + x] =
                    anatomy((x as i64 - c) as f64 * PIXEL, (y as i64 - c) as f64 * PIXEL);
            }
        }
        let reach = (3.0 * blur / PIXEL).ceil() as i64;
        let kernel: Vec<f64> = (-reach..=reach)
            .map(|k| (-(k as f64 * PIXEL).powi(2) / (2.0 * blur * blur)).exp())
            .collect();
        let total: f64 = kernel.iter().sum();
        let pass = |input: &[f64], dx: i64, dy: i64| -> Vec<f64> {
            let mut output = input.to_vec();
            for y in 0..side as i64 {
                for x in 0..side as i64 {
                    let mut sum = 0.0;
                    for (k, w) in kernel.iter().enumerate() {
                        let o = k as i64 - reach;
                        let xx = (x + o * dx).clamp(0, side as i64 - 1);
                        let yy = (y + o * dy).clamp(0, side as i64 - 1);
                        sum += w * input[yy as usize * side + xx as usize];
                    }
                    output[y as usize * side + x as usize] = sum / total;
                }
            }
            output
        };
        let mut values = pass(&pass(&sharp, 1, 0), 0, 1);
        if sd > 0.0 {
            let mut state = seed;
            let mut gaussian = || {
                let mut sum = 0.0;
                for _ in 0..12 {
                    state = state
                        .wrapping_mul(6_364_136_223_846_793_005)
                        .wrapping_add(1_442_695_040_888_963_407);
                    sum += (state >> 11) as f64 / (1u64 << 53) as f64;
                }
                sum - 6.0
            };
            let n = (side as f64 * PIXEL / 0.4).ceil() as usize + 2;
            let grid: Vec<f64> = (0..n * n).map(|_| gaussian() * sd).collect();
            for y in 0..side {
                for x in 0..side {
                    let (gx, gy) = (x as f64 * PIXEL / 0.4, y as f64 * PIXEL / 0.4);
                    let (x0, y0) = (gx as usize, gy as usize);
                    let (fx, fy) = (gx - x0 as f64, gy - y0 as f64);
                    let top = grid[y0 * n + x0] * (1.0 - fx) + grid[y0 * n + x0 + 1] * fx;
                    let bottom =
                        grid[(y0 + 1) * n + x0] * (1.0 - fx) + grid[(y0 + 1) * n + x0 + 1] * fx;
                    values[y * side + x] += top * (1.0 - fy) + bottom * fy;
                }
            }
        }
        (values, side)
    }
    #[test]
    fn the_ellipse_through_points_of_an_ellipse_is_that_ellipse() {
        let (center, axes, turn) = ((3.0, -2.0), (26.0, 18.0), 0.4f64);
        let points: Vec<V2> = (0..24)
            .map(|k| {
                let t = k as f64 * 2.0 * PI / 24.0 + 0.1;
                let (x, y) = (axes.0 * t.cos(), axes.1 * t.sin());
                add(
                    center,
                    (
                        x * turn.cos() - y * turn.sin(),
                        x * turn.sin() + y * turn.cos(),
                    ),
                )
            })
            .collect();
        let shape = ellipse(&points).unwrap_or_else(|| panic!("no ellipse"));
        assert!(length(sub(shape.center, center)) < 1e-6);
        assert!((shape.axes.0.max(shape.axes.1) - 26.0).abs() < 1e-6);
        assert!((shape.shortest() - 18.0).abs() < 1e-6);
        assert!((shape.ratio() - 26.0 / 18.0).abs() < 1e-6 && !shape.is_circle());
        for p in &points {
            assert!(shape.distance(*p) < 1e-6);
        }
        let along = (turn.cos(), turn.sin());
        assert!((shape.reach(along) - 26.0).abs() < 1e-6);
        let l = 1.0f64.hypot(0.5);
        let direction = (1.0 / l, 0.5 / l);
        let crossing = shape
            .crossing(direction)
            .unwrap_or_else(|| panic!("no crossing"));
        assert!(shape.distance(scale(direction, crossing)) < 1e-6);
        assert!(shape.holds((0.0, 0.0), 3.0));
        assert!(!shape.holds(add(center, scale(along, 25.0)), 3.0));
        let line: Vec<V2> = (0..6).map(|k| (k as f64, 2.0 * k as f64)).collect();
        assert!(ellipse(&line).is_none());
        let round: Vec<V2> = (0..12)
            .map(|k| {
                let t = k as f64 * PI / 6.0;
                (1.0 + 5.0 * t.cos(), -2.0 + 5.0 * t.sin())
            })
            .collect();
        let (c, r) = circle(&round).unwrap_or_else(|| panic!("no circle"));
        assert!(length(sub(c, (1.0, -2.0))) < 1e-9 && (r - 5.0).abs() < 1e-9);
        assert!(circle(&round[..2]).is_none());
    }
    #[test]
    fn calcium_over_an_arc_of_the_wall_is_no_ring_of_struts() {
        for arc in [90.0f64, 180.0] {
            for r in [0.6, 1.0, 2.0, 3.0] {
                for (calcium, thickness) in [
                    (600.0, 1.2),
                    (1000.0, 0.3),
                    (1000.0, 0.6),
                    (1500.0, 0.15),
                    (1500.0, 0.3),
                ] {
                    for blur in [0.35, 0.45] {
                        for sd in [0.0, 25.0] {
                            let (values, side) = section(blur, sd, 4242, &|x, y| {
                                let rho = x.hypot(y);
                                if rho <= r {
                                    400.0
                                } else if rho <= r + thickness
                                    && y.atan2(x).abs() <= arc / 2.0 * PI / 180.0
                                {
                                    calcium
                                } else {
                                    50.0
                                }
                            });
                            let ring = sharp_strut_ring(&values, side, &settings(), None);
                            assert!(
                                ring.beyond.is_none(),
                                "r {r}, {calcium}, {thickness} mm, {arc} degrees, blur {blur}, sd {sd}"
                            );
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn a_ring_is_taken_where_three_sections_around_show_one() {
        let ring = Some(vec![true; 4]);
        let positions = [0.0, 0.5, 1.0, 1.5, 2.0, 2.5];
        let rings = vec![None, ring.clone(), ring.clone(), None, ring.clone(), None];
        assert_eq!(reach(0.5), 1.5 + 1e-6);
        assert_eq!(verdict(3, &positions, &rings, 0.5), StrutVerdict::Missed);
        assert_eq!(verdict(2, &positions, &rings, 0.5), StrutVerdict::None);
        let all = vec![ring.clone(); 6];
        assert_eq!(
            verdict(0, &positions, &all, 0.5),
            StrutVerdict::Told(vec![true; 4])
        );
        let seen = StrutRing {
            beyond: None,
            seen: true,
        };
        let short = vec![seen.clone(); 6];
        assert!(!holds_stent(&short, &positions, &mut |_| Some(vec![])));
        let long: Vec<f64> = (0..=20).map(|i| i as f64 * 0.5).collect();
        let seen_long = vec![seen; 21];
        assert!(holds_stent(&seen_long, &long, &mut |i| (i % 2 == 0).then(Vec::new)));
        assert!(!holds_stent(&seen_long, &long, &mut |i| (i % 3 == 0).then(Vec::new)));
        let told = candidates(&seen_long, true, &mut |i| (i == 4).then(|| vec![false]));
        assert_eq!(told.iter().filter(|c| c.is_some()).count(), 1);
    }
}
