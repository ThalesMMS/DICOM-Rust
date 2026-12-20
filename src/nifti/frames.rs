use super::{
    Error, Header, NIFTI1_HEADER_SIZE, NIFTI2_HEADER_SIZE, ReadCode, ReadOptions, Sentinel, Volume,
    datatype_bytes, datatype_error, normalized_read_options, open_error, parse_header,
    prepare_layout, read_error, swap_to_little_endian,
};
use std::io::{Read, Seek, SeekFrom};
const RGB24: i16 = 128;
const MAX_FRAME_BYTES: u64 = 64 << 20;
#[derive(Debug, PartialEq)]
pub enum Frame {
    Scalar(Vec<f64>),
    Rgba(Vec<[u8; 4]>),
}
pub struct Reader<R> {
    source: R,
    layout: Volume,
    extensions: Vec<Extension>,
    offset: u64,
    frame_bytes: usize,
}
pub struct Extension {
    pub code: i32,
    pub payload: Vec<u8>,
}
fn extensions<R: Read + Seek>(
    header: &mut R,
    h: &Header,
    offset: u64,
    max_header: u64,
) -> Result<Vec<Extension>, Error> {
    let invalid = || {
        read_error(
            ReadCode::Header,
            "extension",
            Sentinel::MalformedHeader,
            None,
        )
    };
    let start = h.size() as u64;
    let end = if h.paired {
        header
            .seek(SeekFrom::End(0))
            .map_err(|err| open_error(&err))?
    } else {
        offset
    };
    if end > max_header {
        return Err(read_error(
            ReadCode::Limit,
            "extension",
            Sentinel::LimitExceeded,
            None,
        ));
    }
    let mut items = Vec::new();
    if end == start {
        return Ok(items);
    }
    let mut remaining = end.checked_sub(start + 4).ok_or_else(invalid)?;
    header
        .seek(SeekFrom::Start(start))
        .map_err(|err| open_error(&err))?;
    let mut flag = [0; 4];
    read_exact(header, &mut flag)?;
    if flag[0] == 0 {
        return Ok(items);
    }
    let number = if h.big_endian {
        i32::from_be_bytes
    } else {
        i32::from_le_bytes
    };
    loop {
        if remaining < 16 {
            return Err(invalid());
        }
        if items.len() >= 4096 {
            return Err(read_error(
                ReadCode::Limit,
                "extension",
                Sentinel::LimitExceeded,
                None,
            ));
        }
        let mut word = [0; 4];
        read_exact(header, &mut word)?;
        let size = number(word);
        if size < 16 || size % 16 != 0 || size as u64 > remaining {
            return Err(invalid());
        }
        read_exact(header, &mut word)?;
        let code = number(word);
        let mut payload = Vec::new();
        let len = size as usize - 8;
        payload.try_reserve_exact(len).map_err(|_| limit())?;
        payload.resize(len, 0);
        read_exact(header, &mut payload)?;
        items.push(Extension { code, payload });
        remaining -= size as u64;
        if remaining == 0 {
            return Ok(items);
        }
    }
}
fn limit() -> Error {
    read_error(ReadCode::Limit, "frame", Sentinel::LimitExceeded, None)
}
fn truncated() -> Error {
    read_error(ReadCode::Truncated, "data", Sentinel::TruncatedData, None)
}
fn read_exact(source: &mut impl Read, bytes: &mut [u8]) -> Result<(), Error> {
    source.read_exact(bytes).map_err(|err| {
        if err.kind() == std::io::ErrorKind::UnexpectedEof {
            truncated()
        } else {
            open_error(&err)
        }
    })
}
impl<R: Read + Seek> Reader<R> {
    pub fn new(mut header: R, image: Option<R>, options: &ReadOptions) -> Result<Self, Error> {
        let mut bytes = [0u8; NIFTI2_HEADER_SIZE];
        header.rewind().map_err(|err| open_error(&err))?;
        read_exact(&mut header, &mut bytes[..NIFTI1_HEADER_SIZE])?;
        if bytes[..4] == (NIFTI2_HEADER_SIZE as u32).to_le_bytes()
            || bytes[..4] == (NIFTI2_HEADER_SIZE as u32).to_be_bytes()
        {
            read_exact(&mut header, &mut bytes[NIFTI1_HEADER_SIZE..])?;
        }
        let h = parse_header(&bytes)?;
        Self::open(header, image, options, h)
    }
    pub fn analyze(mut header: R, image: R, options: &ReadOptions) -> Result<Self, Error> {
        header.rewind().map_err(|err| open_error(&err))?;
        let mut bytes = [0; NIFTI1_HEADER_SIZE];
        read_exact(&mut header, &mut bytes)?;
        let h = super::header::parse_analyze_header(&bytes)?;
        Self::open(header, Some(image), options, h)
    }
    fn open(
        mut header: R,
        image: Option<R>,
        options: &ReadOptions,
        h: Header,
    ) -> Result<Self, Error> {
        let options = normalized_read_options(*options)?;
        if h.paired != image.is_some() {
            return Err(read_error(
                ReadCode::Format,
                "magic",
                if h.paired {
                    Sentinel::PairedFile
                } else {
                    Sentinel::NotNifti
                },
                None,
            ));
        }
        let size = if h.datatype == RGB24 {
            3
        } else {
            datatype_bytes(h.datatype).ok_or_else(|| datatype_error(h.datatype))?
        };
        if h.bit_pix != (size * 8) as i16 {
            return Err(read_error(
                ReadCode::Header,
                "bitpix",
                Sentinel::MalformedHeader,
                None,
            ));
        }
        let (mut layout, offset) = prepare_layout(h, &options, h.paired, size)?;
        let offset = offset as u64;
        let count = (layout.dimensions[0] as u64)
            .checked_mul(layout.dimensions[1] as u64)
            .ok_or_else(limit)?;
        let decoded_bytes = if h.datatype == RGB24 { 4 } else { 8 };
        if count > MAX_FRAME_BYTES / decoded_bytes {
            return Err(limit());
        }
        let frame_bytes = count as usize * size;
        let extensions = if h.version == 0 {
            Vec::new()
        } else {
            extensions(&mut header, &h, offset, options.limits.max_header_bytes)?
        };
        layout.header.extended = !extensions.is_empty();
        let mut source = image.unwrap_or(header);
        let end = source
            .seek(SeekFrom::End(0))
            .map_err(|err| open_error(&err))?;
        let required = layout.dimensions[2..]
            .iter()
            .try_fold(frame_bytes as u64, |n, &dim| n.checked_mul(dim as u64))
            .ok_or_else(limit)?;
        if offset.checked_add(required).ok_or_else(limit)? > end {
            return Err(truncated());
        }
        Ok(Self {
            source,
            layout,
            extensions,
            offset,
            frame_bytes,
        })
    }
    pub fn header(&self) -> &Header {
        &self.layout.header
    }
    pub fn extensions(&self) -> &[Extension] {
        &self.extensions
    }
    pub fn geometry(&self) -> &super::Geometry {
        &self.layout.geometry
    }
    pub fn frame(&mut self, k: i64, t: i64) -> Result<Frame, Error> {
        let [_, _, depth, times] = self.layout.dimensions;
        if !(0..depth).contains(&k) || !(0..times).contains(&t) {
            return Err(read_error(
                ReadCode::Dimensions,
                "frame",
                Sentinel::UnsupportedDimensions,
                None,
            ));
        }
        let offset = self.offset + (k + t * depth) as u64 * self.frame_bytes as u64;
        self.source
            .seek(SeekFrom::Start(offset))
            .map_err(|err| open_error(&err))?;
        let mut data = vec![0; self.frame_bytes];
        read_exact(&mut self.source, &mut data)?;
        if self.layout.header.datatype == RGB24 {
            return Ok(Frame::Rgba(
                data.as_chunks::<3>()
                    .0
                    .iter()
                    .map(|&[r, g, b]| [r, g, b, 255])
                    .collect(),
            ));
        }
        let size = self.layout.bytes_per_voxel;
        if self.layout.header.big_endian {
            swap_to_little_endian(&mut data, size);
        }
        let slice = Volume {
            header: self.layout.header,
            scaling: self.layout.scaling,
            bytes_per_voxel: size,
            data,
            expected: self.frame_bytes,
            ..Default::default()
        };
        Ok(Frame::Scalar(
            (0..slice.len()).map(|i| slice.value(i)).collect(),
        ))
    }
}
