use super::{
    CodedEntry, ContentItem, Document, ImageReference, KEY_OBJECT_SELECTION_DOCUMENT_STORAGE,
    RELATIONSHIP_CONTAINS, current_content_date_time, document_series_uid, from_code, value,
};
use crate::codes::dcm;
use std::collections::HashMap;
pub fn kos_title_of_interest() -> CodedEntry {
    from_code(dcm::OfInterest)
}
pub fn kos_finding_concept() -> CodedEntry {
    from_code(dcm::Finding)
}
pub fn new_key_object_selection(
    sop_instance_uid: &str,
    refs: &[ImageReference],
    findings: Option<&HashMap<String, String>>,
) -> Document {
    let (content_date, content_time) = current_content_date_time();
    let mut doc = Document {
        sop_class_uid: KEY_OBJECT_SELECTION_DOCUMENT_STORAGE.into(),
        sop_instance_uid: sop_instance_uid.into(),
        series_instance_uid: document_series_uid(
            KEY_OBJECT_SELECTION_DOCUMENT_STORAGE,
            sop_instance_uid,
            "",
        ),
        modality: "KO".into(),
        title: kos_title_of_interest(),
        content_date,
        content_time,
        ..Default::default()
    };
    for (i, r) in refs.iter().enumerate() {
        if i == 0 {
            doc.study_instance_uid = r.study_instance_uid.clone();
        } else if r.study_instance_uid != doc.study_instance_uid {
            doc.study_instance_uid.clear();
            break;
        }
    }
    let mut lines = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for r in refs {
        let item = ContentItem {
            value_type: value::IMAGE.into(),
            relationship_type: RELATIONSHIP_CONTAINS.into(),
            image: ImageReference {
                study_instance_uid: r.study_instance_uid.clone(),
                series_instance_uid: r.series_instance_uid.clone(),
                sop_class_uid: r.sop_class_uid.clone(),
                sop_instance_uid: r.sop_instance_uid.clone(),
                frames: r.frames.clone(),
            },
            ..Default::default()
        };
        if let Some(finding) = findings.and_then(|f| f.get(&r.sop_instance_uid))
            && !finding.is_empty()
            && seen.insert(&r.sop_instance_uid)
        {
            let text = finding
                .replace('\\', "\\\\")
                .replace('\r', "\\r")
                .replace('\n', "\\n");
            lines.push(format!("Image {}: {text}", r.sop_instance_uid));
        }
        doc.content.push(item);
    }
    if !lines.is_empty() {
        doc.content.insert(
            0,
            ContentItem {
                value_type: value::TEXT.into(),
                relationship_type: RELATIONSHIP_CONTAINS.into(),
                concept_name: from_code(dcm::KeyObjectDescription),
                text: format!("{FINDINGS}\r\n{}", lines.join("\r\n")),
                ..Default::default()
            },
        );
    }
    doc
}
pub fn key_object_selection_images(doc: Option<&Document>) -> Vec<ImageReference> {
    let Some(doc) = doc else {
        return Vec::new();
    };
    doc.content
        .iter()
        .filter(|i| i.value_type == value::IMAGE)
        .map(|i| i.image.clone())
        .collect()
}
const FINDINGS: &str = "IsiX image findings v1";
fn description(doc: &Document) -> Option<HashMap<String, String>> {
    let mut items = doc.content.iter().filter(|i| {
        i.value_type == value::TEXT
            && i.relationship_type == RELATIONSHIP_CONTAINS
            && i.concept_name.code_value == "113012"
            && i.concept_name.coding_scheme_designator == "DCM"
    });
    let text = &items.next()?.text;
    if items.next().is_some() {
        return None;
    }
    let mut lines = text.lines().skip_while(|line| *line != FINDINGS);
    lines.next()?;
    let images: std::collections::HashSet<_> = doc
        .content
        .iter()
        .filter(|i| i.value_type == value::IMAGE && i.relationship_type == RELATIONSHIP_CONTAINS)
        .map(|i| i.image.sop_instance_uid.as_str())
        .collect();
    let mut out = HashMap::new();
    for line in lines {
        let (uid, raw) = line.strip_prefix("Image ")?.split_once(": ")?;
        if !images.contains(uid) {
            return None;
        }
        let mut chars = raw.chars();
        let mut text = String::new();
        while let Some(c) = chars.next() {
            text.push(if c == '\\' {
                match chars.next()? {
                    'r' => '\r',
                    'n' => '\n',
                    '\\' => '\\',
                    _ => return None,
                }
            } else {
                c
            });
        }
        if out.insert(uid.into(), text).is_some() {
            return None;
        }
    }
    Some(out)
}
pub fn key_object_selection_findings(doc: Option<&Document>) -> HashMap<String, String> {
    let Some(doc) = doc else {
        return HashMap::new();
    };
    let mut out = description(doc).unwrap_or_default();
    for item in &doc.content {
        if item.value_type != value::IMAGE || item.image.sop_instance_uid.is_empty() {
            continue;
        }
        if let Some(child) = item
            .children
            .iter()
            .find(|c| c.value_type == value::TEXT && !c.text.is_empty())
        {
            out.insert(item.image.sop_instance_uid.clone(), child.text.clone());
        }
    }
    out
}
#[test]
fn one_description_preserves_findings_by_sop_and_rejects_unreferenced_keys() {
    let refs = ["1.2.3", "1.2.4"].map(|uid| ImageReference {
        sop_instance_uid: uid.into(),
        ..Default::default()
    });
    let findings = HashMap::from([
        ("1.2.3".into(), "first\nImage 1.2.4: not a key".into()),
        ("1.2.4".into(), "Δ\\r".into()),
    ]);
    let mut doc = new_key_object_selection("1.2.5", &refs, Some(&findings));
    assert_eq!(doc.content.len(), 3);
    assert!(doc.content.iter().all(|i| i.children.is_empty()));
    assert_eq!(key_object_selection_findings(Some(&doc)), findings);
    doc.content[0].text.push_str("\r\nImage 2.3.4: other");
    assert!(key_object_selection_findings(Some(&doc)).is_empty());
    doc.content[1].children.push(ContentItem {
        value_type: value::TEXT.into(),
        relationship_type: super::RELATIONSHIP_HAS_ACQ_CONTEXT.into(),
        text: "old".into(),
        ..Default::default()
    });
    assert_eq!(key_object_selection_findings(Some(&doc))["1.2.3"], "old");
}
