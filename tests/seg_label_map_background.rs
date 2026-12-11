#![cfg(feature = "render")]
#[path = "support/build.rs"]
mod build;
use build::*;
use dicom_rust::object::{self, Tag, Vr, writer};
use dicom_rust::render::{SliceGeometry, Vec3};
use dicom_rust::seg;
use std::collections::BTreeMap;
const STUDY: &str = "1.2.826.0.1.3680043.10.5.1";
const SERIES: &str = "1.2.826.0.1.3680043.10.5.1.1";
const PIXEL_PADDING_VALUE: Tag = Tag::new(0x0028, 0x0120);
const COLUMNS: i64 = 5;
const ROWS: i64 = 6;
fn through_a_file(f: &object::File) -> object::File {
    let bytes = writer::write_file(f).expect("write");
    object::read_file(&bytes)
        .map_err(|(_, e)| e)
        .expect("read back")
}
fn slice(z: f64) -> SliceGeometry {
    let unit = |x, y, z| Vec3 { x, y, z };
    SliceGeometry {
        origin: unit(-10.0, -12.0, z),
        row_dir: unit(1.0, 0.0, 0.0),
        col_dir: unit(0.0, 1.0, 0.0),
        normal: unit(0.0, 0.0, 1.0),
        row_spacing: 0.5,
        col_spacing: 0.75,
        rows: ROWS,
        columns: COLUMNS,
    }
}
fn segment(number: i64, label: &str) -> seg::Segment {
    seg::Segment {
        number,
        label: label.into(),
        algorithm_type: "MANUAL".into(),
        segmented_property_category: seg::generic_roi_category_code(),
        segmented_property_type: seg::generic_roi_type_code(),
        ..Default::default()
    }
}
const CELLS: [&[(i64, i64, u16)]; 2] = [
    &[(0, 0, 0), (1, 0, 0), (4, 5, 7)],
    &[(2, 2, 7), (2, 3, 7), (3, 3, 0)],
];
fn labels(fill: u16, cells: &[(i64, i64, u16)]) -> Vec<u16> {
    let mut out = vec![fill; (ROWS * COLUMNS) as usize];
    for &(x, y, v) in cells {
        out[(y * COLUMNS + x) as usize] = v;
    }
    out
}
fn label_map(fill: u16, padding: Option<u16>) -> seg::Document {
    let mut segments = vec![segment(0, "Liver"), segment(7, "Lesion")];
    if fill != 0 {
        segments.push(segment(i64::from(fill), "Background"));
    }
    seg::Document {
        sop_class_uid: seg::LABEL_MAP_SEGMENTATION_STORAGE.into(),
        sop_instance_uid: "1.2.826.0.1.3680043.10.5.30".into(),
        study_instance_uid: STUDY.into(),
        series_instance_uid: "1.2.826.0.1.3680043.10.5.6".into(),
        frame_of_reference_uid: "1.2.826.0.1.3680043.10.5.5".into(),
        rows: ROWS,
        columns: COLUMNS,
        segmentation_type: seg::SEGMENTATION_TYPE_LABEL_MAP.into(),
        pixel_padding_value: padding,
        segments,
        referenced_images: (1..=2)
            .map(|n| seg::ReferencedImage {
                series_instance_uid: SERIES.into(),
                sop_class_uid: CT_IMAGE.into(),
                sop_instance_uid: format!("{SERIES}.{n}"),
                frames: Vec::new(),
            })
            .collect(),
        frames: (0..2)
            .map(|i| seg::Frame {
                slice_index: i,
                referenced_sop_instance_uid: format!("{SERIES}.{}", i + 1),
                geometry: slice(i as f64 * 2.5),
                label_map: labels(fill, CELLS[i as usize]),
                ..Default::default()
            })
            .collect(),
        content_date: "20240102".into(),
        content_time: "030405".into(),
        ..Default::default()
    }
}
fn frame_masks(doc: &seg::Document) -> BTreeMap<(usize, i64), Vec<(i64, i64)>> {
    let extractor =
        seg::FrameMaskExtractor::new(doc, seg::RoiOptions::default()).expect("extractor");
    let mut out = BTreeMap::new();
    for (i, frame) in doc.frames.iter().enumerate() {
        for m in extractor.masks(frame).expect("masks") {
            let mut cells = Vec::new();
            for y in 0..ROWS {
                for x in 0..COLUMNS {
                    if m.mask.get(x, y) {
                        cells.push((x, y));
                    }
                }
            }
            out.insert((i, m.segment_number), cells);
        }
    }
    out
}
fn expected_masks() -> BTreeMap<(usize, i64), Vec<(i64, i64)>> {
    let mut out: BTreeMap<(usize, i64), Vec<(i64, i64)>> = BTreeMap::new();
    for (i, cells) in CELLS.iter().enumerate() {
        for &(x, y, v) in cells.iter() {
            out.entry((i, i64::from(v))).or_default().push((x, y));
        }
    }
    for cells in out.values_mut() {
        cells.sort_by_key(|&(x, y)| (y, x));
    }
    out
}
#[test]
fn a_non_zero_background_round_trips_and_is_no_segment() {
    let doc = label_map(3, Some(3));
    let f = seg::write(&doc).expect("write label map");
    assert_eq!(f.dataset.get_ints(PIXEL_PADDING_VALUE).ok(), Some(vec![3]));
    assert_eq!(
        f.dataset.get(PIXEL_PADDING_VALUE).map(|e| e.vr()),
        Some(Vr::US)
    );
    let back = through_a_file(&f);
    let read = seg::read(&back.dataset).expect("read label map");
    assert_eq!(read.pixel_padding_value, Some(3));
    assert_eq!(seg::label_map_background(&read), Some(3));
    assert_eq!(read.frames[0].label_map, labels(3, CELLS[0]));
    assert_eq!(frame_masks(&read), expected_masks());
    let roi = seg::to_roi(&read, 0).expect("roi");
    let lesion = roi.mask_at(1).expect("slice 1");
    assert!(lesion.get(2, 2) && lesion.get(2, 3) && !lesion.get(3, 3));
    assert!(!lesion.get(0, 0));
    let (binary, numbers) = seg::to_binary(
        &read,
        &seg::BinaryOptions {
            sop_instance_uid: "1.2.826.0.1.3680043.10.5.31".into(),
            ..Default::default()
        },
    )
    .expect("to binary");
    assert_eq!(numbers, BTreeMap::from([(0, 1), (7, 2)]));
    let labels: Vec<&str> = binary.segments.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(labels, ["Liver", "Lesion"]);
    let voxels: i64 = binary
        .frames
        .iter()
        .map(|f| f.mask.as_ref().map_or(0, |m| m.count()))
        .sum();
    assert_eq!(voxels, 6);
}
#[test]
fn resampling_leaves_the_padding_value_out_and_keeps_segment_zero() {
    let doc =
        seg::read(&through_a_file(&seg::write(&label_map(3, Some(3))).expect("write")).dataset)
            .expect("read");
    let resampler = seg::Resampler::new(&doc, seg::ResampleOptions::default()).expect("resampler");
    let grid = resampler.grid().clone();
    let out = resampler.resample(None, &grid).expect("resample");
    let counts: BTreeMap<i64, i64> = out.segments.iter().map(|s| (s.number, s.voxels)).collect();
    assert_eq!(counts, BTreeMap::from([(0, 3), (7, 3)]));
    let zero = out
        .segments
        .iter()
        .find(|s| s.number == 0)
        .expect("segment 0");
    let masks = zero.masks.as_ref().expect("masks");
    let first = masks[0].as_ref().expect("slice 0");
    assert!(first.get(0, 0) && first.get(1, 0) && !first.get(2, 0));
}
#[test]
fn without_pixel_padding_value_zero_stays_the_background() {
    let mut doc = label_map(0, None);
    doc.segments[0].label = "Background".into();
    let f = seg::write(&doc).expect("write");
    assert!(f.dataset.get(PIXEL_PADDING_VALUE).is_none());
    let read = seg::read(&through_a_file(&f).dataset).expect("read");
    assert_eq!(read.pixel_padding_value, None);
    assert_eq!(seg::label_map_background(&read), Some(0));
    let mut want = expected_masks();
    want.retain(|&(_, number), _| number != 0);
    assert_eq!(frame_masks(&read), want);
}
#[test]
fn a_negative_signed_padding_value_designates_no_background() {
    let mut f = seg::write(&label_map(3, Some(3))).expect("write");
    f.dataset.remove(PIXEL_PADDING_VALUE);
    f.dataset.set_ss(PIXEL_PADDING_VALUE, &[-1]);
    let read = seg::read(&through_a_file(&f).dataset).expect("read");
    assert_eq!(read.pixel_padding_value, None);
    assert_eq!(seg::label_map_background(&read), Some(0));
    f.dataset.set_ss(PIXEL_PADDING_VALUE, &[3]);
    let read = seg::read(&through_a_file(&f).dataset).expect("read");
    assert_eq!(read.pixel_padding_value, Some(3));
}
#[test]
fn a_label_map_made_from_binary_records_its_zero_background() {
    let binary = seg::Document {
        sop_instance_uid: "1.2.826.0.1.3680043.10.5.32".into(),
        rows: ROWS,
        columns: COLUMNS,
        segmentation_type: "BINARY".into(),
        segments: vec![segment(1, "Lesion")],
        frames: vec![seg::Frame {
            segment_number: 1,
            geometry: slice(0.0),
            mask: Some({
                let mut m = dicom_rust::roi::RasterMask::new(COLUMNS, ROWS);
                m.set(1, 1, true);
                m
            }),
            ..Default::default()
        }],
        ..Default::default()
    };
    let (out, _) = seg::to_label_map(
        &binary,
        &seg::LabelMapOptions {
            sop_instance_uid: "1.2.826.0.1.3680043.10.5.33".into(),
            ..Default::default()
        },
    )
    .map_err(|(_, e)| e)
    .expect("to label map");
    assert_eq!(out.pixel_padding_value, Some(0));
}
#[test]
fn a_padding_value_above_a_byte_widens_the_samples() {
    let mut doc = label_map(0, Some(300));
    doc.segments.push(segment(300, "Background"));
    let f = seg::write(&doc).expect("write");
    assert_eq!(
        f.dataset.get_ints(Tag::new(0x0028, 0x0100)).ok(),
        Some(vec![16])
    );
    let read = seg::read(&through_a_file(&f).dataset).expect("read");
    assert_eq!(read.pixel_padding_value, Some(300));
    let masks = frame_masks(&read);
    assert_eq!(masks[&(0, 0)].len(), (ROWS * COLUMNS - 1) as usize);
    assert_eq!(masks[&(0, 7)], vec![(4, 5)]);
}
