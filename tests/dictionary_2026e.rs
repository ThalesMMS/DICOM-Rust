use dicom_rust::dictionary::uid::{self, StorageCategory};
use dicom_rust::object::{Tag, Vr, dict};
#[test]
fn the_tag_dictionary_is_at_2026e() {
    assert_eq!(dict::EDITION, "2026e");
    assert_eq!(uid::STORAGE_CATALOG_EDITION, "2026e");
    let total = Tag::new(0x0020, 0x9168);
    assert_eq!(dict::by_tag(total).map(|e| e.vr), Some(Vr::UL));
    assert_eq!(dict::vm(total), Some("1"));
    assert_eq!(
        dict::by_keyword("TotalNumberOfFramesInConcatenation"),
        Some((total, "TotalNumberOfFramesInConcatenation"))
    );
    for tag in [
        Tag::new(0x0010, 0x0047),
        Tag::new(0x0014, 0x4106),
        Tag::new(0x0014, 0x6025),
    ] {
        assert_eq!(dict::vm(tag), Some("1"), "{tag}");
    }
}
#[test]
fn ct_for_processing_classes_are_registered() {
    for (class, keyword) in [
        ("1.2.840.10008.5.1.4.1.1.2.3", "CTImageStorageForProcessing"),
        (
            "1.2.840.10008.5.1.4.1.1.2.4",
            "EnhancedCTImageStorageForProcessing",
        ),
        (
            "1.2.840.10008.5.1.4.1.1.2.5",
            "LegacyConvertedEnhancedCTImageStorageForProcessing",
        ),
    ] {
        let entry = uid::by_uid(class);
        assert_eq!(entry.map(|e| e.keyword), Some(keyword), "{class}");
        assert_eq!(entry.map(|e| e.typ), Some(uid::Type::SOP_CLASS));
        assert_eq!(uid::by_keyword(keyword).map(|e| e.uid), Some(class));
        let storage = uid::lookup_storage_sop_class(class);
        assert_eq!(storage.map(|s| s.keyword), Some(keyword));
        assert_eq!(storage.map(|s| s.category), Some(StorageCategory::Image));
    }
}
#[test]
fn rt_dose_and_parametric_map_are_image_storage() {
    for (class, modality) in [
        ("1.2.840.10008.5.1.4.1.1.481.2", "RTDOSE"),
        ("1.2.840.10008.5.1.4.1.1.30", ""),
    ] {
        let storage = uid::lookup_storage_sop_class(class);
        assert_eq!(storage.map(|s| s.category), Some(StorageCategory::Image));
        assert_eq!(storage.map(|s| s.modality), Some(modality));
    }
    let subset = uid::storage_scu_subset::<&str>(&[]);
    for class in [
        "1.2.840.10008.5.1.4.1.1.481.2",
        "1.2.840.10008.5.1.4.1.1.30",
    ] {
        assert!(subset.iter().any(|u| u == class), "{class}");
    }
}
#[cfg(feature = "render")]
mod bspline_names {
    use dicom_rust::registration::{BSpline, Matrix3, Transform, read_itk_text, write_itk_text};
    use dicom_rust::render::Vec3;
    fn bspline_text(name: &str) -> String {
        let b = BSpline::new(
            [4, 4, 4],
            Vec3::ZERO,
            Vec3::new(1.0, 1.0, 1.0),
            Matrix3::identity(),
        );
        assert!(b.is_ok(), "{:?}", b.err());
        let b = b.ok().unwrap_or_default();
        let text = write_itk_text(Some(&b as &dyn Transform));
        assert!(text.is_ok(), "{:?}", text.err());
        let text = text.unwrap_or_default();
        assert!(text.contains("Transform: BSplineTransform_double_3_3\n"));
        text.replace(
            "Transform: BSplineTransform_double_3_3\n",
            &format!("Transform: {name}\n"),
        )
    }
    #[test]
    fn a_cubic_spline_order_reads_like_the_four_token_name() {
        for name in [
            "BSplineTransform_double_3_3",
            "BSplineTransform_double_3_3_3",
        ] {
            let read = read_itk_text(bspline_text(name).as_bytes());
            assert!(read.is_ok(), "{name}: {:?}", read.err());
            assert_eq!(read.map(|t| t.len()).ok(), Some(1));
        }
    }
    #[test]
    fn another_spline_order_is_named_in_the_error() {
        for order in ["1", "2", "5"] {
            let name = format!("BSplineTransform_double_3_3_{order}");
            let err = read_itk_text(bspline_text(&name).as_bytes())
                .err()
                .map(|e| e.to_string())
                .unwrap_or_default();
            assert!(
                err.contains(&format!("B-spline order \"{order}\"")),
                "{name}: {err}"
            );
        }
    }
}
