use crate::{
    derivedio as de,
    object::{DataSet, Element, ElementHeader, File, Object, Tag, Value, Vr, transfer},
};
use std::ops::Range;
const SCALAR: Tag = Tag::new(24, 0x1063);
const VECTOR: Tag = Tag::new(24, 0x1065);
const POINTER: Tag = Tag::new(40, 9);
const CHANNELS: Tag = Tag::new(58, 0x300);
const SEQUENCING: Tag = Tag::new(24, 0x1244);
const FRAMES: Tag = Tag::new(40, 8);
const START: Tag = Tag::new(8, 0x2142);
const STOP: Tag = Tag::new(8, 0x2143);
const DISPLAY: Tag = Tag::new(8, 0x2144);
const RATE: Tag = Tag::new(24, 0x40);
const ACTUAL: Tag = Tag::new(24, 0x1242);
const DELAY: Tag = Tag::new(24, 0x1066);
const TRIGGER: Tag = Tag::new(24, 0x1067);
const EFFECTIVE: Tag = Tag::new(24, 0x72);
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidTiming,
    UnknownTiming,
    InvalidFrame,
    Syntax,
    Payload,
    Header,
}
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Audio {
    pub id: i64,
    pub mode: String,
    pub source: DataSet,
}
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cine {
    pub interval: Option<f64>,
    pub increments: Vec<f64>,
    pub start_trim: Option<i64>,
    pub stop_trim: Option<i64>,
    pub display_rate: Option<i64>,
    pub cine_rate: Option<i64>,
    pub actual: Option<i64>,
    pub delay: Option<f64>,
    pub trigger: Option<f64>,
    pub effective: Option<f64>,
    pub playback: Option<i64>,
    pub audio: Vec<Audio>,
}
impl Cine {
    pub fn read(ds: &Object) -> Self {
        let int = |t| ds.get_int(t).ok();
        let float = |t| ds.get_float(t).ok();
        Self {
            interval: float(SCALAR),
            increments: ds.get_floats(VECTOR).unwrap_or_default(),
            start_trim: int(START),
            stop_trim: int(STOP),
            display_rate: int(DISPLAY),
            cine_rate: int(RATE),
            actual: int(ACTUAL),
            delay: float(DELAY),
            trigger: float(TRIGGER),
            effective: float(EFFECTIVE),
            playback: int(SEQUENCING),
            audio: ds
                .get_sequence(CHANNELS)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|c| {
                    Some(Audio {
                        id: c.get_int(Tag::new(58, 0x301)).ok()?,
                        mode: c.get_string(Tag::new(58, 0x302))?,
                        source: de::data_set(
                            c.get_sequence(Tag::new(58, 0x208))?
                                .first()?
                                .elements()
                                .to_vec(),
                        ),
                    })
                })
                .collect(),
        }
    }
    fn validate(&self, frames: usize) -> Result<(), Error> {
        if frames == 0
            || frames > i32::MAX as usize
            || self
                .interval
                .is_some_and(|v| !v.is_finite() || v < 0. || (frames > 1 && v == 0.))
            || (!self.increments.is_empty()
                && (self.increments.len() != frames
                    || self.increments[0] != 0.
                    || self.increments[1..]
                        .iter()
                        .any(|v| !v.is_finite() || *v <= 0.)))
        {
            return Err(Error::InvalidTiming);
        }
        Ok(())
    }
    pub fn apply(&self, ds: &mut Object, frames: usize) -> Result<(), Error> {
        self.validate(frames)?;
        let mut attrs = vec![];
        for (tag, value) in [
            (START, self.start_trim),
            (STOP, self.stop_trim),
            (DISPLAY, self.display_rate),
            (RATE, self.cine_rate),
            (ACTUAL, self.actual),
        ] {
            if let Some(v) = value {
                i32::try_from(v).map_err(|_| Error::InvalidTiming)?;
                attrs.push(de::is(tag, &[v]));
            }
        }
        for (tag, value) in [
            (SCALAR, self.interval),
            (DELAY, self.delay),
            (TRIGGER, self.trigger),
            (EFFECTIVE, self.effective),
        ] {
            if let Some(v) = value {
                if !v.is_finite() {
                    return Err(Error::InvalidTiming);
                }
                attrs.push(de::ds(tag, &[v]));
            }
        }
        if !self.increments.is_empty() {
            attrs.push(de::ds(VECTOR, &self.increments));
        }
        if let Some(v) = self.playback {
            attrs.push(de::us(
                SEQUENCING,
                &[u16::try_from(v).map_err(|_| Error::InvalidTiming)?],
            ));
        }
        if !self.audio.is_empty() {
            let mut channels = vec![];
            for c in &self.audio {
                u16::try_from(c.id).map_err(|_| Error::InvalidTiming)?;
                channels.push(de::data_set(vec![
                    de::is(Tag::new(58, 0x301), &[c.id]),
                    de::cs(Tag::new(58, 0x302), &c.mode),
                    de::seq(Tag::new(58, 0x208), vec![c.source.clone()]),
                ]));
            }
            attrs.push(de::seq(CHANNELS, channels));
        }
        if self.interval.is_some() || !self.increments.is_empty() {
            let target = if self.increments.is_empty() {
                SCALAR
            } else {
                VECTOR
            };
            attrs.push(de::raw(
                POINTER,
                Vr::AT,
                de::uint16_bytes(&[target.group, target.element]),
            ));
            ds.remove(SCALAR);
            ds.remove(VECTOR);
        }
        for attr in attrs {
            ds.put(attr)
        }
        Ok(())
    }
    pub fn fps(&self) -> Option<f64> {
        self.display_rate
            .filter(|r| *r > 0)
            .or(self.cine_rate.filter(|r| *r > 0))
            .map(|r| r as f64)
            .or_else(|| {
                self.interval
                    .filter(|v| *v > 0. && v.is_finite())
                    .map(|v| 1000. / v)
            })
    }
    pub fn seconds(&self, frames: usize) -> Option<f64> {
        self.validate(frames).ok()?;
        if !self.increments.is_empty() {
            Some(self.increments.iter().sum::<f64>() / 1000.)
        } else if let Some(t) = self.interval {
            Some(t * frames as f64 / 1000.)
        } else {
            Some(frames as f64 / self.fps()?)
        }
    }
    pub fn time_range(&self, frames: usize, range: Range<usize>) -> Result<Range<u64>, Error> {
        self.validate(frames)?;
        if range.is_empty() || range.end > frames {
            return Err(Error::InvalidFrame);
        }
        let at = |i: usize| {
            let ms = if self.increments.is_empty() {
                i as f64 * self.interval.ok_or(Error::UnknownTiming)?
            } else {
                self.increments[..=i.min(frames - 1)].iter().sum::<f64>()
                    + if i == frames {
                        self.interval.ok_or(Error::UnknownTiming)?
                    } else {
                        0.
                    }
            };
            let us = (ms * 1000.).round();
            if !us.is_finite() || us >= u64::MAX as f64 {
                return Err(Error::InvalidTiming);
            }
            Ok(us as u64)
        };
        Ok(at(range.start)?..at(range.end)?)
    }
}
pub fn encapsulate(
    mut header: Object,
    syntax: &str,
    frames: usize,
    mut fragments: Vec<Vec<u8>>,
    cine: &Cine,
) -> Result<File, Error> {
    if !crate::transfer::is_video_transfer_syntax(syntax) {
        return Err(Error::Syntax);
    }
    let transfer = transfer::lookup(syntax).ok_or(Error::Syntax)?;
    if fragments.is_empty()
        || fragments.len() > super::DEFAULT_MAX_FRAGMENTS
        || (fragments.len() > 1 && !syntax.ends_with(".1"))
        || fragments
            .iter()
            .enumerate()
            .any(|(i, f)| f.is_empty() || (i + 1 < fragments.len() && !f.len().is_multiple_of(2)))
        || fragments
            .iter()
            .try_fold(0usize, |sum, f| sum.checked_add(f.len()))
            .is_none_or(|n| n > super::DEFAULT_MAX_BYTES as usize)
    {
        return Err(Error::Payload);
    }
    if let Some(last) = fragments.last_mut()
        && !last.len().is_multiple_of(2)
    {
        last.push(0)
    }
    let sop = header.get_uid(Tag::new(8, 22)).ok_or(Error::Header)?;
    let instance = header.get_uid(Tag::new(8, 24)).ok_or(Error::Header)?;
    cine.apply(&mut header, frames)?;
    Cine::read(&header).validate(frames)?;
    header.put(de::is(FRAMES, &[frames as i64]));
    for t in [1, 2, 3] {
        header.remove(Tag::new(0x7fe0, t));
    }
    header.put(Element {
        header: ElementHeader {
            tag: Tag::PIXEL_DATA,
            vr: Vr::OB,
            length: u32::MAX,
            length_set: true,
        },
        value: Value::Fragments {
            offset_table: vec![],
            fragments,
        },
    });
    let mut file = de::file(&sop, &instance, Some(header)).map_err(|_| Error::Header)?;
    file.transfer_syntax = transfer;
    file.rebuild_file_meta().map_err(|_| Error::Header)?;
    Ok(file)
}
pub struct Payload {
    syntax: &'static str,
    stream: Vec<u8>,
    offsets: Vec<Range<usize>>,
}
impl Payload {
    pub fn read(file: &File, indexed: bool, limit: usize) -> Result<Self, Error> {
        let syntax = file.transfer_syntax.uid;
        if !crate::transfer::is_video_transfer_syntax(syntax) {
            return Err(Error::Syntax);
        }
        let Some(Value::Fragments {
            fragments,
            offset_table,
        }) = file.dataset.get(Tag::PIXEL_DATA).map(|e| &e.value)
        else {
            return Err(Error::Payload);
        };
        if !offset_table.is_empty()
            || fragments.is_empty()
            || fragments.len() > super::DEFAULT_MAX_FRAGMENTS
            || (fragments.len() > 1 && !syntax.ends_with(".1"))
        {
            return Err(Error::Payload);
        }
        let mut total = 0usize;
        let mut offsets = Vec::new();
        for f in fragments {
            if f.is_empty() || !f.len().is_multiple_of(2) {
                return Err(Error::Payload);
            }
            let end = total
                .checked_add(f.len())
                .filter(|&n| n <= limit.min(super::DEFAULT_MAX_BYTES as usize))
                .ok_or(Error::Payload)?;
            if indexed {
                offsets.push(total..end)
            }
            total = end;
        }
        let mut stream = Vec::new();
        stream
            .try_reserve_exact(total)
            .map_err(|_| Error::Payload)?;
        for f in fragments {
            stream.extend_from_slice(f);
        }
        Ok(Self {
            syntax,
            stream,
            offsets,
        })
    }
    pub fn forward(&self, syntax: &str) -> Result<&[u8], Error> {
        if self.syntax != syntax {
            return Err(Error::Syntax);
        }
        Ok(&self.stream)
    }
    pub fn fragments(&self) -> impl ExactSizeIterator<Item = &[u8]> {
        self.offsets.iter().map(|range| &self.stream[range.clone()])
    }
}
