use dicom_rust::{
    mrdiffusion::{direction_frame, read},
    object::open_file,
};
#[test]
#[ignore = "DICOM_RUST_DTI_CASES must point to the external diffusion test cases"]
fn real_directions() {
    let path = std::path::PathBuf::from(std::env::var_os("DICOM_RUST_DTI_CASES").unwrap());
    use dicom_rust::mrdiffusion::{
        TensorEncoding, TensorGeometry, TensorOptions, TensorVolume, fit_tensor,
        read_tensor_encoding,
    };
    let base = TensorVolume {
        geometry: TensorGeometry {
            size: [3, 1, 1],
            spacing: dicom_rust::render::Vec3 {
                x: 1.,
                y: 1.,
                z: 1.,
            },
            direction: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            frame_of_reference_uid: "2.25.1".into(),
            ..Default::default()
        },
        encoding: TensorEncoding {
            axes: "patient-lps".into(),
            ..Default::default()
        },
        signals: vec![1000.; 3],
        sources: vec![],
    };
    let mut groups = std::collections::BTreeMap::new();
    let mut count = 0;
    for line in std::fs::read_to_string(path.join("cases")).unwrap().lines() {
        let mut parts = line.split_whitespace();
        let name = parts.next().unwrap();
        let file = open_file(path.join(name)).unwrap();
        let frame = read(Some(&file.dataset), 0).unwrap();
        assert!(
            frame.has_direction && frame.direction_frame == direction_frame::PATIENT,
            "{name} {frame:?}"
        );
        let expected: Vec<f64> = parts.map(|s| s.parse().unwrap()).collect();
        let err = |sign: f64| {
            (0..3)
                .map(|i| (frame.direction[i] - sign * expected[i]).abs())
                .fold(0., f64::max)
        };
        assert!(
            err(1.).min(err(-1.)) < 0.00001,
            "{name} {:?} {expected:?}",
            frame.direction
        );
        let group = name.rsplit_once('-').unwrap().0;
        let stack = groups
            .entry(group.to_owned())
            .or_insert_with(|| vec![base.clone()]);
        let mut v = base.clone();
        v.encoding = read_tensor_encoding(Some(&file.dataset), 0)
            .unwrap_or_else(|e| panic!("{name} {e} {frame:?}"));
        for (s, g) in v.signals.iter_mut().zip(expected) {
            *s = (1000. * (-frame.b_value * (0.0004 + 0.0012 * g * g)).exp()) as f32;
        }
        stack.push(v);
        count += 1;
    }
    assert_eq!(groups.len(), 4);
    for (name, stack) in groups {
        let result = fit_tensor(&stack, &TensorOptions::default()).unwrap();
        let rgb: Vec<_> = result.voxels.iter().map(|v| v.rgb).collect();
        println!("{name} {rgb:?}");
        assert_eq!(rgb, [[180, 0, 0], [0, 180, 0], [0, 0, 180]]);
    }
    println!("{count} directions");
    assert_eq!(count, 50);
}
use dicom_rust::object::{Object, Tag, Vr};
fn text(ds: &mut Object, g: u16, e: u16, vr: Vr, value: &str) {
    ds.set_strings(
        Tag::new(g, e),
        vr,
        &value.split('\\').map(str::to_owned).collect::<Vec<_>>(),
    )
    .unwrap();
}
#[test]
fn vendor_axis_signs_and_refusals() {
    for ge in [true, false] {
        let mut ds = Object::new();
        text(&mut ds, 8, 0x16, Vr::UI, "1.2.840.10008.5.1.4.1.1.4");
        text(&mut ds, 8, 8, Vr::CS, r"ORIGINAL\PRIMARY\OTHER");
        text(&mut ds, 0x18, 0x5100, Vr::CS, "HFS");
        text(&mut ds, 0x18, 0x1312, Vr::CS, "COL");
        ds.set_ds(Tag::new(0x20, 0x37), &[0.8, 0.6, 0., -0.6, 0.8, 0.])
            .unwrap();
        if ge {
            text(&mut ds, 8, 0x70, Vr::LO, "GE MEDICAL SYSTEMS");
            text(&mut ds, 8, 0x1090, Vr::LO, "SIGNA Pioneer");
            text(&mut ds, 0x18, 0x1020, Vr::LO, r"28\LX\MR29.1_EA_2039.g");
            text(&mut ds, 0x43, 0x10, Vr::LO, "GEMS_PARM_01");
            text(&mut ds, 0x19, 0x10, Vr::LO, "GEMS_ACQU_01");
            ds.set_is(Tag::new(0x43, 0x1039), &[1000]).unwrap();
            ds.set_fd(Tag::new(0x18, 0x9087), &[1000.]);
            for (e, x) in [(0xbb, -0.48), (0xbc, 0.36), (0xbd, 0.8)] {
                ds.set_ds(Tag::new(0x19, 0x1000 + e), &[x]).unwrap();
            }
        } else {
            text(&mut ds, 8, 0x70, Vr::LO, "Philips");
            text(&mut ds, 8, 0x1090, Vr::LO, "Ingenia Elition X");
            text(&mut ds, 0x18, 0x1020, Vr::LO, r"5.7.1\5.7.1.2");
            text(&mut ds, 0x2001, 0x10, Vr::LO, "Philips Imaging DD 001");
            text(&mut ds, 0x2005, 0x10, Vr::LO, "Philips MR Imaging DD 001");
            ds.set_fl(Tag::new(0x2001, 0x1003), &[1000.]);
            for (e, x) in [(0xb0, 0.6), (0xb1, 0.), (0xb2, 0.8)] {
                ds.set_fl(Tag::new(0x2005, 0x1000 + e), &[x]);
            }
        }
        let f = read(Some(&ds), 0).unwrap();
        assert_eq!(f.direction_frame, direction_frame::PATIENT);
        assert!(f.has_direction);
        for (got, want) in f.direction.into_iter().zip([0.6, 0., 0.8]) {
            assert!((got - want).abs() < 1e-6);
        }
        for (e, value) in [(0x1312, "ROW"), (0x5100, "FFS"), (0x1020, "other")] {
            let mut other = ds.clone();
            text(&mut other, 0x18, e, Vr::LO, value);
            let f = read(Some(&other), 0).unwrap();
            assert!(!f.has_direction || f.direction_frame != direction_frame::PATIENT);
        }
    }
}
