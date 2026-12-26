use super::FrameFault;
use std::fmt;
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisplayError {
    Frame {
        field: &'static str,
        fault: FrameFault,
    },
    InvalidLutDescriptor(String),
    InvalidLutData(String),
    NonstandardLut {
        data: bool,
        detail: String,
    },
}
impl DisplayError {
    pub(super) fn frame(field: &'static str, fault: FrameFault) -> DisplayError {
        DisplayError::Frame { field, fault }
    }
}
const INVALID_DESCRIPTOR: &str = "display: invalid LUT descriptor";
const INVALID_DATA: &str = "display: LUT data does not match descriptor";
const NONSTANDARD: &str = "display: nonstandard LUT encoding (read with LutOptions::lenient)";
impl fmt::Display for FrameFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            FrameFault::Invalid => "display: invalid frame metadata",
            FrameFault::UnsupportedBitsAllocated => "display: unsupported BitsAllocated",
            FrameFault::PixelDataTooShort => "display: pixel data too short for frame",
            FrameFault::DestinationTooShort => "display: modality destination too short",
            FrameFault::SizeOverflow => "display: frame size overflow",
        })
    }
}
impl fmt::Display for DisplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DisplayError::Frame { field, fault } => write!(f, "{fault}: {field}"),
            DisplayError::InvalidLutDescriptor(detail) => {
                write!(f, "{INVALID_DESCRIPTOR}: {detail}")
            }
            DisplayError::InvalidLutData(detail) => write!(f, "{INVALID_DATA}: {detail}"),
            DisplayError::NonstandardLut { data, detail } => {
                let base = if *data {
                    INVALID_DATA
                } else {
                    INVALID_DESCRIPTOR
                };
                write!(f, "{base}: {NONSTANDARD}: {detail}")
            }
        }
    }
}
impl std::error::Error for DisplayError {}
