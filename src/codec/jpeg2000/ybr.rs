use super::j2kcore::{Codestream, Image};
use super::{Error, ErrorKind, Metadata};
use crate::textfmt;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ybr {
    Full,
    Full422,
}
impl Ybr {
    pub(super) fn of(m: &Metadata) -> Option<Ybr> {
        if m.samples_per_pixel != 3 {
            return None;
        }
        match textfmt::to_upper(m.photometric_interpretation.trim()).as_str() {
            "YBR_FULL" => Some(Ybr::Full),
            "YBR_FULL_422" => Some(Ybr::Full422),
            _ => None,
        }
    }
    fn sampling(self) -> [(i64, i64); 3] {
        match self {
            Ybr::Full => [(1, 1); 3],
            Ybr::Full422 => [(1, 1), (2, 1), (2, 1)],
        }
    }
    pub(super) fn check(self, stream: &Codestream) -> Result<(), Error> {
        let refuse = |detail: String| {
            Err(Error::wrap(
                ErrorKind::UnsupportedPhotometricInterpretation,
                detail,
            ))
        };
        let want = self.sampling();
        if stream.components.len() != want.len() {
            return refuse(format!("{} components for YCbCr", stream.components.len()));
        }
        let depth = stream.components.first().map_or(0, |c| c.depth);
        for (i, (component, &(dx, dy))) in stream.components.iter().zip(&want).enumerate() {
            if component.signed || component.depth != depth {
                return refuse(format!(
                    "YCbCr component {i} is {} {}-bit",
                    if component.signed {
                        "signed"
                    } else {
                        "unsigned"
                    },
                    component.depth
                ));
            }
            if (component.dx, component.dy) != (dx, dy) {
                return refuse(format!(
                    "YCbCr component {i} subsampling {}x{}, want {dx}x{dy}",
                    component.dx, component.dy
                ));
            }
        }
        let tiles = stream.num_tiles();
        let mut own = 0i64;
        for (_, cod) in stream
            .tile_coding
            .iter()
            .filter(|(tile, _)| (0..tiles).contains(*tile))
        {
            if cod.mct {
                return refuse("YCbCr with a multi-component transform".to_string());
            }
            own = own.saturating_add(1);
        }
        if own < tiles && stream.coding.mct {
            return refuse("YCbCr with a multi-component transform".to_string());
        }
        Ok(())
    }
}
pub(super) fn to_rgb(image: &mut Image, bits_stored: u16) {
    let bits = u32::from(bits_stored.clamp(1, 16));
    let max = f64::from(1u32.wrapping_shl(bits).saturating_sub(1));
    let half = f64::from(1u32.wrapping_shl(bits.saturating_sub(1)));
    let clamp = |v: f64| crate::fmath::max(0.0, crate::fmath::min(max, v)).round() as i32;
    let [y, cb, cr] = image.components.as_mut_slice() else {
        return;
    };
    for ((y, cb), cr) in y.iter_mut().zip(cb.iter_mut()).zip(cr.iter_mut()) {
        let (luma, b, r) = (f64::from(*y), f64::from(*cb) - half, f64::from(*cr) - half);
        *y = clamp(luma + 1.402 * r);
        *cb = clamp(luma - 0.344136 * b - 0.714136 * r);
        *cr = clamp(luma + 1.772 * b);
    }
}
