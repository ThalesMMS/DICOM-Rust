use super::*;
use crate::sr::ImageReference;
use crate::sr::kos::new_key_object_selection;
use crate::sr::read::read_document;
const CT: &str = "1.2.840.10008.5.1.4.1.1.2";
const GSPS: &str = "1.2.840.10008.5.1.4.1.1.11.1";
fn image(sop: &str, frames: Vec<i64>) -> ImageReference {
    ImageReference {
        study_instance_uid: "1.2.3".into(),
        series_instance_uid: "1.2.3.1".into(),
        sop_class_uid: CT.into(),
        sop_instance_uid: sop.into(),
        frames,
    }
}
fn state(image: &str, sop: &str) -> ImagePresentationState {
    ImagePresentationState {
        image_sop_instance_uid: image.into(),
        study_instance_uid: "1.2.3".into(),
        series_instance_uid: "1.2.3.7".into(),
        sop_class_uid: GSPS.into(),
        sop_instance_uid: sop.into(),
    }
}
fn kos() -> Object {
    let mut doc = new_key_object_selection(
        "1.2.3.9.1",
        &[image("1.2.3.1.1", vec![]), image("1.2.3.1.2", vec![3])],
        None,
    );
    doc.series_instance_uid = "1.2.3.9".into();
    doc.dataset().expect("KOS data set")
}
#[test]
fn images_are_selected_with_their_states_and_read_back() {
    let mut obj = kos();
    let states = vec![
        state("1.2.3.1.1", "1.2.3.7.1"),
        state("1.2.3.1.2", "1.2.3.7.2"),
    ];
    assert_eq!(attach_presentation_states(&mut obj, &states), Ok(2));
    assert_eq!(presentation_states(&obj), states);
    let doc = read_document(Some(&obj)).expect("read");
    let images = crate::sr::kos::key_object_selection_images(Some(&doc));
    assert_eq!(images.len(), 2);
    assert_eq!(images[1].frames, vec![3]);
    let refs = crate::derivation::identity::referenced_instances(&obj);
    let sops: Vec<&str> = refs.iter().map(|r| r.sop_instance_uid.as_str()).collect();
    assert!(
        sops.contains(&"1.2.3.7.1") && sops.contains(&"1.2.3.7.2"),
        "{sops:?}"
    );
    assert!(sops.contains(&"1.2.3.1.1"));
    assert_eq!(attach_presentation_states(&mut obj, &states[..1]), Ok(1));
    assert_eq!(presentation_states(&obj), states);
    let evidence_states = refs.iter().filter(|r| r.sop_class_uid == GSPS).count();
    let again = crate::derivation::identity::referenced_instances(&obj)
        .iter()
        .filter(|r| r.sop_class_uid == GSPS)
        .count();
    assert_eq!(evidence_states, again);
}
#[test]
fn a_state_for_an_unselected_image_or_without_uids_changes_nothing() {
    let mut obj = kos();
    let before = obj.clone();
    assert!(attach_presentation_states(&mut obj, &[state("9.9.9", "1.2.3.7.1")]).is_err());
    let mut incomplete = state("1.2.3.1.1", "1.2.3.7.1");
    incomplete.series_instance_uid.clear();
    assert!(attach_presentation_states(&mut obj, &[incomplete]).is_err());
    assert_eq!(obj.elements(), before.elements());
    assert!(presentation_states(&obj).is_empty());
}
