use super::{DEFAULT_MAX_BYTES, DEFAULT_MAX_FRAGMENTS, Error, Kind, cine::Cine, malformed};
use crate::object::{File, Tag, Value};
use std::{borrow::Cow, ops::Range};
mod ordering;
mod validation;
pub use validation::{Conditions, Diagnostic, Outcome, Report, validate};
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Codec {
    Mpeg2,
    Avc,
    Hevc,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Framing {
    StartCodes,
    LengthPrefixed(u8),
}
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Header {
    pub width: u16,
    pub height: u16,
    pub profile: Option<u8>,
    pub level: Option<u8>,
    pub fps: Option<f64>,
    pub progressive: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub decode_index: usize,
    pub presentation_index: usize,
    pub bytes: Range<usize>,
    pub fragments: Range<usize>,
    pub sync: bool,
}
pub struct Stream<'a> {
    data: Cow<'a, [u8]>,
    codec: Codec,
    header: Header,
    framing: Framing,
    pictures: Vec<Picture>,
    closed: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sample<'a> {
    pub picture: &'a Picture,
    pub data: &'a [u8],
    pub lead_in: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    OpenGop,
    UnknownTiming,
    InvalidRange,
}
impl<'a> Stream<'a> {
    pub fn read(data: &'a [u8], codec: Codec) -> Result<Self, Error> {
        Self::index(Cow::Borrowed(data), codec, &[data.len()])
    }
    pub fn from_file(file: &'a File) -> Result<Self, Error> {
        let uid = file.transfer_syntax.uid;
        let codec = validation::codec(uid)?;
        let Some(Value::Fragments {
            offset_table,
            fragments,
        }) = file.dataset.get(Tag::PIXEL_DATA).map(|e| &e.value)
        else {
            return Err(Error::bare(Kind::PixelDataUnavailable));
        };
        if fragments.len() > DEFAULT_MAX_FRAGMENTS {
            return Err(Error::bare(Kind::TooManyFragments));
        }
        if !offset_table.is_empty()
            || fragments.is_empty()
            || (fragments.len() > 1 && !uid.ends_with(".1"))
            || fragments
                .iter()
                .any(|f| f.is_empty() || !f.len().is_multiple_of(2))
        {
            return Err(Error::bare(Kind::MalformedFragments));
        }
        let mut ends = Vec::with_capacity(fragments.len());
        let mut total = 0;
        for fragment in fragments {
            if fragment.len() > DEFAULT_MAX_BYTES as usize - total {
                return Err(Error::bare(Kind::MediaTooLarge));
            }
            total += fragment.len();
            ends.push(total);
        }
        let data = if fragments.len() == 1 {
            Cow::Borrowed(fragments[0].as_slice())
        } else {
            let mut data = Vec::new();
            data.try_reserve_exact(total)
                .map_err(|_| Error::bare(Kind::MediaTooLarge))?;
            for fragment in fragments {
                data.extend_from_slice(fragment);
            }
            Cow::Owned(data)
        };
        Self::index(data, codec, &ends)
    }
    fn index(data: Cow<'a, [u8]>, codec: Codec, ends: &[usize]) -> Result<Self, Error> {
        if data.len() > DEFAULT_MAX_BYTES as usize {
            return Err(Error::bare(Kind::MediaTooLarge));
        }
        let (framing, header, mut pictures, closed) = ordering::inspect(&data, codec)?;
        for p in &mut pictures {
            let first = ends.partition_point(|&end| end <= p.bytes.start);
            let last = ends.partition_point(|&end| end < p.bytes.end);
            if last >= ends.len() || first > last {
                return Err(malformed("invalid picture range"));
            }
            p.fragments = first..last + 1;
        }
        Ok(Self {
            data,
            codec,
            header,
            framing,
            pictures,
            closed,
        })
    }
    pub fn bytes(&self) -> &[u8] {
        &self.data
    }
    pub fn codec(&self) -> Codec {
        self.codec
    }
    pub fn header(&self) -> Header {
        self.header
    }
    pub fn framing(&self) -> Framing {
        self.framing
    }
    pub fn pictures(&self) -> &[Picture] {
        &self.pictures
    }
    pub fn closed_gop(&self) -> bool {
        self.closed
    }
    pub fn temporal_read(
        &self,
        cine: &Cine,
        window: Range<u64>,
    ) -> Result<Vec<Sample<'_>>, ReadError> {
        if !self.closed {
            return Err(ReadError::OpenGop);
        }
        if window.is_empty() {
            return Err(ReadError::InvalidRange);
        }
        let n = self.pictures.len();
        let mut starts = Vec::with_capacity(n + 1);
        if cine.increments.is_empty() {
            let ms = cine
                .interval
                .or_else(|| self.header.fps.map(|f| 1000. / f))
                .ok_or(ReadError::UnknownTiming)?;
            for i in 0..=n {
                starts.push(micros(i as f64 * ms)?);
            }
        } else {
            cine.seconds(n).ok_or(ReadError::UnknownTiming)?;
            let mut ms = 0.;
            for &delta in &cine.increments {
                ms += delta;
                starts.push(micros(ms)?);
            }
            if let Some(t) = cine.interval {
                starts.push(micros(ms + t)?);
            }
        }
        if starts.windows(2).any(|p| p[0] >= p[1]) {
            return Err(ReadError::UnknownTiming);
        }
        if window.end > *starts.last().ok_or(ReadError::UnknownTiming)? {
            return Err(if starts.len() <= n {
                ReadError::UnknownTiming
            } else {
                ReadError::InvalidRange
            });
        }
        let begin = starts
            .partition_point(|&t| t <= window.start)
            .saturating_sub(1);
        let end = starts.partition_point(|&t| t < window.end);
        let requested = begin..end;
        let selected = |p: &Picture| requested.contains(&p.presentation_index);
        let first = self
            .pictures
            .iter()
            .position(selected)
            .ok_or(ReadError::InvalidRange)?;
        let last = self
            .pictures
            .iter()
            .rposition(selected)
            .ok_or(ReadError::InvalidRange)?;
        let start = self.pictures[..=first]
            .iter()
            .rposition(|p| p.sync)
            .ok_or(ReadError::OpenGop)?;
        Ok(self.pictures[start..=last]
            .iter()
            .map(|picture| Sample {
                picture,
                data: &self.data[picture.bytes.clone()],
                lead_in: !selected(picture),
            })
            .collect())
    }
}
fn micros(ms: f64) -> Result<u64, ReadError> {
    let value = (ms * 1000.).round();
    if !(0.0..u64::MAX as f64).contains(&value) {
        return Err(ReadError::UnknownTiming);
    }
    Ok(value as u64)
}
