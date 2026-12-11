use super::*;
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
fn sample(image: &Image, x: usize, y: usize, channel: usize) -> Option<u8> {
    let columns = image.columns as usize;
    if image.color {
        let plane = columns * image.rows as usize;
        return image
            .pixel_data
            .get(channel * plane + y * columns + x)
            .copied();
    }
    let value = if image.bits > 8 {
        let at = (y * columns + x) * 2;
        let low = *image.pixel_data.get(at)?;
        let high = *image.pixel_data.get(at + 1)?;
        let v = u16::from_le_bytes([low, high]);
        let shift = (image.bits - 8).clamp(0, 8) as u32;
        (v >> shift).min(255) as u8
    } else {
        *image.pixel_data.get(y * columns + x)?
    };
    Some(if image.photometric.trim() == "MONOCHROME1" {
        255 - value
    } else {
        value
    })
}
pub fn compose_sheet(film: &FilmBox, options: SheetOptions) -> Result<Sheet> {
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
        (height - grid_h as usize) / 2,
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
        let (columns, rows) = (image.columns as usize, image.rows as usize);
        let (x0, y0) = cell_origin(ib.position as usize - 1);
        let (x0, y0) = (x0 + (cell.0 - columns) / 2, y0 + (cell.1 - rows) / 2);
        let reverse = ib.polarity.trim() == "REVERSE";
        for y in 0..rows {
            for x in 0..columns {
                let at = ((y0 + y) * width + x0 + x) * channels;
                for c in 0..channels {
                    let v = sample(image, x, y, c)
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
    Ok(Sheet {
        color,
        columns: width,
        rows: height,
        pixels,
        placed,
    })
}
