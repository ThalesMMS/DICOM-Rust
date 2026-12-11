use super::*;
use crate::roi::calcium::protocol::{Limitation, Parameter, Protocol, acquisition_kvp};
const TOLERANCE: f64 = 1e-9;
const COLUMNS: i64 = 20;
const ROWS: i64 = 16;
fn block(slice: &mut [f32], x: std::ops::Range<i64>, y: std::ops::Range<i64>, hu: f32) {
    for row in y {
        for column in x.clone() {
            slice[(row * COLUMNS + column) as usize] = hu;
        }
    }
}
fn phantom() -> Vec<Vec<f32>> {
    let mut slices = vec![vec![40.0f32; (COLUMNS * ROWS) as usize]; 4];
    block(&mut slices[0], 1..4, 1..2, 500.0);
    block(&mut slices[0], 10..15, 1..3, 129.0);
    block(&mut slices[0], 2..4, 10..12, 200.0);
    block(&mut slices[0], 4..6, 12..14, 200.0);
    block(&mut slices[1], 4..8, 4..8, 150.0);
    block(&mut slices[1], 5..6, 5..6, 250.0);
    block(&mut slices[1], 14..17, 4..8, 350.0);
    block(&mut slices[2], 5..7, 5..7, 450.0);
    block(&mut slices[3], 10..12, 12..14, 130.0);
    slices
}
fn geometry(increment: f64) -> Geometry {
    Geometry {
        columns: COLUMNS,
        rows: ROWS,
        pixel_spacing: [0.5, 0.5],
        slice_positions: (0..4).map(|z| f64::from(z) * increment).collect(),
        slice_thickness_mm: increment,
    }
}
fn analyse(increment: f64, opts: Options) -> Analysis {
    let slices = phantom();
    let mut read = slice_values(&slices);
    detect(None, &geometry(increment), Some(&mut read), opts).unwrap()
}
fn close(got: f64, want: f64, what: &str) {
    assert!(
        (got - want).abs() <= TOLERANCE,
        "{what}: got {got}, want {want}"
    );
}
fn check(score: &VesselScore, lesions: i64, agatston: f64, volume: f64, mass: f64) {
    let name = score.vessel.as_str();
    assert_eq!(score.lesions, lesions, "{name} lesions");
    close(score.agatston, agatston, &format!("{name} Agatston"));
    close(score.volume_mm3, volume, &format!("{name} volume"));
    close(score.mass_mg, mass, &format!("{name} mass"));
}
fn assign_phantom(analysis: &mut Analysis) {
    assert_eq!(analysis.assign_group(1, LAD).unwrap(), 2);
    analysis.assign(2, RCA).unwrap();
    analysis.assign(4, LCX).unwrap();
}
#[test]
fn the_phantom_lesions_have_their_hand_computed_components() {
    let analysis = analyse(3.0, Options::default());
    close(analysis.increment_mm, 3.0, "increment");
    close(analysis.normalization_factor, 1.0, "normalization");
    let want = [
        (0, 0, 2.0, 200.0, 2, 4.0, 6.0, 200.0),
        (1, 1, 4.0, 250.0, 2, 8.0, 12.0, 156.25),
        (1, 2, 3.0, 350.0, 3, 9.0, 9.0, 350.0),
        (2, 1, 1.0, 450.0, 4, 4.0, 3.0, 450.0),
        (3, 4, 1.0, 130.0, 1, 1.0, 3.0, 130.0),
    ];
    assert_eq!(analysis.lesions.len(), want.len(), "{:?}", analysis.lesions);
    for (lesion, w) in analysis.lesions.iter().zip(want) {
        let what = format!("lesion {}", lesion.id);
        assert_eq!(lesion.slice, w.0, "{what} slice");
        assert_eq!(lesion.group, w.1, "{what} group");
        close(lesion.area_mm2, w.2, &format!("{what} area"));
        close(lesion.peak_hu, w.3, &format!("{what} peak"));
        assert_eq!(lesion.weight, w.4, "{what} weight");
        close(lesion.agatston, w.5, &format!("{what} Agatston"));
        close(lesion.volume_mm3, w.6, &format!("{what} volume"));
        close(lesion.mean_hu, w.7, &format!("{what} mean"));
        assert_eq!(lesion.vessel, UNASSIGNED);
    }
}
#[test]
fn the_phantom_scores_sum_per_artery_and_in_total() {
    let mut analysis = analyse(3.0, Options::default());
    assign_phantom(&mut analysis);
    let score = analysis.score();
    assert!(!score.mass_calibrated);
    check(&score.vessel(&LM), 0, 0.0, 0.0, 0.0);
    check(&score.vessel(&LAD), 2, 12.0, 15.0, 0.0);
    check(&score.vessel(&LCX), 1, 1.0, 3.0, 0.0);
    check(&score.vessel(&RCA), 1, 9.0, 9.0, 0.0);
    check(&score.vessel(&OTHER), 0, 0.0, 0.0, 0.0);
    check(&score.total, 4, 22.0, 27.0, 0.0);
    check(&score.unassigned, 1, 4.0, 6.0, 0.0);
    analysis.set_mass_calibration(0.8).unwrap();
    let score = analysis.score();
    assert!(score.mass_calibrated);
    check(&score.vessel(&LAD), 2, 12.0, 15.0, 2.58);
    check(&score.vessel(&LCX), 1, 1.0, 3.0, 0.312);
    check(&score.vessel(&RCA), 1, 9.0, 9.0, 2.52);
    check(&score.total, 4, 22.0, 27.0, 5.412);
    check(&score.unassigned, 1, 4.0, 6.0, 0.96);
}
#[test]
fn reassigning_or_excluding_a_lesion_moves_its_whole_contribution() {
    let mut analysis = analyse(3.0, Options::default());
    assign_phantom(&mut analysis);
    analysis.assign(2, LAD).unwrap();
    let score = analysis.score();
    check(&score.vessel(&LAD), 3, 21.0, 24.0, 0.0);
    check(&score.vessel(&RCA), 0, 0.0, 0.0, 0.0);
    check(&score.total, 4, 22.0, 27.0, 0.0);
    analysis.assign(2, UNASSIGNED).unwrap();
    let score = analysis.score();
    check(&score.vessel(&LAD), 2, 12.0, 15.0, 0.0);
    check(&score.total, 3, 13.0, 18.0, 0.0);
    check(&score.unassigned, 2, 13.0, 15.0, 0.0);
    analysis.assign(2, RCA).unwrap();
    analysis.assign(2, RCA).unwrap();
    check(&analysis.score().total, 4, 22.0, 27.0, 0.0);
}
#[test]
fn four_connected_lesions_split_at_a_corner() {
    let analysis = analyse(
        3.0,
        Options {
            four_connected: true,
            ..Options::default()
        },
    );
    let on_slice_0: Vec<&Lesion> = analysis.lesions.iter().filter(|l| l.slice == 0).collect();
    assert_eq!(on_slice_0.len(), 2);
    for lesion in on_slice_0 {
        close(lesion.area_mm2, 1.0, "area");
        close(lesion.agatston, 2.0, "Agatston");
    }
}
#[test]
fn thin_contiguous_slices_are_normalized_to_three_millimetres() {
    let mut analysis = analyse(1.5, Options::default());
    close(analysis.normalization_factor, 0.5, "normalization");
    assign_phantom(&mut analysis);
    let score = analysis.score();
    check(&score.vessel(&LAD), 2, 6.0, 7.5, 0.0);
    check(&score.total, 4, 11.0, 13.5, 0.0);
}
#[test]
fn a_higher_threshold_drops_the_weaker_lesions() {
    let analysis = analyse(
        3.0,
        Options {
            threshold_hu: 200.0,
            ..Options::default()
        },
    );
    let found: Vec<(i64, f64)> = analysis
        .lesions
        .iter()
        .map(|l| (l.slice, l.agatston))
        .collect();
    assert_eq!(found, vec![(0, 4.0), (1, 9.0), (2, 4.0)]);
}
#[test]
fn the_density_weights_change_at_200_300_and_400_hu() {
    for (peak, weight) in [
        (130.0, 1),
        (199.9, 1),
        (200.0, 2),
        (299.9, 2),
        (300.0, 3),
        (399.9, 3),
        (400.0, 4),
        (1500.0, 4),
    ] {
        assert_eq!(density_weight(peak), weight, "{peak} HU");
    }
}
fn standard() -> Protocol {
    Protocol {
        kvp: Some(120.0),
        kvp_mixed: false,
        threshold_hu: 130.0,
        min_lesion_area_mm2: 1.0,
        reference_thickness_mm: 3.0,
        four_connected: false,
        slice_thickness_mm: 3.0,
        increment_mm: 3.0,
        mass_calibration: 0.0,
    }
}
#[test]
fn the_phantom_protocol_is_comparable_at_120_kvp() {
    let analysis = analyse(3.0, Options::default());
    let protocol = Protocol::of(&analysis, Some(120.0), false);
    assert_eq!(protocol, standard());
    assert!(protocol.comparable(), "{:?}", protocol.limitations());
    assert!(!protocol.mass_calibrated());
}
#[test]
fn acquisitions_outside_the_method_are_calculable_but_not_comparable() {
    let cases: Vec<(Protocol, Vec<Limitation>)> = vec![
        (
            Protocol {
                kvp: None,
                ..standard()
            },
            vec![Limitation::KvpNotRecorded],
        ),
        (
            Protocol {
                kvp: Some(100.0),
                ..standard()
            },
            vec![Limitation::KvpNotStandard(100.0)],
        ),
        (
            Protocol {
                kvp_mixed: true,
                ..standard()
            },
            vec![Limitation::KvpMixed],
        ),
        (
            Protocol {
                threshold_hu: 100.0,
                ..standard()
            },
            vec![Limitation::ThresholdNotStandard(100.0)],
        ),
        (
            Protocol {
                min_lesion_area_mm2: 0.5,
                ..standard()
            },
            vec![Limitation::MinAreaNotStandard(0.5)],
        ),
        (
            Protocol {
                reference_thickness_mm: 2.5,
                ..standard()
            },
            vec![Limitation::ReferenceThicknessNotStandard(2.5)],
        ),
        (
            Protocol {
                slice_thickness_mm: 0.0,
                ..standard()
            },
            vec![Limitation::ThicknessNotRecorded],
        ),
        (
            Protocol {
                slice_thickness_mm: 2.5,
                increment_mm: 2.5,
                ..standard()
            },
            vec![],
        ),
        (
            Protocol {
                slice_thickness_mm: 1.0,
                increment_mm: 1.0,
                ..standard()
            },
            vec![Limitation::ThicknessNotStandard(1.0)],
        ),
        (
            Protocol {
                increment_mm: 4.0,
                ..standard()
            },
            vec![Limitation::Gaps {
                increment_mm: 4.0,
                thickness_mm: 3.0,
            }],
        ),
        (
            Protocol {
                increment_mm: 1.5,
                ..standard()
            },
            vec![Limitation::Overlap {
                increment_mm: 1.5,
                thickness_mm: 3.0,
            }],
        ),
    ];
    for (protocol, want) in cases {
        assert_eq!(protocol.limitations(), want, "{protocol:?}");
        assert_eq!(protocol.comparable(), want.is_empty());
        for limitation in &want {
            assert!(!limitation.text().is_empty());
        }
    }
    assert_eq!(
        Limitation::KvpNotStandard(100.0).text(),
        "tube voltage 100 kVp; the 130 HU threshold and the density weights are defined at 120 kVp"
    );
}
#[test]
fn protocols_list_the_parameters_they_differ_on() {
    assert!(standard().differences(&standard()).is_empty());
    let other = Protocol {
        kvp: Some(100.0),
        slice_thickness_mm: 2.5,
        increment_mm: 2.5,
        mass_calibration: 0.8,
        ..standard()
    };
    assert_eq!(
        standard().differences(&other),
        vec![
            Parameter::Kvp,
            Parameter::SliceThickness,
            Parameter::Increment,
            Parameter::MassCalibration
        ]
    );
    let unknown = Protocol {
        kvp: None,
        threshold_hu: 100.0,
        four_connected: true,
        ..standard()
    };
    assert_eq!(
        standard().differences(&unknown),
        vec![
            Parameter::Kvp,
            Parameter::Threshold,
            Parameter::Connectivity
        ]
    );
}
#[test]
fn the_tube_voltage_is_read_from_kvp() {
    use crate::object::{Object, Tag, Vr};
    let kvp = Tag::new(0x0018, 0x0060);
    let mut obj = Object::default();
    assert_eq!(acquisition_kvp(Some(&obj)), None);
    obj.set_strings(kvp, Vr::DS, &["120 ".to_string()]).unwrap();
    assert_eq!(acquisition_kvp(Some(&obj)), Some(120.0));
    obj.set_strings(kvp, Vr::DS, &["-5".to_string()]).unwrap();
    assert_eq!(acquisition_kvp(Some(&obj)), None);
    assert_eq!(acquisition_kvp(None), None);
}
