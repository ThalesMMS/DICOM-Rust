use dicom_rust::display::{Frame, GrayImage, PixelFormat};
use dicom_rust::gsps::{
    self, DisplayedArea, GraphicAnnotation, ImageState, Point2D, ReferencedImage, RenderOptions,
    SpatialTransform, State,
};
use serde_json::Value;
const IMAGE_SOP: &str = "1.2.826.0.1.3680043.10.1010.475.1.1";
const CT: &str = "1.2.840.10008.5.1.4.1.1.2";
fn reference() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/gsps_geometry/reference.json"
    );
    serde_json::from_slice(&std::fs::read(path).expect("reference set")).expect("reference json")
}
fn bytes(v: &Value) -> Vec<u8> {
    v.as_array()
        .expect("array")
        .iter()
        .map(|x| x.as_u64().expect("byte") as u8)
        .collect()
}
fn pair(v: &Value) -> (f64, f64) {
    (v[0].as_f64().expect("x"), v[1].as_f64().expect("y"))
}
fn point(units: &str, at: (f64, f64)) -> GraphicAnnotation {
    let mut a = GraphicAnnotation::default();
    a.layer_name = "MARKS".into();
    a.graphic_type = gsps::GRAPHIC_TYPE_POINT.into();
    a.graphic_units = units.into();
    a.polyline = vec![Point2D::new(at.0, at.1)];
    a
}
fn state(case: &Value, columns: i64, rows: i64, annotations: Vec<GraphicAnnotation>) -> State {
    let reference = ReferencedImage {
        series_instance_uid: "1.2.826.0.1.3680043.10.1010.475.1".into(),
        sop_class_uid: CT.into(),
        sop_instance_uid: IMAGE_SOP.into(),
        frames: Vec::new(),
    };
    let mut state = State {
        sop_instance_uid: "1.2.826.0.1.3680043.10.1010.475.2.1".into(),
        study_instance_uid: "1.2.826.0.1.3680043.10.1010.475".into(),
        series_instance_uid: "1.2.826.0.1.3680043.10.1010.475.2".into(),
        content_label: "REFERENCE".into(),
        referenced_images: vec![reference],
        spatial_transform: SpatialTransform {
            rotation_degrees: case["rotation"].as_i64().expect("rotation"),
            flip_horizontal: case["flip"].as_bool().expect("flip"),
        },
        presentation_lut_shape: gsps::PRESENTATION_LUT_IDENTITY.into(),
        graphic_annotations: annotations,
        ..State::default()
    };
    let corners: Vec<i64> = match case["area"].as_array() {
        Some(area) => area.iter().map(|v| v.as_i64().expect("corner")).collect(),
        None => vec![1, 1, columns, rows],
    };
    state.displayed_area = DisplayedArea {
        defined: true,
        top_left_x: corners[0],
        top_left_y: corners[1],
        bottom_right_x: corners[2],
        bottom_right_y: corners[3],
        presentation_size_mode: gsps::PRESENTATION_SIZE_SCALE_TO_FIT.into(),
        pixel_aspect_ratio: vec![1, 1],
        ..DisplayedArea::default()
    };
    state.displayed_areas = vec![state.displayed_area.clone()];
    let file = gsps::write(Some(&state)).expect("write the state");
    gsps::read(Some(&file.dataset)).expect("read the state back")
}
fn render(image: &[u8], columns: i64, rows: i64, state: &State, annotations: bool) -> GrayImage {
    let frame = Frame {
        rows,
        columns,
        pixels: image,
        format: PixelFormat {
            bits_allocated: 8,
            bits_stored: 8,
            high_bit: 7,
            signed: false,
            big_endian: false,
        },
        modality: Default::default(),
        voi: Default::default(),
    };
    let target = ImageState {
        sop_instance_uid: IMAGE_SOP.into(),
        frame_number: 1,
        rows,
        columns,
    };
    let opts = RenderOptions {
        no_annotations: !annotations,
        ..RenderOptions::default()
    };
    gsps::render(&frame, Some(state), &target, &opts).expect("render")
}
fn mark_centre(plain: &GrayImage, marked: &GrayImage) -> Option<(f64, f64)> {
    let (mut sx, mut sy, mut n) = (0.0, 0.0, 0.0);
    for y in 0..plain.height {
        for x in 0..plain.width {
            if plain.pixels[y * plain.width + x] != marked.pixels[y * plain.width + x] {
                sx += x as f64 + 0.5;
                sy += y as f64 + 0.5;
                n += 1.0;
            }
        }
    }
    (n > 0.0).then(|| (sx / n, sy / n))
}
#[test]
fn rotation_flip_area_and_both_units_match_the_reference_set() {
    let set = reference();
    let (columns, rows) = (
        set["columns"].as_i64().expect("columns"),
        set["rows"].as_i64().expect("rows"),
    );
    let image = bytes(&set["image"]);
    let cases = set["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 16);
    for case in cases {
        let name = case["name"].as_str().expect("name");
        let plain_state = state(case, columns, rows, Vec::new());
        let plain = render(&image, columns, rows, &plain_state, true);
        assert_eq!(
            (plain.width as u64, plain.height as u64),
            (
                case["width"].as_u64().expect("width"),
                case["height"].as_u64().expect("height")
            ),
            "{name}: size"
        );
        assert_eq!(plain.pixels, bytes(&case["pixels"]), "{name}: pixels");
        for (units, at, shown) in [
            (
                gsps::ANNOTATION_UNITS_PIXEL,
                pair(&case["pixel_point"]),
                pair(&case["pixel_point_shown"]),
            ),
            (
                gsps::ANNOTATION_UNITS_DISPLAY,
                pair(&case["display_point"]),
                pair(&case["display_point_shown"]),
            ),
        ] {
            let marked_state = state(case, columns, rows, vec![point(units, at)]);
            let marked = render(&image, columns, rows, &marked_state, true);
            let centre = mark_centre(&plain, &marked)
                .unwrap_or_else(|| panic!("{name}: the {units} point drew nothing"));
            assert!(
                (centre.0 - shown.0).abs() <= 0.5 && (centre.1 - shown.1).abs() <= 0.5,
                "{name}: {units} point shown at {centre:?}, reference {shown:?}"
            );
            let without = render(&image, columns, rows, &marked_state, false);
            assert_eq!(without.pixels, plain.pixels, "{name}: without annotations");
        }
    }
}
#[test]
#[ignore = "set DICOM_RUST_DCMTK_GSPS to the output directory of tests/data/gsps_geometry/dcmtk.py"]
fn dcmtk_written_states_match_product_rasters_exactly() {
    let root = std::path::PathBuf::from(std::env::var_os("DICOM_RUST_DCMTK_GSPS").unwrap());
    let pixels: Vec<u8> = (0..=255).collect();
    for rotation in [0, 90, 180, 270] {
        for flip in ["Y", "N"] {
            let name = format!("{rotation}{flip}");
            let data = std::fs::read(root.join(format!("{name}.dcm"))).unwrap();
            let file = dicom_rust::object::read_file(&data)
                .map_err(|(_, e)| e)
                .unwrap();
            let state = gsps::read(Some(&file.dataset)).unwrap();
            let rendered = render(&pixels, 32, 8, &state, false);
            let expected = std::fs::read(root.join(format!("{name}.pgm"))).unwrap();
            let header = format!("P5\n{} {} 255\n", rendered.width, rendered.height);
            assert_eq!(
                expected
                    .strip_prefix(header.as_bytes())
                    .expect("PGM dimensions"),
                rendered.pixels,
                "{name}"
            );
        }
    }
}
