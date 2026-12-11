#![cfg(feature = "codes")]
use dicom_rust::object::{Object, Tag, writer};
use dicom_rust::sr::{self, ImageReference, SeriesRetrieval};
const STUDY: &str = "1.2.826.0.1.3680043.10.51.1";
const SERIES_A: &str = "1.2.826.0.1.3680043.10.51.2";
const SERIES_B: &str = "1.2.826.0.1.3680043.10.51.3";
const CT_IMAGE: &str = "1.2.840.10008.5.1.4.1.1.2";
const URL_A: &str = "https://pacs.example.invalid/dicomweb/studies/1/series/2";
const EVIDENCE: Tag = Tag::new(0x0040, 0xA375);
const REFERENCED_SERIES: Tag = Tag::new(0x0008, 0x1115);
const SERIES_INSTANCE_UID: Tag = Tag::new(0x0020, 0x000E);
const RETRIEVE_URL: Tag = Tag::new(0x0008, 0x1190);
fn image(series: &str, n: u32) -> ImageReference {
    ImageReference {
        study_instance_uid: STUDY.into(),
        series_instance_uid: series.into(),
        sop_class_uid: CT_IMAGE.into(),
        sop_instance_uid: format!("{series}.{n}"),
        frames: Vec::new(),
    }
}
fn retrieval(series: &str, url: &str) -> SeriesRetrieval {
    SeriesRetrieval {
        study_instance_uid: STUDY.into(),
        series_instance_uid: series.into(),
        retrieve_url: url.into(),
    }
}
fn kos(series_retrieval: Vec<SeriesRetrieval>) -> sr::Document {
    let refs = [image(SERIES_A, 1), image(SERIES_A, 2), image(SERIES_B, 1)];
    let mut doc = sr::kos::new_key_object_selection("1.2.826.0.1.3680043.10.51.9", &refs, None);
    doc.content_date = "20261125".into();
    doc.content_time = "120000".into();
    doc.series_instance_uid = "1.2.826.0.1.3680043.10.51.8".into();
    doc.series_retrieval = series_retrieval;
    doc
}
fn evidence_urls(ds: &Object) -> Vec<(String, Option<String>)> {
    let studies = ds.get_sequence(EVIDENCE).unwrap_or_default();
    assert_eq!(studies.len(), 1);
    studies[0]
        .get_sequence(REFERENCED_SERIES)
        .unwrap_or_default()
        .iter()
        .map(|s| {
            (
                s.get_string(SERIES_INSTANCE_UID).unwrap_or_default(),
                s.get_string(RETRIEVE_URL),
            )
        })
        .collect()
}
#[test]
fn retrieve_url_is_written_and_read_back() {
    let doc = kos(vec![retrieval(SERIES_A, URL_A)]);
    let elements = doc.elements();
    assert!(elements.is_ok(), "{:?}", elements.err());
    let ds = Object::from_elements(elements.unwrap_or_default());
    assert_eq!(
        evidence_urls(&ds),
        vec![
            (SERIES_A.to_string(), Some(URL_A.to_string())),
            (SERIES_B.to_string(), None),
        ]
    );
    let bytes = writer::write_data_set(&ds, "1.2.840.10008.1.2.1");
    assert!(bytes.is_ok(), "{:?}", bytes.err());
    let read = sr::read_document(Some(&ds));
    assert!(read.is_ok(), "{:?}", read.as_ref().err().map(|e| &e.error));
    let read = read.ok().unwrap_or_default();
    assert_eq!(read.series_retrieval, vec![retrieval(SERIES_A, URL_A)]);
    assert_eq!(sr::kos::key_object_selection_images(Some(&read)).len(), 3);
}
#[test]
fn a_document_without_retrieve_url_is_unchanged() {
    let ds = Object::from_elements(kos(Vec::new()).elements().unwrap_or_default());
    assert_eq!(
        evidence_urls(&ds),
        vec![(SERIES_A.to_string(), None), (SERIES_B.to_string(), None)]
    );
    let read = sr::read_document(Some(&ds)).ok().unwrap_or_default();
    assert!(read.series_retrieval.is_empty());
}
#[test]
fn malformed_retrieval_is_refused() {
    let other_series = "1.2.826.0.1.3680043.10.51.77";
    for (case, why) in [
        (vec![retrieval(other_series, URL_A)], "does not reference"),
        (
            vec![retrieval(SERIES_A, "https://a\\https://b")],
            "not one UR value",
        ),
        (
            vec![retrieval(SERIES_A, "https://a/\u{7}")],
            "not one UR value",
        ),
        (
            vec![
                retrieval(SERIES_A, URL_A),
                retrieval(SERIES_A, "https://other.invalid/"),
            ],
            "second Retrieve URL",
        ),
    ] {
        let err = kos(case).elements().err().map(|e| e.to_string());
        assert!(
            err.as_deref().is_some_and(|e| e.contains(why)),
            "{why}: {err:?}"
        );
    }
    assert!(kos(vec![retrieval(other_series, "")]).elements().is_ok());
    assert!(
        kos(vec![retrieval(SERIES_A, URL_A), retrieval(SERIES_A, URL_A)])
            .elements()
            .is_ok()
    );
}
#[cfg(all(feature = "dicomweb", feature = "net"))]
mod manifest {
    use super::{EVIDENCE, REFERENCED_SERIES, RETRIEVE_URL, URL_A};
    use dicom_rust::dcmtime::ZonedTime;
    use dicom_rust::net::ul::Ctx;
    use dicom_rust::net::xdsi::{InstanceRef, ManifestOptions, build_manifest, parse_manifest};
    use dicom_rust::object::{self, Element, ElementHeader, Object, Tag, Value, Vr, writer};
    const STUDY: &str = "1.2.826.0.1.3680043.10.52.1";
    const SERIES: &str = "1.2.826.0.1.3680043.10.52.2";
    fn source() -> Object {
        let mut qualifiers = Object::new();
        let _ = qualifiers.set_strings(Tag::new(0x0040, 0x0032), Vr::UT, &["1.2.3.4".into()]);
        let _ = qualifiers.set_strings(Tag::new(0x0040, 0x0033), Vr::CS, &["ISO".into()]);
        let mut ds = Object::new();
        let _ = ds.set_strings(Tag::new(0x0010, 0x0010), Vr::PN, &["Doe^Jane".into()]);
        let _ = ds.set_strings(Tag::new(0x0010, 0x0020), Vr::LO, &["PID1".into()]);
        ds.set_sequence(Tag::new(0x0010, 0x0024), &[Some(&qualifiers)]);
        let _ = ds.set_strings(Tag::new(0x0020, 0x000D), Vr::UI, &[STUDY.into()]);
        ds
    }
    fn manifest_bytes() -> Vec<u8> {
        let opts = ManifestOptions {
            source: Some(source()),
            sop_instance_uid: "1.2.826.0.1.3680043.10.52.5".into(),
            series_uid: "1.2.826.0.1.3680043.10.52.6".into(),
            retrieve_location_uid: "1.2.826.0.1.3680043.10.52.7".into(),
            retrieve_ae_title: "XDSISOURCE".into(),
            created_at: Some(ZonedTime::from_unix_utc(1_795_000_000, 0)),
            references: vec![InstanceRef {
                study_uid: STUDY.into(),
                series_uid: SERIES.into(),
                sop_class_uid: super::CT_IMAGE.into(),
                sop_instance_uid: format!("{SERIES}.1"),
            }],
        };
        let built = build_manifest(&Ctx::background(), &opts);
        assert!(built.is_ok(), "{:?}", built.err());
        built.map(|m| m.bytes().to_vec()).unwrap_or_default()
    }
    fn with_retrieve_url(url: &str) -> Vec<u8> {
        let read = object::read_file(&manifest_bytes());
        let Ok(mut file) = read.map_err(|(_, e)| e) else {
            panic!("manifest does not read back");
        };
        let mut studies = file.dataset.get_sequence(EVIDENCE).unwrap_or_default();
        let mut series = studies[0]
            .get_sequence(REFERENCED_SERIES)
            .unwrap_or_default();
        let mut raw = url.as_bytes().to_vec();
        if raw.len() % 2 == 1 {
            raw.push(b' ');
        }
        series[0].put(Element {
            header: ElementHeader::new(RETRIEVE_URL, Vr::UR, raw.len() as u32),
            value: Value::Raw(raw),
        });
        studies[0].set_sequence(REFERENCED_SERIES, &[Some(&series[0])]);
        file.dataset.set_sequence(EVIDENCE, &[Some(&studies[0])]);
        let written = writer::write_file(&file);
        assert!(written.is_ok(), "{:?}", written.err());
        written.unwrap_or_default()
    }
    #[test]
    fn a_manifest_carrying_a_retrieve_url_is_accepted() {
        let ctx = Ctx::background();
        assert!(parse_manifest(&ctx, &manifest_bytes()).is_ok());
        let parsed = parse_manifest(&ctx, &with_retrieve_url(URL_A));
        assert!(parsed.is_ok(), "{:?}", parsed.err());
        let parsed = parsed.ok();
        assert_eq!(parsed.map(|m| m.references().len()), Some(1));
        assert!(parse_manifest(&ctx, &with_retrieve_url("")).is_ok());
    }
    #[test]
    fn a_manifest_with_a_malformed_retrieve_url_is_refused() {
        let ctx = Ctx::background();
        for url in [
            "https://a.invalid/\\https://b.invalid/",
            "https://a.invalid/\u{1}",
        ] {
            assert!(
                parse_manifest(&ctx, &with_retrieve_url(url)).is_err(),
                "{url:?}"
            );
        }
    }
}
