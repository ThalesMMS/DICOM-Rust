use super::{ChannelInfo, Recording, SECOND, Sample};
use std::ops::Range;
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub samples: usize,
    pub bytes: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            samples: 1_000_000,
            bytes: 8 << 20,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Closed,
    Group,
    Channel,
    Range,
    Projection,
    SampleLimit,
    ByteLimit,
    Format,
    Source,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bucket {
    pub start: f64,
    pub end: f64,
    pub first: Option<f64>,
    pub last: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
}
pub fn project(
    samples: &[Option<f64>],
    start: f64,
    frequency: f64,
    count: usize,
) -> Result<Vec<Bucket>, Failure> {
    if count == 0
        || frequency <= 0.
        || !frequency.is_finite()
        || !start.is_finite()
        || !(start + samples.len() as f64 / frequency).is_finite()
        || samples.iter().flatten().any(|v| !v.is_finite())
    {
        return Err(Failure::Projection);
    }
    let count = count.min(samples.len());
    let boundary = |i: usize| (i as u128 * samples.len() as u128 / count as u128) as usize;
    Ok((0..count)
        .map(|i| {
            let (lo, hi) = (boundary(i), boundary(i + 1));
            let values = &samples[lo..hi];
            let valid = values.iter().flatten().copied();
            Bucket {
                start: start + lo as f64 / frequency,
                end: start + hi as f64 / frequency,
                first: values[0],
                last: values[values.len() - 1],
                min: valid.clone().reduce(f64::min),
                max: valid.reduce(f64::max),
            }
        })
        .collect())
}
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub channel: ChannelInfo,
    pub start: f64,
    pub frequency: f64,
    pub samples: Vec<Sample>,
}
impl Segment {
    pub fn project(&self, count: usize) -> Result<Vec<Bucket>, Failure> {
        let values: Vec<_> = self
            .samples
            .iter()
            .map(|s| s.valid.then_some(s.value))
            .collect();
        project(&values, self.start, self.frequency, count)
    }
}
impl Recording {
    pub fn segment(
        &self,
        group: usize,
        channels: &[usize],
        span: Range<usize>,
        limits: Limits,
    ) -> Result<Vec<Segment>, Failure> {
        if self.closed {
            return Err(Failure::Closed);
        }
        let g = self.groups.get(group).ok_or(Failure::Group)?;
        let info = &g.info;
        if !info.supported {
            return Err(Failure::Format);
        }
        if span.is_empty() || span.end > info.sample_count as usize {
            return Err(Failure::Range);
        }
        if channels.is_empty() || channels.len() > info.channels.len() {
            return Err(Failure::Channel);
        }
        let mut indices = vec![None; info.channels.len()];
        for (i, &c) in channels.iter().enumerate() {
            if c >= indices.len() || indices[c].replace(i).is_some() {
                return Err(Failure::Channel);
            }
        }
        if span.len() > limits.samples {
            return Err(Failure::SampleLimit);
        }
        if span
            .len()
            .checked_mul(g.decoder.width)
            .and_then(|n| n.checked_mul(indices.len()))
            .is_none_or(|n| n > limits.bytes)
        {
            return Err(Failure::ByteLimit);
        }
        let mut out = Vec::with_capacity(channels.len());
        for &index in channels {
            let mut samples = Vec::new();
            samples
                .try_reserve_exact(span.len())
                .map_err(|_| Failure::SampleLimit)?;
            out.push(Segment {
                channel: info.channels[index].clone(),
                frequency: info.sampling_frequency_hz,
                start: 0.,
                samples,
            })
        }
        g.scan_samples(span.start as i64, span.end as i64, channels, |p, c| {
            if let Some(i) = indices[c] {
                out[i].samples.push(g.public_sample(c, p))
            }
        })
        .map_err(|_| Failure::Source)?;
        for series in &mut out {
            let t = series.samples.first().ok_or(Failure::Source)?.time;
            series.start = info.time_offset as f64 / SECOND as f64 + t as f64 / SECOND as f64;
        }
        Ok(out)
    }
    pub fn timed_segment(
        &self,
        group: usize,
        channels: &[usize],
        seconds: Range<f64>,
        limits: Limits,
    ) -> Result<Vec<Segment>, Failure> {
        if self.closed {
            return Err(Failure::Closed);
        }
        let g = &self.groups.get(group).ok_or(Failure::Group)?.info;
        let index = |t: f64| {
            let v = (t - g.time_offset as f64 / SECOND as f64) * g.sampling_frequency_hz;
            let index = if (v - v.round()).abs() <= f64::EPSILON * 8. * v.abs().max(1.) {
                v.round()
            } else {
                v.ceil()
            };
            if !index.is_finite() || v < 0. || index > g.sample_count as f64 {
                return Err(Failure::Range);
            }
            Ok(index as usize)
        };
        self.segment(
            group,
            channels,
            index(seconds.start)?..index(seconds.end)?,
            limits,
        )
    }
}
