use crate::object::{Kind, inflate};
#[derive(Debug, PartialEq, Eq)]
pub struct Inspection {
    pub consumed: usize,
    pub inflated: usize,
    pub padding: usize,
    pub even: bool,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Shape,
    Empty,
    Odd,
    Inflate,
    Excess(usize),
    Length(usize, usize),
    Tail(usize),
    Fragments,
    Compress,
}
pub fn byte_count(
    rows: usize,
    columns: usize,
    channels: usize,
    bits: usize,
    ybr_422: bool,
) -> Option<usize> {
    if rows == 0
        || columns == 0
        || !matches!(channels, 1 | 3 | 4)
        || !(bits == 1 || ((8..=64).contains(&bits) && bits.is_multiple_of(8)))
    {
        return None;
    }
    let samples = if ybr_422 {
        if channels != 3 || !columns.is_multiple_of(2) || bits != 8 {
            return None;
        }
        2
    } else {
        channels
    };
    rows.checked_mul(columns)?
        .checked_mul(samples)?
        .checked_mul(bits)
        .map(|n| n.div_ceil(8))
}
fn inflate_one(
    fragment: &[u8],
    expected: usize,
    strict: bool,
) -> Result<(Vec<u8>, Inspection), Error> {
    if expected == 0 || expected as u64 > inflate::DEFAULT_MAX_INFLATED_BYTES {
        return Err(Error::Shape);
    }
    if fragment.len() < 2 {
        return Err(Error::Empty);
    }
    let even = fragment.len().is_multiple_of(2);
    if strict && !even {
        return Err(Error::Odd);
    }
    let (out, error, consumed) = inflate::inflate_raw_limited(fragment, expected as u64 + 1);
    let inflated = out.len();
    if inflated > expected {
        return Err(Error::Excess(expected));
    }
    if !error.is(Kind::Eof) {
        return Err(Error::Inflate);
    }
    if inflated != expected {
        return Err(Error::Length(expected, inflated));
    }
    let padding = fragment.len() - consumed;
    if padding > 1 || (padding == 1 && fragment.last() != Some(&0)) {
        return Err(Error::Tail(padding));
    }
    Ok((
        out,
        Inspection {
            consumed,
            inflated,
            padding,
            even,
        },
    ))
}
pub fn inspect(fragment: &[u8], expected: usize) -> Result<Inspection, Error> {
    inflate_one(fragment, expected, false).map(|(_, info)| info)
}
pub fn decode(fragment: &[u8], expected: usize) -> Result<Vec<u8>, Error> {
    inflate_one(fragment, expected, true).map(|(out, _)| out)
}
pub fn encode(frame: &[u8], level: i32) -> Result<Vec<u8>, Error> {
    if frame.is_empty() {
        return Err(Error::Shape);
    }
    let chunk = 256 << 10;
    let ends: Vec<_> = (chunk..frame.len()).step_by(chunk).collect();
    let mut out =
        crate::deflater::compress_chunks(frame, &ends, level).map_err(|_| Error::Compress)?;
    if !out.len().is_multiple_of(2) {
        out.push(0);
    }
    if out.len() as u64 > 0xffff_fffe {
        return Err(Error::Compress);
    }
    Ok(out)
}
pub fn validate(file: &crate::object::File) -> Result<(), (usize, Error)> {
    use crate::{
        object::{Tag, Value},
        pixel::pixeldata,
    };
    if file.transfer_syntax.uid != "1.2.840.10008.1.2.8.1" {
        return Err((0, Error::Shape));
    }
    let metadata = pixeldata::extract_metadata(&file.dataset).map_err(|_| (0, Error::Shape))?;
    let size = byte_count(
        usize::from(metadata.rows),
        usize::from(metadata.columns),
        usize::from(metadata.samples_per_pixel),
        usize::from(metadata.bits_allocated),
        metadata
            .photometric_interpretation
            .trim()
            .eq_ignore_ascii_case("YBR_FULL_422"),
    )
    .ok_or((0, Error::Shape))?;
    let Some(Value::Fragments { fragments, .. }) =
        file.dataset.get(Tag::PIXEL_DATA).map(|e| &e.value)
    else {
        return Err((0, Error::Fragments));
    };
    if metadata.number_of_frames <= 0 || fragments.len() as i64 != metadata.number_of_frames {
        return Err((0, Error::Fragments));
    }
    for (index, fragment) in fragments.iter().enumerate() {
        decode(fragment, size).map_err(|e| (index, e))?;
    }
    Ok(())
}
