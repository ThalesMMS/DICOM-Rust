use super::*;
use crate::{
    derivedio as io,
    object::{
        Element,
        frame_writer::{self, FrameSource, FrameWriteOptions, offset_table},
    },
    pixel::{frame_reader::FrameReader, pixeldata},
};
const EOT: Tag = Tag::new(0x7fe0, 1);
const PYRAMID_UID: Tag = Tag::new(8, 0x19);
const DERIVATION: Tag = Tag::new(8, 0x9124);
const SOURCE: Tag = Tag::new(8, 0x2112);
fn detail(e: impl std::fmt::Display) -> Error {
    Error::invalid(e.to_string())
}
fn validate_uid(uid: &str) -> Result<(), Error> {
    if !crate::object::is_valid_uid(uid.as_bytes()) {
        return Err(Error::invalid("invalid slide identifier"));
    }
    Ok(())
}
fn container(source: &File) -> Result<File, Error> {
    if source.partial_read.is_some()
        || source.incomplete_pixel_data.is_some()
        || source.dataset.value_big_endian()
    {
        return Err(Error::invalid("requires a complete little-endian slide"));
    }
    let elements = source
        .dataset
        .elements()
        .iter()
        .filter(|e| e.tag().group != 0x7fe0)
        .cloned()
        .collect();
    Ok(File {
        preamble: vec![0; 128],
        dataset: io::object(elements),
        transfer_syntax: source.transfer_syntax,
        meta: source.meta.clone(),
        partial_read: None,
        incomplete_pixel_data: None,
    })
}
pub fn write(header: &File, frames: &[Vec<u8>], extended: bool) -> Result<Vec<u8>, Error> {
    let model = read(header)?;
    let count = model.level.frame_count;
    if count as usize != frames.len() || frames.is_empty() {
        return Err(Error::invalid("frame count"));
    }
    if !header.transfer_syntax.encapsulated {
        let metadata = pixeldata::extract_metadata(&header.dataset).map_err(detail)?;
        let size = pixeldata::frame_size(&metadata);
        if extended
            || metadata.bits_allocated < 8
            || size <= 0
            || frames.iter().any(|b| b.len() as i64 != size)
        {
            return Err(Error::invalid("invalid native tile data"));
        }
    }
    let mut target = container(header)?;
    target.rebuild_file_meta().map_err(detail)?;
    let opts = FrameWriteOptions {
        offset_table: if extended {
            offset_table::EXTENDED
        } else {
            offset_table::AUTO
        },
        ..Default::default()
    };
    frame_writer::write_file_frames(
        &target,
        FrameSource {
            frames,
            packed_bits: None,
        },
        &opts,
    )
    .map_err(detail)
}
pub fn rewrap(source: &File, changes: &[Element]) -> Result<Vec<u8>, Error> {
    read(source)?;
    let mut target = container(source)?;
    for e in changes {
        if !matches!(e.tag(), TAG_SOP_INSTANCE_UID | TAG_SERIES_INSTANCE_UID) || e.vr() != Vr::UI {
            return Err(Error::invalid("not an identity edit"));
        }
        target.dataset.put(e.clone());
        validate_uid(&io::clean_uid(&target.dataset, e.tag()))?;
    }
    let reader = FrameReader::new(source, Default::default()).map_err(detail)?;
    let frames = (0..reader.metadata().number_of_frames)
        .map(|i| reader.raw_frame(i))
        .collect::<Result<Vec<_>, _>>()
        .map_err(detail)?;
    write(&target, &frames, source.dataset.get(EOT).is_some())
}
pub fn region(source: &File, area: Rect, sop: &str, series: &str) -> Result<Vec<u8>, Error> {
    let slide = read(source)?;
    let l = &slide.level;
    validate_uid(sop)?;
    validate_uid(series)?;
    if sop == series
        || [sop, series].iter().any(|&s| {
            s == l.source.sop_instance_uid
                || s == l.source.series_instance_uid
                || s == l.source.study_instance_uid
        })
    {
        return Err(Error::invalid(
            "new instance and series identifiers required",
        ));
    }
    if !l.implicit_tiling
        || !l.concatenation_uid().is_empty()
        || l.optical_path_ids.len() != 1
        || l.focal_plane_offsets.len() != 1
        || source
            .dataset
            .get(TAG_PER_FRAME_FUNCTIONAL_GROUPS)
            .is_some()
        || area.is_empty()
        || area.intersect(l.matrix_bounds()) != area
    {
        return Err(Error::invalid("unsupported slide layout or region"));
    }
    let mut groups = io::sequence(&source.dataset, TAG_SHARED_FUNCTIONAL_GROUPS);
    let [shared] = groups.as_mut_slice() else {
        return Err(Error::invalid("missing shared geometry"));
    };
    if shared.get(TAG_PIXEL_MEASURES_SEQUENCE).is_none() {
        return Err(Error::invalid("missing pixel measures"));
    }
    let mut tiles = l.tiles_for_viewport(area, &l.optical_path_ids[0], 0);
    tiles.sort_by_key(|tile| tile.frame_number);
    let first = tiles
        .first()
        .ok_or_else(|| Error::invalid("empty region"))?;
    let last = tiles.last().ok_or_else(|| Error::invalid("empty region"))?;
    let width = last.column + last.width - first.column;
    let height = last.row + last.height - first.row;
    let origin = l.slide_coordinate(first.column, first.row, l.origin.z)?;
    let reader = FrameReader::new(source, Default::default()).map_err(detail)?;
    let numbers: Vec<_> = tiles.iter().map(|tile| tile.frame_number).collect();
    let frames = numbers
        .iter()
        .map(|&n| reader.raw_frame(n - 1))
        .collect::<Result<Vec<_>, _>>()
        .map_err(detail)?;
    let mut target = container(source)?;
    let root = &mut target.dataset;
    root.put(io::ui(TAG_SOP_INSTANCE_UID, sop));
    root.put(io::ui(TAG_SERIES_INSTANCE_UID, series));
    root.put(io::is(TAG_NUMBER_OF_FRAMES, &[frames.len() as i64]));
    root.put(io::ul(
        TAG_TOTAL_PIXEL_MATRIX_COLUMNS,
        &[u32::try_from(width).map_err(detail)?],
    ));
    root.put(io::ul(
        TAG_TOTAL_PIXEL_MATRIX_ROWS,
        &[u32::try_from(height).map_err(detail)?],
    ));
    root.put(io::fl(
        TAG_IMAGED_VOLUME_WIDTH,
        &[l.pixel_spacing_x * width as f64],
    ));
    root.put(io::fl(
        TAG_IMAGED_VOLUME_HEIGHT,
        &[l.pixel_spacing_y * height as f64],
    ));
    root.put(io::seq(
        TAG_TOTAL_PIXEL_MATRIX_ORIGIN_SEQUENCE,
        vec![io::data_set(vec![
            io::ds(TAG_X_OFFSET_SLIDE, &[origin.x]),
            io::ds(TAG_Y_OFFSET_SLIDE, &[origin.y]),
            io::ds(TAG_Z_OFFSET_SLIDE, &[origin.z * 1000.]),
        ])],
    ));
    let mut image_type = root.get_strings(TAG_IMAGE_TYPE).unwrap_or_default();
    let Some(kind) = image_type.first_mut() else {
        return Err(Error::invalid("missing Image Type"));
    };
    *kind = "DERIVED".to_string();
    root.put(io::strings(TAG_IMAGE_TYPE, Vr::CS, &image_type));
    root.remove(PYRAMID_UID);
    let reference = io::data_set(vec![
        io::ui(
            Tag::new(8, 0x1150),
            &io::clean_uid(&source.dataset, TAG_SOP_CLASS_UID),
        ),
        io::ui(Tag::new(8, 0x1155), &l.source.sop_instance_uid),
        io::is(Tag::new(8, 0x1160), &numbers),
    ]);
    let mut derivations = io::sequence(shared, DERIVATION)
        .iter()
        .map(Object::to_data_set)
        .collect::<Vec<_>>();
    derivations.push(io::data_set(vec![io::seq(SOURCE, vec![reference])]));
    shared.put(io::seq(DERIVATION, derivations));
    root.put(io::seq(
        TAG_SHARED_FUNCTIONAL_GROUPS,
        vec![shared.to_data_set()],
    ));
    write(&target, &frames, source.dataset.get(EOT).is_some())
}
