use super::*;
use crate::object::{Object, Tag, Vr};
const C: f64 = 5000.0;
fn close(actual: f64, expected: f64) {
    let tolerance = 1e-12 * expected.abs().max(1e-300);
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} differs from {expected}"
    );
}
fn reference() -> Metadata {
    Metadata {
        units: "BQML".into(),
        decay_correction: "ADMIN".into(),
        corrected_image: vec!["ATTN".into(), "DECY".into()],
        patient_weight_kg: 70.0,
        patient_height_m: 1.75,
        patient_sex: "M".into(),
        total_dose_bq: 370e6,
        half_life_seconds: 6586.2,
        radiopharmaceutical_items: 1,
        ..Metadata::default()
    }
}
fn suv(meta: &Metadata, n: SuvNormalization) -> f64 {
    let factor = meta
        .suv_factor(n)
        .unwrap_or_else(|e| panic!("{n} unavailable: {e}"));
    factor.apply(C).expect("finite value")
}
fn refused(meta: &Metadata, n: SuvNormalization) -> SuvUnavailable {
    match meta.suv_factor(n) {
        Ok(f) => panic!("{n} gave factor {}", f.factor),
        Err(e) => e,
    }
}
#[test]
fn the_four_normalizations_match_hand_computed_values() {
    let m = reference();
    close(suv(&m, SuvNormalization::BodyWeight), 0.945945945945946);
    close(
        suv(&m, SuvNormalization::LeanBodyMassJanmahasatian),
        0.7548257800348308,
    );
    close(
        suv(&m, SuvNormalization::LeanBodyMassJames128),
        0.7637837837837838,
    );
    close(
        suv(&m, SuvNormalization::BodySurfaceAreaDuBois),
        0.24974905650288462,
    );
    let f = m
        .suv_factor(SuvNormalization::LeanBodyMassJanmahasatian)
        .unwrap();
    close(f.body_measure, 55.857107722577474);
    let f = m
        .suv_factor(SuvNormalization::LeanBodyMassJames128)
        .unwrap();
    close(f.body_measure, 56.52);
    let f = m
        .suv_factor(SuvNormalization::BodySurfaceAreaDuBois)
        .unwrap();
    close(f.body_measure, 1.8481430181213463);
    assert_eq!(f.height_m, Some(1.75));
    assert_eq!(f.sex, None, "BSA does not use sex");
    close(m.suv_bw(C).unwrap(), 0.945945945945946);
}
#[test]
fn female_formulas() {
    let m = Metadata {
        patient_weight_kg: 60.0,
        patient_height_m: 1.62,
        patient_sex: "F".into(),
        ..reference()
    };
    let measure = |n| m.suv_factor(n).unwrap().body_measure;
    close(
        measure(SuvNormalization::LeanBodyMassJanmahasatian),
        38.736858262536046,
    );
    close(
        measure(SuvNormalization::LeanBodyMassJames128),
        43.89821673525378,
    );
    close(
        measure(SuvNormalization::BodySurfaceAreaDuBois),
        1.6367373408787114,
    );
    assert_eq!(
        m.suv_factor(SuvNormalization::LeanBodyMassJames128)
            .unwrap()
            .sex,
        Some(PatientSex::Female)
    );
}
#[test]
fn start_decay_uses_the_series_time() {
    let m = Metadata {
        decay_correction: "START".into(),
        administration_time: ZonedTime::from_fields(2026, 3, 1, 9, 0, 0, 0, 0),
        administration_time_ok: true,
        administration_date: AdministrationDate::Recorded,
        series_time: ZonedTime::from_fields(2026, 3, 1, 10, 0, 0, 0, 0),
        series_time_ok: true,
        acquisition_time: ZonedTime::from_fields(2026, 3, 1, 10, 18, 0, 0, 0),
        acquisition_time_ok: true,
        ..reference()
    };
    close(suv(&m, SuvNormalization::BodyWeight), 1.3816834085882161);
    let f = m.suv_factor(SuvNormalization::BodyWeight).unwrap();
    close(f.elapsed_seconds.unwrap(), 3600.0);
    close(f.decay_factor, 0.6846329195720021);
    close(f.dose_at_reference_bq, 370e6 * 0.6846329195720021);
}
#[test]
fn time_refusals() {
    let base = Metadata {
        decay_correction: "START".into(),
        administration_time: ZonedTime::from_fields(2026, 3, 1, 9, 0, 0, 0, 0),
        administration_time_ok: true,
        administration_date: AdministrationDate::Recorded,
        series_time: ZonedTime::from_fields(2026, 3, 1, 10, 0, 0, 0, 0),
        series_time_ok: true,
        ..reference()
    };
    let bw = SuvNormalization::BodyWeight;
    let m = Metadata {
        series_time_ok: false,
        ..base.clone()
    };
    assert_eq!(refused(&m, bw), SuvUnavailable::ReferenceTimeMissing);
    let m = Metadata {
        administration_time_ok: false,
        ..base.clone()
    };
    assert_eq!(refused(&m, bw), SuvUnavailable::AdministrationTimeMissing);
    let m = Metadata {
        half_life_seconds: 0.0,
        ..base.clone()
    };
    assert_eq!(refused(&m, bw), SuvUnavailable::HalfLifeMissing);
    let m = Metadata {
        administration_time: ZonedTime::from_fields(2026, 3, 1, 10, 30, 0, 0, 0),
        ..base.clone()
    };
    assert_eq!(
        refused(&m, bw),
        SuvUnavailable::AdministrationAfterReference
    );
    let m = Metadata {
        acquisition_time: ZonedTime::from_fields(2026, 3, 1, 9, 59, 0, 0, 0),
        acquisition_time_ok: true,
        ..base.clone()
    };
    assert_eq!(refused(&m, bw), SuvUnavailable::SeriesTimeAfterAcquisition);
    let m = Metadata {
        administration_date: AdministrationDate::SameDay,
        half_life_seconds: 45_720.0,
        ..base.clone()
    };
    assert_eq!(refused(&m, bw), SuvUnavailable::AdministrationDateAmbiguous);
    let m = Metadata {
        half_life_seconds: 45_720.0,
        ..base.clone()
    };
    assert!(m.suv_factor(bw).is_ok());
    let m = Metadata {
        decay_correction: "ADMIN".into(),
        administration_time_ok: false,
        series_time_ok: false,
        ..base
    };
    assert!(m.suv_factor(bw).is_ok());
}
#[test]
fn missing_or_implausible_inputs_refuse_only_what_needs_them() {
    use SuvNormalization::*;
    let r = reference();
    let m = Metadata {
        patient_weight_kg: 0.0,
        ..r.clone()
    };
    for n in SuvNormalization::ALL {
        assert_eq!(refused(&m, n), SuvUnavailable::WeightMissing);
    }
    let m = Metadata {
        patient_weight_kg: 700.0,
        ..r.clone()
    };
    assert_eq!(
        refused(&m, BodyWeight),
        SuvUnavailable::WeightOutOfRange(700.0)
    );
    let m = Metadata {
        patient_height_m: 0.0,
        ..r.clone()
    };
    assert!(m.suv_factor(BodyWeight).is_ok());
    for n in [
        LeanBodyMassJanmahasatian,
        LeanBodyMassJames128,
        BodySurfaceAreaDuBois,
    ] {
        assert_eq!(refused(&m, n), SuvUnavailable::HeightMissing);
    }
    let m = Metadata {
        patient_height_m: 175.0,
        ..r.clone()
    };
    assert_eq!(
        refused(&m, BodySurfaceAreaDuBois),
        SuvUnavailable::HeightOutOfRange(175.0)
    );
    let m = Metadata {
        patient_sex: "O".into(),
        ..r.clone()
    };
    assert_eq!(
        refused(&m, LeanBodyMassJanmahasatian),
        SuvUnavailable::SexUnsupported("O".into())
    );
    assert!(m.suv_factor(BodySurfaceAreaDuBois).is_ok());
    let m = Metadata {
        patient_sex: String::new(),
        ..r.clone()
    };
    assert_eq!(
        refused(&m, LeanBodyMassJames128),
        SuvUnavailable::SexMissing
    );
    let m = Metadata {
        total_dose_bq: 370.0,
        ..r.clone()
    };
    assert_eq!(
        refused(&m, BodyWeight),
        SuvUnavailable::DoseOutOfRange(370.0)
    );
    let m = Metadata {
        total_dose_bq: 0.0,
        ..r.clone()
    };
    assert_eq!(refused(&m, BodyWeight), SuvUnavailable::DoseMissing);
    let m = Metadata {
        radiopharmaceutical_items: 2,
        ..r.clone()
    };
    assert_eq!(
        refused(&m, BodyWeight),
        SuvUnavailable::RadiopharmaceuticalItems(2)
    );
    let m = Metadata {
        corrected_image: vec!["DECY".into()],
        ..r.clone()
    };
    assert_eq!(
        refused(&m, BodyWeight),
        SuvUnavailable::NotAttenuationCorrected
    );
    let m = Metadata {
        corrected_image: vec!["ATTN".into()],
        ..r.clone()
    };
    assert_eq!(refused(&m, BodyWeight), SuvUnavailable::NotDecayCorrected);
    let m = Metadata {
        decay_correction: "NONE".into(),
        ..r.clone()
    };
    assert_eq!(
        refused(&m, BodyWeight),
        SuvUnavailable::DecayCorrectionUnsupported("NONE".into())
    );
    let m = Metadata {
        units: "CNTS".into(),
        ..r.clone()
    };
    assert_eq!(
        refused(&m, BodyWeight),
        SuvUnavailable::UnitsUnsupported("CNTS".into())
    );
    let m = Metadata {
        patient_weight_kg: 140.0,
        ..r
    };
    assert_eq!(
        refused(&m, LeanBodyMassJames128),
        SuvUnavailable::JamesOutOfRange
    );
    assert!(m.suv_factor(LeanBodyMassJanmahasatian).is_ok());
}
#[test]
fn stored_normalized_values() {
    let m = Metadata {
        units: "GML".into(),
        ..Metadata::default()
    };
    let f = m.suv_factor(SuvNormalization::BodyWeight).unwrap();
    assert!(f.stored_normalized);
    assert_eq!(f.apply(2.5), Some(2.5));
    assert_eq!(
        refused(&m, SuvNormalization::LeanBodyMassJanmahasatian),
        SuvUnavailable::StoredNormalization("BW".into())
    );
    let m = Metadata {
        units: "GML".into(),
        suv_type: "LBM".into(),
        ..Metadata::default()
    };
    assert_eq!(
        refused(&m, SuvNormalization::BodyWeight),
        SuvUnavailable::StoredNormalization("LBM".into())
    );
    assert_eq!(m.suv_bw(2.5), None);
}
#[test]
fn parameters_reproduce_the_factor_and_different_normalizations_do_not_compare() {
    let m = Metadata {
        decay_correction: "START".into(),
        administration_time: ZonedTime::from_fields(2026, 3, 1, 9, 0, 0, 0, -3 * 3600),
        administration_time_ok: true,
        administration_date: AdministrationDate::Recorded,
        series_time: ZonedTime::from_fields(2026, 3, 1, 10, 0, 0, 0, -3 * 3600),
        series_time_ok: true,
        ..reference()
    };
    let janma = m
        .suv_factor(SuvNormalization::LeanBodyMassJanmahasatian)
        .unwrap();
    let p: std::collections::HashMap<_, _> = janma.parameters().into_iter().collect();
    assert_eq!(p["normalization"], "lbm-janmahasatian");
    assert_eq!(p["quantity"], "SUVlbm(Janma)");
    assert_eq!(p["code"], "DCM 126405");
    assert_eq!(p["unit"], "g/ml{SUVlbm(Janma)}");
    assert_eq!(p["sex"], "M");
    assert_eq!(p["injection_time"], "20260301090000.000000-0300");
    assert_eq!(p["decay_reference_time"], "20260301100000.000000-0300");
    assert_eq!(p["injection_date"], "recorded");
    let num = |k: &str| p[k].parse::<f64>().unwrap();
    let lbm = num("lean_body_mass_kg");
    close(lbm, 55.857107722577474);
    let decay = (-std::f64::consts::LN_2 * num("elapsed_s") / num("half_life_s")).exp();
    close(
        num("factor_per_bq_ml"),
        lbm * 1000.0 / (num("injected_dose_bq") * decay),
    );
    let bw = m.suv_factor(SuvNormalization::BodyWeight).unwrap();
    assert_eq!(bw.comparable_with(&bw.clone()), Ok(()));
    let err = bw.comparable_with(&janma).unwrap_err();
    assert_eq!(
        err.to_string(),
        "SUVbw and SUVlbm(Janma) are different normalizations and are not comparable"
    );
    assert_eq!(
        SuvNormalization::from_key("bsa-dubois"),
        Some(SuvNormalization::BodySurfaceAreaDuBois)
    );
    assert_eq!(SuvNormalization::from_key("lbm"), None);
}
fn text(obj: &mut Object, group: u16, element: u16, vr: Vr, value: &str) {
    obj.set_strings(Tag::new(group, element), vr, &[value.to_string()])
        .expect("valid value");
}
fn data_set(date: &str, series: &str, acquisition: &str, start: &str) -> Object {
    let mut obj = Object::new();
    text(&mut obj, 0x0008, 0x0060, Vr::CS, "PT");
    text(&mut obj, 0x0008, 0x0021, Vr::DA, date);
    text(&mut obj, 0x0008, 0x0022, Vr::DA, date);
    text(&mut obj, 0x0008, 0x0031, Vr::TM, series);
    text(&mut obj, 0x0008, 0x0032, Vr::TM, acquisition);
    text(&mut obj, 0x0010, 0x0040, Vr::CS, "M");
    text(&mut obj, 0x0010, 0x1020, Vr::DS, "1.75");
    text(&mut obj, 0x0010, 0x1030, Vr::DS, "70");
    obj.set_strings(
        Tag::new(0x0028, 0x0051),
        Vr::CS,
        &["ATTN".to_string(), "DECY".to_string()],
    )
    .expect("valid value");
    text(&mut obj, 0x0054, 0x1001, Vr::CS, "BQML");
    text(&mut obj, 0x0054, 0x1102, Vr::CS, "START");
    let mut isotope = Object::new();
    text(&mut isotope, 0x0018, 0x1072, Vr::TM, start);
    text(&mut isotope, 0x0018, 0x1074, Vr::DS, "370000000");
    text(&mut isotope, 0x0018, 0x1075, Vr::DS, "6586.2");
    obj.set_sequence(Tag::new(0x0054, 0x0016), &[Some(&isotope)]);
    obj
}
#[test]
fn injection_before_midnight_and_acquisition_after() {
    let obj = data_set("20260302", "003000", "003000", "233000");
    let m = parse_classic_metadata(&obj).unwrap();
    assert!(m.administration_time_ok);
    assert_eq!(m.administration_date, AdministrationDate::PreviousDay);
    assert_eq!(
        (
            m.administration_time.day(),
            m.administration_time.hour(),
            m.administration_time.minute()
        ),
        (1, 23, 30)
    );
    let f = m.suv_factor(SuvNormalization::BodyWeight).unwrap();
    close(f.elapsed_seconds.unwrap(), 3600.0);
    close(f.apply(C).unwrap(), 1.3816834085882161);
    let p: std::collections::HashMap<_, _> = f.parameters().into_iter().collect();
    assert_eq!(p["injection_date"], "time only, day before the series");
    let lbm = m
        .suv_factor(SuvNormalization::LeanBodyMassJanmahasatian)
        .unwrap();
    close(
        lbm.apply(C).unwrap(),
        0.7548257800348308 / 0.6846329195720021,
    );
}
#[test]
fn injection_and_series_on_the_same_day() {
    let obj = data_set("20260302", "100000", "100000", "090000");
    let m = parse_classic_metadata(&obj).unwrap();
    assert_eq!(m.administration_date, AdministrationDate::SameDay);
    assert_eq!(m.patient_height_m, 1.75);
    assert_eq!(m.patient_sex, "M");
    assert_eq!(m.radiopharmaceutical_items, 1);
    let f = m.suv_factor(SuvNormalization::BodyWeight).unwrap();
    close(f.apply(C).unwrap(), 1.3816834085882161);
}
#[test]
fn every_bed_position_decays_to_the_series_time() {
    for acquisition in ["103700.859", "104916.406", "105523.953"] {
        let mut obj = data_set("20060508", "103700.859", acquisition, "093000");
        text(&mut obj, 0x0010, 0x1030, Vr::DS, "73");
        let mut isotope = Object::new();
        text(&mut isotope, 0x0018, 0x1072, Vr::TM, "093000");
        text(&mut isotope, 0x0018, 0x1074, Vr::DS, "378000000");
        text(&mut isotope, 0x0018, 0x1075, Vr::DS, "6586.2");
        obj.set_sequence(Tag::new(0x0054, 0x0016), &[Some(&isotope)]);
        let m = parse_classic_metadata(&obj).unwrap();
        let f = m.suv_factor(SuvNormalization::BodyWeight).unwrap();
        close(f.elapsed_seconds.unwrap(), 4020.859);
        close(f.factor, 2.948554345467224e-4);
    }
}
#[test]
fn a_data_set_without_height_or_with_two_radiopharmaceuticals() {
    let mut obj = data_set("20260302", "100000", "100000", "090000");
    obj.remove(Tag::new(0x0010, 0x1020));
    let m = parse_classic_metadata(&obj).unwrap();
    assert!(m.suv_factor(SuvNormalization::BodyWeight).is_ok());
    assert_eq!(
        m.suv_factor(SuvNormalization::BodySurfaceAreaDuBois),
        Err(SuvUnavailable::HeightMissing)
    );
    let mut isotope = Object::new();
    text(&mut isotope, 0x0018, 0x1074, Vr::DS, "370000000");
    obj.set_sequence(Tag::new(0x0054, 0x0016), &[Some(&isotope), Some(&isotope)]);
    let m = parse_classic_metadata(&obj).unwrap();
    assert_eq!(
        m.suv_factor(SuvNormalization::BodyWeight),
        Err(SuvUnavailable::RadiopharmaceuticalItems(2))
    );
}
#[test]
fn offsets_known_and_unknown_do_not_mix() {
    let mut obj = data_set("20260302", "100000", "100000", "090000");
    let mut isotope = Object::new();
    text(&mut isotope, 0x0018, 0x1078, Vr::DT, "20260302090000-0300");
    text(&mut isotope, 0x0018, 0x1074, Vr::DS, "370000000");
    text(&mut isotope, 0x0018, 0x1075, Vr::DS, "6586.2");
    obj.set_sequence(Tag::new(0x0054, 0x0016), &[Some(&isotope)]);
    let m = parse_classic_metadata(&obj).unwrap();
    assert!(!m.administration_time_ok);
    assert_eq!(
        m.suv_factor(SuvNormalization::BodyWeight),
        Err(SuvUnavailable::AdministrationTimeMissing)
    );
    text(&mut obj, 0x0008, 0x0201, Vr::SH, "-0300");
    let m = parse_classic_metadata(&obj).unwrap();
    assert_eq!(m.administration_date, AdministrationDate::Recorded);
    let f = m.suv_factor(SuvNormalization::BodyWeight).unwrap();
    close(f.elapsed_seconds.unwrap(), 3600.0);
}
#[test]
fn instances_that_disagree_make_the_series_unavailable() {
    let first =
        parse_classic_metadata(&data_set("20260302", "100000", "100000", "090000")).unwrap();
    let other =
        parse_classic_metadata(&data_set("20260302", "100000", "101500", "090000")).unwrap();
    let mut merged = first.clone();
    merged.merge_instance(&other);
    assert!(merged.inconsistent_attributes.is_empty());
    assert!(merged.suv_factor(SuvNormalization::BodyWeight).is_ok());
    let mut obj = data_set("20260302", "100000", "100000", "090000");
    text(&mut obj, 0x0010, 0x1030, Vr::DS, "80");
    let heavier = parse_classic_metadata(&obj).unwrap();
    merged.merge_instance(&heavier);
    merged.merge_instance(&heavier);
    assert_eq!(
        merged.inconsistent_attributes,
        vec!["Patient's Weight".to_string()]
    );
    for n in SuvNormalization::ALL {
        assert_eq!(
            merged.suv_factor(n),
            Err(SuvUnavailable::InconsistentInstances(vec![
                "Patient's Weight".to_string()
            ]))
        );
    }
    assert_eq!(
        SuvUnavailable::InconsistentInstances(vec!["Patient's Weight".into()]).to_string(),
        "the images of the series differ in Patient's Weight"
    );
}
fn code_item(value: &str, scheme: &str, meaning: &str) -> Object {
    let mut item = Object::new();
    text(&mut item, 0x0008, 0x0100, Vr::SH, value);
    text(&mut item, 0x0008, 0x0102, Vr::SH, scheme);
    text(&mut item, 0x0008, 0x0104, Vr::LO, meaning);
    item
}
fn described(
    radiopharmaceutical: &str,
    code: Option<&str>,
    glucose: Option<(&str, &str, &str)>,
) -> Object {
    let mut obj = data_set("20260302", "100000", "100000", "090000");
    text(&mut obj, 0x0008, 0x0070, Vr::LO, "Maker");
    text(&mut obj, 0x0008, 0x1090, Vr::LO, "Scanner 1");
    text(&mut obj, 0x0054, 0x1103, Vr::LO, "OSEM 3i21s");
    let mut isotope = Object::new();
    text(&mut isotope, 0x0018, 0x0031, Vr::LO, radiopharmaceutical);
    text(&mut isotope, 0x0018, 0x1072, Vr::TM, "090000");
    text(&mut isotope, 0x0018, 0x1074, Vr::DS, "370000000");
    text(&mut isotope, 0x0018, 0x1075, Vr::DS, "6586.2");
    if let Some(code) = code {
        let item = code_item(code, "SCT", radiopharmaceutical);
        isotope.set_sequence(Tag::new(0x0054, 0x0304), &[Some(&item)]);
    }
    obj.set_sequence(Tag::new(0x0054, 0x0016), &[Some(&isotope)]);
    if let Some((concept, value, unit)) = glucose {
        let mut item = Object::new();
        text(&mut item, 0x0040, 0xA040, Vr::CS, "NUMERIC");
        let name = code_item(concept, "LN", "Glucose");
        item.set_sequence(Tag::new(0x0040, 0xA043), &[Some(&name)]);
        text(&mut item, 0x0040, 0xA30A, Vr::DS, value);
        let units = code_item(unit, "UCUM", unit);
        item.set_sequence(Tag::new(0x0040, 0x08EA), &[Some(&units)]);
        obj.set_sequence(Tag::new(0x0040, 0x0555), &[Some(&item)]);
    }
    obj
}
#[test]
fn acquisitions_are_compared_from_the_files() {
    use acquisition::{Agreement, compare};
    let fdg = parse_classic_metadata(&described(
        "Fluorodeoxyglucose F^18^",
        Some("35321007"),
        None,
    ))
    .unwrap()
    .acquisition;
    assert_eq!(fdg.scanner_text(), "Maker Scanner 1");
    assert_eq!(fdg.reconstruction, "OSEM 3i21s");
    assert_eq!(fdg.tracer_text(), "Fluorodeoxyglucose F^18^");
    close(fdg.half_life_seconds, 6586.2);
    let same = compare(&fdg, &fdg);
    assert!(!same.tracer_differs());
    assert_eq!(same.proposal(), Some(true));
    let other = parse_classic_metadata(&described("Other F-18 tracer", Some("999999001"), None))
        .unwrap()
        .acquisition;
    let c = compare(&fdg, &other);
    assert!(c.radiopharmaceutical_by_code && c.tracer_differs());
    assert_eq!(c.radionuclide, Agreement::Same);
    let named = parse_classic_metadata(&described("FDG", None, None))
        .unwrap()
        .acquisition;
    let c = compare(&fdg, &named);
    assert!(!c.tracer_differs());
    assert!(c.radiopharmaceutical.differs());
    assert_eq!(c.proposal(), Some(false));
    let spaced = parse_classic_metadata(&described("fluorodeoxyglucose f 18", None, None))
        .unwrap()
        .acquisition;
    assert_eq!(compare(&fdg, &spaced).radiopharmaceutical, Agreement::Same);
    let mut anonymous = fdg.clone();
    anonymous.model.clear();
    let c = compare(&fdg, &anonymous);
    assert_eq!(c.scanner, Agreement::Unknown);
    assert_eq!(c.proposal(), None);
}
#[test]
fn a_recorded_glucose_is_read_from_the_acquisition_context() {
    let m =
        parse_classic_metadata(&described("FDG", None, Some(("2339-0", "104", "mg/dL")))).unwrap();
    let g = m.recorded_glucose.unwrap();
    close(g.mg_dl, 104.0);
    assert_eq!(g.concept.value, "2339-0");
    assert_eq!(
        g.source_text(),
        "Acquisition Context (0040,0555), Glucose (LN 2339-0)"
    );
    let m = parse_classic_metadata(&described("FDG", None, Some(("15074-8", "5.5", "mmol/L"))))
        .unwrap();
    close(
        m.recorded_glucose.unwrap().mg_dl,
        5.5 * GLUCOSE_MG_DL_PER_MMOL_L,
    );
    for (concept, unit) in [("1234-5", "mg/dL"), ("2339-0", "g/L")] {
        let m =
            parse_classic_metadata(&described("FDG", None, Some((concept, "1", unit)))).unwrap();
        assert!(m.recorded_glucose.is_none(), "{concept} {unit}");
    }
    assert!(
        parse_classic_metadata(&described("FDG", None, None))
            .unwrap()
            .recorded_glucose
            .is_none()
    );
}
