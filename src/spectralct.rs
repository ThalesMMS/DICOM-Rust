#![forbid(unsafe_code)]
use crate::object::{Object, Tag, Vr};
const IMAGE_TYPE: Tag = Tag::new(0x0008, 0x0008);
const FRAME_TYPE: Tag = Tag::new(0x0008, 0x9007);
const MODALITY: Tag = Tag::new(0x0008, 0x0060);
const SERIES_DESCRIPTION: Tag = Tag::new(0x0008, 0x103E);
const MULTIENERGY_ACQUISITION: Tag = Tag::new(0x0018, 0x9361);
const MULTIENERGY_ACQUISITION_SEQUENCE: Tag = Tag::new(0x0018, 0x9362);
const MULTIENERGY_PROCESSING_SEQUENCE: Tag = Tag::new(0x0018, 0x9363);
const MULTIENERGY_CHARACTERISTICS_SEQUENCE: Tag = Tag::new(0x0018, 0x9364);
const CT_IMAGE_FRAME_TYPE: Tag = Tag::new(0x0018, 0x9329);
const MONOENERGETIC_ENERGY: Tag = Tag::new(0x0018, 0x937C);
const MATERIAL_CODE_SEQUENCE: Tag = Tag::new(0x0018, 0x937D);
const DECOMPOSITION_METHOD: Tag = Tag::new(0x0018, 0x937E);
const DECOMPOSITION_DESCRIPTION: Tag = Tag::new(0x0018, 0x937F);
const RESCALE_TYPE: Tag = Tag::new(0x0028, 0x1054);
const PIXEL_VALUE_TRANSFORMATION: Tag = Tag::new(0x0028, 0x9145);
const SHARED_FUNCTIONAL_GROUPS: Tag = Tag::new(0x5200, 0x9229);
const PER_FRAME_FUNCTIONAL_GROUPS: Tag = Tag::new(0x5200, 0x9230);
const CODE_VALUE: Tag = Tag::new(0x0008, 0x0100);
const CODE_MEANING: Tag = Tag::new(0x0008, 0x0104);
const MAX_DEPTH: usize = 5;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    VirtualMonoenergetic,
    MaterialSpecific,
    MaterialRemoved,
    MaterialFractional,
    EffectiveAtomicNumber,
    ElectronDensity,
    MaterialModified,
    MaterialValueBased,
}
impl Kind {
    pub const ALL: [Kind; 8] = [
        Kind::VirtualMonoenergetic,
        Kind::MaterialSpecific,
        Kind::MaterialRemoved,
        Kind::MaterialFractional,
        Kind::EffectiveAtomicNumber,
        Kind::ElectronDensity,
        Kind::MaterialModified,
        Kind::MaterialValueBased,
    ];
    pub fn term(self) -> &'static str {
        match self {
            Kind::VirtualMonoenergetic => "VMI",
            Kind::MaterialSpecific => "MAT_SPECIFIC",
            Kind::MaterialRemoved => "MAT_REMOVED",
            Kind::MaterialFractional => "MAT_FRACTIONAL",
            Kind::EffectiveAtomicNumber => "EFFECTIVE_ATOMIC_NUMBER",
            Kind::ElectronDensity => "ELECTRON_DENSITY",
            Kind::MaterialModified => "MAT_MODIFIED",
            Kind::MaterialValueBased => "MAT_VALUE_BASED",
        }
    }
    fn from_term(term: &str) -> Option<Kind> {
        let term = term.trim();
        Kind::ALL
            .into_iter()
            .find(|k| k.term().eq_ignore_ascii_case(term))
    }
    pub fn caption(self) -> &'static str {
        match self {
            Kind::VirtualMonoenergetic => "Virtual monoenergetic image",
            Kind::MaterialSpecific => "Material-specific map",
            Kind::MaterialRemoved => "Material-removed image",
            Kind::MaterialFractional => "Material fraction map",
            Kind::EffectiveAtomicNumber => "Effective atomic number map",
            Kind::ElectronDensity => "Electron density map",
            Kind::MaterialModified => "Material-modified image",
            Kind::MaterialValueBased => "Material value-based map",
        }
    }
    fn attenuation(self) -> bool {
        matches!(self, Kind::VirtualMonoenergetic | Kind::MaterialRemoved)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueUnit {
    Hounsfield,
    HounsfieldAssumed,
    Other(String),
    Unstated,
}
impl ValueUnit {
    pub fn is_hounsfield(&self) -> bool {
        matches!(self, ValueUnit::Hounsfield | ValueUnit::HounsfieldAssumed)
    }
    pub fn label(&self) -> String {
        match self {
            ValueUnit::Hounsfield | ValueUnit::HounsfieldAssumed => "HU".into(),
            ValueUnit::Other(unit) => unit.clone(),
            ValueUnit::Unstated => "?".into(),
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpectralIdentity {
    pub multienergy_acquisition: bool,
    pub kind: Option<Kind>,
    pub image_type: Vec<String>,
    pub kev: Option<f64>,
    pub kev_from_description: Option<f64>,
    pub materials: Vec<String>,
    pub decomposition_method: String,
    pub decomposition_description: String,
    pub rescale_type: String,
    pub mapping_unit: Option<(String, String)>,
}
fn rescale_type_unit(term: &str) -> Option<ValueUnit> {
    let term = term.trim().to_ascii_uppercase();
    Some(match term.as_str() {
        "" => return None,
        "HU" => ValueUnit::Hounsfield,
        "HU_MOD" => ValueUnit::Other("HU_MOD".into()),
        "Z_EFF" => ValueUnit::Other("Zeff".into()),
        "ED" => ValueUnit::Other("ED".into()),
        "EDW" => ValueUnit::Other("EDW".into()),
        "MGML" => ValueUnit::Other("mg/mL".into()),
        "PCT" => ValueUnit::Other("%".into()),
        "US" => ValueUnit::Unstated,
        other => ValueUnit::Other(other.to_string()),
    })
}
impl SpectralIdentity {
    pub fn is_spectral(&self) -> bool {
        self.multienergy_acquisition
            || self.kind.is_some()
            || self.kev.is_some()
            || self.kev_from_description.is_some()
            || !self.materials.is_empty()
    }
    pub fn value_unit(&self) -> ValueUnit {
        if let Some((value, meaning)) = &self.mapping_unit {
            if value == "[hnsf'U]" || value.eq_ignore_ascii_case("HU") {
                return ValueUnit::Hounsfield;
            }
            let label = if value.is_empty() { meaning } else { value };
            if !label.is_empty() && label != "1" {
                return ValueUnit::Other(label.clone());
            }
            if label == "1" {
                return ValueUnit::Other("no unit".into());
            }
        }
        if let Some(unit) = rescale_type_unit(&self.rescale_type) {
            return unit;
        }
        match self.kind {
            Some(kind) if kind.attenuation() => ValueUnit::HounsfieldAssumed,
            Some(Kind::EffectiveAtomicNumber) => ValueUnit::Other("Zeff".into()),
            Some(_) => ValueUnit::Unstated,
            None => ValueUnit::HounsfieldAssumed,
        }
    }
}
pub fn kev_in_text(text: &str) -> Option<f64> {
    let lower = text.to_ascii_lowercase();
    let at = lower.find("kev")?;
    let before = lower[..at].trim_end();
    let digits: String = before
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let kev: f64 = digits.parse().ok()?;
    (kev > 0.0 && kev < 1000.0).then_some(kev)
}
fn strings(obj: &Object, tag: Tag) -> Vec<String> {
    obj.get_strings(tag)
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.replace('\0', "").trim().to_string())
        .collect()
}
fn first_string(obj: &Object, tag: Tag) -> String {
    strings(obj, tag).into_iter().next().unwrap_or_default()
}
fn walk(obj: &Object, depth: usize, out: &mut Vec<Object>) {
    if depth == 0 {
        return;
    }
    for element in obj.elements() {
        let tag = element.tag();
        if element.vr() != Vr::SQ
            || tag == PER_FRAME_FUNCTIONAL_GROUPS
            || tag == SHARED_FUNCTIONAL_GROUPS
        {
            continue;
        }
        for item in obj.get_sequence(tag).unwrap_or_default() {
            walk(&item, depth - 1, out);
            out.push(item);
        }
    }
}
pub fn search_objects(dataset: &Object, frame: i64, macros: &[Tag]) -> Vec<Object> {
    let mut objects = Vec::new();
    for tag in macros {
        for item in dataset.functional_group_items(frame, *tag).0 {
            walk(&item, MAX_DEPTH, &mut objects);
            objects.push(item);
        }
    }
    walk(dataset, MAX_DEPTH, &mut objects);
    objects
}
const CT_MACROS: [Tag; 5] = [
    CT_IMAGE_FRAME_TYPE,
    PIXEL_VALUE_TRANSFORMATION,
    MULTIENERGY_ACQUISITION_SEQUENCE,
    MULTIENERGY_PROCESSING_SEQUENCE,
    MULTIENERGY_CHARACTERISTICS_SEQUENCE,
];
pub fn identify(dataset: &Object, frame: i64) -> Option<SpectralIdentity> {
    if !first_string(dataset, MODALITY).eq_ignore_ascii_case("CT") {
        return None;
    }
    let image_type = strings(dataset, IMAGE_TYPE);
    let description = first_string(dataset, SERIES_DESCRIPTION);
    let worth_reading = image_type
        .iter()
        .skip(2)
        .any(|v| Kind::from_term(v).is_some())
        || dataset.has(MULTIENERGY_ACQUISITION)
        || dataset.has(MULTIENERGY_ACQUISITION_SEQUENCE)
        || dataset.has(MULTIENERGY_PROCESSING_SEQUENCE)
        || dataset.has_functional_groups()
        || rescale_type_unit(&first_string(dataset, RESCALE_TYPE))
            .is_some_and(|u| !u.is_hounsfield())
        || kev_in_text(&description).is_some();
    if !worth_reading {
        return None;
    }
    let found = search_objects(dataset, frame, &CT_MACROS);
    let objects: Vec<&Object> = found.iter().chain(std::iter::once(dataset)).collect();
    let mut id = SpectralIdentity::default();
    let frame_type = objects
        .iter()
        .map(|o| strings(o, FRAME_TYPE))
        .find(|v| !v.is_empty());
    id.image_type = frame_type.unwrap_or(image_type);
    id.kind = id
        .image_type
        .iter()
        .skip(2)
        .find_map(|v| Kind::from_term(v));
    for o in &objects {
        if !id.multienergy_acquisition
            && (first_string(o, MULTIENERGY_ACQUISITION).eq_ignore_ascii_case("YES")
                || o.has(MULTIENERGY_ACQUISITION_SEQUENCE)
                || o.has(MULTIENERGY_PROCESSING_SEQUENCE))
        {
            id.multienergy_acquisition = true;
        }
        if id.kev.is_none()
            && let Ok(values) = o.get_floats(MONOENERGETIC_ENERGY)
            && let Some(kev) = values
                .first()
                .copied()
                .filter(|v| v.is_finite() && *v > 0.0)
        {
            id.kev = Some(kev);
        }
        if id.decomposition_method.is_empty() {
            id.decomposition_method = first_string(o, DECOMPOSITION_METHOD);
        }
        if id.decomposition_description.is_empty() {
            id.decomposition_description = first_string(o, DECOMPOSITION_DESCRIPTION);
        }
        for item in o.get_sequence(MATERIAL_CODE_SEQUENCE).unwrap_or_default() {
            let meaning = first_string(&item, CODE_MEANING);
            let name = if meaning.is_empty() {
                first_string(&item, CODE_VALUE)
            } else {
                meaning
            };
            if !name.is_empty() && !id.materials.contains(&name) {
                id.materials.push(name);
            }
        }
    }
    let (transform, _, _) = dataset.functional_group_item(frame, PIXEL_VALUE_TRANSFORMATION);
    id.rescale_type = transform
        .as_ref()
        .map(|t| first_string(t, RESCALE_TYPE))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| first_string(dataset, RESCALE_TYPE));
    let (mappings, _) = crate::realworld::mappings_at(Some(dataset), frame);
    id.mapping_unit = mappings
        .iter()
        .map(|m| {
            (
                m.units.code_value.trim().to_string(),
                m.units.code_meaning.trim().to_string(),
            )
        })
        .find(|(v, m)| !v.is_empty() || !m.is_empty());
    if id.kev.is_none() && id.kind.is_none_or(|k| k == Kind::VirtualMonoenergetic) {
        id.kev_from_description = kev_in_text(&description);
    }
    let non_hu_rescale = rescale_type_unit(&id.rescale_type).is_some_and(|u| !u.is_hounsfield());
    (id.is_spectral() || (non_hu_rescale && id.rescale_type != "US")).then_some(id)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn element(group: u16, elem: u16, vr: &str, value: &[u8]) -> Vec<u8> {
        let mut value = value.to_vec();
        if value.len() % 2 == 1 {
            value.push(if matches!(vr, "UI" | "OB" | "OW") {
                0
            } else {
                b' '
            });
        }
        let mut out = Vec::with_capacity(value.len() + 12);
        out.extend_from_slice(&group.to_le_bytes());
        out.extend_from_slice(&elem.to_le_bytes());
        out.extend_from_slice(vr.as_bytes());
        if matches!(vr, "OB" | "OW" | "OF" | "OD" | "SQ" | "UT" | "UN") {
            out.extend_from_slice(&[0, 0]);
            out.extend_from_slice(&(value.len() as u32).to_le_bytes());
        } else {
            out.extend_from_slice(&(value.len() as u16).to_le_bytes());
        }
        out.extend(value);
        out
    }
    fn sequence(group: u16, elem: u16, items: &[Vec<u8>]) -> Vec<u8> {
        let mut body = Vec::new();
        for item in items {
            body.extend_from_slice(&0xFFFEu16.to_le_bytes());
            body.extend_from_slice(&0xE000u16.to_le_bytes());
            body.extend_from_slice(&(item.len() as u32).to_le_bytes());
            body.extend_from_slice(item);
        }
        element(group, elem, "SQ", &body)
    }
    fn code_item(value: &str, scheme: &str, meaning: &str) -> Vec<u8> {
        let mut out = element(0x0008, 0x0100, "SH", value.as_bytes());
        out.extend(element(0x0008, 0x0102, "SH", scheme.as_bytes()));
        out.extend(element(0x0008, 0x0104, "LO", meaning.as_bytes()));
        out
    }
    const ENHANCED_CT: &str = "1.2.840.10008.5.1.4.1.1.2.1";
    fn dataset(
        image_type: &str,
        kev: Option<&str>,
        materials: &[&str],
        rescale_type: &str,
        unit: Option<(&str, &str)>,
        description: &str,
    ) -> Object {
        let mut body = Vec::new();
        body.extend(element(0x0008, 0x0008, "CS", image_type.as_bytes()));
        body.extend(element(0x0008, 0x0016, "UI", ENHANCED_CT.as_bytes()));
        body.extend(element(0x0008, 0x0018, "UI", b"2.25.4390001"));
        body.extend(element(0x0008, 0x0060, "CS", b"CT"));
        body.extend(element(0x0008, 0x103E, "LO", description.as_bytes()));
        body.extend(element(0x0018, 0x9361, "CS", b"YES"));
        let mut shared = Vec::new();
        let mut processing = Vec::new();
        if let Some(kev) = kev {
            processing.extend(element(
                0x0018,
                0x937C,
                "FD",
                &kev.parse::<f64>().unwrap().to_le_bytes(),
            ));
        }
        if !materials.is_empty() {
            let codes: Vec<Vec<u8>> = materials
                .iter()
                .map(|m| code_item(&m.to_ascii_uppercase(), "99TEST", m))
                .collect();
            processing.extend(sequence(0x0018, 0x937D, &codes));
            processing.extend(element(0x0018, 0x937E, "CS", b"IMAGE_BASED"));
        }
        if !processing.is_empty() {
            shared.extend(sequence(0x0018, 0x9363, &[processing]));
        }
        let mut transform = element(0x0028, 0x1052, "DS", b"0");
        transform.extend(element(0x0028, 0x1053, "DS", b"1"));
        if !rescale_type.is_empty() {
            transform.extend(element(0x0028, 0x1054, "LO", rescale_type.as_bytes()));
        }
        shared.extend(sequence(0x0028, 0x9145, &[transform]));
        if let Some((value, meaning)) = unit {
            let mut mapping = sequence(0x0040, 0x08EA, &[code_item(value, "UCUM", meaning)]);
            mapping.extend(element(0x0040, 0x9210, "SH", b"MAP"));
            mapping.extend(element(0x0040, 0x9211, "US", &4095u16.to_le_bytes()));
            mapping.extend(element(0x0040, 0x9216, "US", &0u16.to_le_bytes()));
            mapping.extend(element(0x0040, 0x9224, "FD", &0f64.to_le_bytes()));
            mapping.extend(element(0x0040, 0x9225, "FD", &0.1f64.to_le_bytes()));
            shared.extend(sequence(0x0040, 0x9096, &[mapping]));
        }
        body.extend(sequence(0x5200, 0x9229, &[shared]));
        crate::object::read_data_set_bytes(
            &body,
            crate::object::transfer::EXPLICIT_VR_LITTLE_ENDIAN,
        )
        .expect("data set parses")
    }
    #[test]
    fn monoenergetic_image_keeps_hounsfield_units() {
        let ds = dataset(
            "DERIVED\\PRIMARY\\AXIAL\\VMI",
            Some("70"),
            &[],
            "HU",
            None,
            "",
        );
        let id = identify(&ds, 0).unwrap();
        assert_eq!(id.kind, Some(Kind::VirtualMonoenergetic));
        assert_eq!(id.kev, Some(70.0));
        assert!(id.multienergy_acquisition);
        assert_eq!(id.value_unit(), ValueUnit::Hounsfield);
    }
    #[test]
    fn material_maps_are_not_hounsfield() {
        let iodine = dataset(
            "DERIVED\\PRIMARY\\AXIAL\\MAT_SPECIFIC",
            None,
            &["Iodine"],
            "MGML",
            None,
            "",
        );
        let id = identify(&iodine, 0).unwrap();
        assert_eq!(id.kind, Some(Kind::MaterialSpecific));
        assert_eq!(id.materials, vec!["Iodine".to_string()]);
        assert_eq!(id.decomposition_method, "IMAGE_BASED");
        assert_eq!(id.value_unit(), ValueUnit::Other("mg/mL".into()));
        assert!(!id.value_unit().is_hounsfield());
        let zeff = dataset(
            "DERIVED\\PRIMARY\\AXIAL\\EFFECTIVE_ATOMIC_NUMBER",
            None,
            &[],
            "",
            None,
            "",
        );
        let id = identify(&zeff, 0).unwrap();
        assert_eq!(id.value_unit(), ValueUnit::Other("Zeff".into()));
        let mapped = dataset(
            "DERIVED\\PRIMARY\\AXIAL\\MAT_SPECIFIC",
            None,
            &["Calcium"],
            "US",
            Some(("mg/cm3", "milligram per cubic centimeter")),
            "",
        );
        assert_eq!(
            identify(&mapped, 0).unwrap().value_unit(),
            ValueUnit::Other("mg/cm3".into())
        );
        let bare = dataset(
            "DERIVED\\PRIMARY\\AXIAL\\MAT_FRACTIONAL",
            None,
            &[],
            "",
            None,
            "",
        );
        let id = identify(&bare, 0).unwrap();
        assert_eq!(id.value_unit(), ValueUnit::Unstated);
    }
    #[test]
    fn conventional_ct_and_description_energies() {
        let mut body = Vec::new();
        body.extend(element(0x0008, 0x0008, "CS", b"ORIGINAL\\PRIMARY\\AXIAL"));
        body.extend(element(0x0008, 0x0060, "CS", b"CT"));
        body.extend(element(0x0008, 0x103E, "LO", b"Abdomen 2.0"));
        body.extend(element(0x0028, 0x1054, "LO", b"HU"));
        let plain = crate::object::read_data_set_bytes(
            &body,
            crate::object::transfer::EXPLICIT_VR_LITTLE_ENDIAN,
        )
        .unwrap();
        assert_eq!(identify(&plain, 0), None);
        let described = dataset(
            "DERIVED\\SECONDARY\\AXIAL",
            None,
            &[],
            "",
            None,
            "MonoE 55keV",
        );
        let id = identify(&described, 0).unwrap();
        assert_eq!((id.kev, id.kev_from_description), (None, Some(55.0)));
        assert_eq!(kev_in_text("VMI 40 keV"), Some(40.0));
        assert_eq!(kev_in_text("120 kVp"), None);
    }
}
