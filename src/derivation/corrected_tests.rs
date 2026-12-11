use super::*;
use crate::object::writer::write_file;
use crate::object::{Vr, read_file};
const CT: &str = "1.2.840.10008.5.1.4.1.1.2";
const STUDY: &str = "1.2.826.0.1.3680043.10.1561.602";
const SERIES: &str = "1.2.826.0.1.3680043.10.1561.602.1";
const PATIENT_NAME: Tag = Tag::new(0x0010, 0x0010);
const STUDY_DATE: Tag = Tag::new(0x0008, 0x0020);
const LATERALITY: Tag = Tag::new(0x0020, 0x0060);
const PIXEL_DATA: Tag = Tag::new(0x7FE0, 0x0010);
const SOURCE_IMAGE_SEQUENCE: Tag = Tag::new(0x0008, 0x2112);
const DERIVATION_DESCRIPTION: Tag = Tag::new(0x0008, 0x2111);
const IMAGE_TYPE: Tag = Tag::new(0x0008, 0x0008);
fn image(n: u32) -> File {
    let sop = format!("{SERIES}.{n}");
    let obj = dio::object(vec![
        dio::strings(IMAGE_TYPE, Vr::CS, &["ORIGINAL".into(), "PRIMARY".into()]),
        dio::ui(TAG_SOP_CLASS_UID, CT),
        dio::ui(TAG_SOP_INSTANCE_UID, &sop),
        dio::str_elem(STUDY_DATE, Vr::DA, "20240102"),
        dio::lo(TAG_SERIES_DESCRIPTION, "Phantom knee"),
        dio::str_elem(PATIENT_NAME, Vr::PN, "PHANTOM^ONE"),
        dio::ui(TAG_STUDY_INSTANCE_UID, STUDY),
        dio::ui(TAG_SERIES_INSTANCE_UID, SERIES),
        dio::cs(LATERALITY, "L"),
        dio::us(Tag::new(0x0028, 0x0002), &[1]),
        dio::cs(Tag::new(0x0028, 0x0004), "MONOCHROME2"),
        dio::us(Tag::new(0x0028, 0x0010), &[2]),
        dio::us(Tag::new(0x0028, 0x0011), &[2]),
        dio::us(Tag::new(0x0028, 0x0100), &[16]),
        dio::us(Tag::new(0x0028, 0x0101), &[16]),
        dio::us(Tag::new(0x0028, 0x0102), &[15]),
        dio::us(Tag::new(0x0028, 0x0103), &[0]),
        dio::raw(PIXEL_DATA, Vr::OW, vec![1, 0, 2, 0, 3, 0, n as u8, 0]),
    ]);
    dio::file(CT, &sop, Some(obj)).expect("file")
}
fn laterality(value: &str) -> Correction {
    Correction {
        tag: LATERALITY,
        vr: Vr::CS,
        value: value.into(),
        max_values: 1,
    }
}
fn options(corrections: Vec<Correction>, new_study: bool) -> CorrectedCopyOptions {
    CorrectedCopyOptions {
        corrections,
        new_study,
        description: "Attribute correction: Laterality".into(),
        series_description_suffix: " (corrected)".into(),
        modifying_system: "TEST".into(),
        source_of_previous_values: "TEST".into(),
        modification_datetime: "20261210120000".into(),
    }
}
#[test]
fn a_series_level_correction_renews_instance_and_series_and_keeps_the_study() {
    let (a, b) = (image(1), image(2));
    let before = write_file(&a).expect("bytes");
    let mut uids = UidMap::new();
    let opts = options(vec![laterality("R")], false);
    let (copy_a, id_a) = corrected_copy(&a, &opts, &mut uids).expect("copy");
    let (_, id_b) = corrected_copy(&b, &opts, &mut uids).expect("copy");
    assert_eq!(write_file(&a).expect("bytes"), before);
    assert_eq!(id_a.study_instance_uid, STUDY);
    assert_ne!(id_a.series_instance_uid, SERIES);
    assert_eq!(id_a.series_instance_uid, id_b.series_instance_uid);
    assert_ne!(id_a.sop_instance_uid, id_b.sop_instance_uid);
    assert_ne!(id_a.sop_instance_uid, id_a.source_sop_instance_uid);
    let bytes = write_file(&copy_a).expect("write the copy");
    let read = read_file(&bytes)
        .map_err(|(_, e)| e)
        .expect("read the copy");
    let ds = &read.dataset;
    assert_eq!(dio::clean_string(ds, LATERALITY), "R");
    assert_eq!(
        dio::clean_uid(ds, TAG_SOP_INSTANCE_UID),
        id_a.sop_instance_uid
    );
    assert_eq!(
        dio::clean_uid(&read.meta, Tag::new(0x0002, 0x0003)),
        id_a.sop_instance_uid
    );
    assert_eq!(
        dio::clean_string(ds, TAG_SERIES_DESCRIPTION),
        "Phantom knee (corrected)"
    );
    assert_eq!(
        dio::clean_string(ds, DERIVATION_DESCRIPTION),
        "Attribute correction: Laterality"
    );
    let sources = dio::sequence(ds, SOURCE_IMAGE_SEQUENCE);
    assert_eq!(sources.len(), 1);
    assert_eq!(
        dio::clean_uid(&sources[0], Tag::new(0x0008, 0x1155)),
        format!("{SERIES}.1")
    );
    assert_eq!(dio::clean_uid(&sources[0], Tag::new(0x0008, 0x1150)), CT);
    assert_eq!(ds.get_raw(PIXEL_DATA), a.dataset.get_raw(PIXEL_DATA));
    assert_eq!(
        ds.get_strings(IMAGE_TYPE),
        a.dataset.get_strings(IMAGE_TYPE)
    );
    let records = correction_records(ds);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].reason, REASON_CORRECT);
    assert_eq!(records[0].datetime, "20261210120000");
    assert_eq!(
        records[0].previous,
        [
            (TAG_SERIES_DESCRIPTION, "Phantom knee".to_string()),
            (TAG_SERIES_INSTANCE_UID, SERIES.to_string()),
            (LATERALITY, "L".to_string()),
        ]
    );
}
#[test]
fn a_patient_or_study_correction_renews_the_study_once_for_all_copies() {
    let mut uids = UidMap::new();
    let opts = options(
        vec![
            Correction {
                tag: PATIENT_NAME,
                vr: Vr::PN,
                value: "PHANTOM^TWO".into(),
                max_values: 1,
            },
            Correction {
                tag: STUDY_DATE,
                vr: Vr::DA,
                value: "20240103".into(),
                max_values: 1,
            },
        ],
        true,
    );
    let (copy, id_a) = corrected_copy(&image(1), &opts, &mut uids).expect("copy");
    let (_, id_b) = corrected_copy(&image(2), &opts, &mut uids).expect("copy");
    assert_ne!(id_a.study_instance_uid, STUDY);
    assert_eq!(id_a.study_instance_uid, id_b.study_instance_uid);
    assert_eq!(uids.get(STUDY), Some(id_a.study_instance_uid.as_str()));
    let ds = &copy.dataset;
    assert_eq!(dio::clean_string(ds, PATIENT_NAME), "PHANTOM^TWO");
    assert_eq!(dio::clean_string(ds, STUDY_DATE), "20240103");
    let previous = &correction_records(ds)[0].previous;
    assert!(previous.contains(&(TAG_STUDY_INSTANCE_UID, STUDY.to_string())));
    assert!(previous.contains(&(PATIENT_NAME, "PHANTOM^ONE".to_string())));
    assert!(previous.contains(&(STUDY_DATE, "20240102".to_string())));
    let again = options(vec![laterality("R")], false);
    let (second, _) = corrected_copy(&copy, &again, &mut UidMap::new()).expect("copy");
    assert_eq!(correction_records(&second.dataset).len(), 2);
    assert_eq!(
        dio::sequence(&second.dataset, SOURCE_IMAGE_SEQUENCE).len(),
        2
    );
    assert_eq!(
        dio::clean_string(&second.dataset, TAG_SERIES_DESCRIPTION),
        "Phantom knee (corrected)"
    );
}
#[test]
fn a_value_outside_its_representation_is_refused_before_anything_is_built() {
    let check = |vr: Vr, value: &str, most: usize| {
        check_correction(
            &Correction {
                tag: LATERALITY,
                vr,
                value: value.into(),
                max_values: most,
            },
            None,
        )
    };
    assert_eq!(check(Vr::CS, "r", 1), Err(Refusal::Character('r')));
    assert_eq!(check(Vr::CS, "R", 1), Ok(()));
    assert_eq!(check(Vr::CS, "", 1), Ok(()));
    assert_eq!(
        check(Vr::CS, "A\\F", 1),
        Err(Refusal::TooManyValues { given: 2, most: 1 })
    );
    assert_eq!(check(Vr::CS, "A\\F", 2), Ok(()));
    assert_eq!(
        check(Vr::CS, "ABCDEFGHIJKLMNOPQ", 1),
        Err(Refusal::TooLong { most: 16 })
    );
    assert_eq!(check(Vr::DA, "20240230", 1), Err(Refusal::Format));
    assert_eq!(check(Vr::DA, "20240229", 1), Ok(()));
    assert_eq!(
        check(Vr::DA, "2024-02-01", 1),
        Err(Refusal::TooLong { most: 8 })
    );
    assert_eq!(check(Vr::TM, "2360", 1), Err(Refusal::Format));
    assert_eq!(check(Vr::TM, "235959.123", 1), Ok(()));
    assert_eq!(check(Vr::TM, "0930", 1), Ok(()));
    assert_eq!(check(Vr::IS, "12a", 1), Err(Refusal::Format));
    assert_eq!(check(Vr::IS, "-12", 1), Ok(()));
    assert_eq!(check(Vr::PN, "A^B^C^D^E^F", 1), Err(Refusal::PersonName));
    assert_eq!(check(Vr::PN, "A=B=C=D", 1), Err(Refusal::PersonName));
    assert_eq!(
        check(Vr::LO, "line\nbreak", 1),
        Err(Refusal::Character('\n'))
    );
    assert_eq!(check(Vr::OB, "00", 1), Err(Refusal::Representation(Vr::OB)));
    let source = image(1);
    let charset = source.dataset.character_set().expect("charset");
    let name = Correction {
        tag: PATIENT_NAME,
        vr: Vr::PN,
        value: "JOÃO^PHANTOM".into(),
        max_values: 1,
    };
    assert_eq!(
        check_correction(&name, Some(&charset)),
        Err(Refusal::NotEncodable)
    );
    let err = corrected_copy(&source, &options(vec![name], true), &mut UidMap::new())
        .expect_err("refused");
    assert!(err.to_string().contains("(0010,0010)"), "{err}");
    assert!(
        corrected_copy(&source, &options(Vec::new(), false), &mut UidMap::new()).is_err(),
        "a copy without a correction"
    );
}
