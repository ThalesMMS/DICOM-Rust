#![cfg(feature = "render")]
#[path = "support/build.rs"]
mod build;
use build::*;
use dicom_rust::object::{self, Tag, Vr, writer};
use dicom_rust::render::{SliceGeometry, Vec3};
use dicom_rust::seg;
const STUDY: &str = "1.2.826.0.1.3680043.10.6.1";
const SERIES: &str = "1.2.826.0.1.3680043.10.6.1.1";
const TRACKING_ID: Tag = Tag::new(0x0062, 0x0020);
const TRACKING_UID: Tag = Tag::new(0x0062, 0x0021);
const SEGMENT_SEQUENCE: Tag = Tag::new(0x0062, 0x0002);
const COLUMNS: i64 = 4;
const ROWS: i64 = 3;
const LESION_UID: &str = "2.25.123456789012345678901234567890";
fn through_a_file(f: &object::File) -> object::File {
    let bytes = writer::write_file(f).expect("write");
    object::read_file(&bytes)
        .map_err(|(_, e)| e)
        .expect("read back")
}
fn slice(z: f64) -> SliceGeometry {
    let unit = |x, y, z| Vec3 { x, y, z };
    SliceGeometry {
        origin: unit(0.0, 0.0, z),
        row_dir: unit(1.0, 0.0, 0.0),
        col_dir: unit(0.0, 1.0, 0.0),
        normal: unit(0.0, 0.0, 1.0),
        row_spacing: 1.0,
        col_spacing: 1.0,
        rows: ROWS,
        columns: COLUMNS,
    }
}
fn segment(number: i64, label: &str, tracking: Option<(&str, &str)>) -> seg::Segment {
    let (tracking_id, tracking_uid) = tracking.unwrap_or_default();
    seg::Segment {
        number,
        label: label.into(),
        algorithm_type: "MANUAL".into(),
        segmented_property_category: seg::generic_roi_category_code(),
        segmented_property_type: seg::generic_roi_type_code(),
        tracking_id: tracking_id.into(),
        tracking_uid: tracking_uid.into(),
        ..Default::default()
    }
}
fn document(mut segments: Vec<seg::Segment>) -> seg::Document {
    segments.insert(0, segment(0, "Background", None));
    let mut labels = vec![0u16; (ROWS * COLUMNS) as usize];
    for (i, s) in segments.iter().enumerate() {
        labels[1 + 5 * i] = s.number as u16;
    }
    seg::Document {
        sop_class_uid: seg::LABEL_MAP_SEGMENTATION_STORAGE.into(),
        sop_instance_uid: "1.2.826.0.1.3680043.10.6.30".into(),
        study_instance_uid: STUDY.into(),
        series_instance_uid: "1.2.826.0.1.3680043.10.6.6".into(),
        frame_of_reference_uid: "1.2.826.0.1.3680043.10.6.5".into(),
        rows: ROWS,
        columns: COLUMNS,
        segmentation_type: seg::SEGMENTATION_TYPE_LABEL_MAP.into(),
        segments,
        referenced_images: vec![seg::ReferencedImage {
            series_instance_uid: SERIES.into(),
            sop_class_uid: CT_IMAGE.into(),
            sop_instance_uid: format!("{SERIES}.1"),
            frames: Vec::new(),
        }],
        frames: vec![seg::Frame {
            slice_index: 0,
            referenced_sop_instance_uid: format!("{SERIES}.1"),
            geometry: slice(0.0),
            label_map: labels,
            ..Default::default()
        }],
        content_date: "20261207".into(),
        content_time: "101500".into(),
        ..Default::default()
    }
}
#[test]
fn mixed_series_references_round_trip_with_frame_only_derivations() {
    let mut doc = document(vec![segment(1, "Test", None)]);
    let mut known = doc.referenced_images[0].clone();
    known.frames = vec![1];
    let mut resolved = known.clone();
    resolved.series_instance_uid.clear();
    resolved.frames = vec![2];
    let mut unknown = known.clone();
    unknown.series_instance_uid.clear();
    unknown.sop_instance_uid = "2.25.991".into();
    unknown.frames = vec![3, 7];
    doc.referenced_images = vec![resolved, known, unknown];
    let frame = doc.frames[0].clone();
    doc.frames = [1, 2, 3, 7]
        .into_iter()
        .enumerate()
        .map(|(i, n)| seg::Frame {
            slice_index: i as i64,
            geometry: slice(i as f64),
            referenced_sop_instance_uid: if n > 2 {
                "2.25.991".into()
            } else {
                format!("{SERIES}.1")
            },
            referenced_frame_number: n,
            ..frame.clone()
        })
        .collect();
    let file = through_a_file(&seg::write(&doc).unwrap());
    let groups = file.dataset.get_sequence(Tag::new(8, 0x1115)).unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(
        groups[0].get_uid(Tag::new(0x20, 0xe)).as_deref(),
        Some(SERIES)
    );
    let read = seg::read(&file.dataset).unwrap();
    assert_eq!(read.frames[3].referenced_frame_number, 7);
    let unknown = read
        .referenced_images
        .iter()
        .find(|r| r.sop_instance_uid == "2.25.991")
        .unwrap();
    assert!(unknown.series_instance_uid.is_empty());
    assert_eq!(unknown.sop_class_uid, CT_IMAGE);
    assert_eq!(unknown.frames, [3, 7]);
    assert!(seg::write(&read).is_ok());
    let mut missing = doc.clone();
    missing.referenced_images[2].sop_class_uid.clear();
    assert!(seg::write(&missing).is_err());
    doc.referenced_images[0].series_instance_uid = "2.25.999".into();
    assert!(seg::write(&doc).is_err());
}
#[test]
fn the_tracking_pair_round_trips_and_an_untracked_segment_has_none() {
    let doc = document(vec![
        segment(1, "Lesion", Some(("Lesion A", LESION_UID))),
        segment(2, "Liver", None),
    ]);
    let f = seg::write(&doc).expect("write");
    let items = f.dataset.get_sequence(SEGMENT_SEQUENCE).unwrap_or_default();
    assert_eq!(items.len(), 3);
    let lesion = &items[1];
    assert_eq!(lesion.get(TRACKING_ID).map(|e| e.vr()), Some(Vr::LO));
    assert_eq!(lesion.get(TRACKING_UID).map(|e| e.vr()), Some(Vr::UI));
    for untracked in [&items[0], &items[2]] {
        assert!(untracked.get(TRACKING_ID).is_none());
        assert!(untracked.get(TRACKING_UID).is_none());
    }
    let back = through_a_file(&f);
    let read = seg::read(&back.dataset).expect("read");
    assert_eq!(read.segments[1].tracking_id, "Lesion A");
    assert_eq!(read.segments[1].tracking_uid, LESION_UID);
    assert_eq!(read.segments[2].tracking_id, "");
    assert_eq!(read.segments[2].tracking_uid, "");
    let (binary, _) = seg::to_binary(
        &read,
        &seg::BinaryOptions {
            sop_instance_uid: "1.2.826.0.1.3680043.10.6.31".into(),
            ..Default::default()
        },
    )
    .expect("to binary");
    let lesion = binary
        .segments
        .iter()
        .find(|s| s.label == "Lesion")
        .expect("lesion segment");
    assert_eq!(lesion.tracking_uid, LESION_UID);
    assert_eq!(lesion.tracking_id, "Lesion A");
}
#[test]
fn half_a_pair_or_a_bad_uid_is_refused() {
    for (tracking, needle) in [
        (("Lesion A", ""), "without a Tracking UID"),
        (("", LESION_UID), "without a Tracking ID"),
        (("Lesion A", "not-a-uid"), "is not a valid UID"),
        (("A\\B", LESION_UID), "not a valid LO value"),
    ] {
        let doc = document(vec![segment(1, "Lesion", Some(tracking))]);
        let err = seg::write(&doc).expect_err("half a tracking pair");
        assert!(err.to_string().contains(needle), "{err} lacks {needle:?}");
    }
    let s = segment(1, "Lesion", Some(("Lesion A", LESION_UID)));
    assert!(s.validate_tracking().is_ok());
    assert!(segment(1, "Lesion", None).validate_tracking().is_ok());
}
