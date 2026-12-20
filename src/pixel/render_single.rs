use super::extract;
use super::frame::{FrameImage, new_encapsulated_frame, new_native_frame};
use super::frame_reader::decode_file_frame;
use super::pixeldata::{PixelError, PixelErrorKind};
use crate::object::File;
#[doc(hidden)]
pub fn render_single_frame(file: &File, index: i64) -> Result<FrameImage, PixelError> {
    let opts = extract::frame_options_at(&file.dataset, file.transfer_syntax.big_endian, index)?;
    let (metadata, data, encapsulated) = decode_file_frame(file, index, None)
        .map_err(|e| PixelError::new(PixelErrorKind::Other, e.to_string()))?;
    let frame = if encapsulated {
        new_encapsulated_frame(index, data, metadata, opts)
    } else {
        new_native_frame(index, data, metadata, opts)
    };
    frame
        .image()
        .map_err(|e| PixelError::new(PixelErrorKind::Frame, e.to_string()))
}
#[doc(hidden)]
pub fn render_file_frame(file: &File, index: i64) -> Result<FrameImage, PixelError> {
    match render_single_frame(file, index) {
        Ok(image) => Ok(image),
        Err(_) => extract::render_frame(file, index),
    }
}
