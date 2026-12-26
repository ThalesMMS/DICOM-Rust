use super::{
    MprLimits, Plane, RenderError, SlabMode, Volume, invalid_field, limited_field,
    validate_mpr_reslice,
};
use crate::render::{
    mpr_fusion::{FusedMprRequest, FusedMprSlab, fused_slab_plan},
    parallel::{Cancellation, ctx_err},
    view_state::Interpolation,
};
use std::sync::Arc;
pub struct RgbReslice<'a> {
    pub channels: [&'a Arc<Volume>; 3],
    pub plane: Plane,
    pub size: [i64; 2],
    pub slab: FusedMprSlab,
    pub interpolation: Interpolation,
    pub limits: MprLimits,
}
impl RgbReslice<'_> {
    pub fn project(
        &self,
        ctx: Option<&dyn Cancellation>,
    ) -> Result<Vec<Option<[f64; 3]>>, RenderError> {
        if let Some(e) = ctx_err(ctx) {
            return Err(e);
        }
        let [r, g, b] = self.channels;
        if r.geometry() != g.geometry() || r.geometry() != b.geometry() {
            return Err(invalid_field("channel_geometry"));
        }
        let mode = SlabMode::from_code(self.slab.mode).ok_or_else(|| invalid_field("slab_mode"))?;
        let (axis, first, step, samples) = fused_slab_plan(&FusedMprRequest {
            base: Some(r),
            target_plane: self.plane,
            slab: self.slab,
            ..Default::default()
        })?;
        let [width, height] = self.size;
        let bytes = std::mem::size_of::<Option<[f64; 3]>>() as i64;
        validate_mpr_reslice(&self.plane, width, height, samples, bytes, self.limits)?;
        let pixels = width
            .checked_mul(height)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| limited_field("output_pixels"))?;
        let mut output = Vec::new();
        output
            .try_reserve_exact(pixels)
            .map_err(|_| limited_field("working_bytes"))?;
        let readers = [
            r.acquire_reader()?,
            g.acquire_reader()?,
            b.acquire_reader()?,
        ];
        for y in 0..height {
            if let Some(e) = ctx_err(ctx) {
                return Err(e);
            }
            for x in 0..width {
                let point = self.plane.at(
                    x as f64 / (width - 1).max(1) as f64,
                    y as f64 / (height - 1).max(1) as f64,
                );
                let mut rgb = [0_f64; 3];
                let mut count = 0;
                for k in 0..samples {
                    let p = point.add(axis.scale(first + k as f64 * step));
                    let [Some(red), Some(green), Some(blue)] = readers
                        .each_ref()
                        .map(|reader| reader.sample_patient_at(p, self.interpolation))
                    else {
                        continue;
                    };
                    for (acc, value) in rgb.iter_mut().zip([red, green, blue]) {
                        *acc = match mode {
                            _ if count == 0 => value,
                            SlabMode::Mip => acc.max(value),
                            SlabMode::MinIp => acc.min(value),
                            _ => *acc + value,
                        };
                    }
                    count += 1;
                }
                if count > 0 && mode == SlabMode::Average {
                    rgb = rgb.map(|v| v / f64::from(count));
                }
                output.push((count > 0).then_some(rgb));
            }
        }
        Ok(output)
    }
}
