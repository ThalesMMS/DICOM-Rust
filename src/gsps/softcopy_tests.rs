use super::*;
use crate::gsps::{self, DisplayedArea, GraphicAnnotation, Point2D, SpatialTransform};
use crate::object::Vr;
const CT: &str = "1.2.840.10008.5.1.4.1.1.2";
const IMAGE: &str = "1.2.826.0.1.3680043.10.1561.475.1.1";
const OTHER_IMAGE: &str = "1.2.826.0.1.3680043.10.1561.475.3.1";
fn reference(sop: &str) -> ReferencedImage {
    ReferencedImage {
        series_instance_uid: "1.2.826.0.1.3680043.10.1561.475.1".into(),
        sop_class_uid: CT.into(),
        sop_instance_uid: sop.into(),
        frames: Vec::new(),
    }
}
fn grayscale() -> Object {
    let area = DisplayedArea {
        defined: true,
        top_left_x: 3,
        top_left_y: 2,
        bottom_right_x: 20,
        bottom_right_y: 10,
        presentation_size_mode: gsps::PRESENTATION_SIZE_SCALE_TO_FIT.into(),
        pixel_aspect_ratio: vec![1, 1],
        ..DisplayedArea::default()
    };
    let state = State {
        sop_instance_uid: "1.2.826.0.1.3680043.10.1561.475.2.1".into(),
        study_instance_uid: "1.2.826.0.1.3680043.10.1561.475".into(),
        series_instance_uid: "1.2.826.0.1.3680043.10.1561.475.2".into(),
        content_label: "SOFTCOPY".into(),
        referenced_images: vec![reference(IMAGE)],
        spatial_transform: SpatialTransform {
            rotation_degrees: 90,
            flip_horizontal: true,
        },
        displayed_area: area.clone(),
        displayed_areas: vec![area],
        presentation_lut_shape: gsps::PRESENTATION_LUT_IDENTITY.into(),
        graphic_annotations: vec![GraphicAnnotation {
            layer_name: "NOTES".into(),
            graphic_type: gsps::GRAPHIC_TYPE_POINT.into(),
            graphic_units: gsps::ANNOTATION_UNITS_PIXEL.into(),
            polyline: vec![Point2D::new(5.0, 6.0)],
            ..GraphicAnnotation::default()
        }],
        ..State::default()
    };
    gsps::write(Some(&state)).expect("write").dataset
}
fn of_class(class: SoftcopyClass) -> Object {
    let mut obj = grayscale();
    obj.put(dio::ui(dio::TAG_SOP_CLASS_UID, class.sop_class_uid()));
    obj
}
fn shared_modules_read(s: &SoftcopyState) {
    assert_eq!(s.state.spatial_transform.rotation_degrees, 90);
    assert!(s.state.spatial_transform.flip_horizontal);
    assert_eq!(s.state.displayed_area.top_left_x, 3);
    assert_eq!(s.state.displayed_area.bottom_right_y, 10);
    assert_eq!(s.state.graphic_annotations.len(), 1);
    assert_eq!(s.state.content_label, "SOFTCOPY");
    assert_eq!(s.state.sop_class_uid, s.class.sop_class_uid());
}
#[test]
fn every_class_is_recognised_by_its_uid_and_only_grayscale_is_written() {
    for class in SoftcopyClass::ALL {
        assert_eq!(SoftcopyClass::of(class.sop_class_uid()), Some(class));
        assert_eq!(class.written(), class == SoftcopyClass::Grayscale);
        assert!(!class.modules().is_empty());
        assert!(!class.name().is_empty() && !class.short_name().is_empty());
    }
    assert_eq!(SoftcopyClass::of(CT), None);
    assert_eq!(SoftcopyClass::of("1.2.840.10008.5.1.4.1.1.11.6"), None);
}
#[test]
fn the_module_table_says_what_each_class_leaves_unread() {
    let unread = |class: SoftcopyClass| -> Vec<&'static str> {
        class
            .modules()
            .iter()
            .filter(|m| m.handling == Handling::NotRead)
            .map(|m| m.module)
            .collect()
    };
    assert_eq!(unread(SoftcopyClass::Grayscale), ["Mask"]);
    assert_eq!(unread(SoftcopyClass::Color), ["ICC Profile"]);
    assert_eq!(
        unread(SoftcopyClass::PseudoColor),
        ["Mask", "Palette Color Lookup Table", "ICC Profile"]
    );
    assert_eq!(
        unread(SoftcopyClass::Blending),
        [
            "Presentation State Blending",
            "Palette Color Lookup Table",
            "ICC Profile"
        ]
    );
    assert_eq!(
        unread(SoftcopyClass::XaXrfGrayscale),
        [
            "XA/XRF Presentation State Mask",
            "XA/XRF Presentation State Shutter",
            "XA/XRF Presentation State Presentation"
        ]
    );
    assert_eq!(
        unread(SoftcopyClass::AdvancedBlending),
        [
            "Advanced Blending Presentation State",
            "Advanced Blending Presentation State Display",
            "ICC Profile"
        ]
    );
    for class in SoftcopyClass::ALL {
        for module in [
            "Displayed Area",
            "Spatial Transformation",
            "Graphic Annotation",
            "Graphic Layer",
        ] {
            assert!(
                class
                    .modules()
                    .iter()
                    .any(|m| m.module == module && m.handling == Handling::Read),
                "{class:?} {module}"
            );
        }
    }
}
#[test]
fn a_grayscale_state_reads_whole_and_the_same_as_read() {
    let obj = grayscale();
    let s = read_softcopy(Some(&obj)).expect("read");
    assert_eq!(s.class, SoftcopyClass::Grayscale);
    assert!(s.complete());
    shared_modules_read(&s);
    let plain = gsps::read(Some(&obj)).expect("read");
    assert_eq!(plain.referenced_images, s.state.referenced_images);
    assert_eq!(plain.graphic_annotations, s.state.graphic_annotations);
}
#[test]
fn a_color_state_reads_its_shared_modules_and_names_the_profile() {
    let mut obj = of_class(SoftcopyClass::Color);
    let s = read_softcopy(Some(&obj)).expect("read");
    assert_eq!(s.class, SoftcopyClass::Color);
    assert!(s.complete(), "{:?}", s.not_read);
    obj.put(dio::raw(TAG_ICC_PROFILE, Vr::OB, vec![0; 128]));
    obj.put(dio::cs(TAG_COLOR_SPACE, "SRGB"));
    let s = read_softcopy(Some(&obj)).expect("read");
    assert_eq!(s.not_read, [NOT_READ_ICC_PROFILE, NOT_READ_COLOR_SPACE]);
    shared_modules_read(&s);
    assert_eq!(s.state.referenced_images, [reference(IMAGE)]);
    assert!(
        gsps::read(Some(&obj))
            .unwrap_err()
            .is(Kind::UnsupportedSopClass)
    );
}
#[test]
fn a_pseudo_color_state_always_names_its_palette() {
    let mut obj = of_class(SoftcopyClass::PseudoColor);
    obj.put(dio::us(TAG_PALETTE[0], &[256, 0, 16]));
    obj.put(dio::seq(TAG_MASK_SUBTRACTION_SEQUENCE, Vec::new()));
    let s = read_softcopy(Some(&obj)).expect("read");
    assert_eq!(s.not_read, [NOT_READ_PALETTE, NOT_READ_MASK]);
    shared_modules_read(&s);
    let bare = read_softcopy(Some(&of_class(SoftcopyClass::PseudoColor))).expect("read");
    assert_eq!(bare.not_read, [NOT_READ_PALETTE]);
}
#[test]
fn an_xa_xrf_state_names_its_mask_and_frame_modules() {
    let mut obj = of_class(SoftcopyClass::XaXrfGrayscale);
    obj.put(dio::seq(TAG_MASK_SUBTRACTION_SEQUENCE, Vec::new()));
    obj.put(dio::seq(TAG_FRAME_DISPLAY_SHUTTER_SEQUENCE, Vec::new()));
    obj.put(dio::seq(TAG_PIXEL_SHIFT_SEQUENCE, Vec::new()));
    let s = read_softcopy(Some(&obj)).expect("read");
    assert_eq!(
        s.not_read,
        [NOT_READ_MASK, NOT_READ_FRAME_SHUTTER, NOT_READ_PIXEL_SHIFT]
    );
    shared_modules_read(&s);
}
#[test]
fn a_blending_state_references_its_underlying_images_only() {
    let mut obj = of_class(SoftcopyClass::Blending);
    let set = |position: &str, sop: &str| {
        dio::data_set(vec![
            dio::cs(TAG_BLENDING_POSITION, position),
            dio::seq(
                TAG_REFERENCED_SERIES_SEQUENCE,
                vec![dio::data_set(vec![
                    dio::ui(
                        dio::TAG_SERIES_INSTANCE_UID,
                        "1.2.826.0.1.3680043.10.1561.475.1",
                    ),
                    dio::seq(
                        TAG_REFERENCED_IMAGE_SEQUENCE,
                        vec![dio::data_set(vec![
                            dio::ui(dio::TAG_REF_SOP_CLASS_UID, CT),
                            dio::ui(dio::TAG_REF_SOP_INSTANCE_UID, sop),
                        ])],
                    ),
                ])],
            ),
        ])
    };
    obj.put(dio::seq(
        TAG_BLENDING_SEQUENCE,
        vec![set("SUPERIMPOSED", OTHER_IMAGE), set("UNDERLYING", IMAGE)],
    ));
    let s = read_softcopy(Some(&obj)).expect("read");
    assert_eq!(s.class, SoftcopyClass::Blending);
    assert!(s.class.blends());
    assert_eq!(s.state.referenced_images, [reference(IMAGE)]);
    assert_eq!(s.not_read, [NOT_READ_BLENDING, NOT_READ_RELATIVE_OPACITY]);
    shared_modules_read(&s);
    let advanced = read_softcopy(Some(&of_class(SoftcopyClass::AdvancedBlending))).expect("read");
    assert_eq!(
        advanced.not_read,
        [NOT_READ_ADVANCED_BLENDING, NOT_READ_BLENDING_DISPLAY]
    );
}
#[test]
fn another_class_is_refused_by_name() {
    let mut obj = grayscale();
    obj.put(dio::ui(dio::TAG_SOP_CLASS_UID, CT));
    let err = read_softcopy(Some(&obj)).unwrap_err();
    assert!(err.is(Kind::UnsupportedSopClass));
    assert!(read_softcopy(None).is_err());
}
