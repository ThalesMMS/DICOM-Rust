#![forbid(unsafe_code)]
use super::error::Error;
use super::obj::{Object, TAG_SPECIFIC_CHARACTER_SET};
use super::text::trim_text_value_bytes;
use super::types::{Element, ElementHeader, Tag, Value, Vr};
use super::writer::encode_element_explicit_le;
const TAG_PATIENTS_NAME: Tag = Tag::new(0x0010, 0x0010);
const TAG_PATIENT_ID: Tag = Tag::new(0x0010, 0x0020);
const TAG_ISSUER_OF_PATIENT_ID: Tag = Tag::new(0x0010, 0x0021);
const TAG_TYPE_OF_PATIENT_ID: Tag = Tag::new(0x0010, 0x0022);
const TAG_ISSUER_QUALIFIERS: Tag = Tag::new(0x0010, 0x0024);
const TAG_PATIENTS_BIRTH_DATE: Tag = Tag::new(0x0010, 0x0030);
const TAG_PATIENTS_SEX: Tag = Tag::new(0x0010, 0x0040);
pub const PATIENT_IDENTITY_TAGS: [Tag; 7] = [
    TAG_PATIENTS_NAME,
    TAG_PATIENT_ID,
    TAG_ISSUER_OF_PATIENT_ID,
    TAG_TYPE_OF_PATIENT_ID,
    TAG_ISSUER_QUALIFIERS,
    TAG_PATIENTS_BIRTH_DATE,
    TAG_PATIENTS_SEX,
];
pub const ERR_PATIENT_IDENTITY_CHARACTER_SET: &str =
    "dicom: patient identity uses a character set the target does not declare";
