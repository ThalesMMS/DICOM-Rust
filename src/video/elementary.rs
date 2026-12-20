use super::{
    h264::*,
    nal::{BitReader, rbsp},
};
use std::{collections::HashMap, rc::Rc};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Prefix,
    Empty,
    Residual(usize),
    Short(usize, usize),
    Budget(usize),
    Reordering,
    Parameters,
    Malformed,
    NoVideo,
}
pub fn units(bytes: &[u8]) -> Result<Vec<&[u8]>, Failure> {
    super::nal::split_annex_b(bytes, super::DEFAULT_MAX_FRAGMENTS as i64)
        .map_err(|_| Failure::Malformed)
}
pub struct AnnexB {
    prefix: usize,
    bytes: Vec<u8>,
}
impl AnnexB {
    pub fn new(prefix: usize, sps: &[u8], pps: &[u8]) -> Result<Self, Failure> {
        if !matches!(prefix, 1 | 2 | 4) {
            return Err(Failure::Prefix);
        }
        if sps.first().map(|v| v & 31) != Some(7) || pps.first().map(|v| v & 31) != Some(8) {
            return Err(Failure::Parameters);
        }
        let mut bytes = vec![];
        for unit in [sps, pps] {
            bytes.extend([0, 0, 0, 1]);
            bytes.extend(unit);
        }
        Ok(Self { prefix, bytes })
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn append(&mut self, mut sample: &[u8], limit: usize) -> Result<(), Failure> {
        let mut pending = Vec::new();
        while !sample.is_empty() {
            let (len, rest) = sample
                .split_at_checked(self.prefix)
                .ok_or(Failure::Residual(sample.len()))?;
            let n = len.iter().fold(0usize, |a, &v| a << 8 | usize::from(v));
            if n == 0 {
                return Err(Failure::Empty);
            }
            let (unit, next) = rest
                .split_at_checked(n)
                .ok_or(Failure::Short(n, rest.len()))?;
            if self
                .bytes
                .len()
                .saturating_add(pending.len())
                .saturating_add(4)
                .saturating_add(n)
                > limit
            {
                return Err(Failure::Budget(limit));
            }
            pending.extend([0, 0, 0, 1]);
            pending.extend(unit);
            sample = next;
        }
        self.bytes.append(&mut pending);
        Ok(())
    }
}
fn simple_pps(unit: &[u8]) -> bool {
    let data = rbsp(&unit[1..]);
    let mut bits = BitReader::new(&data);
    bits.ue();
    bits.ue();
    bits.skip(2);
    if bits.ue() != 0 {
        return false;
    }
    bits.ue();
    bits.ue();
    let weighted = bits.u(3);
    weighted == 0 && bits.err.is_none()
}
fn simple_slice(unit: &[u8], sl: &H264Slice<'_>) -> bool {
    let data = rbsp(&unit[1..unit.len().min(128)]);
    let mut bits = BitReader::new(&data);
    bits.ue();
    let code = bits.ue();
    let kind = code % 5;
    if code > 9 || kind > 2 || sl.idr && kind != 2 || kind == 1 && sl.ref_idc != 0 {
        return false;
    }
    bits.ue();
    bits.skip(sl.sps.log2_max_frame_num as usize);
    if sl.idr {
        bits.ue();
    }
    bits.skip(sl.sps.log2_max_poc_lsb as usize);
    if kind == 1 {
        bits.skip(1);
    }
    if kind != 2 {
        if bits.flag() {
            bits.ue();
            if kind == 1 {
                bits.ue();
            }
        }
        if bits.flag() || kind == 1 && bits.flag() {
            return false;
        }
    }
    if sl.ref_idc != 0 {
        if sl.idr {
            bits.skip(2);
        } else if bits.flag() {
            return false;
        }
    }
    bits.err.is_none()
}
pub fn presentation(units: &[&[u8]], expected: usize) -> Result<Vec<usize>, Failure> {
    let bad = Failure::Reordering;
    let mut spss = HashMap::new();
    let mut ppss = HashMap::new();
    let mut parameters = [None, None];
    let mut poc = H264Poc::default();
    let mut base = 0;
    let mut display = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut max_index = 0;
    if units.len() > super::DEFAULT_MAX_FRAGMENTS {
        return Err(bad);
    }
    for &unit in units {
        let header = *unit.first().ok_or(bad)?;
        if header & 128 != 0 {
            return Err(bad);
        }
        match header & 31 {
            k @ (7 | 8) => {
                if unit.len() > 65535 {
                    return Err(bad);
                }
                let slot = &mut parameters[(k - 7) as usize];
                if slot.is_some_and(|old| old != unit) {
                    return Err(bad);
                }
                *slot = Some(unit);
                if k == 7 {
                    let sps = parse_h264_sps(unit).map_err(|_| bad)?;
                    if !sps.frame_mbs_only || sps.poc_type != 0 || sps.separate_colour_plane {
                        return Err(bad);
                    }
                    spss.insert(sps.id, Rc::new(sps));
                } else {
                    let pps = parse_h264_pps(unit).map_err(|_| bad)?;
                    if pps.bottom_field_pic_order_present || !simple_pps(unit) {
                        return Err(bad);
                    }
                    ppss.insert(pps.id, pps);
                }
            }
            1 | 5 => {
                let sl = parse_h264_slice(unit, &spss, &ppss).map_err(|_| bad)?;
                if sl.first_mb != 0 || display.is_empty() && !sl.idr || !simple_slice(unit, &sl) {
                    return Err(bad);
                }
                if sl.idr {
                    if sl.ref_idc == 0 || sl.poc_lsb != 0 || max_index != display.len() {
                        return Err(bad);
                    }
                    base = display.len();
                }
                let value = usize::try_from(poc.next(&sl)).map_err(|_| bad)?;
                if !value.is_multiple_of(2) {
                    return Err(bad);
                }
                let index = base.checked_add(value / 2).ok_or(bad)?;
                if index >= expected || !seen.insert(index) {
                    return Err(bad);
                }
                max_index = max_index.max(index + 1);
                display.push(index);
            }
            6 | 9..=12 => {}
            _ => return Err(bad),
        }
    }
    if display.len() != expected || display.is_empty() {
        return Err(bad);
    }
    Ok(display)
}
pub fn mpeg_video(mut stream: &[u8]) -> Result<Option<Vec<u8>>, Failure> {
    let bad = Failure::Malformed;
    if !stream.starts_with(&[0, 0, 1]) || stream.get(3).is_none() {
        return Err(bad);
    }
    if stream[3] < 0xb9 {
        return Ok(None);
    }
    let mut out = Vec::new();
    let mut video = None;
    let mut packets = 0;
    while !stream.is_empty() {
        packets += 1;
        if packets > super::DEFAULT_MAX_FRAGMENTS || !stream.starts_with(&[0, 0, 1]) {
            return Err(bad);
        }
        let code = *stream.get(3).ok_or(bad)?;
        if code == 0xb9 {
            if stream.len() != 4 {
                return Err(bad);
            }
            break;
        }
        if code == 0xba {
            let length = match stream.get(4).copied().ok_or(bad)? {
                b if b & 0xc0 == 0x40 => 14 + usize::from(stream.get(13).ok_or(bad)? & 7),
                b if b & 0xf0 == 0x20 => 12,
                _ => return Err(bad),
            };
            stream = stream.get(length..).ok_or(bad)?;
            continue;
        }
        if code < 0xbb {
            return Err(bad);
        }
        let (head, rest) = stream.split_at_checked(6).ok_or(bad)?;
        let n = u16::from_be_bytes([head[4], head[5]]) as usize;
        let length = if n == 0 && (0xe0..=0xef).contains(&code) {
            rest.windows(4)
                .position(|w| w[..3] == [0, 0, 1] && w[3] >= 0xb9)
                .unwrap_or(rest.len())
        } else {
            n
        };
        let (mut payload, next) = rest.split_at_checked(length).ok_or(bad)?;
        stream = next;
        if !(0xe0..=0xef).contains(&code) {
            continue;
        }
        if *video.get_or_insert(code) != code {
            return Err(bad);
        }
        if *payload.first().ok_or(bad)? & 0xc0 == 0x80 {
            let skip = 3 + usize::from(payload.get(2).copied().ok_or(bad)?);
            payload = payload.get(skip..).ok_or(bad)?;
        } else {
            while let [255, rest @ ..] = payload {
                payload = rest;
            }
            if *payload.first().ok_or(bad)? & 0xc0 == 0x40 {
                payload = payload.get(2..).ok_or(bad)?;
            }
            let skip = match *payload.first().ok_or(bad)? {
                15 => 1,
                0x20..=0x2f => 5,
                0x30..=0x3f => 10,
                _ => return Err(bad),
            };
            payload = payload.get(skip..).ok_or(bad)?;
        }
        out.extend(payload);
    }
    if out.is_empty() {
        Err(Failure::NoVideo)
    } else {
        Ok(Some(out))
    }
}
