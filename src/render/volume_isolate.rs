#![forbid(unsafe_code)]
use super::error::{ErrorKind, RenderError};
use super::frame::Frame;
use super::parallel::{Cancellation, ctx_err};
use super::vec3::Vec3;
use super::volume::{Sampler, Stack, Volume, build_volume};
use super::{Rescale, WindowLevel};
use std::sync::Arc;
fn refused(message: &str) -> RenderError {
    RenderError::new(
        ErrorKind::InvalidVolumeSnapshot,
        format!("render: invalid volume snapshot: {message}"),
    )
}
impl Volume {
    pub fn masked_copy(
        self: &Arc<Self>,
        ctx: Option<&dyn Cancellation>,
        keep: &[u8],
        elsewhere: f64,
    ) -> Result<Arc<Volume>, RenderError> {
        let (cols, rows, depth) = (self.cols as usize, self.rows as usize, self.depth as usize);
        let plane = cols * rows;
        if self.components() != 1
            || self.geometry().requires_resampling
            || plane == 0
            || depth == 0
            || self.slice_count() != depth
            || keep.len() != plane * depth
            || !elsewhere.is_finite()
        {
            return Err(refused("the volume cannot be copied through a mask"));
        }
        let sampler = Sampler::new(self)?;
        let mut values: Vec<f64> = Vec::new();
        let (mut low, mut high) = (elsewhere, elsewhere);
        let mut exact = elsewhere.fract() == 0.0;
        for z in 0..depth {
            if let Some(e) = ctx_err(ctx) {
                return Err(e);
            }
            for i in (0..plane).filter(|i| keep[z * plane + i] != 0) {
                let at = Vec3::new((i % cols) as f64, (i / cols) as f64, z as f64);
                let v = sampler
                    .trilinear_at(at)
                    .filter(|v| v.is_finite())
                    .unwrap_or(elsewhere);
                let v = if (v - v.round()).abs() <= 1e-6 {
                    v.round()
                } else {
                    v
                };
                low = low.min(v);
                high = high.max(v);
                exact &= v.fract() == 0.0;
                values.push(v);
            }
        }
        exact &= low >= f64::from(i16::MIN) && high <= f64::from(i16::MAX);
        let (slope, intercept) = if exact {
            (1.0, 0.0)
        } else if high > low {
            ((high - low) / 65535.0, low)
        } else {
            (1.0, low)
        };
        let stored = |v: f64| -> [u8; 2] {
            if exact {
                (v as i16).to_le_bytes()
            } else {
                (((v - intercept) / slope).round().clamp(0.0, 65535.0) as u16).to_le_bytes()
            }
        };
        let window = WindowLevel::new((low + high) / 2.0, (high - low).max(1.0));
        let mut stack = Stack::new(Vec::with_capacity(depth));
        stack.pixel_spacing = vec![self.row_spacing, self.col_spacing];
        stack.slice_thickness = self.slice_spacing;
        stack.spacing_between_slices = self.slice_spacing;
        stack.default_window = window.clone();
        let fill = stored(elsewhere);
        let mut next = values.iter();
        for z in 0..depth {
            if let Some(e) = ctx_err(ctx) {
                return Err(e);
            }
            let Some(source) = self.slice_frame(z) else {
                return Err(refused("the volume cannot be copied through a mask"));
            };
            let mut pixels = vec![0u8; plane * 2];
            for i in 0..plane {
                let bytes = if keep[z * plane + i] != 0 {
                    stored(next.next().copied().unwrap_or(elsewhere))
                } else {
                    fill
                };
                pixels[i * 2..i * 2 + 2].copy_from_slice(&bytes);
            }
            let mut frame: Frame = (**source).clone();
            frame.sop_instance_uid = format!("{}.1", source.sop_instance_uid);
            frame.frame_index = 0;
            frame.metadata.rows = rows as u16;
            frame.metadata.columns = cols as u16;
            frame.metadata.samples_per_pixel = 1;
            frame.metadata.bits_allocated = 16;
            frame.metadata.bits_stored = 16;
            frame.metadata.high_bit = 15;
            frame.metadata.pixel_representation = u16::from(exact);
            frame.metadata.number_of_frames = 1;
            if frame.metadata.photometric_interpretation != "MONOCHROME1" {
                frame.metadata.photometric_interpretation = "MONOCHROME2".into();
            }
            frame.transfer_syntax_uid = String::new();
            frame.transfer_syntax_name = String::new();
            frame.big_endian = false;
            frame.pixel_bytes = Arc::new(pixels);
            frame.load_pixels = None;
            frame.default_window = window.clone();
            frame.rescale = Rescale { slope, intercept };
            frame.preserve_modality_precision = false;
            frame.pixel_padding = None;
            frame.decode_err = None;
            frame.encapsulated = false;
            frame.cache_identity = None;
            stack.frames.push(Some(Arc::new(frame)));
        }
        let copy = build_volume(&stack)?;
        if (copy.cols, copy.rows, copy.depth) != (self.cols, self.rows, self.depth) {
            return Err(refused("the masked copy has another grid"));
        }
        Ok(copy)
    }
}
