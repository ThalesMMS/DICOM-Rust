use super::{Codec, Error, Framing, Header, Kind, Picture, malformed};
use crate::video::{
    h264::*,
    hevc::*,
    nal::{BitReader, rbsp},
    unsupported_stream,
};
use std::{collections::HashMap, rc::Rc};
const MAX_UNITS: usize = 1 << 18;
const MAX_PARAMETER_BYTES: usize = 1 << 16;
struct Unit<'a> {
    at: usize,
    data: &'a [u8],
}
fn lengths(data: &[u8], width: usize) -> Option<Vec<Unit<'_>>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < data.len() {
        if out.len() >= MAX_UNITS {
            return None;
        }
        let offset = at + width;
        let n = data
            .get(at..offset)?
            .iter()
            .fold(0usize, |n, &byte| n << 8 | usize::from(byte));
        if n == 0 {
            return None;
        }
        let end = offset.checked_add(n)?;
        let bytes = data.get(offset..end)?;
        if bytes[0] & 128 != 0 {
            return None;
        }
        out.push(Unit { at, data: bytes });
        at = end;
    }
    (!out.is_empty()).then_some(out)
}
fn start_codes(data: &[u8], mpeg: bool) -> Result<Vec<Unit<'_>>, Error> {
    let mut out = Vec::new();
    let mut start = None;
    for (at, prefix) in data.windows(3).enumerate() {
        if prefix != [0, 0, 1] {
            continue;
        }
        let prefix_start = if !mpeg && at > 0 && data[at - 1] == 0 {
            at - 1
        } else {
            at
        };
        if let Some((previous, body)) = start {
            if body >= prefix_start {
                return Err(malformed("overlapping or empty start codes"));
            }
            out.push(unit(data, previous, body, prefix_start, mpeg)?);
            if out.len() >= MAX_UNITS {
                return Err(Error::bare(Kind::TooManyFragments));
            }
        } else if data[..at].iter().any(|&b| b != 0) {
            return Err(malformed("unexpected prefix before start codes"));
        }
        start = Some((prefix_start, at + 3));
    }
    let (at, body) = start.ok_or_else(|| malformed("missing start code"))?;
    out.push(unit(data, at, body, data.len(), mpeg)?);
    Ok(out)
}
fn unit(data: &[u8], at: usize, body: usize, end: usize, mpeg: bool) -> Result<Unit<'_>, Error> {
    let mut bytes = data
        .get(body..end)
        .ok_or_else(|| malformed("invalid coding unit extent"))?;
    if !mpeg {
        let n = bytes.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
        bytes = &bytes[..n];
    }
    if bytes.is_empty() {
        return Err(malformed("empty coding unit"));
    }
    Ok(Unit { at, data: bytes })
}
fn units(data: &[u8], codec: Codec) -> Result<(Framing, Vec<Unit<'_>>), Error> {
    let mpeg = codec == Codec::Mpeg2;
    if !mpeg {
        for width in [4, 2] {
            if let Some(parts) = lengths(data, width) {
                return Ok((Framing::LengthPrefixed(width as u8), parts));
            }
        }
    }
    Ok((Framing::StartCodes, start_codes(data, mpeg)?))
}
struct Sequence {
    header: Option<Header>,
    pictures: Vec<Picture>,
    order: Vec<(i64, usize)>,
    pending: Option<usize>,
    closed: bool,
}
impl Sequence {
    fn prefix(&mut self, at: usize) {
        self.pending.get_or_insert(at);
    }
    fn format(&mut self, header: Header) -> Result<(), Error> {
        if self
            .header
            .replace(header)
            .is_some_and(|prior| prior != header)
        {
            return Err(unsupported_stream("format change within sequence"));
        }
        Ok(())
    }
    fn finish_group(&mut self) -> Result<(), Error> {
        self.order.sort_unstable();
        if self.order.windows(2).any(|w| w[0].0 == w[1].0) {
            return Err(unsupported_stream("ambiguous presentation order"));
        }
        let start = self.pictures.len() - self.order.len();
        for (offset, (_, index)) in self.order.drain(..).enumerate() {
            self.pictures[index].presentation_index = start + offset;
        }
        Ok(())
    }
    fn push(&mut self, at: usize, poc: i64, sync: bool) -> Result<(), Error> {
        if sync {
            self.finish_group()?;
        }
        if self.pictures.is_empty() && !sync {
            self.closed = false;
        }
        let start = self.pending.take().unwrap_or(at);
        let decode_index = self.pictures.len();
        let start = if let Some(previous) = self.pictures.last_mut() {
            if start <= previous.bytes.start {
                return Err(malformed("overlapping pictures"));
            }
            previous.bytes.end = start;
            start
        } else {
            0
        };
        self.order.push((poc, decode_index));
        self.pictures.push(Picture {
            decode_index,
            presentation_index: 0,
            bytes: start..start,
            fragments: 0..0,
            sync,
        });
        Ok(())
    }
    fn continuation(&self) -> Result<(), Error> {
        if self.pictures.is_empty() || self.pending.is_some() {
            return Err(malformed("missing initial slice of picture"));
        }
        Ok(())
    }
}
pub(super) fn inspect(
    data: &[u8],
    codec: Codec,
) -> Result<(Framing, Header, Vec<Picture>, bool), Error> {
    let (framing, units) = units(data, codec)?;
    let mut seq = Sequence {
        header: None,
        pictures: vec![],
        order: vec![],
        pending: Some(0),
        closed: true,
    };
    match codec {
        Codec::Mpeg2 => mpeg2(&units, &mut seq)?,
        Codec::Avc => avc(&units, &mut seq)?,
        Codec::Hevc => hevc(&units, &mut seq)?,
    }
    seq.finish_group()?;
    let last = seq
        .pictures
        .last_mut()
        .ok_or_else(|| malformed("no video pictures"))?;
    last.bytes.end = data.len();
    let header = seq
        .header
        .ok_or_else(|| malformed("missing video format"))?;
    Ok((framing, header, seq.pictures, seq.closed))
}
fn parameters(data: &[u8]) -> Result<&[u8], Error> {
    if data.len() > MAX_PARAMETER_BYTES {
        return Err(unsupported_stream("oversize video parameter set"));
    }
    Ok(data)
}
fn avc_rate(sps: &H264Sps<'_>) -> Option<f64> {
    let bytes = rbsp(&sps.raw[1..]);
    let mut r = BitReader::new(&bytes);
    r.skip(sps.vui_bit_offset);
    if !r.flag() {
        return None;
    }
    if r.flag() && r.u(8) == 255 {
        r.skip(32);
    }
    if r.flag() {
        r.skip(1);
    }
    if r.flag() {
        r.skip(4);
        if r.flag() {
            r.skip(24);
        }
    }
    if r.flag() {
        r.ue();
        r.ue();
    }
    if !r.flag() {
        return None;
    }
    let tick = r.u(32);
    let scale = r.u(32);
    if tick == 0 || scale == 0 || r.err.is_some() {
        return None;
    }
    Some(f64::from(scale) / (2. * f64::from(tick)))
}
fn avc(units: &[Unit<'_>], seq: &mut Sequence) -> Result<(), Error> {
    let mut spss = HashMap::new();
    let mut ppss = HashMap::new();
    let mut poc = H264Poc::default();
    let mut headers = HashMap::new();
    for &Unit { at, data } in units {
        if data[0] & 128 != 0 {
            return Err(malformed("invalid AVC NAL header"));
        }
        let kind = data[0] & 31;
        match kind {
            H264_NAL_SPS => {
                seq.prefix(at);
                let s = parse_h264_sps(parameters(data)?)?;
                if s.offset_for_ref_frame
                    .iter()
                    .any(|x| x.unsigned_abs() > (1 << 20))
                {
                    return Err(unsupported_stream(
                        "excessive AVC picture order cycle offset",
                    ));
                }
                headers.insert(
                    s.id,
                    Header {
                        width: s.width as u16,
                        height: s.height as u16,
                        profile: Some(s.profile),
                        level: Some(s.level),
                        fps: avc_rate(&s),
                        progressive: Some(s.frame_mbs_only),
                    },
                );
                spss.insert(s.id, Rc::new(s));
            }
            H264_NAL_PPS => {
                seq.prefix(at);
                let p = parse_h264_pps(parameters(data)?)?;
                ppss.insert(p.id, p);
            }
            H264_NAL_AUD | H264_NAL_SEI | H264_NAL_PREFIX | H264_NAL_SUBSET_SPS => seq.prefix(at),
            H264_NAL_SLICE | H264_NAL_IDR => {
                let s = parse_h264_slice(data, &spss, &ppss)?;
                if s.first_mb != 0 {
                    seq.continuation()?;
                    continue;
                }
                let head = rbsp(&data[1..data.len().min(64)]);
                let mut r = BitReader::new(&head);
                r.ue();
                let ty = r.ue_max(9, "slice_type") % 5;
                if let Some(e) = r.err {
                    return Err(e);
                }
                if !s.idr && matches!(ty, 2 | 4) {
                    seq.closed = false;
                }
                seq.format(headers[&s.sps.id])?;
                seq.push(at, poc.next(&s), s.idr)?;
            }
            H264_NAL_END_SEQ | H264_NAL_END_STREAM | H264_NAL_FILLER => {}
            _ => return Err(unsupported_stream("unsupported AVC NAL type")),
        }
    }
    Ok(())
}
fn hevc(units: &[Unit<'_>], seq: &mut Sequence) -> Result<(), Error> {
    let mut spss = HashMap::new();
    let mut ppss = HashMap::new();
    let mut poc = HevcPoc::default();
    for &Unit { at, data } in units {
        if data.len() < 2 || data[0] & 128 != 0 || data[1] & 7 == 0 {
            return Err(malformed("invalid HEVC NAL header"));
        }
        if data[0] & 1 != 0 || data[1] & 0xf8 != 0 {
            return Err(unsupported_stream("multi-layer HEVC"));
        }
        match hevc_type(data) {
            HEVC_NAL_SPS => {
                seq.prefix(at);
                let s = parse_hevc_sps(parameters(data)?)?;
                spss.insert(s.id, Rc::new(s));
            }
            HEVC_NAL_PPS => {
                seq.prefix(at);
                let p = parse_hevc_pps(parameters(data)?)?;
                ppss.insert(p.id, p);
            }
            HEVC_NAL_VPS | HEVC_NAL_AUD | HEVC_NAL_SEI_PREFIX => seq.prefix(at),
            HEVC_NAL_EOS => poc.after_eos = true,
            ty @ 0..=31 => {
                if data.len() < 3 {
                    return Err(malformed("missing HEVC slice header"));
                }
                if data[2] & 128 == 0 {
                    seq.continuation()?;
                    continue;
                }
                let sl = parse_hevc_slice(data, &spss, &ppss)?;
                let s = &sl.sps;
                seq.format(Header {
                    width: u16::try_from(s.width)
                        .map_err(|_| malformed("HEVC width exceeds DICOM limit"))?,
                    height: u16::try_from(s.height)
                        .map_err(|_| malformed("HEVC height exceeds DICOM limit"))?,
                    profile: Some(s.ptl[0] & 31),
                    level: Some(s.ptl[11]),
                    progressive: None,
                    fps: None,
                })?;
                let (order, sync) = poc.next(&sl);
                if hevc_rasl(ty) || (hevc_irap(ty) && !sync) {
                    seq.closed = false;
                }
                seq.push(at, order, sync)?;
            }
            _ => {}
        }
    }
    Ok(())
}
fn mpeg2(units: &[Unit<'_>], seq: &mut Sequence) -> Result<(), Error> {
    let mut current: Option<Header> = None;
    let mut next_group = true;
    let mut group_closed = false;
    for &Unit { at, data } in units {
        let payload = &data[1..];
        match data[0] {
            0xb3 => {
                seq.prefix(at);
                if payload.len() < 4 {
                    return Err(malformed("truncated MPEG-2 sequence"));
                }
                let word = u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]);
                let width = (word >> 20) as u16;
                let height = ((word >> 8) & 0xfff) as u16;
                if width == 0 || height == 0 {
                    return Err(malformed("zero MPEG-2 dimension"));
                }
                let fps = match word & 15 {
                    1 => Some(24000. / 1001.),
                    2 => Some(24.),
                    3 => Some(25.),
                    4 => Some(30000. / 1001.),
                    5 => Some(30.),
                    6 => Some(50.),
                    7 => Some(60000. / 1001.),
                    8 => Some(60.),
                    _ => None,
                };
                current = Some(Header {
                    width,
                    height,
                    profile: None,
                    level: None,
                    fps,
                    progressive: None,
                });
            }
            0xb5 if payload.first().is_some_and(|b| b >> 4 == 1) => {
                let h = current
                    .as_mut()
                    .ok_or_else(|| malformed("extension without sequence"))?;
                let mut r = BitReader::new(payload);
                r.skip(4);
                h.profile = Some(r.u(4) as u8);
                h.level = Some(r.u(4) as u8);
                h.progressive = Some(r.flag());
                r.skip(2);
                h.width |= (r.u(2) as u16) << 12;
                h.height |= (r.u(2) as u16) << 12;
                r.skip(22);
                let num = f64::from(r.u(2) + 1);
                let den = f64::from(r.u(5) + 1);
                if let Some(e) = r.err {
                    return Err(e);
                }
                h.fps = h.fps.map(|base| base * num / den);
            }
            0xb8 => {
                seq.prefix(at);
                let flags = payload
                    .get(3)
                    .ok_or_else(|| malformed("truncated MPEG-2 GOP"))?;
                group_closed = flags & 0x40 != 0;
                next_group = true;
            }
            0x00 => {
                if payload.len() < 2 {
                    return Err(malformed("truncated MPEG-2 picture"));
                }
                seq.format(current.ok_or_else(|| malformed("picture without sequence"))?)?;
                let picture = u16::from_be_bytes([payload[0], payload[1]]);
                let kind = (picture >> 3) & 7;
                if !(1..=3).contains(&kind) {
                    return Err(malformed("unsupported MPEG-2 picture type"));
                }
                if next_group && (!group_closed || kind != 1) {
                    seq.closed = false;
                }
                seq.push(at, i64::from(picture >> 6), next_group && kind == 1)?;
                next_group = false;
            }
            0xba..=0xff => return Err(unsupported_stream("MPEG system layer in elementary video")),
            _ => {}
        }
    }
    Ok(())
}
