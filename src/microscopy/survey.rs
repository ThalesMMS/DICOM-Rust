use super::*;
use std::collections::{BTreeMap, HashMap};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finding {
    FrameCount,
    PartialConcatenation,
    NoPosition(usize),
    OutsideMatrix(usize),
    NoPath(usize),
    UnknownPath { frame: usize, item: usize },
}
#[derive(Clone, Debug, Default)]
pub struct Survey {
    pub organization: String,
    pub image_type: Vec<String>,
    pub instance: Option<Instance>,
    pub unpositioned: Vec<usize>,
    pub positions: BTreeMap<usize, [f64; 2]>,
    pub overlap: bool,
    pub findings: Vec<Finding>,
}
impl Survey {
    pub fn flavor(&self) -> Option<&str> {
        self.image_type.get(2).map(String::as_str).filter(|v| {
            matches!(
                *v,
                "VOLUME" | "LABEL" | "OVERVIEW" | "THUMBNAIL" | "LOCALIZER"
            )
        })
    }
}
fn overlapping(level: &Level) -> bool {
    let mut cells = HashMap::<_, Vec<Rect>>::new();
    for t in &level.tiles {
        let bounds = t.bounds();
        for y in t.row / level.tile_height..=(t.row + t.height - 1) / level.tile_height {
            for x in t.column / level.tile_width..=(t.column + t.width - 1) / level.tile_width {
                let cell = cells
                    .entry((t.optical_path.as_str(), t.focal_plane, x, y))
                    .or_default();
                if cell.iter().any(|r| r.overlaps(bounds)) {
                    return true;
                }
                cell.push(bounds);
            }
        }
    }
    false
}
pub fn inspect(file: &File) -> Result<Option<Survey>, Error> {
    let root = &file.dataset;
    if !matches!(
        derivedio::clean_uid(root, TAG_SOP_CLASS_UID).as_str(),
        VL_WHOLE_SLIDE_MICROSCOPY_IMAGE_STORAGE | CONFOCAL_MICROSCOPY_TILED_PYRAMIDAL_STORAGE
    ) {
        return Ok(None);
    }
    let mut out = Survey {
        organization: derivedio::clean_string(root, TAG_DIMENSION_ORGANIZATION_TYPE),
        image_type: root
            .get_strings(TAG_IMAGE_TYPE)
            .unwrap_or_default()
            .into_iter()
            .map(|v| v.trim().to_owned())
            .collect(),
        ..Default::default()
    };
    let count = tiles::slide_count(root, TAG_NUMBER_OF_FRAMES, MAX_MICROSCOPY_FRAMES)?;
    let full = out.organization == "TILED_FULL";
    let supplied = match root.get(TAG_PER_FRAME_FUNCTIONAL_GROUPS).map(|e| &e.value) {
        Some(Value::Sequence(items)) => Some(items.len() as i64),
        _ => None,
    };
    if (supplied.is_some() || !full) && supplied != Some(count) {
        out.findings.push(Finding::FrameCount);
        return Ok(Some(out));
    }
    let paths = read_optical_paths(root)?;
    let level = Level {
        matrix_width: derivedio::int(root, TAG_TOTAL_PIXEL_MATRIX_COLUMNS),
        matrix_height: derivedio::int(root, TAG_TOTAL_PIXEL_MATRIX_ROWS),
        tile_width: derivedio::int(root, TAG_COLUMNS),
        tile_height: derivedio::int(root, TAG_ROWS),
        ..Level::default()
    };
    if full {
        if !tiles::is_single_frame_slide_flavor(root) {
            let planes = tiles::slide_count(root, TAG_TOTAL_PIXEL_MATRIX_FOCAL_PLANES, 4096)?;
            let expected = concatenation::implicit_tile_count(
                level.matrix_width,
                level.matrix_height,
                level.tile_width,
                level.tile_height,
                paths.len().max(1) as i64,
                planes,
            )?;
            if !derivedio::clean_uid(root, Tag::new(0x20, 0x9161)).is_empty() {
                out.findings.push(Finding::PartialConcatenation);
            } else if expected != count {
                out.findings.push(Finding::FrameCount);
                return Ok(Some(out));
            }
        }
        out.instance = Some(read(file)?);
        return Ok(Some(out));
    }
    let shared = derivedio::sequence(root, TAG_SHARED_FUNCTIONAL_GROUPS);
    let shared_path = shared
        .first()
        .and_then(|g| g.get_sequence(TAG_OPTICAL_PATH_IDENTIFICATION_SEQUENCE))
        .is_some_and(|items| items.len() == 1);
    let mut good = Vec::new();
    let mut indices = Vec::new();
    for (index, group) in derivedio::sequence(root, TAG_PER_FRAME_FUNCTIONAL_GROUPS)
        .into_iter()
        .enumerate()
    {
        let before = out.findings.len();
        let selections = derivedio::sequence(&group, TAG_OPTICAL_PATH_IDENTIFICATION_SEQUENCE);
        if selections.is_empty() && !shared_path && paths.len() > 1 {
            out.findings.push(Finding::NoPath(index));
        }
        for (item, selection) in selections.iter().enumerate() {
            let id = derivedio::clean_string(selection, TAG_OPTICAL_PATH_IDENTIFIER);
            if !paths.iter().any(|path| path.identifier == id) {
                out.findings
                    .push(Finding::UnknownPath { frame: index, item });
            }
        }
        let pos = derivedio::sequence(&group, TAG_PLANE_POSITION_SLIDE_SEQUENCE);
        if let [position] = pos.as_slice() {
            if tiles::slide_tile_position(position, 0., &level).is_err() {
                out.findings.push(Finding::OutsideMatrix(index));
            } else if let (Ok(x), Ok(y)) = (
                position.get_float(TAG_X_OFFSET_SLIDE),
                position.get_float(TAG_Y_OFFSET_SLIDE),
            ) {
                out.positions.insert(index, [x, y]);
            }
        } else {
            out.findings.push(Finding::NoPosition(index));
        }
        if before == out.findings.len() {
            good.push(group.to_data_set());
            indices.push(index);
        } else {
            out.positions.remove(&index);
            out.unpositioned.push(index);
        }
    }
    if !good.is_empty() {
        let mut instance = if out.unpositioned.is_empty() {
            read(file)?
        } else {
            let mut header = Object::from_elements(
                root.elements()
                    .iter()
                    .filter(|e| {
                        e.tag().group != 0x7fe0 && e.tag() != TAG_PER_FRAME_FUNCTIONAL_GROUPS
                    })
                    .cloned()
                    .collect(),
            );
            header.set_value_big_endian(root.value_big_endian());
            header.put(derivedio::is(TAG_NUMBER_OF_FRAMES, &[good.len() as i64]));
            header.put(derivedio::seq(TAG_PER_FRAME_FUNCTIONAL_GROUPS, good));
            read_metadata(&header)?
        };
        for (tile, index) in instance.level.tiles.iter_mut().zip(indices) {
            tile.frame_number = index as i64 + 1;
        }
        instance.level.frame_count = count;
        out.overlap = overlapping(&instance.level);
        out.instance = Some(instance);
    }
    Ok(Some(out))
}
