use super::*;
use crate::fixed_font as font;
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SheetOptions {
    pub max_pixels: i64,
    pub border: i64,
    pub grid_only: bool,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sheet {
    pub color: bool,
    pub columns: usize,
    pub rows: usize,
    pub pixels: Vec<u8>,
    pub placed: Vec<Option<SheetPlacement>>,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SheetPlacement {
    pub x: usize,
    pub y: usize,
    pub columns: usize,
    pub rows: usize,
}
pub fn film_size_mm(film_size_id: &str) -> Option<(f64, f64)> {
    const INCH: f64 = 25.4;
    Some(match film_size_id.trim() {
        "8INX10IN" => (8.0 * INCH, 10.0 * INCH),
        "8_5INX11IN" => (8.5 * INCH, 11.0 * INCH),
        "10INX12IN" => (10.0 * INCH, 12.0 * INCH),
        "10INX14IN" => (10.0 * INCH, 14.0 * INCH),
        "11INX14IN" => (11.0 * INCH, 14.0 * INCH),
        "11INX17IN" => (11.0 * INCH, 17.0 * INCH),
        "14INX14IN" => (14.0 * INCH, 14.0 * INCH),
        "14INX17IN" => (14.0 * INCH, 17.0 * INCH),
        "24CMX24CM" => (240.0, 240.0),
        "24CMX30CM" => (240.0, 300.0),
        "A4" => (210.0, 297.0),
        "A3" => (297.0, 420.0),
        _ => return None,
    })
}
fn density(value: &str) -> u8 {
    if value.trim() == "WHITE" { 255 } else { 0 }
}
fn sample(
    image: &Image,
    x: usize,
    y: usize,
    channel: usize,
    lut: Option<&crate::display::Lut>,
) -> Option<u8> {
    let columns = image.columns as usize;
    if image.color {
        let plane = columns * image.rows as usize;
        return image
            .pixel_data
            .get(channel * plane + y * columns + x)
            .copied();
    }
    let raw = if image.bits > 8 {
        let at = (y * columns + x) * 2;
        let low = *image.pixel_data.get(at)?;
        let high = *image.pixel_data.get(at + 1)?;
        u16::from_le_bytes([low, high])
    } else {
        u16::from(*image.pixel_data.get(y * columns + x)?)
    };
    let value = if let Some(lut) = lut {
        let v = if image.photometric.trim() == "MONOCHROME1" {
            ((1u16 << image.bits) - 1).saturating_sub(raw)
        } else {
            raw
        };
        return Some(lut.entry_byte(lut.lookup(i64::from(v))));
    } else {
        (raw >> (image.bits - 8).clamp(0, 8)).min(255) as u8
    };
    Some(if image.photometric.trim() == "MONOCHROME1" {
        255 - value
    } else {
        value
    })
}
pub fn compose_sheet(film: &FilmBox, options: SheetOptions) -> Result<Sheet> {
    compose_job_sheet(film, &[], options)
}
pub fn sheet_area(p: &FilmBoxPresentation, columns: i64, rows: i64) -> Result<ImageBoxArea> {
    if columns < 1 || rows < 1 {
        return Err(Kind::PhysicalGeometry.into());
    }
    let (mut w, mut h) = film_size_mm(&p.film_size_id).ok_or(Kind::PhysicalGeometry)?;
    if p.film_orientation.trim() == "LANDSCAPE" {
        std::mem::swap(&mut w, &mut h);
    }
    Ok(ImageBoxArea {
        width_mm: w / columns as f64,
        height_mm: h / rows as f64,
        native_pixel_pitch_mm: 0.0,
    })
}
pub fn compose_job_sheet(
    film: &FilmBox,
    luts: &[PresentationLutInstance],
    options: SheetOptions,
) -> Result<Sheet> {
    let invalid = |text: &str| Error::Wrapped(Kind::InvalidFilm, text.to_string());
    if film.columns <= 0 || film.rows <= 0 {
        return Err(invalid("the film box has no image display grid"));
    }
    let (grid_columns, grid_rows) = (film.columns as usize, film.rows as usize);
    let mut cell = (0usize, 0usize);
    let mut color = film.color;
    for ib in &film.image_boxes {
        if let Some(image) = &ib.image {
            if image.columns <= 0 || image.rows <= 0 {
                return Err(invalid("an image has no size"));
            }
            cell.0 = cell.0.max(image.columns as usize);
            cell.1 = cell.1.max(image.rows as usize);
            color |= image.color;
        }
    }
    if cell.0 == 0 || cell.1 == 0 {
        return Err(invalid("no image box has an image"));
    }
    let border = match options.border {
        b if b < 0 => 0,
        0 => (cell.0 / 100).max(2),
        b => b as usize,
    };
    let max_pixels = if options.max_pixels <= 0 {
        64_000_000
    } else {
        options.max_pixels as u64
    };
    let grid_w =
        (grid_columns as u64) * (cell.0 as u64) + (grid_columns as u64 + 1) * border as u64;
    let grid_h = (grid_rows as u64) * (cell.1 as u64) + (grid_rows as u64 + 1) * border as u64;
    let (mut width, mut height) = (grid_w, grid_h);
    if !options.grid_only
        && let Some((w_mm, h_mm)) = film_size_mm(&film.presentation.film_size_id)
    {
        let (w_mm, h_mm) = if film.presentation.film_orientation.trim() == "LANDSCAPE" {
            (h_mm, w_mm)
        } else {
            (w_mm, h_mm)
        };
        let by_width = (grid_w as f64 * h_mm / w_mm).ceil() as u64;
        if by_width >= grid_h {
            height = by_width;
        } else {
            width = (grid_h as f64 * w_mm / h_mm).ceil() as u64;
        }
    }
    let mut bars = [0usize; 2];
    for a in film
        .annotation_boxes
        .iter()
        .filter(|a| !a.text.trim().is_empty())
    {
        let slot = match a.position {
            1 => 0,
            2 => 1,
            _ => return Err(invalid("unsupported annotation position")),
        };
        bars[slot] = 17;
        width = width.max(4 + a.text.chars().count() as u64 * 7);
    }
    let canvas_height = height;
    height = height.saturating_add((bars[0] + bars[1]) as u64);
    if width.saturating_mul(height) > max_pixels {
        return Err(invalid("the sheet passes the pixel limit"));
    }
    let (width, height) = (width as usize, height as usize);
    let channels = if color { 3 } else { 1 };
    let background = density(&film.presentation.border_density);
    let empty = density(&film.presentation.empty_image_density);
    let mut pixels = vec![background; width * height * channels];
    let (left, top) = (
        (width - grid_w as usize) / 2,
        bars[0] + (canvas_height as usize - grid_h as usize) / 2,
    );
    let cell_origin = |position: usize| {
        let (column, row) = (position % grid_columns, position / grid_columns);
        (
            left + border + column * (cell.0 + border),
            top + border + row * (cell.1 + border),
        )
    };
    if empty != background {
        for position in 0..grid_columns * grid_rows {
            let (x0, y0) = cell_origin(position);
            for y in y0..y0 + cell.1 {
                let from = (y * width + x0) * channels;
                pixels[from..from + cell.0 * channels].fill(empty);
            }
        }
    }
    let mut placed = Vec::with_capacity(film.image_boxes.len());
    for ib in &film.image_boxes {
        let Some(image) = &ib.image else {
            placed.push(None);
            continue;
        };
        if ib.position < 1 || ib.position as usize > grid_columns * grid_rows {
            return Err(invalid("an image box position is outside the grid"));
        }
        let uid = if ib.presentation_lut_uid.is_empty() {
            &film.presentation.presentation_lut_uid
        } else {
            &ib.presentation_lut_uid
        };
        let lut = if uid.is_empty() {
            None
        } else {
            if image.color {
                return Err(invalid("a grayscale LUT cannot render a color box"));
            }
            let entry = luts
                .iter()
                .find(|l| &l.sop_instance_uid == uid)
                .ok_or_else(|| invalid("missing Presentation LUT"))?;
            Some(entry.lut.display_lut(
                image.bits,
                &film.presentation.native_print_density()?,
                None,
            )?)
        };
        let mut rect = [0., 0., 1., 1.];
        let (columns, rows) = if ib.presentation.requested_width_mm != 0. {
            let area = sheet_area(&film.presentation, film.columns, film.rows)?;
            let plan = plan_image_box(
                image.rows,
                image.columns,
                image.pixel_aspect_ratio,
                &ib.presentation,
                &area,
                &film.presentation.magnification_type,
                "FAIL",
            )?;
            rect = [
                plan.source_left,
                plan.source_top,
                plan.source_right,
                plan.source_bottom,
            ];
            let pitch = (cell.0 as f64 / area.width_mm).min(cell.1 as f64 / area.height_mm);
            (
                ((plan.accepted_width_mm * pitch).round() as usize).clamp(1, cell.0),
                ((plan.accepted_height_mm * pitch).round() as usize).clamp(1, cell.1),
            )
        } else {
            (image.columns as usize, image.rows as usize)
        };
        let source = |i: usize, n: usize, dim: usize, lo: f64, hi: f64| {
            ((dim as f64 * (lo + (i as f64 + 0.5) * (hi - lo) / n as f64)) as usize).min(dim - 1)
        };
        let (x0, y0) = cell_origin(ib.position as usize - 1);
        let (x0, y0) = (x0 + (cell.0 - columns) / 2, y0 + (cell.1 - rows) / 2);
        let reverse = ib.polarity.trim() == "REVERSE";
        for y in 0..rows {
            for x in 0..columns {
                let at = ((y0 + y) * width + x0 + x) * channels;
                for c in 0..channels {
                    let sx = source(x, columns, image.columns as usize, rect[0], rect[2]);
                    let sy = source(y, rows, image.rows as usize, rect[1], rect[3]);
                    let v = sample(image, sx, sy, c, lut.as_ref())
                        .ok_or_else(|| invalid("an image has less pixel data than its size"))?;
                    pixels[at + c] = if reverse { 255 - v } else { v };
                }
            }
        }
        placed.push(Some(SheetPlacement {
            x: x0,
            y: y0,
            columns,
            rows,
        }));
    }
    let mut used = [false; 2];
    for annotation in &film.annotation_boxes {
        if annotation.text.trim().is_empty() {
            continue;
        }
        let slot = match annotation.position {
            1 => 0,
            2 => 1,
            _ => return Err(invalid("unsupported annotation position")),
        };
        if used[slot] {
            return Err(invalid("duplicate annotation position"));
        }
        used[slot] = true;
        let y0 = if slot == 0 { 0 } else { height - 17 };
        pixels[y0 * width * channels..(y0 + 17) * width * channels].fill(0);
        for (i, ch) in annotation.text.chars().enumerate() {
            let index = font::glyph(ch) * 13;
            for (row, bits) in font::GLYPHS[index..index + 13].iter().enumerate() {
                for col in 0..6 {
                    if bits & (1 << (5 - col)) != 0 {
                        let at = ((y0 + 2 + row) * width + 2 + i * 7 + col) * channels;
                        pixels[at..at + channels].fill(255);
                    }
                }
            }
        }
    }
    Ok(Sheet {
        color,
        columns: width,
        rows: height,
        pixels,
        placed,
    })
}
