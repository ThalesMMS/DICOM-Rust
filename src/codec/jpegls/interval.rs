use super::{Codec, Encoder, Error, ErrorKind, MAX_FRAME_BYTES, Metadata, Region, decoder};
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    Cancelled,
    Invalid(Error),
}
impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        Self::Invalid(e)
    }
}
struct Header<'a> {
    prefix: Vec<u8>,
    scan_at: usize,
    height_at: usize,
    interval: Option<u16>,
    data: &'a [u8],
}
fn invalid() -> Error {
    Error::invalid("invalid restart framing")
}
fn header(bytes: &[u8]) -> Result<Header<'_>, Error> {
    if bytes.len() as u64 > MAX_FRAME_BYTES {
        return Err(Error::bare(ErrorKind::ResourceLimit));
    }
    let mut prefix = vec![255, 216];
    let mut interval = None;
    let mut height = None;
    let mut rest = bytes.strip_prefix(&[255, 216]).ok_or_else(invalid)?;
    loop {
        let [255, marker, a, b, ..] = rest else {
            return Err(invalid());
        };
        let n = usize::from(u16::from_be_bytes([*a, *b]));
        if n < 2 || prefix.len() > 65536 {
            return Err(invalid());
        }
        let (part, tail) = rest
            .split_at_checked(n.saturating_add(2))
            .ok_or_else(invalid)?;
        rest = tail;
        if *marker == 0xdd {
            let [_, _, _, _, hi, lo] = part else {
                return Err(invalid());
            };
            let count = u16::from_be_bytes([*hi, *lo]);
            if count == 0 || interval.replace(count).is_some() {
                return Err(invalid());
            }
            continue;
        }
        let start = prefix.len();
        if *marker == 0xf7 && height.replace(start.saturating_add(5)).is_some() {
            return Err(invalid());
        }
        prefix.extend_from_slice(part);
        if *marker == 0xda {
            return Ok(Header {
                prefix,
                interval,
                scan_at: start,
                height_at: height.ok_or_else(invalid)?,
                data: rest,
            });
        }
    }
}
pub fn encode(encoder: &Encoder, m: &Metadata, source: &[u8], rows: u16) -> Result<Vec<u8>, Error> {
    if rows == 0 || m.samples_per_pixel != 1 || m.number_of_frames != 1 {
        return Err(invalid());
    }
    Codec::lossless().validate_decode_metadata(m)?;
    let stride = usize::from(m.columns).saturating_mul(usize::from(m.bits_allocated / 8));
    if source.len() != stride.saturating_mul(usize::from(m.rows)) {
        return Err(Error::bare(ErrorKind::PixelDataSizeMismatch));
    }
    let mut out = Vec::new();
    let mut part = m.clone();
    for (i, block) in source
        .chunks(stride.saturating_mul(usize::from(rows)))
        .enumerate()
    {
        part.rows = block.len().checked_div(stride).ok_or_else(invalid)? as u16;
        let stream = encoder.encode_frame(block, &part)?;
        let mut h = header(&stream)?;
        if i == 0 {
            let y = h.height_at;
            h.prefix
                .get_mut(y..y.saturating_add(2))
                .ok_or_else(invalid)?
                .copy_from_slice(&m.rows.to_be_bytes());
            let (a, b) = h.prefix.split_at_checked(h.scan_at).ok_or_else(invalid)?;
            out.extend_from_slice(a);
            out.extend([255, 221, 0, 4]);
            out.extend(rows.to_be_bytes());
            out.extend_from_slice(b);
        } else {
            out.extend([255, 0xd0 | (i.saturating_sub(1) as u8 & 7)]);
        }
        out.extend_from_slice(h.data.strip_suffix(&[255, 217]).ok_or_else(invalid)?);
        if out.len().saturating_add(2) as u64 > MAX_FRAME_BYTES {
            return Err(Error::bare(ErrorKind::ResourceLimit));
        }
    }
    out.extend([255, 217]);
    Ok(out)
}
pub fn decode(
    codec: &Codec,
    m: &Metadata,
    stream: &[u8],
    mut proceed: impl FnMut() -> bool,
) -> Result<Vec<u8>, Failure> {
    if m.number_of_frames != 1 {
        return Err(invalid().into());
    }
    let mut h = header(stream)?;
    h.prefix.extend([255, 217]);
    let (mut desc, _, _) = codec.prepare_region(&h.prefix, m, Default::default())?;
    let bytes = usize::from(m.bits_allocated / 8);
    let stride = usize::from(m.columns).saturating_mul(bytes);
    let rows = usize::from(h.interval.unwrap_or(m.rows));
    let mut output = vec![0; stride.saturating_mul(usize::from(m.rows))];
    let mut data = h.data;
    let mut remaining = m.rows;
    for (i, chunk) in output.chunks_mut(rows.saturating_mul(stride)).enumerate() {
        let len = remaining.min(rows as u16);
        remaining = remaining.saturating_sub(len);
        let (entropy, end) = decoder::read_entropy(data, 0)?;
        let [255, marker, tail @ ..] = data.get(end..).ok_or_else(invalid)? else {
            return Err(invalid().into());
        };
        if remaining == 0 {
            if *marker != 217 || !matches!(tail, [] | [0]) {
                return Err(invalid().into());
            }
        } else if *marker != (0xd0 | (i as u8 & 7)) {
            return Err(invalid().into());
        }
        data = tail;
        desc.rows = i64::from(len);
        let area = Region::new(0, 0, desc.columns, desc.rows);
        if !decoder::decode_native_scan(entropy, &desc, chunk, area, 0, bytes, &mut proceed)? {
            return Err(Failure::Cancelled);
        }
    }
    Ok(output)
}
