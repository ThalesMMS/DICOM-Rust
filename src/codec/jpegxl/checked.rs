use super::{
    bitio::BitReader,
    codestream::{
        COLOUR_SPACE_GREY, FLAG_PATCHES, FLAG_SPLINES, FRAME_LF, FRAME_REGULAR, ImageMetadata,
        read_codestream_header, read_frame_fields,
    },
    container,
    dicom::{self, UID_JPEG_RECOMPRESSION, UID_JPEG_XL, UID_LOSSLESS},
    reconstruct_jpeg,
};
use crate::pixel::Metadata;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Unsupported,
    Malformed,
    Mismatch,
    Cancelled,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub kind: Kind,
    pub reason: String,
}
use Kind::*;
fn error(kind: Kind, reason: &str) -> Failure {
    Failure {
        kind,
        reason: reason.into(),
    }
}
fn profile(m: &Metadata, jpeg: bool, encode: bool) -> Result<usize, Failure> {
    let samples = usize::from(m.rows)
        .saturating_mul(usize::from(m.columns))
        .saturating_mul(usize::from(m.samples_per_pixel));
    let colour = m.samples_per_pixel == 3;
    let invalid = m.number_of_frames != 1
        || !matches!(m.samples_per_pixel, 1 | 3)
        || !matches!(m.bits_allocated, 8 | 16)
        || m.bits_stored == 0
        || m.bits_stored > m.bits_allocated
        || m.high_bit != m.bits_stored.saturating_sub(1)
        || m.pixel_representation > 1
        || samples == 0
        || samples > 1 << 28
        || m.rows > 16384
        || m.columns > 16384;
    let rgb = colour
        && (m.pixel_representation != 0
            || m.bits_stored != m.bits_allocated
            || encode && m.bits_allocated != 8
            || m.planar_configuration != 0);
    if invalid
        || rgb
        || jpeg && (m.bits_allocated != 8 || m.bits_stored != 8 || m.pixel_representation != 0)
    {
        return Err(error(Unsupported, "unsupported image pixel description"));
    }
    Ok(samples.saturating_mul(usize::from(m.bits_allocated / 8)))
}
pub fn encode(raw: &[u8], m: &Metadata) -> Result<Vec<u8>, Failure> {
    let n = profile(m, false, true)?;
    if n != raw.len() {
        return Err(error(
            Mismatch,
            "frame byte count differs from the declared size",
        ));
    }
    let bits = u32::from(m.bits_stored);
    let signed = m.pixel_representation == 1;
    let low = if signed {
        (1i32 << bits.saturating_sub(1)).saturating_neg()
    } else {
        0
    };
    let high = low.saturating_add(1i32 << bits);
    for s in raw.chunks_exact(usize::from(m.bits_allocated / 8)) {
        let v = match s {
            [x] if signed => i32::from(*x as i8),
            [x] => i32::from(*x),
            [lo, hi] if signed => i32::from(i16::from_le_bytes([*lo, *hi])),
            [lo, hi] => i32::from(u16::from_le_bytes([*lo, *hi])),
            _ => return Err(error(Mismatch, "incomplete sample")),
        };
        if !(low..high).contains(&v) {
            return Err(error(Mismatch, "sample outside Bits Stored"));
        }
    }
    let unsupported = || error(Unsupported, "unsupported lossless encoding");
    let img = dicom::frame_image(raw, m).map_err(|_| unsupported())?;
    super::encode::encode_modular_image(
        &img,
        super::LosslessOptions {
            bits_per_sample: bits,
        },
        true,
    )
    .map_err(|_| unsupported())
}
#[derive(PartialEq, Eq, Debug)]
pub enum Frame {
    Pixels(Vec<u8>),
    Jpeg(Vec<u8>),
}
fn check(cancelled: &impl Fn() -> bool) -> Result<(), Failure> {
    if cancelled() {
        return Err(error(Cancelled, "request cancelled"));
    }
    Ok(())
}
fn check_pixel_frame(
    reader: &mut BitReader,
    info: &ImageMetadata,
    uid: &str,
) -> Result<(), Failure> {
    if info.orientation != 1 {
        return Err(error(
            Unsupported,
            &format!("JPEG XL orientation {}", info.orientation),
        ));
    }
    let f =
        read_frame_fields(reader, info).map_err(|_| error(Malformed, "invalid frame header"))?;
    let reason = if f.frame_type == FRAME_LF {
        "standalone DC frame"
    } else if f.frame_type != FRAME_REGULAR || !f.is_last || info.have_animation {
        "multiple or non-display frames"
    } else if f.flags & FLAG_PATCHES != 0 {
        "patch dictionary"
    } else if f.flags & FLAG_SPLINES != 0 {
        "splines"
    } else if f.have_crop {
        "custom size or origin"
    } else if f.blend_mode != 0 {
        "frame blending"
    } else if !info.extra_channels.is_empty() {
        if f.upsampling > 1 || f.ec_upsampling.iter().any(|&factor| factor != 1) {
            "extra channels in an upsampled frame"
        } else {
            "extra channels"
        }
    } else if uid == UID_LOSSLESS && (!f.modular || info.xyb_encoded || f.epf_iters != 0 || f.gab) {
        "lossless syntax requires reversible Modular coding"
    } else {
        return Ok(());
    };
    Err(error(Unsupported, reason))
}
pub fn decode(
    b: &[u8],
    m: &Metadata,
    uid: &str,
    cancelled: impl Fn() -> bool,
) -> Result<Frame, Failure> {
    check(&cancelled)?;
    if !matches!(uid, UID_LOSSLESS | UID_JPEG_XL | UID_JPEG_RECOMPRESSION) {
        return Err(error(Unsupported, "invalid JPEG XL syntax"));
    }
    let n = profile(m, uid == UID_JPEG_RECOMPRESSION, false)?;
    if b.len() > 512 << 20 {
        return Err(error(Unsupported, "frame exceeds byte limit"));
    }
    let malformed = || error(Malformed, "invalid JPEG XL payload");
    let c = container::parse(b).map_err(|_| malformed())?;
    if c.jbrd.is_some() && uid == UID_LOSSLESS || c.jbrd.is_none() && uid == UID_JPEG_RECOMPRESSION
    {
        return Err(malformed());
    }
    let mut reader = BitReader::new(&c.codestream);
    let header = read_codestream_header(&mut reader).map_err(|_| malformed())?;
    let info = header.meta;
    if info.width != usize::from(m.columns) || info.height != usize::from(m.rows) {
        return Err(error(
            Mismatch,
            &format!(
                "JPEG XL dimensions {}x{} differ from {}x{}",
                info.width, info.height, m.columns, m.rows
            ),
        ));
    }
    let channels = if info.colour.colour_space == COLOUR_SPACE_GREY {
        1
    } else {
        3
    };
    if m.samples_per_pixel != channels || u32::from(m.bits_stored) != info.depth.bits_per_sample {
        return Err(error(
            Mismatch,
            "codestream precision or channel count differs",
        ));
    }
    check(&cancelled)?;
    if uid != UID_JPEG_RECOMPRESSION {
        check_pixel_frame(&mut reader, &info, uid)?;
    }
    let frame = if c.jbrd.is_some() {
        let data = reconstruct_jpeg(b).map_err(|_| malformed())?;
        Frame::Jpeg(data)
    } else {
        let (data, _) = dicom::decode_native_frame(b, m, uid).map_err(|_| malformed())?;
        if data.len() != n {
            return Err(error(Mismatch, "decoded size differs from metadata"));
        }
        Frame::Pixels(data)
    };
    check(&cancelled)?;
    Ok(frame)
}