fn is_type2(tag: Tag) -> bool {
    matches!(
        tag,
        TAG_PATIENTS_NAME | TAG_PATIENT_ID | TAG_PATIENTS_BIRTH_DATE | TAG_PATIENTS_SEX
    )
}
pub(super) fn string_values(element: &Element) -> Vec<String> {
    let vr = element.vr();
    match &element.value {
        Value::Raw(raw) => {
            let parts: Vec<&[u8]> = raw.split(|&b| b == b'\\').collect();
            if parts.len() == 1 && trim_text_value_bytes(vr, parts[0]).is_empty() {
                return Vec::new();
            }
            parts
                .iter()
                .map(|p| String::from_utf8_lossy(trim_text_value_bytes(vr, p)).into_owned())
                .collect()
        }
        Value::Strings(values) => values
            .iter()
            .map(|v| super::text::trim_text_value(vr, v).to_string())
            .collect(),
        _ => Vec::new(),
    }
}
fn character_set_terms(obj: &Object) -> String {
    let Some(element) = obj.get(TAG_SPECIFIC_CHARACTER_SET) else {
        return String::new();
    };
    let terms: Vec<String> = string_values(element)
        .iter()
        .map(|v| v.trim().to_string())
        .collect();
    terms.join("\\").trim_end_matches('\\').to_string()
}
fn is_plain_ascii(value: &[u8]) -> bool {
    value.iter().all(|&b| b < 0x80 && b != 0x1b)
}
fn element_has_non_ascii_text(element: &Element) -> bool {
    match &element.value {
        Value::Sequence(items) => items
            .iter()
            .any(|item| item.elements.iter().any(element_has_non_ascii_text)),
        Value::Strings(values) => values.iter().any(|v| !is_plain_ascii(v.as_bytes())),
        Value::Raw(raw) => element.vr().is_string_like() && !is_plain_ascii(raw),
        _ => false,
    }
}
pub(super) fn previous_value(existing: Option<&Element>, replacement: &Element) -> Element {
    if let Some(existing) = existing {
        return existing.clone();
    }
    let header = ElementHeader {
        tag: replacement.tag(),
        vr: replacement.vr(),
        length: 0,
        length_set: false,
    };
    if replacement.vr() == Vr::SQ {
        return Element {
            header,
            value: Value::Sequence(Vec::new()),
        };
    }
    Element {
        header,
        value: Value::Raw(Vec::new()),
    }
}
pub(super) fn element_empty(element: &Element) -> bool {
    match &element.value {
        Value::Nil => !element.header.length_set || element.header.length == 0,
        Value::Sequence(items) => items.is_empty(),
        Value::Strings(values) => values.iter().all(|v| v.trim().is_empty()),
        Value::Raw(raw) => raw.is_empty(),
        _ => encode_element_explicit_le(element)
            .is_some_and(|encoded| encoded.len() <= 12 && encoded_value_length(&encoded) == 0),
    }
}
fn encoded_value_length(encoded: &[u8]) -> usize {
    if encoded.len() < 8 {
        return 0;
    }
    let long = Vr::parse(&encoded[4..6]).is_some_and(Vr::uses_long_explicit_length);
    if long && encoded.len() >= 12 {
        return u32::from_le_bytes([encoded[8], encoded[9], encoded[10], encoded[11]]) as usize;
    }
    usize::from(u16::from_le_bytes([encoded[6], encoded[7]]))
}
pub(super) fn elements_equal(a: &Element, b: &Element) -> bool {
    if a.tag() != b.tag() || a.vr() != b.vr() {
        return false;
    }
    let (a_missing, b_missing) = (matches!(a.value, Value::Nil), matches!(b.value, Value::Nil));
    if a_missing || b_missing {
        return a_missing && b_missing && a.header.length == b.header.length;
    }
    match (encode_element_explicit_le(a), encode_element_explicit_le(b)) {
        (Some(x), Some(y)) => x == y,
        _ => a.value == b.value,
    }
}
pub fn copy_patient_identity(source: &Object, obj: &mut Object) -> Result<Vec<Element>, Error> {
    let aliases = [
        (TAG_PATIENTS_NAME, Tag::new(0x10, 0x1001), Vr::PN),
        (TAG_PATIENT_ID, Tag::new(0x10, 0x1000), Vr::LO),
    ];
    let mut patch = Object::new();
    let mut prepared = Object::new();
    let mut modified = Vec::new();
    let incompatible = |tag| Error::msg(format!("{ERR_PATIENT_IDENTITY_CHARACTER_SET}: {tag}"));
    if let Some(declaration) = obj.get(TAG_SPECIFIC_CHARACTER_SET) {
        patch.put(declaration.clone());
    } else if PATIENT_IDENTITY_TAGS
        .iter()
        .any(|tag| source.get(*tag).is_some_and(element_has_non_ascii_text))
    {
        if obj.elements().iter().any(element_has_non_ascii_text) {
            return Err(incompatible(TAG_SPECIFIC_CHARACTER_SET));
        }
        patch.set_strings(
            TAG_SPECIFIC_CHARACTER_SET,
            Vr::CS,
            &["ISO_IR 192".to_owned()],
        )?;
        modified.push(previous_value(
            None,
            patch.get(TAG_SPECIFIC_CHARACTER_SET).unwrap(),
        ));
    }
    if let Some(cs) = patch.get(TAG_SPECIFIC_CHARACTER_SET) {
        prepared.put(cs.clone());
    }
    let different = character_set_terms(source) != character_set_terms(&patch);
    let charset = patch
        .character_set()
        .map_err(|_| incompatible(TAG_SPECIFIC_CHARACTER_SET))?;
    for tag in PATIENT_IDENTITY_TAGS {
        if let Some(prior) = obj.get(tag) {
            patch.put(prior.clone());
        }
        if let Some(element) = source.get(tag) {
            if different && element_has_non_ascii_text(element) {
                let vr = element.vr();
                if !vr.uses_specific_character_set() {
                    return Err(incompatible(tag));
                }
                let values = source.lookup_strings(tag).map_err(|_| incompatible(tag))?;
                for text in &values {
                    if vr == Vr::PN {
                        charset.encode_person_name(text)
                    } else {
                        charset.encode(text)
                    }
                    .map_err(|_| incompatible(tag))?;
                }
                prepared
                    .set_strings(tag, vr, &values)
                    .map_err(|_| incompatible(tag))?;
            } else {
                prepared.put(element.clone());
            }
        }
    }
    modified.extend(apply_identity(&prepared, &mut patch));
    for (tag, alias, vr) in aliases {
        if obj.get(tag).is_none() || !modified.iter().any(|v| v.tag() == tag) {
            continue;
        }
        let old = obj.lookup_strings(tag)?;
        if old.iter().all(|text| text.trim().is_empty())
            || patch.get_strings(tag).as_ref() == Some(&old)
        {
            continue;
        }
        let mut values = if obj.get(alias).is_some() {
            obj.lookup_strings(alias)?
        } else {
            Vec::new()
        };
        values.extend(old.into_iter().filter(|text| !text.trim().is_empty()));
        patch
            .set_strings(alias, vr, &values)
            .map_err(|_| incompatible(alias))?;
        modified.push(previous_value(obj.get(alias), patch.get(alias).unwrap()));
    }
    for old in &modified {
        if let Some(updated) = patch.get(old.tag()) {
            obj.put(updated.clone());
        } else {
            obj.remove(old.tag());
        }
    }
    Ok(modified)
}
fn apply_identity(source: &Object, obj: &mut Object) -> Vec<Element> {
    let issuer_before = obj.get_string(TAG_ISSUER_OF_PATIENT_ID).unwrap_or_default();
    let issuer_after = source
        .get_string(TAG_ISSUER_OF_PATIENT_ID)
        .unwrap_or_default();
    let issuer_changes = issuer_before.trim() != issuer_after.trim();
    let mut modified = Vec::new();
    for tag in PATIENT_IDENTITY_TAGS {
        let existing = obj.get(tag).cloned();
        if let Some(replacement) = source.get(tag) {
            if existing
                .as_ref()
                .is_some_and(|e| elements_equal(e, replacement))
            {
                continue;
            }
            modified.push(previous_value(existing.as_ref(), replacement));
            obj.put(replacement.clone());
            continue;
        }
        let Some(existing) = existing else {
            continue;
        };
        if is_type2(tag) {
            if element_empty(&existing) {
                continue;
            }
            obj.put(previous_value(None, &existing));
            modified.push(existing);
        } else if tag == TAG_ISSUER_QUALIFIERS && !issuer_changes {
            continue;
        } else {
            modified.push(existing);
            obj.remove(tag);
        }
    }
    modified
}
