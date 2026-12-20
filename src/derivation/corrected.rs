use super::{Derivation, Error, Source, apply as apply_derivation, invalid};
use crate::attrpath::element_from_string;
use crate::charset::SpecificCharacterSet;
use crate::derivedio as dio;
use crate::object::clone::clone_file;
use crate::object::inherit::new_uid;
use crate::object::{File, Object, Tag, Vr};
use std::collections::HashMap;
const TAG_SOP_CLASS_UID: Tag = Tag::new(0x0008, 0x0016);
const TAG_SOP_INSTANCE_UID: Tag = Tag::new(0x0008, 0x0018);
const TAG_STUDY_INSTANCE_UID: Tag = Tag::new(0x0020, 0x000D);
const TAG_SERIES_INSTANCE_UID: Tag = Tag::new(0x0020, 0x000E);
const TAG_SERIES_DESCRIPTION: Tag = Tag::new(0x0008, 0x103E);
const TAG_ORIGINAL_ATTRIBUTES_SEQUENCE: Tag = Tag::new(0x0400, 0x0561);
const TAG_MODIFIED_ATTRIBUTES_SEQUENCE: Tag = Tag::new(0x0400, 0x0550);
const TAG_ATTRIBUTE_MODIFICATION_DATETIME: Tag = Tag::new(0x0400, 0x0562);
const TAG_MODIFYING_SYSTEM: Tag = Tag::new(0x0400, 0x0563);
const TAG_SOURCE_OF_PREVIOUS_VALUES: Tag = Tag::new(0x0400, 0x0564);
const TAG_REASON_FOR_MODIFICATION: Tag = Tag::new(0x0400, 0x0565);
pub const REASON_CORRECT: &str = "CORRECT";
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Correction {
    pub tag: Tag,
    pub vr: Vr,
    pub value: String,
    pub max_values: usize,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Representation(Vr),
    TooManyValues { given: usize, most: usize },
    TooLong { most: usize },
    Character(char),
    Format,
    PersonName,
    NotEncodable,
}
impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Representation(vr) => write!(f, "VR {vr} cannot be corrected"),
            Refusal::TooManyValues { given, most } => {
                write!(f, "{given} values where at most {most} are allowed")
            }
            Refusal::TooLong { most } => write!(f, "longer than {most} characters"),
            Refusal::Character(c) => write!(f, "character {c:?} is not allowed"),
            Refusal::Format => f.write_str("not a valid value of the representation"),
            Refusal::PersonName => {
                f.write_str("a person name has at most three groups of five components")
            }
            Refusal::NotEncodable => f.write_str("cannot be written in the Specific Character Set"),
        }
    }
}
fn max_chars(vr: Vr) -> Option<usize> {
    Some(match vr {
        Vr::CS | Vr::SH | Vr::AE | Vr::DS | Vr::TM => 16,
        Vr::LO | Vr::PN => 64,
        Vr::IS => 12,
        Vr::DA => 8,
        _ => return None,
    })
}
fn valid_date(v: &str) -> bool {
    if v.len() != 8 || !v.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let n = |r: std::ops::Range<usize>| v[r].parse::<u32>().unwrap_or(0);
    let (year, month, day) = (n(0..4), n(4..6), n(6..8));
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    year >= 1 && (1..=days).contains(&day)
}
fn valid_time(v: &str) -> bool {
    let (clock, fraction) = match v.split_once('.') {
        Some((c, f)) => (c, Some(f)),
        None => (v, None),
    };
    if !matches!(clock.len(), 2 | 4 | 6) || !clock.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    if let Some(f) = fraction
        && (clock.len() != 6
            || f.is_empty()
            || f.len() > 6
            || !f.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    let n = |r: std::ops::Range<usize>| clock.get(r).and_then(|s| s.parse::<u32>().ok());
    n(0..2).is_some_and(|h| h < 24)
        && n(2..4).is_none_or(|m| m < 60)
        && n(4..6).is_none_or(|s| s < 60)
}
fn check_one(vr: Vr, value: &str) -> Result<(), Refusal> {
    let Some(most) = max_chars(vr) else {
        return Err(Refusal::Representation(vr));
    };
    if let Some(c) = value.chars().find(|c| c.is_control()) {
        return Err(Refusal::Character(c));
    }
    match vr {
        Vr::PN => {
            let groups: Vec<&str> = value.split('=').collect();
            if groups.len() > 3 || groups.iter().any(|g| g.split('^').count() > 5) {
                return Err(Refusal::PersonName);
            }
            if groups.iter().any(|g| g.chars().count() > most) {
                return Err(Refusal::TooLong { most });
            }
            return Ok(());
        }
        _ if value.chars().count() > most => return Err(Refusal::TooLong { most }),
        _ => {}
    }
    if value.is_empty() {
        return Ok(());
    }
    match vr {
        Vr::CS => {
            if let Some(c) = value
                .chars()
                .find(|c| !(c.is_ascii_uppercase() || c.is_ascii_digit() || *c == ' ' || *c == '_'))
            {
                return Err(Refusal::Character(c));
            }
        }
        Vr::DA if !valid_date(value) => return Err(Refusal::Format),
        Vr::TM if !valid_time(value) => return Err(Refusal::Format),
        Vr::IS if value.trim().parse::<i32>().is_err() => return Err(Refusal::Format),
        Vr::DS if !value.trim().parse::<f64>().is_ok_and(f64::is_finite) => {
            return Err(Refusal::Format);
        }
        _ => {}
    }
    Ok(())
}
pub fn check_correction(
    correction: &Correction,
    charset: Option<&SpecificCharacterSet>,
) -> Result<(), Refusal> {
    let values: Vec<&str> = if correction.value.is_empty() {
        Vec::new()
    } else {
        correction.value.split('\\').collect()
    };
    let most = correction.max_values.max(1);
    if values.len() > most {
        return Err(Refusal::TooManyValues {
            given: values.len(),
            most,
        });
    }
    if max_chars(correction.vr).is_none() {
        return Err(Refusal::Representation(correction.vr));
    }
    for value in &values {
        check_one(correction.vr, value)?;
    }
    if let Some(set) = charset {
        let encoded = if correction.vr == Vr::PN {
            set.encode_person_name(&correction.value)
        } else {
            set.encode(&correction.value)
        };
        if encoded.is_err() {
            return Err(Refusal::NotEncodable);
        }
    }
    Ok(())
}
#[derive(Clone, Debug, Default)]
pub struct UidMap {
    map: HashMap<String, String>,
}
impl UidMap {
    pub fn new() -> UidMap {
        UidMap::default()
    }
    pub fn renewed(&mut self, source: &str) -> String {
        self.map
            .entry(source.to_string())
            .or_insert_with(new_uid)
            .clone()
    }
    pub fn get(&self, source: &str) -> Option<&str> {
        self.map.get(source).map(String::as_str)
    }
}
#[derive(Clone, Debug, Default)]
pub struct CorrectedCopyOptions {
    pub corrections: Vec<Correction>,
    pub new_study: bool,
    pub description: String,
    pub series_description_suffix: String,
    pub modifying_system: String,
    pub source_of_previous_values: String,
    pub modification_datetime: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CopyIdentity {
    pub source_sop_instance_uid: String,
    pub sop_instance_uid: String,
    pub series_instance_uid: String,
    pub study_instance_uid: String,
}
fn append_suffix(description: &str, suffix: &str) -> String {
    if description.ends_with(suffix) {
        return description.to_string();
    }
    let room = 64usize.saturating_sub(suffix.chars().count());
    let kept: String = description.chars().take(room).collect();
    format!("{}{suffix}", kept.trim_end())
}
pub fn corrected_copy(
    source: &File,
    opts: &CorrectedCopyOptions,
    uids: &mut UidMap,
) -> Result<(File, CopyIdentity), Error> {
    make_copy(source, opts, uids, true)
}
pub fn corrected_document(
    source: &File,
    opts: &CorrectedCopyOptions,
    uids: &mut UidMap,
) -> Result<(File, CopyIdentity), Error> {
    make_copy(source, opts, uids, false)
}
fn make_copy(
    source: &File,
    opts: &CorrectedCopyOptions,
    uids: &mut UidMap,
    image: bool,
) -> Result<(File, CopyIdentity), Error> {
    if image && opts.corrections.is_empty() {
        return Err(invalid("a corrected copy needs a correction"));
    }
    let src = &source.dataset;
    let class = dio::clean_uid(src, TAG_SOP_CLASS_UID);
    let sop = dio::clean_uid(src, TAG_SOP_INSTANCE_UID);
    let study = dio::clean_uid(src, TAG_STUDY_INSTANCE_UID);
    let series = dio::clean_uid(src, TAG_SERIES_INSTANCE_UID);
    if [&class, &sop, &study, &series].iter().any(|u| u.is_empty()) {
        return Err(invalid(
            "the source lacks a SOP Class, SOP Instance, Study or Series Instance UID",
        ));
    }
    let charset = src
        .character_set()
        .map_err(|e| invalid(format!("Specific Character Set: {e}")))?;
    for c in &opts.corrections {
        check_correction(c, Some(&charset)).map_err(|r| invalid(format!("{}: {r}", c.tag)))?;
    }
    let mut file = clone_file(source).map_err(|e| invalid(e.to_string()))?;
    let big_endian = file.transfer_syntax.big_endian;
    let obj: &mut Object = &mut file.dataset;
    let mut previous = Vec::new();
    if !image && let Some(original) = obj.get(TAG_SOP_INSTANCE_UID) {
        previous.push(original.clone());
    }
    for tag in [TAG_STUDY_INSTANCE_UID, TAG_SERIES_INSTANCE_UID] {
        if tag == TAG_STUDY_INSTANCE_UID && !opts.new_study {
            continue;
        }
        if let Some(e) = obj.get(tag) {
            previous.push(e.clone());
        }
    }
    for c in &opts.corrections {
        if let Some(e) = obj.get(c.tag) {
            previous.push(e.clone());
        }
        let element = element_from_string(c.tag, c.vr, &c.value, big_endian)
            .map_err(|e| invalid(e.to_string()))?;
        obj.put(element);
    }
    let suffix = opts.series_description_suffix.as_str();
    if !suffix.is_empty() {
        let described = dio::clean_string(obj, TAG_SERIES_DESCRIPTION);
        if !opts
            .corrections
            .iter()
            .any(|c| c.tag == TAG_SERIES_DESCRIPTION)
            && let Some(e) = obj.get(TAG_SERIES_DESCRIPTION)
        {
            previous.push(e.clone());
        }
        obj.put(dio::lo(
            TAG_SERIES_DESCRIPTION,
            &append_suffix(&described, suffix),
        ));
    }
    let identity = CopyIdentity {
        source_sop_instance_uid: sop.clone(),
        sop_instance_uid: uids.renewed(&sop),
        series_instance_uid: uids.renewed(&series),
        study_instance_uid: if opts.new_study {
            uids.renewed(&study)
        } else {
            study
        },
    };
    obj.put(dio::ui(TAG_SOP_INSTANCE_UID, &identity.sop_instance_uid));
    obj.put(dio::ui(
        TAG_SERIES_INSTANCE_UID,
        &identity.series_instance_uid,
    ));
    obj.put(dio::ui(
        TAG_STUDY_INSTANCE_UID,
        &identity.study_instance_uid,
    ));
    let derivation = Derivation {
        description: opts.description.clone(),
        codes: Vec::new(),
        sources: vec![Source {
            sop_class_uid: class,
            sop_instance_uid: sop,
            frames: Vec::new(),
            purpose: None,
        }],
    };
    if image {
        apply_derivation(Some(obj), &derivation)?;
    }
    let mut items = dio::sequence(obj, TAG_ORIGINAL_ATTRIBUTES_SEQUENCE)
        .iter()
        .map(|o| dio::data_set(o.elements().to_vec()))
        .collect::<Vec<_>>();
    let mut item = vec![dio::seq(
        TAG_MODIFIED_ATTRIBUTES_SEQUENCE,
        vec![dio::data_set(previous)],
    )];
    item.push(dio::str_elem(
        TAG_ATTRIBUTE_MODIFICATION_DATETIME,
        Vr::DT,
        &opts.modification_datetime,
    ));
    item.push(dio::lo(TAG_MODIFYING_SYSTEM, &opts.modifying_system));
    item.push(dio::lo(
        TAG_SOURCE_OF_PREVIOUS_VALUES,
        &opts.source_of_previous_values,
    ));
    item.push(dio::cs(TAG_REASON_FOR_MODIFICATION, REASON_CORRECT));
    items.push(dio::data_set(item));
    obj.put(dio::seq(TAG_ORIGINAL_ATTRIBUTES_SEQUENCE, items));
    file.rebuild_file_meta()
        .map_err(|e| invalid(e.to_string()))?;
    Ok((file, identity))
}
#[derive(Clone, Debug, Default)]
pub struct CorrectionRecord {
    pub reason: String,
    pub datetime: String,
    pub modifying_system: String,
    pub previous: Vec<(Tag, String)>,
}
pub fn correction_records(obj: &Object) -> Vec<CorrectionRecord> {
    dio::sequence(obj, TAG_ORIGINAL_ATTRIBUTES_SEQUENCE)
        .iter()
        .map(|item| CorrectionRecord {
            reason: dio::clean_string(item, TAG_REASON_FOR_MODIFICATION),
            datetime: dio::clean_string(item, TAG_ATTRIBUTE_MODIFICATION_DATETIME),
            modifying_system: dio::clean_string(item, TAG_MODIFYING_SYSTEM),
            previous: dio::sequence(item, TAG_MODIFIED_ATTRIBUTES_SEQUENCE)
                .first()
                .map(|modified| {
                    modified
                        .elements()
                        .iter()
                        .map(|e| {
                            (
                                e.tag(),
                                modified.get_strings(e.tag()).unwrap_or_default().join("\\"),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default(),
        })
        .collect()
}
#[cfg(test)]
#[path = "corrected_tests.rs"]
mod tests;
