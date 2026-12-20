use super::pixeldata::is_jpip_referenced_transfer_syntax;
use super::transcode::{DecoderRegistry, FrameEncoder};
use crate::transfer::{self, Syntax};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Compression {
    None,
    Lossless,
    Lossy,
    LosslessOrLossy,
}
impl Compression {
    pub fn as_str(self) -> &'static str {
        match self {
            Compression::None => "none",
            Compression::Lossless => "lossless",
            Compression::Lossy => "lossy",
            Compression::LosslessOrLossy => "lossless-or-lossy",
        }
    }
    pub fn may_be_lossy(self) -> bool {
        matches!(self, Compression::Lossy | Compression::LosslessOrLossy)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxCapability {
    pub uid: String,
    pub name: String,
    pub readable: bool,
    pub encapsulated: bool,
    pub media_payload: bool,
    pub referenced_pixels: bool,
    pub native_frames: bool,
    pub decoded_by_default: bool,
    pub decoded_with_jpeg_xl: bool,
    pub encode_lossless: bool,
    pub encode_lossy: bool,
    pub encode_collections_only: bool,
    pub compression: Compression,
    pub feature: Option<&'static str>,
}
pub fn codec_feature(uid: &str) -> Option<&'static str> {
    let uid = transfer::normalize_uid(uid);
    match uid {
        "1.2.840.10008.1.2.4.50"
        | "1.2.840.10008.1.2.4.51"
        | "1.2.840.10008.1.2.4.53"
        | "1.2.840.10008.1.2.4.55" => Some("jpeg"),
        "1.2.840.10008.1.2.4.57" | "1.2.840.10008.1.2.4.70" => Some("jpeg-lossless"),
        _ if transfer::is_jpeg_ls_transfer_syntax(uid) => Some("jpeg-ls"),
        _ if transfer::is_jpeg_2000_transfer_syntax(uid) => Some("jpeg2000"),
        _ if transfer::is_jpeg_xl_transfer_syntax(uid) => Some("jpeg-xl"),
        _ => None,
    }
}
pub fn compression(uid: &str) -> Compression {
    let uid = transfer::normalize_uid(uid);
    if transfer::is_video_transfer_syntax(uid) {
        return Compression::Lossy;
    }
    match uid {
        "1.2.840.10008.1.2.4.50"
        | "1.2.840.10008.1.2.4.51"
        | "1.2.840.10008.1.2.4.52"
        | "1.2.840.10008.1.2.4.53"
        | "1.2.840.10008.1.2.4.54"
        | "1.2.840.10008.1.2.4.55"
        | "1.2.840.10008.1.2.4.56"
        | "1.2.840.10008.1.2.4.59"
        | "1.2.840.10008.1.2.4.60"
        | "1.2.840.10008.1.2.4.61"
        | "1.2.840.10008.1.2.4.62"
        | "1.2.840.10008.1.2.4.63"
        | "1.2.840.10008.1.2.4.64"
        | "1.2.840.10008.1.2.4.111" => Compression::Lossy,
        "1.2.840.10008.1.2.4.57"
        | "1.2.840.10008.1.2.4.58"
        | "1.2.840.10008.1.2.4.65"
        | "1.2.840.10008.1.2.4.66"
        | "1.2.840.10008.1.2.4.70"
        | "1.2.840.10008.1.2.4.80"
        | "1.2.840.10008.1.2.4.90"
        | "1.2.840.10008.1.2.4.92"
        | "1.2.840.10008.1.2.4.110"
        | "1.2.840.10008.1.2.4.201"
        | "1.2.840.10008.1.2.4.202"
        | "1.2.840.10008.1.2.5"
        | "1.2.840.10008.1.2.8.1" => Compression::Lossless,
        "1.2.840.10008.1.2.4.81"
        | "1.2.840.10008.1.2.4.91"
        | "1.2.840.10008.1.2.4.93"
        | "1.2.840.10008.1.2.4.112"
        | "1.2.840.10008.1.2.4.203" => Compression::LosslessOrLossy,
        _ => Compression::None,
    }
}
pub fn builtin_encoders() -> Vec<FrameEncoder> {
    #[cfg_attr(not(feature = "codecs"), allow(unused_mut))]
    let mut out = vec![FrameEncoder::Rle, FrameEncoder::Deflate(-1)];
    #[cfg(feature = "jpeg")]
    {
        use crate::codec::jpeg;
        if let Ok(e) = jpeg::Encoder::new(90) {
            out.push(FrameEncoder::JpegBaseline(e));
        }
        if let Ok(e) = jpeg::ExtendedEncoder::new(90) {
            out.push(FrameEncoder::JpegExtended(e));
        }
    }
    #[cfg(feature = "jpeg-lossless")]
    {
        use crate::codec::jpeglossless;
        out.push(FrameEncoder::JpegLossless(jpeglossless::Encoder::sv1()));
        if let Ok(e) = jpeglossless::Encoder::process14(1) {
            out.push(FrameEncoder::JpegLossless(e));
        }
    }
    #[cfg(feature = "jpeg-ls")]
    {
        use crate::codec::jpegls;
        out.push(FrameEncoder::JpegLs(jpegls::Encoder::new()));
        if let Ok(e) = jpegls::Encoder::with_options(jpegls::EncoderOptions {
            near: 2,
            allow_lossy: true,
            interleave: 0,
        }) {
            out.push(FrameEncoder::JpegLs(e));
        }
    }
    #[cfg(feature = "jpeg2000")]
    {
        use crate::codec::jpeg2000::{self, encoder};
        let options = |uid: &str, lossy: bool| encoder::Options {
            transfer_syntax_uid: uid.to_string(),
            color_transform: false,
            levels: 3,
            step_size: if lossy { 0.02 } else { 0.0 },
            allow_lossy: lossy,
        };
        for (uid, lossy) in [
            (jpeg2000::UID_LOSSLESS, false),
            (jpeg2000::UID_LOSSY, true),
            (jpeg2000::UID_HTJ2K_LOSSLESS, false),
            (jpeg2000::UID_HTJ2K_LOSSLESS_RPCL, false),
            (jpeg2000::UID_HTJ2K, true),
        ] {
            if let Ok(e) = encoder::Encoder::new(&options(uid, lossy)) {
                out.push(FrameEncoder::Jpeg2000(e));
            }
        }
        for (uid, lossy) in [
            (jpeg2000::UID_PART2_LOSSLESS, false),
            (jpeg2000::UID_PART2, true),
        ] {
            if let Ok(e) = encoder::Part2Encoder::new(&options(uid, lossy)) {
                out.push(FrameEncoder::Jpeg2000Part2(e));
            }
        }
    }
    #[cfg(feature = "jpeg-xl")]
    {
        use crate::codec::jpegxl;
        out.push(FrameEncoder::JpegXlLossless);
        if let Ok(e) = jpegxl::dicom::LossyEncoder::new(90) {
            out.push(FrameEncoder::JpegXlLossy(e));
        }
    }
    out
}
fn capability(syntax: &Syntax, encoders: &[FrameEncoder]) -> SyntaxCapability {
    let uid = syntax.uid.as_ref();
    let mut encode_lossless = false;
    let mut encode_lossy = false;
    #[cfg_attr(not(feature = "jpeg2000"), allow(unused_mut))]
    let mut encode_collections_only = false;
    for e in encoders {
        let caps = e.capabilities();
        if transfer::normalize_uid(&caps.transfer_syntax_uid) != uid {
            continue;
        }
        if caps.lossless {
            encode_lossless = true;
        } else {
            encode_lossy = true;
        }
        #[cfg(feature = "jpeg2000")]
        if matches!(e, FrameEncoder::Jpeg2000Part2(_)) {
            encode_collections_only = true;
        }
    }
    let referenced_pixels = is_jpip_referenced_transfer_syntax(uid);
    let native_frames = syntax.supported
        && !syntax.media_payload
        && !referenced_pixels
        && !syntax.codec_required
        && !(syntax.encapsulated && syntax.codec_available);
    SyntaxCapability {
        uid: uid.to_string(),
        name: syntax.name.to_string(),
        readable: syntax.supported,
        encapsulated: syntax.encapsulated,
        media_payload: syntax.media_payload,
        referenced_pixels,
        native_frames,
        decoded_by_default: DecoderRegistry::Builtin.decodes(uid),
        decoded_with_jpeg_xl: DecoderRegistry::BuiltinWithJpegXl.decodes(uid),
        encode_lossless,
        encode_lossy,
        encode_collections_only,
        compression: compression(uid),
        feature: codec_feature(uid),
    }
}
pub fn transfer_syntax_capabilities() -> Vec<SyntaxCapability> {
    let encoders = builtin_encoders();
    let mut out: Vec<SyntaxCapability> = transfer::default_registry()
        .all()
        .iter()
        .map(|s| capability(s, &encoders))
        .collect();
    out.sort_by(|a, b| a.uid.cmp(&b.uid));
    out
}
pub fn transfer_syntax_capability(uid: &str) -> Option<SyntaxCapability> {
    let syntax = transfer::default_registry().get(transfer::normalize_uid(uid))?;
    Some(capability(&syntax, &builtin_encoders()))
}
pub const CODEC_PACKAGE_VERSION: &str = env!("CARGO_PKG_VERSION");
pub fn codec_features_built() -> Vec<&'static str> {
    let mut out = Vec::new();
    if cfg!(feature = "jpeg") {
        out.push("jpeg");
    }
    if cfg!(feature = "jpeg-lossless") {
        out.push("jpeg-lossless");
    }
    if cfg!(feature = "jpeg-ls") {
        out.push("jpeg-ls");
    }
    if cfg!(feature = "jpeg2000") {
        out.push("jpeg2000");
    }
    if cfg!(feature = "jpeg-xl") {
        out.push("jpeg-xl");
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    fn cap(uid: &str) -> SyntaxCapability {
        match transfer_syntax_capability(uid) {
            Some(c) => c,
            None => panic!("{uid} is not registered"),
        }
    }
    #[test]
    fn every_registered_syntax_has_one_row() {
        let rows = transfer_syntax_capabilities();
        assert_eq!(rows.len(), transfer::default_registry().all().len());
        assert!(rows.windows(2).all(|w| w[0].uid < w[1].uid));
    }
    #[test]
    fn native_syntaxes_need_no_codec() {
        for uid in [
            "1.2.840.10008.1.2",
            "1.2.840.10008.1.2.1",
            "1.2.840.10008.1.2.1.99",
            "1.2.840.10008.1.2.2",
        ] {
            let c = cap(uid);
            assert!(c.readable && c.native_frames, "{uid}");
            assert_eq!(c.compression, Compression::None, "{uid}");
            assert_eq!(c.feature, None, "{uid}");
        }
    }
    #[test]
    fn video_and_jpip_are_kept_not_decoded() {
        for uid in ["1.2.840.10008.1.2.4.100", "1.2.840.10008.1.2.4.107"] {
            let c = cap(uid);
            assert!(c.media_payload && c.readable, "{uid}");
            assert!(!c.decoded_by_default && !c.decoded_with_jpeg_xl, "{uid}");
            assert!(!c.encode_lossless && !c.encode_lossy, "{uid}");
            assert_eq!(c.compression, Compression::Lossy, "{uid}");
        }
        let jpip = cap("1.2.840.10008.1.2.4.94");
        assert!(jpip.referenced_pixels && !jpip.native_frames && !jpip.decoded_by_default);
    }
    #[test]
    fn decode_and_encode_follow_the_codec_features() {
        let features = codec_features_built();
        for c in transfer_syntax_capabilities() {
            let Some(feature) = c.feature else {
                continue;
            };
            let built = features.contains(&feature);
            if feature == "jpeg-xl" {
                assert!(!c.decoded_by_default, "{}", c.uid);
                assert_eq!(c.decoded_with_jpeg_xl, built, "{}", c.uid);
            } else {
                assert_eq!(c.decoded_by_default, built, "{}", c.uid);
            }
            if !built {
                assert!(!c.encode_lossless && !c.encode_lossy, "{}", c.uid);
            }
        }
        let rle = cap("1.2.840.10008.1.2.5");
        assert!(rle.decoded_by_default && rle.encode_lossless && !rle.encode_lossy);
    }
    #[test]
    fn lossless_syntaxes_have_no_lossy_encoder_and_lossy_ones_no_lossless() {
        for c in transfer_syntax_capabilities() {
            match c.compression {
                Compression::Lossless => assert!(!c.encode_lossy, "{}", c.uid),
                Compression::Lossy => assert!(!c.encode_lossless, "{}", c.uid),
                Compression::None => {
                    assert!(!c.encode_lossy && !c.encode_lossless, "{}", c.uid)
                }
                Compression::LosslessOrLossy => {}
            }
        }
    }
    #[cfg(feature = "jpeg-ls")]
    #[test]
    fn jpeg_ls_build_decodes_and_encodes_jpeg_ls() {
        let c = cap("1.2.840.10008.1.2.4.80");
        assert!(c.decoded_by_default && c.encode_lossless);
        let near = cap("1.2.840.10008.1.2.4.81");
        assert!(near.decoded_by_default && near.encode_lossy);
    }
    #[cfg(not(feature = "jpeg-ls"))]
    #[test]
    fn build_without_jpeg_ls_refuses_jpeg_ls() {
        for uid in ["1.2.840.10008.1.2.4.80", "1.2.840.10008.1.2.4.81"] {
            let c = cap(uid);
            assert!(c.readable, "{uid}: still read and stored");
            assert!(!c.decoded_by_default && !c.encode_lossless && !c.encode_lossy);
            assert!(DecoderRegistry::Builtin.check(uid).is_err());
        }
    }
}
