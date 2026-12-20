use super::{DIGITAL_MAMMOGRAPHY_FOR_PRESENTATION, Intent, Kind, Modifier};
use crate::object::{Object, Tag};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Unsupported,
    Absent,
    Displaced,
    SpecialView,
    Ambiguous,
}
pub fn eligible(ds: &Object) -> Result<(), Refusal> {
    let get = |g, e| {
        ds.get_string(Tag::new(g, e))
            .unwrap_or_default()
            .trim()
            .to_ascii_uppercase()
    };
    if get(0x28, 0x1300) == "NO" {
        return Err(Refusal::Absent);
    }
    let f = super::read(ds).ok_or(Refusal::Unsupported)?;
    if f.kind != Kind::Acquired2D
        || f.frames != 1
        || f.sop_class_uid != DIGITAL_MAMMOGRAPHY_FOR_PRESENTATION
        || f.intent == Intent::Processing
        || get(8, 0x68) == "FOR PROCESSING"
        || f.image_type
            .first()
            .is_some_and(|s| s.eq_ignore_ascii_case("DERIVED"))
    {
        return Err(Refusal::Unsupported);
    }
    for label in [get(0x18, 0x5101), get(8, 0x103e), get(0x18, 0x1030)] {
        let token = |word: &str| {
            label
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|s| s == word)
        };
        if f.modifiers.contains(&Modifier::ImplantDisplaced)
            || label.contains("EKLUND")
            || label.contains("DISPLAC")
            || ["ID", "IDCC", "IDMLO", "CCID", "MLOID"]
                .iter()
                .any(|v| token(v))
        {
            return Err(Refusal::Displaced);
        }
        if f.modifiers.iter().any(|m| {
            matches!(
                m,
                Modifier::SpotCompression | Modifier::AnteriorCompression | Modifier::Magnification
            )
        }) || label.contains("MAGNIF")
            || label.contains("COMPRESS")
            || ["MAG", "SPOT", "M", "S", "AC"].iter().any(|v| token(v))
        {
            return Err(Refusal::SpecialView);
        }
    }
    Ok(())
}
pub struct Correction {
    pub mask: Vec<bool>,
    pub pixels: Vec<u16>,
    pub window: [u16; 2],
    pub offset: u16,
}
fn percentile(hist: &[u32], n: usize, percent: usize) -> u16 {
    let rank = n.saturating_sub(1) * percent / 100;
    let mut seen = 0;
    for (i, &count) in hist.iter().enumerate() {
        seen += count as usize;
        if seen > rank {
            return i as u16;
        }
    }
    0
}
pub fn correct(
    width: usize,
    height: usize,
    values: &[u16],
    seed: Option<(usize, usize)>,
) -> Result<Correction, Refusal> {
    let n = values.len();
    if width < 16
        || height < 16
        || width.checked_mul(height) != Some(n)
        || n > 32 * 1024 * 1024
        || seed.is_some_and(|(x, y)| x >= width || y >= height)
    {
        return Err(Refusal::Unsupported);
    }
    let mut hist = vec![0u32; 65536];
    for &v in values {
        hist[v as usize] += 1;
    }
    let lo = percentile(&hist, n, 1);
    let hi = percentile(&hist, n, 99);
    let span = hi - lo;
    if span < 32 {
        return Err(Refusal::Ambiguous);
    }
    let air = lo + span / 20;
    let breast = values.iter().filter(|&&v| v > air).count();
    let mut last = air;
    let mut gap = 0;
    let mut start = 0;
    for v in air + 1..=hi {
        if hist[v as usize] == 0 {
            continue;
        }
        if last > air && v - last > gap {
            gap = v - last;
            start = v;
        }
        last = v;
    }
    if gap < span / 8 {
        return Err(Refusal::Ambiguous);
    }
    let mut seen = vec![false; n];
    let mut region = Vec::new();
    let mut selected = None;
    for i in 0..n {
        if seen[i] || values[i] < start {
            continue;
        }
        seen[i] = true;
        region.push(i as u32);
        let mut next = 0;
        let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
        let mut perimeter = 0;
        while next < region.len() {
            let j = region[next] as usize;
            next += 1;
            let (x, y) = (j % width, j / width);
            left = left.min(x);
            right = right.max(x);
            top = top.min(y);
            bottom = bottom.max(y);
            for (k, inside) in [
                (j.wrapping_sub(1), x > 0),
                (j + 1, x + 1 < width),
                (j.wrapping_sub(width), y > 0),
                (j + width, y + 1 < height),
            ] {
                if !inside || values[k] < start {
                    perimeter += 1usize;
                } else if !seen[k] {
                    seen[k] = true;
                    region.push(k as u32);
                }
            }
        }
        let area = region.len();
        let w = right - left + 1;
        let h = bottom - top + 1;
        if area * 20 >= breast
            && area * 100 <= 85 * breast
            && w.min(h) >= 8
            && w.max(h) <= 4 * w.min(h)
            && area * 10 >= 6 * w * h
            && area * 100 <= 96 * w * h
            && perimeter <= 3 * (w + h)
            && seed.is_none_or(|(x, y)| region.contains(&((y * width + x) as u32)))
        {
            if selected.is_some() {
                return Err(Refusal::Ambiguous);
            }
            selected = Some(std::mem::take(&mut region));
        }
        region.clear();
    }
    let selected = selected.ok_or(Refusal::Ambiguous)?;
    let mut mask = vec![false; n];
    hist.fill(0);
    for &index in &selected {
        mask[index as usize] = true;
        hist[values[index as usize] as usize] += 1;
    }
    let dense = percentile(&hist, selected.len(), 50);
    hist.fill(0);
    let mut tissue = 0;
    for &v in values {
        if v > air && v < start {
            hist[v as usize] += 1;
            tissue += 1;
        }
    }
    let window = [percentile(&hist, tissue, 1), percentile(&hist, tissue, 99)];
    if window[1] <= window[0] {
        return Err(Refusal::Ambiguous);
    }
    let offset = dense
        .checked_sub(percentile(&hist, tissue, 50))
        .ok_or(Refusal::Ambiguous)?;
    if start < offset {
        return Err(Refusal::Ambiguous);
    }
    let mut pixels = values.to_vec();
    for index in selected {
        pixels[index as usize] -= offset;
    }
    Ok(Correction {
        mask,
        pixels,
        window,
        offset,
    })
}
