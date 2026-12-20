use super::{
    SoftcopyClass, TAG_BLENDING_POSITION, TAG_BLENDING_SEQUENCE, TAG_ICC_PROFILE, TAG_PALETTE,
    TAG_RELATIVE_OPACITY,
};
use crate::{
    derivedio as dio,
    display::{
        Lut, LutAdjustment, LutOptions, PaletteColorLut, encode_lut_data, lut_from_item,
        palette_from_object,
    },
    gsps::{self, Error, ModalityLut, ReferencedImage, SoftcopyVoi, State, invalid},
    object::{Element, File, Object, Tag, Vr, is_valid_uid},
};
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildError {
    InputCount(usize),
    DuplicatePosition,
    RelativeOpacity,
    MissingUid(Tag),
    InvalidUid(Tag),
    Module(Error),
}
impl From<Error> for BuildError {
    fn from(value: Error) -> Self {
        Self::Module(value)
    }
}
impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InputCount(n) => write!(f, "Expected two blending inputs, received {n}"),
            Self::DuplicatePosition => f.write_str("Duplicate blending position"),
            Self::RelativeOpacity => f.write_str("Missing or invalid relative opacity"),
            Self::MissingUid(tag) => write!(f, "Missing required UID {tag:?}"),
            Self::InvalidUid(tag) => write!(f, "Malformed UID {tag:?}"),
            Self::Module(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for BuildError {}
fn uid(value: &str, tag: Tag) -> Result<&str, BuildError> {
    let value = value.trim_matches(|c: char| c.is_whitespace() || c == '\0');
    if value.is_empty() {
        Err(BuildError::MissingUid(tag))
    } else if !is_valid_uid(value.as_bytes()) {
        Err(BuildError::InvalidUid(tag))
    } else {
        Ok(value)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Series {
    uid: String,
    images: Vec<ReferencedImage>,
}
impl Series {
    pub fn new(value: &str, mut images: Vec<ReferencedImage>) -> Result<Self, BuildError> {
        let id = uid(value, dio::TAG_SERIES_INSTANCE_UID)?;
        for image in &mut images {
            if !image.series_instance_uid.is_empty()
                && uid(&image.series_instance_uid, dio::TAG_SERIES_INSTANCE_UID)? != id
            {
                return Err(invalid("Conflicting series in image reference").into());
            }
            image.series_instance_uid = id.into();
            image.sop_class_uid = uid(&image.sop_class_uid, dio::TAG_REF_SOP_CLASS_UID)?.into();
            image.sop_instance_uid =
                uid(&image.sop_instance_uid, dio::TAG_REF_SOP_INSTANCE_UID)?.into();
            if image.frames.iter().any(|f| *f < 1) {
                return Err(invalid("Referenced frames must be positive").into());
            }
        }
        Ok(Self {
            uid: id.into(),
            images,
        })
    }
    pub fn uid(&self) -> &str {
        &self.uid
    }
    pub fn images(&self) -> &[ReferencedImage] {
        &self.images
    }
}
fn references(series: &[Series]) -> Element {
    dio::seq(
        gsps::TAG_REFERENCED_SERIES_SEQUENCE,
        series
            .iter()
            .map(|s| {
                let mut elements = vec![dio::ui(dio::TAG_SERIES_INSTANCE_UID, &s.uid)];
                if !s.images.is_empty() {
                    elements.push(gsps::voi_referenced_image_sequence(&s.images));
                }
                dio::data_set(elements)
            })
            .collect(),
    )
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    Underlying,
    Superimposed,
}
impl Position {
    pub fn code(self) -> &'static str {
        match self {
            Self::Underlying => "UNDERLYING",
            Self::Superimposed => "SUPERIMPOSED",
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Input {
    pub position: Position,
    pub study: String,
    pub series: Vec<Series>,
    pub modality: Option<ModalityLut>,
    pub voi: Vec<SoftcopyVoi>,
}
impl Input {
    fn encode(&self) -> Result<crate::object::DataSet, BuildError> {
        let study = uid(&self.study, dio::TAG_STUDY_INSTANCE_UID)?;
        let mut elements = vec![
            dio::ui(dio::TAG_STUDY_INSTANCE_UID, study),
            dio::cs(TAG_BLENDING_POSITION, self.position.code()),
            references(&self.series),
        ];
        gsps::validate_modality_lut(self.modality.as_ref())?;
        elements.extend(gsps::modality_lut_elements(self.modality.as_ref()));
        let scope = State {
            softcopy_vois: self.voi.clone(),
            ..State::default()
        };
        gsps::validate_softcopy_vois(&scope)?;
        elements.extend(gsps::softcopy_voi_sequence(&scope));
        Ok(dio::data_set(elements))
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Diagnostic {
    Palette,
    Reference,
    Blend,
    ShutterOverlayGroup,
    CompoundGraphic(u32),
    MissingFallback(u32),
    Unsupported(&'static str),
}
#[derive(Clone, Debug, Default)]
pub struct Presentation {
    pub class: SoftcopyClass,
    pub state: State,
    pub series: Vec<Series>,
    pub inputs: Vec<Input>,
    pub opacity: Option<f64>,
    pub icc: Option<Vec<u8>>,
    pub palette: Option<PaletteColorLut>,
    pub diagnostics: Vec<Diagnostic>,
}
fn channels(palette: &PaletteColorLut) -> Option<[&Lut; 3]> {
    Some([
        palette.red.as_ref()?,
        palette.green.as_ref()?,
        palette.blue.as_ref()?,
    ])
}
fn palette_elements(palette: &PaletteColorLut) -> Result<Vec<Element>, Error> {
    let Some(tables) = channels(palette) else {
        return Err(invalid("Incomplete color palette"));
    };
    let mut out = Vec::with_capacity(6);
    for (i, lut) in tables.iter().enumerate() {
        if !(1..=65536).contains(&lut.entries.len())
            || !matches!(lut.bits_per_entry, 8 | 16)
            || !(0..=65535).contains(&lut.first_mapped)
            || !lut.adjustments.is_empty()
            || (lut.bits_per_entry == 8 && lut.entries.iter().any(|v| *v > 255))
            || lut.entries.len() != tables[0].entries.len()
            || lut.bits_per_entry != tables[0].bits_per_entry
            || lut.first_mapped != tables[0].first_mapped
        {
            return Err(invalid("Invalid or inconsistent palette descriptors"));
        }
        let count = u16::try_from(lut.entries.len()).unwrap_or(0);
        out.push(dio::us(
            TAG_PALETTE[i],
            &[count, lut.first_mapped as u16, lut.bits_per_entry as u16],
        ));
        out.push(dio::raw(
            TAG_PALETTE[i + 3],
            Vr::OW,
            encode_lut_data(&lut.entries, lut.bits_per_entry),
        ));
    }
    Ok(out)
}
fn validate_blending(inputs: &[Input], opacity: Option<f64>) -> Result<f64, BuildError> {
    let [first, second] = inputs else {
        return Err(BuildError::InputCount(inputs.len()));
    };
    if first.position == second.position {
        return Err(BuildError::DuplicatePosition);
    }
    opacity
        .filter(|v| (0.0..=1.0).contains(v))
        .ok_or(BuildError::RelativeOpacity)
}
impl Presentation {
    pub const CLASSES: [SoftcopyClass; 4] = [
        SoftcopyClass::Grayscale,
        SoftcopyClass::Color,
        SoftcopyClass::PseudoColor,
        SoftcopyClass::Blending,
    ];
    pub fn file(&self) -> Result<File, BuildError> {
        if !Self::CLASSES.contains(&self.class) || !self.diagnostics.is_empty() {
            return Err(invalid("Unsupported or damaged presentation").into());
        }
        let mut extra = vec![references(&self.series)];
        if self.class == SoftcopyClass::Blending {
            let opacity = validate_blending(&self.inputs, self.opacity)?;
            extra.push(dio::seq(
                TAG_BLENDING_SEQUENCE,
                self.inputs
                    .iter()
                    .map(Input::encode)
                    .collect::<Result<Vec<_>, _>>()?,
            ));
            extra.push(dio::fl(TAG_RELATIVE_OPACITY, &[opacity]));
        } else if !self.inputs.is_empty() || self.opacity.is_some() {
            return Err(invalid("Blending module in unrelated class").into());
        }
        if let Some(palette) = &self.palette {
            if !matches!(
                self.class,
                SoftcopyClass::PseudoColor | SoftcopyClass::Blending
            ) {
                return Err(invalid("Unexpected palette").into());
            }
            extra.extend(palette_elements(palette)?);
        } else if self.class == SoftcopyClass::PseudoColor {
            return Err(invalid("Missing pseudo-color palette").into());
        }
        if let Some(profile) = &self.icc {
            if profile.len() < 128 || &profile[36..40] != b"acsp" {
                return Err(invalid("Invalid ICC header").into());
            }
            let length =
                u32::from_be_bytes([profile[0], profile[1], profile[2], profile[3]]) as usize;
            if length != profile.len()
                && !(length % 2 == 1
                    && length.checked_add(1) == Some(profile.len())
                    && profile.last() == Some(&0))
            {
                return Err(invalid("Invalid ICC length").into());
            }
            extra.push(dio::raw(TAG_ICC_PROFILE, Vr::OB, profile.clone()));
        }
        let mut common = self.state.clone();
        common.sop_class_uid.clear();
        common.referenced_images = images(&self.series);
        if self.class != SoftcopyClass::Grayscale
            && (common.presentation_lut.is_some() || !common.presentation_lut_shape.is_empty())
        {
            return Err(invalid("Unexpected Presentation LUT module").into());
        }
        let mut dataset = gsps::write(Some(&common))?.dataset;
        if self.class != SoftcopyClass::Grayscale {
            dataset.remove(gsps::TAG_PRESENTATION_LUT_SHAPE);
        }
        let class_uid = self.class.sop_class_uid();
        dataset.put(dio::ui(dio::TAG_SOP_CLASS_UID, class_uid));
        for element in extra {
            dataset.put(element);
        }
        dio::file(class_uid, &common.sop_instance_uid, Some(dataset))
            .map_err(|e| BuildError::Module(Error::other(e)))
    }
    pub fn rgb8(&self) -> Option<[Vec<u8>; 3]> {
        Some(
            channels(self.palette.as_ref()?)?
                .map(|lut| lut.entries.iter().map(|&v| lut.entry_byte(v)).collect()),
        )
    }
    pub fn bitmap_origin(&self) -> Option<(u16, i64, i64)> {
        let bitmap = self.state.shutter.as_ref()?.bitmap.as_ref()?;
        Some((
            bitmap.group,
            bitmap.overlay.origin_row.checked_sub(1)?,
            bitmap.overlay.origin_col.checked_sub(1)?,
        ))
    }
}
fn images(series: &[Series]) -> Vec<ReferencedImage> {
    series
        .iter()
        .flat_map(|s| s.images.iter().cloned())
        .collect()
}
fn read_series(obj: &Object, diagnostics: &mut Vec<Diagnostic>) -> Vec<Series> {
    dio::sequence(obj, gsps::TAG_REFERENCED_SERIES_SEQUENCE)
        .iter()
        .filter_map(|item| {
            let series = Series::new(
                &dio::clean_string(item, dio::TAG_SERIES_INSTANCE_UID),
                gsps::read_direct_image_references(item),
            );
            if series.is_err() {
                diagnostics.push(Diagnostic::Reference);
            }
            series.ok()
        })
        .collect()
}
fn read_inputs(obj: &Object, diagnostics: &mut Vec<Diagnostic>) -> Result<Vec<Input>, Error> {
    let mut inputs = Vec::new();
    for item in dio::sequence(obj, TAG_BLENDING_SEQUENCE) {
        let Ok(study) = uid(
            &dio::clean_string(&item, dio::TAG_STUDY_INSTANCE_UID),
            dio::TAG_STUDY_INSTANCE_UID,
        )
        .map(str::to_owned) else {
            diagnostics.push(Diagnostic::Reference);
            continue;
        };
        let position = match dio::clean_string(&item, TAG_BLENDING_POSITION).as_str() {
            "UNDERLYING" => Position::Underlying,
            "SUPERIMPOSED" => Position::Superimposed,
            _ => {
                diagnostics.push(Diagnostic::Blend);
                continue;
            }
        };
        inputs.push(Input {
            position,
            study,
            series: read_series(&item, diagnostics),
            modality: gsps::read_modality_lut(&item)?,
            voi: gsps::read_softcopy_vois(&item)?,
        });
    }
    Ok(inputs)
}
fn inspect_graphics(state: &State, diagnostics: &mut Vec<Diagnostic>) {
    for annotation in &state.graphic_annotations {
        let Some(graphic) = annotation.compound.as_ref() else {
            continue;
        };
        let id = annotation.compound_graphic_id;
        if gsps::validate_compound_graphic(Some(graphic)).is_err()
            || annotation.malformed_compound_link()
        {
            diagnostics.push(Diagnostic::CompoundGraphic(id));
        }
        if !state.graphic_annotations.iter().any(|fallback| {
            fallback.compound.is_none()
                && fallback.compound_graphic_id_present()
                && fallback.compound_graphic_id == id
                && !fallback.malformed_compound_link()
                && fallback.group_index == annotation.group_index
                && fallback.layer_name == annotation.layer_name
                && fallback.referenced_images == annotation.referenced_images
                && (!fallback.text.is_empty() || !fallback.polyline.is_empty())
        }) {
            diagnostics.push(Diagnostic::MissingFallback(id));
        }
    }
}
pub fn inspect(obj: &Object) -> Result<Presentation, Error> {
    let class_uid = dio::clean_uid(obj, dio::TAG_SOP_CLASS_UID);
    let Some(class) =
        SoftcopyClass::of(&class_uid).filter(|class| Presentation::CLASSES.contains(class))
    else {
        return Err(Error::new(gsps::Kind::UnsupportedSopClass, class_uid));
    };
    let mut diagnostics = vec![];
    let without_shutter;
    let source = if dio::clean_string(obj, gsps::TAG_SHUTTER_SHAPE) == "BITMAP"
        && !obj
            .get_int(gsps::TAG_SHUTTER_OVERLAY_GROUP)
            .is_ok_and(|g| (0x6000..=0x601e).contains(&g) && g % 2 == 0)
    {
        diagnostics.push(Diagnostic::ShutterOverlayGroup);
        let mut filtered = obj.clone();
        filtered.remove(gsps::TAG_SHUTTER_SHAPE);
        filtered.remove(gsps::TAG_SHUTTER_OVERLAY_GROUP);
        filtered.remove(gsps::TAG_SHUTTER_PRESENTATION_VALUE);
        filtered.remove(gsps::TAG_SHUTTER_PRESENTATION_COLOR);
        without_shutter = filtered;
        &without_shutter
    } else {
        obj
    };
    let mut state = gsps::read_modules(source, class_uid)?;
    inspect_graphics(&state, &mut diagnostics);
    let series = read_series(obj, &mut diagnostics);
    state.referenced_images = images(&series);
    let inputs = read_inputs(obj, &mut diagnostics)?;
    let opacity = obj.get_float(TAG_RELATIVE_OPACITY).ok();
    if class == SoftcopyClass::Blending && validate_blending(&inputs, opacity).is_err() {
        diagnostics.push(Diagnostic::Blend);
    }
    let palette = palette_from_object(obj, LutOptions::default())
        .ok()
        .flatten();
    if palette.is_none()
        && (class == SoftcopyClass::PseudoColor || TAG_PALETTE.iter().any(|t| obj.has(*t)))
    {
        diagnostics.push(Diagnostic::Palette);
    }
    for keyword in super::not_read_names(class, obj) {
        if !matches!(
            keyword,
            super::NOT_READ_PALETTE
                | super::NOT_READ_ICC_PROFILE
                | super::NOT_READ_BLENDING
                | super::NOT_READ_RELATIVE_OPACITY
        ) {
            diagnostics.push(Diagnostic::Unsupported(keyword));
        }
    }
    Ok(Presentation {
        class,
        state,
        series,
        inputs,
        opacity,
        icc: obj.get_raw(TAG_ICC_PROFILE),
        palette,
        diagnostics,
    })
}
pub fn legacy_table(lut: &Lut, explanation: &str) -> Result<Element, Error> {
    if lut.bits_per_entry != 8
        || lut.first_mapped != 0
        || !lut.adjustments.is_empty()
        || !(1..=65536).contains(&lut.entries.len())
        || lut.entries.iter().any(|v| *v > 255)
    {
        return Err(invalid("Invalid legacy Presentation LUT"));
    }
    Ok(gsps::presentation_lut_sequence(lut, explanation))
}
pub fn read_legacy_table(obj: &Object) -> Result<Lut, Error> {
    let items = dio::sequence(obj, Tag::new(0x2050, 0x0010));
    let [item] = items.as_slice() else {
        return Err(invalid("Expected one Presentation LUT"));
    };
    let lut =
        lut_from_item(Some(item), false, LutOptions { legacy: true }).map_err(Error::other)?;
    if lut.bits_per_entry != 8
        || lut.first_mapped != 0
        || !matches!(
            lut.adjustments.as_slice(),
            [] | [LutAdjustment::OneEntryPerWord]
        )
    {
        return Err(invalid("Invalid legacy Presentation LUT"));
    }
    Ok(lut)
}
