use super::GLUCOSE_MG_DL_PER_MMOL_L;
use crate::object::{Object, Tag};
use crate::textfmt::to_upper;
const TAG_MANUFACTURER: Tag = Tag::new(0x0008, 0x0070);
const TAG_MODEL_NAME: Tag = Tag::new(0x0008, 0x1090);
const TAG_CODE_VALUE: Tag = Tag::new(0x0008, 0x0100);
const TAG_CODING_SCHEME_DESIGNATOR: Tag = Tag::new(0x0008, 0x0102);
const TAG_CODE_MEANING: Tag = Tag::new(0x0008, 0x0104);
const TAG_LONG_CODE_VALUE: Tag = Tag::new(0x0008, 0x0119);
const TAG_URN_CODE_VALUE: Tag = Tag::new(0x0008, 0x0120);
const TAG_RADIOPHARMACEUTICAL: Tag = Tag::new(0x0018, 0x0031);
const TAG_RADIONUCLIDE_HALF_LIFE: Tag = Tag::new(0x0018, 0x1075);
const TAG_ACQUISITION_CONTEXT_SEQUENCE: Tag = Tag::new(0x0040, 0x0555);
const TAG_MEASUREMENT_UNITS_CODE_SEQUENCE: Tag = Tag::new(0x0040, 0x08EA);
const TAG_CONCEPT_NAME_CODE_SEQUENCE: Tag = Tag::new(0x0040, 0xA043);
const TAG_NUMERIC_VALUE: Tag = Tag::new(0x0040, 0xA30A);
const TAG_RADIOPHARMACEUTICAL_INFORMATION_SEQUENCE: Tag = Tag::new(0x0054, 0x0016);
const TAG_RADIONUCLIDE_CODE_SEQUENCE: Tag = Tag::new(0x0054, 0x0300);
const TAG_RADIOPHARMACEUTICAL_CODE_SEQUENCE: Tag = Tag::new(0x0054, 0x0304);
const TAG_RECONSTRUCTION_METHOD: Tag = Tag::new(0x0054, 0x1103);
pub const HALF_LIFE_TOLERANCE: f64 = 0.01;
pub const GLUCOSE_CONCEPTS: [(&str, &str); 6] = [
    ("LN", "2339-0"),
    ("LN", "2345-7"),
    ("LN", "15074-8"),
    ("LN", "14749-6"),
    ("LN", "41653-7"),
    ("SCT", "434912009"),
];
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodeItem {
    pub value: String,
    pub scheme: String,
    pub meaning: String,
}
impl CodeItem {
    pub fn first_of(obj: &Object, tag: Tag) -> Option<CodeItem> {
        let items = obj.get_sequence(tag)?;
        let item = items.first()?;
        let text = |t: Tag| item.get_string(t).unwrap_or_default().trim().to_string();
        let mut value = text(TAG_CODE_VALUE);
        if value.is_empty() {
            value = text(TAG_LONG_CODE_VALUE);
        }
        if value.is_empty() {
            value = text(TAG_URN_CODE_VALUE);
        }
        let scheme = text(TAG_CODING_SCHEME_DESIGNATOR);
        if value.is_empty() || scheme.is_empty() {
            return None;
        }
        Some(CodeItem {
            value,
            scheme,
            meaning: text(TAG_CODE_MEANING),
        })
    }
    pub fn text(&self) -> String {
        if self.meaning.is_empty() {
            format!("{} {}", self.scheme, self.value)
        } else {
            format!("{} ({} {})", self.meaning, self.scheme, self.value)
        }
    }
    fn same_scheme(&self, other: &CodeItem) -> bool {
        scheme_key(&self.scheme) == scheme_key(&other.scheme)
    }
}
fn scheme_key(s: &str) -> String {
    to_upper(s.trim())
}
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AcquisitionFacts {
    pub radiopharmaceutical: String,
    pub radiopharmaceutical_code: Option<CodeItem>,
    pub radionuclide_code: Option<CodeItem>,
    pub half_life_seconds: f64,
    pub manufacturer: String,
    pub model: String,
    pub reconstruction: String,
}
impl AcquisitionFacts {
    pub fn of(dataset: &Object) -> AcquisitionFacts {
        let text = |obj: &Object, t: Tag| {
            obj.get_string(t)
                .unwrap_or_default()
                .trim_end_matches('\0')
                .trim()
                .to_string()
        };
        let mut facts = AcquisitionFacts {
            manufacturer: text(dataset, TAG_MANUFACTURER),
            model: text(dataset, TAG_MODEL_NAME),
            reconstruction: text(dataset, TAG_RECONSTRUCTION_METHOD),
            ..AcquisitionFacts::default()
        };
        if let Some(items) = dataset.get_sequence(TAG_RADIOPHARMACEUTICAL_INFORMATION_SEQUENCE)
            && let [item] = items.as_slice()
        {
            facts.radiopharmaceutical = text(item, TAG_RADIOPHARMACEUTICAL);
            facts.radiopharmaceutical_code =
                CodeItem::first_of(item, TAG_RADIOPHARMACEUTICAL_CODE_SEQUENCE);
            facts.radionuclide_code = CodeItem::first_of(item, TAG_RADIONUCLIDE_CODE_SEQUENCE);
            facts.half_life_seconds = match item.get_floats(TAG_RADIONUCLIDE_HALF_LIFE) {
                Ok(v) if v.len() == 1 && v[0].is_finite() && v[0] > 0.0 => v[0],
                _ => 0.0,
            };
        }
        facts
    }
    pub fn tracer_text(&self) -> String {
        match &self.radiopharmaceutical_code {
            Some(c) if !c.meaning.is_empty() => c.meaning.clone(),
            Some(c) => c.text(),
            None => self.radiopharmaceutical.clone(),
        }
    }
    pub fn scanner_text(&self) -> String {
        [self.manufacturer.as_str(), self.model.as_str()]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ")
    }
    fn radionuclide_text(&self) -> String {
        match &self.radionuclide_code {
            Some(c) => c.text(),
            None if self.half_life_seconds > 0.0 => format!(
                "half-life {} s",
                crate::numtext::format_float(self.half_life_seconds, 'g', -1)
            ),
            None => String::new(),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Agreement {
    Same,
    Different { first: String, second: String },
    Unknown,
}
impl Agreement {
    pub fn differs(&self) -> bool {
        matches!(self, Agreement::Different { .. })
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcquisitionComparison {
    pub radionuclide: Agreement,
    pub radiopharmaceutical: Agreement,
    pub radiopharmaceutical_by_code: bool,
    pub scanner: Agreement,
    pub reconstruction: Agreement,
}
impl AcquisitionComparison {
    pub fn tracer_differs(&self) -> bool {
        self.radionuclide.differs()
            || (self.radiopharmaceutical_by_code && self.radiopharmaceutical.differs())
    }
    pub fn proposal(&self) -> Option<bool> {
        let all = [
            &self.radionuclide,
            &self.radiopharmaceutical,
            &self.scanner,
            &self.reconstruction,
        ];
        if all.iter().any(|a| a.differs()) {
            Some(false)
        } else if all.iter().all(|a| **a == Agreement::Same) {
            Some(true)
        } else {
            None
        }
    }
}
fn letters(s: &str) -> String {
    to_upper(s)
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || !c.is_ascii())
        .collect()
}
fn texts(a: &str, b: &str) -> Agreement {
    let (ka, kb) = (letters(a), letters(b));
    if ka.is_empty() || kb.is_empty() {
        Agreement::Unknown
    } else if ka == kb {
        Agreement::Same
    } else {
        Agreement::Different {
            first: a.trim().to_string(),
            second: b.trim().to_string(),
        }
    }
}
fn codes(a: &CodeItem, b: &CodeItem) -> Agreement {
    if a.value.trim() == b.value.trim() {
        Agreement::Same
    } else {
        Agreement::Different {
            first: a.text(),
            second: b.text(),
        }
    }
}
pub fn compare(a: &AcquisitionFacts, b: &AcquisitionFacts) -> AcquisitionComparison {
    let radionuclide = match (&a.radionuclide_code, &b.radionuclide_code) {
        (Some(x), Some(y)) if x.same_scheme(y) => codes(x, y),
        _ if a.half_life_seconds > 0.0 && b.half_life_seconds > 0.0 => {
            let (x, y) = (a.half_life_seconds, b.half_life_seconds);
            if (x - y).abs() <= HALF_LIFE_TOLERANCE * x.max(y) {
                Agreement::Same
            } else {
                Agreement::Different {
                    first: a.radionuclide_text(),
                    second: b.radionuclide_text(),
                }
            }
        }
        _ => Agreement::Unknown,
    };
    let (radiopharmaceutical, by_code) =
        match (&a.radiopharmaceutical_code, &b.radiopharmaceutical_code) {
            (Some(x), Some(y)) if x.same_scheme(y) => (codes(x, y), true),
            _ => (texts(&a.tracer_text(), &b.tracer_text()), false),
        };
    let scanner = if a.model.is_empty() || b.model.is_empty() {
        Agreement::Unknown
    } else {
        texts(&a.scanner_text(), &b.scanner_text())
    };
    AcquisitionComparison {
        radionuclide,
        radiopharmaceutical,
        radiopharmaceutical_by_code: by_code,
        scanner,
        reconstruction: texts(&a.reconstruction, &b.reconstruction),
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedGlucose {
    pub mg_dl: f64,
    pub value: f64,
    pub unit: String,
    pub concept: CodeItem,
}
impl RecordedGlucose {
    pub fn source_text(&self) -> String {
        format!("Acquisition Context (0040,0555), {}", self.concept.text())
    }
}
pub fn recorded_glucose(dataset: &Object) -> Option<RecordedGlucose> {
    let items = dataset.get_sequence(TAG_ACQUISITION_CONTEXT_SEQUENCE)?;
    items.iter().find_map(|item| {
        let concept = CodeItem::first_of(item, TAG_CONCEPT_NAME_CODE_SEQUENCE)?;
        let known = GLUCOSE_CONCEPTS
            .iter()
            .any(|(s, v)| scheme_key(&concept.scheme) == *s && concept.value == *v);
        if !known {
            return None;
        }
        let value = match item.get_floats(TAG_NUMERIC_VALUE) {
            Ok(v) if v.len() == 1 && v[0].is_finite() => v[0],
            _ => return None,
        };
        let unit = CodeItem::first_of(item, TAG_MEASUREMENT_UNITS_CODE_SEQUENCE)?;
        if scheme_key(&unit.scheme) != "UCUM" {
            return None;
        }
        let mg_dl = match unit.value.to_ascii_lowercase().as_str() {
            "mg/dl" => value,
            "mmol/l" => value * GLUCOSE_MG_DL_PER_MMOL_L,
            _ => return None,
        };
        Some(RecordedGlucose {
            mg_dl,
            value,
            unit: unit.value,
            concept,
        })
    })
}
