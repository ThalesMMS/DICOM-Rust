use super::Error;
#[derive(Debug, Clone, PartialEq)]
pub struct UniformGrid {
    pub start: f64,
    pub dt: f64,
    pub count: usize,
    pub max_interval: f64,
    pub irregular: bool,
}
impl UniformGrid {
    pub fn of(times: &[f64]) -> Result<UniformGrid, Error> {
        if times.len() < 2 {
            return Err(Error::new("fewer than two time points"));
        }
        if times.iter().any(|t| !t.is_finite()) {
            return Err(Error::new("a time point has no finite time"));
        }
        let mut intervals: Vec<f64> = times.windows(2).map(|w| w[1] - w[0]).collect();
        if intervals.iter().any(|&d| d <= 0.0) {
            return Err(Error::new("the time points are not strictly increasing"));
        }
        let max_interval = intervals.iter().copied().fold(0.0, f64::max);
        intervals.sort_by(f64::total_cmp);
        let dt = intervals[intervals.len() / 2];
        let irregular = intervals.iter().any(|&d| (d - dt).abs() > 0.01 * dt);
        let span = times[times.len() - 1] - times[0];
        let count = (span / dt + 1e-9).floor() as usize + 1;
        Ok(UniformGrid {
            start: times[0],
            dt,
            count,
            max_interval,
            irregular,
        })
    }
    pub fn time(&self, i: usize) -> f64 {
        self.start + i as f64 * self.dt
    }
}
pub fn resample(times: &[f64], values: &[f64], grid: &UniformGrid, out: &mut Vec<f64>) {
    out.clear();
    if !grid.irregular && times.len() == grid.count {
        out.extend_from_slice(values);
        return;
    }
    let mut j = 0usize;
    for i in 0..grid.count {
        let t = grid.time(i);
        while j + 2 < times.len() && times[j + 1] < t {
            j += 1;
        }
        let (t0, t1) = (times[j], times[(j + 1).min(times.len() - 1)]);
        let (v0, v1) = (values[j], values[(j + 1).min(values.len() - 1)]);
        let v = if t1 > t0 {
            let w = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
            v0 + (v1 - v0) * w
        } else {
            v0
        };
        out.push(v);
    }
}
pub fn bolus_arrival(mean: &[f64], skip: usize, fraction: f64, rising: bool) -> Option<usize> {
    if mean.len() < skip + 3 {
        return None;
    }
    let sign = if rising { 1.0 } else { -1.0 };
    let base = (mean[skip] + mean[skip + 1]) / 2.0;
    let rise = |v: f64| sign * (v - base);
    let peak = mean[skip..]
        .iter()
        .map(|&v| rise(v))
        .fold(f64::NEG_INFINITY, f64::max);
    if !peak.is_finite() || peak <= 0.0 {
        return None;
    }
    let limit = fraction * peak;
    let arrival = (skip..mean.len()).find(|&i| rise(mean[i]) > limit)?;
    (arrival >= skip + 2).then_some(arrival)
}
pub fn baseline(values: &[f64], skip: usize, end: usize) -> f64 {
    let end = end.min(values.len());
    if end <= skip {
        return f64::NAN;
    }
    values[skip..end].iter().sum::<f64>() / (end - skip) as f64
}
pub fn ct_concentration(values: &[f64], baseline: f64, out: &mut Vec<f64>) {
    out.clear();
    out.extend(values.iter().map(|&v| v - baseline));
}
pub fn dsc_concentration(values: &[f64], baseline: f64, echo_time_s: f64, out: &mut Vec<f64>) {
    out.clear();
    let ok = baseline > 0.0 && echo_time_s > 0.0;
    out.extend(values.iter().map(|&s| {
        if ok && s > 0.0 {
            -(s / baseline).ln() / echo_time_s
        } else {
            f64::NAN
        }
    }));
}
pub fn trapezoid(values: &[f64], dt: f64) -> f64 {
    if values.len() < 2 {
        return 0.0;
    }
    let inner: f64 = values[1..values.len() - 1].iter().sum();
    dt * (inner + (values[0] + values[values.len() - 1]) / 2.0)
}
pub fn gamma_variate(t: f64, t0: f64, alpha: f64, beta: f64) -> f64 {
    if t <= t0 {
        return 0.0;
    }
    let s = t - t0;
    s.powf(alpha) * (-s / beta).exp()
}
