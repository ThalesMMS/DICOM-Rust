use super::{
    Codestream, CoreOptions, Error, ErrorKind, Metadata, UID_HTJ2K, UID_HTJ2K_LOSSLESS,
    UID_HTJ2K_LOSSLESS_RPCL, UID_LOSSLESS, UID_LOSSY,
};
pub fn thumbnail_levels(rows: u16, columns: u16) -> u32 {
    u16::BITS
        .saturating_sub(rows.max(columns).saturating_sub(1).leading_zeros())
        .saturating_sub(6)
}
pub fn has_thumbnail(width: u32, height: u32, levels: u32) -> bool {
    width
        .min(height)
        .div_ceil(1u32.checked_shl(levels).unwrap_or(u32::MAX))
        <= 64
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warning {
    Progression,
    TileLengths,
    Resolution,
}
pub fn inspect(header: &Codestream, uid: &str) -> Result<Option<Warning>, Error> {
    let (ht, lossless) = match uid.trim_end_matches([' ', '\0']) {
        UID_LOSSLESS => (false, true),
        UID_LOSSY => (false, false),
        UID_HTJ2K_LOSSLESS | UID_HTJ2K_LOSSLESS_RPCL => (true, true),
        UID_HTJ2K => (true, false),
        _ => return Err(Error::bare(ErrorKind::CodecNotFound)),
    };
    let mismatch = |message: &str| Error::new(ErrorKind::UnsupportedMetadata, message.to_string());
    let style = &header.coding;
    if header.part15 != ht || (style.block_style & 0x40 != 0) != ht {
        return Err(mismatch(if ht {
            "missing HT capabilities or coding style"
        } else {
            "Part 1 syntax forbids HT coding"
        }));
    }
    if lossless && (style.wavelet != 1 || header.quant.style != 0) {
        return Err(mismatch("lossless syntax requires reversible coding"));
    }
    if uid.trim_end_matches([' ', '\0']) != UID_HTJ2K_LOSSLESS_RPCL {
        return Ok(None);
    }
    Ok(if style.progression != 2 {
        Some(Warning::Progression)
    } else if !header.has_tlm {
        Some(Warning::TileLengths)
    } else if !has_thumbnail(
        header.width.saturating_sub(header.x_offset),
        header.height.saturating_sub(header.y_offset),
        style.levels as u32,
    ) {
        Some(Warning::Resolution)
    } else {
        None
    })
}
pub fn decode(
    data: &[u8],
    metadata: &Metadata,
    uid: &str,
    options: &CoreOptions,
) -> Result<(Vec<u8>, Option<Warning>), Error> {
    super::validate_metadata(metadata, false)?;
    let parsed = super::parse(data, metadata, options)?;
    let warning = inspect(&parsed, uid)?;
    Ok((super::render_parsed(&parsed, metadata, options)?, warning))
}
