#![forbid(unsafe_code)]
pub mod implant;
use crate::object::{Object, Tag};
#[cfg(test)]
mod tests;
pub const DIGITAL_MAMMOGRAPHY_FOR_PRESENTATION: &str = "1.2.840.10008.5.1.4.1.1.1.2";
pub const DIGITAL_MAMMOGRAPHY_FOR_PROCESSING: &str = "1.2.840.10008.5.1.4.1.1.1.2.1";
pub const BREAST_TOMOSYNTHESIS: &str = "1.2.840.10008.5.1.4.1.1.13.1.3";
pub const BREAST_PROJECTION_FOR_PRESENTATION: &str = "1.2.840.10008.5.1.4.1.1.13.1.4";
pub const BREAST_PROJECTION_FOR_PROCESSING: &str = "1.2.840.10008.5.1.4.1.1.13.1.5";
pub const SYNTHESIZED_IMAGE_TYPE_VALUES: &[&str] =
    &["SYNTHESIZED", "SYNTHESISED", "SYNTHETIC", "GENERATED_2D"];
const IMAGE_TYPE: Tag = Tag::new(0x0008, 0x0008);
const SOP_CLASS_UID: Tag = Tag::new(0x0008, 0x0016);
const SOP_INSTANCE_UID: Tag = Tag::new(0x0008, 0x0018);
const MODALITY: Tag = Tag::new(0x0008, 0x0060);
const PRESENTATION_INTENT_TYPE: Tag = Tag::new(0x0008, 0x0068);
const CODE_VALUE: Tag = Tag::new(0x0008, 0x0100);
const CODING_SCHEME_DESIGNATOR: Tag = Tag::new(0x0008, 0x0102);
const REFERENCED_IMAGE_SEQUENCE: Tag = Tag::new(0x0008, 0x1140);
const REFERENCED_SOP_CLASS_UID: Tag = Tag::new(0x0008, 0x1150);
const REFERENCED_SOP_INSTANCE_UID: Tag = Tag::new(0x0008, 0x1155);
const REFERENCED_FRAME_NUMBER: Tag = Tag::new(0x0008, 0x1160);
const SOURCE_IMAGE_SEQUENCE: Tag = Tag::new(0x0008, 0x2112);
const DERIVATION_IMAGE_SEQUENCE: Tag = Tag::new(0x0008, 0x9124);
const BODY_PART_EXAMINED: Tag = Tag::new(0x0018, 0x0015);
const VIEW_POSITION: Tag = Tag::new(0x0018, 0x5101);
const STUDY_INSTANCE_UID: Tag = Tag::new(0x0020, 0x000D);
const SERIES_INSTANCE_UID: Tag = Tag::new(0x0020, 0x000E);
const FRAME_OF_REFERENCE_UID: Tag = Tag::new(0x0020, 0x0052);
const LATERALITY: Tag = Tag::new(0x0020, 0x0060);
const IMAGE_LATERALITY: Tag = Tag::new(0x0020, 0x0062);
const FRAME_ANATOMY_SEQUENCE: Tag = Tag::new(0x0020, 0x9071);
const FRAME_LATERALITY: Tag = Tag::new(0x0020, 0x9072);
const NUMBER_OF_FRAMES: Tag = Tag::new(0x0028, 0x0008);
const PURPOSE_OF_REFERENCE_CODE_SEQUENCE: Tag = Tag::new(0x0040, 0xA170);
const VIEW_CODE_SEQUENCE: Tag = Tag::new(0x0054, 0x0220);
const VIEW_MODIFIER_CODE_SEQUENCE: Tag = Tag::new(0x0054, 0x0222);
const SHARED_FUNCTIONAL_GROUPS: Tag = Tag::new(0x5200, 0x9229);
const PER_FRAME_FUNCTIONAL_GROUPS: Tag = Tag::new(0x5200, 0x9230);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum View {
    Cc,
    Mlo,
    Ml,
    Lm,
    Lmo,
    Fb,
    Sio,
    Iso,
    Xccl,
    Xccm,
    Xcc,
    Specimen,
}
const VIEWS: &[(View, &str, &str, &str)] = &[
    (View::Ml, "399260004", "R-10224", "ML"),
    (View::Mlo, "399368009", "R-10226", "MLO"),
    (View::Lm, "399352003", "R-10228", "LM"),
    (View::Lmo, "399099002", "R-10230", "LMO"),
    (View::Cc, "399162004", "R-10242", "CC"),
    (View::Fb, "399196006", "R-10244", "FB"),
    (View::Sio, "399188001", "R-102D0", "SIO"),
    (View::Iso, "441555000", "R-40AAA", "ISO"),
    (View::Xccl, "399192008", "R-1024A", "XCCL"),
    (View::Xccm, "399101009", "R-1024B", "XCCM"),
    (View::Xcc, "", "", "XCC"),
    (View::Specimen, "127457009", "", "SPECIMEN"),
];
impl View {
    pub const ALL: [View; 12] = [
        View::Ml,
        View::Mlo,
        View::Lm,
        View::Lmo,
        View::Cc,
        View::Fb,
        View::Sio,
        View::Iso,
        View::Xccl,
        View::Xccm,
        View::Xcc,
        View::Specimen,
    ];
    fn entry(self) -> (&'static str, &'static str, &'static str) {
        VIEWS
            .iter()
            .find(|(v, ..)| *v == self)
            .map_or(("", "", ""), |(_, sct, srt, abbr)| (sct, srt, abbr))
    }
    pub fn abbreviation(self) -> &'static str {
        self.entry().2
    }
    pub fn code_value(self) -> &'static str {
        self.entry().0
    }
    pub fn from_code(value: &str) -> Option<(View, bool)> {
        let value = value.trim();
        if value.is_empty() {
            return None;
        }
        VIEWS.iter().find_map(|(v, sct, srt, _)| {
            if *sct == value {
                Some((*v, false))
            } else if !srt.is_empty() && srt.eq_ignore_ascii_case(value) {
                Some((*v, true))
            } else {
                None
            }
        })
    }
    pub fn from_view_position(text: &str) -> Option<View> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        VIEWS
            .iter()
            .find(|(.., abbr)| abbr.eq_ignore_ascii_case(text))
            .map(|(v, ..)| *v)
    }
    pub fn is_craniocaudal(self) -> bool {
        matches!(
            self,
            View::Cc | View::Xccl | View::Xccm | View::Xcc | View::Fb
        )
    }
    pub fn is_oblique(self) -> bool {
        matches!(self, View::Mlo | View::Lmo | View::Sio | View::Iso)
    }
    pub fn is_lateral(self) -> bool {
        matches!(self, View::Ml | View::Lm)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Modifier {
    Cleavage,
    AxillaryTail,
    RolledLateral,
    RolledMedial,
    RolledInferior,
    RolledSuperior,
    ImplantDisplaced,
    Magnification,
    SpotCompression,
    Tangential,
    NippleInProfile,
    AnteriorCompression,
    InfraMammaryFold,
    AxillaryTissue,
}
const MODIFIERS: &[(Modifier, &str, &str)] = &[
    (Modifier::Cleavage, "399161006", "CV"),
    (Modifier::AxillaryTail, "399011000", "AT"),
    (Modifier::RolledLateral, "399197002", "RL"),
    (Modifier::RolledMedial, "399226006", "RM"),
    (Modifier::RolledInferior, "414493004", "RI"),
    (Modifier::RolledSuperior, "415670009", "RS"),
    (Modifier::ImplantDisplaced, "399209000", "ID"),
    (Modifier::Magnification, "399163009", "M"),
    (Modifier::SpotCompression, "399055006", "S"),
    (Modifier::Tangential, "399110001", "TAN"),
    (Modifier::NippleInProfile, "442581004", "NP"),
    (Modifier::AnteriorCompression, "441752004", "AC"),
    (Modifier::InfraMammaryFold, "442593008", "IMF"),
    (Modifier::AxillaryTissue, "442580003", "AX"),
];
impl Modifier {
    pub fn from_code(value: &str) -> Option<Modifier> {
        let value = value.trim();
        MODIFIERS
            .iter()
            .find(|(_, code, _)| *code == value)
            .map(|(m, ..)| *m)
    }
    pub fn abbreviation(self) -> &'static str {
        MODIFIERS
            .iter()
            .find(|(m, ..)| *m == self)
            .map_or("", |(.., abbr)| abbr)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    Right,
    Left,
    Both,
}
impl Side {
    pub fn from_value(text: &str) -> Option<Side> {
        match text.trim().to_ascii_uppercase().as_str() {
            "R" => Some(Side::Right),
            "L" => Some(Side::Left),
            "B" => Some(Side::Both),
            _ => None,
        }
    }
    pub fn letter(self) -> &'static str {
        match self {
            Side::Right => "R",
            Side::Left => "L",
            Side::Both => "B",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Acquired2D,
    Synthesized2D,
    Tomosynthesis,
    TomosynthesisProjection,
    #[default]
    Unknown,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KindEvidence {
    SopClass,
    ImageType,
    SourceReference,
    #[default]
    Default,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Intent {
    Presentation,
    Processing,
    #[default]
    Unknown,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewSource {
    ViewCodeSequence,
    LegacyViewCode,
    ViewPosition,
    #[default]
    None,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SideSource {
    ImageLaterality,
    FrameLaterality,
    SeriesLaterality,
    #[default]
    None,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Issue {
    NoView,
    NoSide,
    BothSides,
    ViewDisagrees {
        coded: View,
        position: String,
    },
    UnknownViewCode {
        scheme: String,
        value: String,
    },
    UnknownViewPosition(String),
    SideDisagrees {
        taken: Side,
        other: Side,
        source: SideSource,
    },
    FramesDisagree,
    KindDisagrees(String),
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reference {
    pub sop_class_uid: String,
    pub sop_instance_uid: String,
    pub purpose: String,
    pub frames: Vec<i64>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub sop_class_uid: String,
    pub sop_instance_uid: String,
    pub study_instance_uid: String,
    pub series_instance_uid: String,
    pub frame_of_reference_uid: String,
    pub frames: i64,
    pub view: Option<View>,
    pub view_source: ViewSource,
    pub modifiers: Vec<Modifier>,
    pub side: Option<Side>,
    pub side_source: SideSource,
    pub kind: Kind,
    pub kind_evidence: KindEvidence,
    pub intent: Intent,
    pub image_type: Vec<String>,
    pub references: Vec<Reference>,
    pub issues: Vec<Issue>,
}
impl Facts {
    pub fn needs_review(&self) -> bool {
        !self.issues.is_empty()
    }
    pub fn references_instance(&self, uid: &str) -> bool {
        let uid = uid.trim();
        !uid.is_empty() && self.references.iter().any(|r| r.sop_instance_uid == uid)
    }
    pub fn label(&self) -> String {
        let mut out = String::from(self.side.map_or("?", Side::letter));
        out.push(' ');
        out.push_str(self.view.map_or("?", View::abbreviation));
        for m in &self.modifiers {
            out.push(' ');
            out.push_str(m.abbreviation());
        }
        out
    }
}
fn text(obj: &Object, tag: Tag) -> String {
    obj.get_string(tag)
        .map(|v| {
            v.trim_matches(|c: char| c == '\0' || c.is_whitespace())
                .to_string()
        })
        .unwrap_or_default()
}
fn uid(obj: &Object, tag: Tag) -> String {
    obj.get_uid(tag)
        .map(|v| {
            v.trim_matches(|c: char| c == '\0' || c.is_whitespace())
                .to_string()
        })
        .unwrap_or_default()
}
fn items(obj: &Object, tag: Tag) -> Vec<Object> {
    obj.get_sequence(tag).unwrap_or_default()
}
pub fn is_breast_class(sop_class_uid: &str) -> bool {
    matches!(
        sop_class_uid.trim(),
        DIGITAL_MAMMOGRAPHY_FOR_PRESENTATION
            | DIGITAL_MAMMOGRAPHY_FOR_PROCESSING
            | BREAST_TOMOSYNTHESIS
            | BREAST_PROJECTION_FOR_PRESENTATION
            | BREAST_PROJECTION_FOR_PROCESSING
    )
}
pub fn is_breast_object(obj: &Object) -> bool {
    is_breast_class(&uid(obj, SOP_CLASS_UID))
        || text(obj, MODALITY).eq_ignore_ascii_case("MG")
        || text(obj, BODY_PART_EXAMINED).eq_ignore_ascii_case("BREAST")
}
fn has_synthesized_value(image_type: &[String]) -> Option<String> {
    image_type.iter().skip(2).find_map(|v| {
        SYNTHESIZED_IMAGE_TYPE_VALUES
            .iter()
            .any(|s| s.eq_ignore_ascii_case(v))
            .then(|| v.clone())
    })
}
fn is_tomosynthesis_class(uid: &str) -> bool {
    matches!(
        uid,
        BREAST_TOMOSYNTHESIS
            | BREAST_PROJECTION_FOR_PRESENTATION
            | BREAST_PROJECTION_FOR_PROCESSING
    )
}
fn reference_items(obj: &Object, out: &mut Vec<Reference>) {
    for tag in [SOURCE_IMAGE_SEQUENCE, REFERENCED_IMAGE_SEQUENCE] {
        for item in items(obj, tag) {
            let purpose = items(&item, PURPOSE_OF_REFERENCE_CODE_SEQUENCE)
                .first()
                .map(|p| text(p, CODE_VALUE))
                .unwrap_or_default();
            let r = Reference {
                sop_class_uid: uid(&item, REFERENCED_SOP_CLASS_UID),
                sop_instance_uid: uid(&item, REFERENCED_SOP_INSTANCE_UID),
                purpose,
                frames: item.get_ints(REFERENCED_FRAME_NUMBER).unwrap_or_default(),
            };
            if !r.sop_instance_uid.is_empty() && !out.contains(&r) {
                out.push(r);
            }
        }
    }
    for item in items(obj, DERIVATION_IMAGE_SEQUENCE) {
        reference_items(&item, out);
    }
}
pub fn references(obj: &Object) -> Vec<Reference> {
    let mut out = Vec::new();
    reference_items(obj, &mut out);
    for group in [SHARED_FUNCTIONAL_GROUPS, PER_FRAME_FUNCTIONAL_GROUPS] {
        for item in items(obj, group) {
            for derivation in items(&item, DERIVATION_IMAGE_SEQUENCE) {
                reference_items(&derivation, &mut out);
            }
        }
    }
    out
}
fn read_view(obj: &Object, facts: &mut Facts) {
    let view_items = items(obj, VIEW_CODE_SEQUENCE);
    let mut coded = None;
    if let Some(item) = view_items.first() {
        let value = text(item, CODE_VALUE);
        match View::from_code(&value) {
            Some((view, legacy)) => coded = Some((view, legacy)),
            None if !value.is_empty() => facts.issues.push(Issue::UnknownViewCode {
                scheme: text(item, CODING_SCHEME_DESIGNATOR),
                value,
            }),
            None => {}
        }
        for m in items(item, VIEW_MODIFIER_CODE_SEQUENCE) {
            if let Some(m) = Modifier::from_code(&text(&m, CODE_VALUE))
                && !facts.modifiers.contains(&m)
            {
                facts.modifiers.push(m);
            }
        }
    }
    for m in items(obj, VIEW_MODIFIER_CODE_SEQUENCE) {
        if let Some(m) = Modifier::from_code(&text(&m, CODE_VALUE))
            && !facts.modifiers.contains(&m)
        {
            facts.modifiers.push(m);
        }
    }
    let position = text(obj, VIEW_POSITION);
    let positioned = View::from_view_position(&position);
    if !position.is_empty() && positioned.is_none() {
        facts
            .issues
            .push(Issue::UnknownViewPosition(position.clone()));
    }
    match (coded, positioned) {
        (Some((view, legacy)), positioned) => {
            facts.view = Some(view);
            facts.view_source = if legacy {
                ViewSource::LegacyViewCode
            } else {
                ViewSource::ViewCodeSequence
            };
            if let Some(p) = positioned
                && p != view
            {
                facts.issues.push(Issue::ViewDisagrees {
                    coded: view,
                    position: position.clone(),
                });
            }
        }
        (None, Some(view)) => {
            facts.view = Some(view);
            facts.view_source = ViewSource::ViewPosition;
        }
        (None, None) => {}
    }
    if facts.view.is_none() {
        facts.issues.push(Issue::NoView);
    }
}
fn frame_sides(obj: &Object, frames: i64) -> Vec<Side> {
    let mut sides = Vec::new();
    let has_groups = obj.has(SHARED_FUNCTIONAL_GROUPS) || obj.has(PER_FRAME_FUNCTIONAL_GROUPS);
    if !has_groups {
        return sides;
    }
    for i in 0..frames.max(1) {
        let (item, _, _) = obj.functional_group_item(i, FRAME_ANATOMY_SEQUENCE);
        if let Some(side) = item.and_then(|item| Side::from_value(&text(&item, FRAME_LATERALITY))) {
            sides.push(side);
        }
    }
    sides
}
fn read_side(obj: &Object, facts: &mut Facts) {
    let image = Side::from_value(&text(obj, IMAGE_LATERALITY));
    let frames = frame_sides(obj, facts.frames);
    let frame = frames.first().copied();
    if frames.iter().any(|s| Some(*s) != frame) {
        facts.issues.push(Issue::FramesDisagree);
    }
    let series = Side::from_value(&text(obj, LATERALITY));
    let candidates = [
        (image, SideSource::ImageLaterality),
        (frame, SideSource::FrameLaterality),
        (series, SideSource::SeriesLaterality),
    ];
    let taken = candidates
        .iter()
        .find_map(|(s, source)| s.map(|s| (s, *source)));
    let Some((side, source)) = taken else {
        facts.issues.push(Issue::NoSide);
        return;
    };
    facts.side = Some(side);
    facts.side_source = source;
    for (other, other_source) in candidates {
        if let Some(other) = other
            && other != side
            && !facts
                .issues
                .iter()
                .any(|i| matches!(i, Issue::SideDisagrees { other: o, .. } if *o == other))
        {
            facts.issues.push(Issue::SideDisagrees {
                taken: side,
                other,
                source: other_source,
            });
        }
    }
    if side == Side::Both {
        facts.issues.push(Issue::BothSides);
    }
}
fn read_kind(facts: &mut Facts) {
    let class = facts.sop_class_uid.as_str();
    let synthesized = has_synthesized_value(&facts.image_type);
    let tomosynthesis_value = facts
        .image_type
        .iter()
        .skip(2)
        .any(|v| v.eq_ignore_ascii_case("TOMOSYNTHESIS"));
    let (kind, evidence) = if class == BREAST_TOMOSYNTHESIS {
        if let Some(value) = synthesized {
            facts.issues.push(Issue::KindDisagrees(value));
        }
        (Kind::Tomosynthesis, KindEvidence::SopClass)
    } else if matches!(
        class,
        BREAST_PROJECTION_FOR_PRESENTATION | BREAST_PROJECTION_FOR_PROCESSING
    ) {
        if synthesized.is_some() {
            (Kind::Synthesized2D, KindEvidence::ImageType)
        } else {
            (Kind::TomosynthesisProjection, KindEvidence::SopClass)
        }
    } else if synthesized.is_some() {
        (Kind::Synthesized2D, KindEvidence::ImageType)
    } else if facts.frames > 1 && tomosynthesis_value {
        (Kind::Tomosynthesis, KindEvidence::ImageType)
    } else if facts
        .image_type
        .first()
        .is_some_and(|v| v.eq_ignore_ascii_case("DERIVED"))
        && facts
            .references
            .iter()
            .any(|r| is_tomosynthesis_class(&r.sop_class_uid))
    {
        (Kind::Synthesized2D, KindEvidence::SourceReference)
    } else if is_breast_class(class) {
        (Kind::Acquired2D, KindEvidence::SopClass)
    } else {
        (Kind::Acquired2D, KindEvidence::Default)
    };
    facts.kind = kind;
    facts.kind_evidence = evidence;
}
fn read_intent(obj: &Object) -> Intent {
    let value = text(obj, PRESENTATION_INTENT_TYPE).to_ascii_uppercase();
    match value.as_str() {
        "FOR PRESENTATION" => return Intent::Presentation,
        "FOR PROCESSING" => return Intent::Processing,
        _ => {}
    }
    match uid(obj, SOP_CLASS_UID).as_str() {
        DIGITAL_MAMMOGRAPHY_FOR_PRESENTATION | BREAST_PROJECTION_FOR_PRESENTATION => {
            Intent::Presentation
        }
        DIGITAL_MAMMOGRAPHY_FOR_PROCESSING | BREAST_PROJECTION_FOR_PROCESSING => Intent::Processing,
        _ => Intent::Unknown,
    }
}
pub fn read(obj: &Object) -> Option<Facts> {
    if !is_breast_object(obj) {
        return None;
    }
    let mut facts = Facts {
        sop_class_uid: uid(obj, SOP_CLASS_UID),
        sop_instance_uid: uid(obj, SOP_INSTANCE_UID),
        study_instance_uid: uid(obj, STUDY_INSTANCE_UID),
        series_instance_uid: uid(obj, SERIES_INSTANCE_UID),
        frame_of_reference_uid: uid(obj, FRAME_OF_REFERENCE_UID),
        frames: obj
            .get_int(NUMBER_OF_FRAMES)
            .ok()
            .filter(|n| *n > 0)
            .unwrap_or(1),
        image_type: obj
            .get_strings(IMAGE_TYPE)
            .unwrap_or_default()
            .iter()
            .flat_map(|v| v.split('\\'))
            .map(|v| v.trim().to_string())
            .collect(),
        references: references(obj),
        intent: read_intent(obj),
        ..Facts::default()
    };
    read_view(obj, &mut facts);
    read_side(obj, &mut facts);
    read_kind(&mut facts);
    Some(facts)
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Basis {
    Reference { purpose: String },
    SharedFrameOfReference,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Relation {
    Linked(Basis),
    Refused,
    None,
}
fn sides_disagree(a: &Facts, b: &Facts) -> bool {
    matches!((a.side, b.side), (Some(x), Some(y)) if x != y)
}
pub fn relation(a: &Facts, b: &Facts) -> Relation {
    if a.sop_instance_uid.is_empty() || a.sop_instance_uid == b.sop_instance_uid {
        return Relation::None;
    }
    let reference = a
        .references
        .iter()
        .find(|r| r.sop_instance_uid == b.sop_instance_uid)
        .or_else(|| {
            b.references
                .iter()
                .find(|r| r.sop_instance_uid == a.sop_instance_uid)
        });
    if let Some(r) = reference {
        if sides_disagree(a, b) {
            return Relation::Refused;
        }
        return Relation::Linked(Basis::Reference {
            purpose: r.purpose.clone(),
        });
    }
    let frame = a.frame_of_reference_uid.trim();
    if !frame.is_empty() && frame == b.frame_of_reference_uid.trim() {
        if sides_disagree(a, b) {
            return Relation::Refused;
        }
        if a.side.is_some() && a.side == b.side && a.view.is_some() && a.view == b.view {
            return Relation::Linked(Basis::SharedFrameOfReference);
        }
    }
    Relation::None
}
