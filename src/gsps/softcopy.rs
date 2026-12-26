pub mod interchange;
use super::ReferencedImage;
use super::{
    Error, GRAYSCALE_SOFTCOPY_PRESENTATION_STATE_STORAGE, Kind, State,
    TAG_REFERENCED_IMAGE_SEQUENCE, TAG_REFERENCED_SERIES_SEQUENCE, invalid, read_modules,
    ref_frames,
};
use crate::derivedio as dio;
use crate::object::{Object, Tag};
pub const COLOR_SOFTCOPY_PRESENTATION_STATE_STORAGE: &str = "1.2.840.10008.5.1.4.1.1.11.2";
pub const PSEUDO_COLOR_SOFTCOPY_PRESENTATION_STATE_STORAGE: &str = "1.2.840.10008.5.1.4.1.1.11.3";
pub const BLENDING_SOFTCOPY_PRESENTATION_STATE_STORAGE: &str = "1.2.840.10008.5.1.4.1.1.11.4";
pub const XA_XRF_GRAYSCALE_SOFTCOPY_PRESENTATION_STATE_STORAGE: &str =
    "1.2.840.10008.5.1.4.1.1.11.5";
pub const ADVANCED_BLENDING_PRESENTATION_STATE_STORAGE: &str = "1.2.840.10008.5.1.4.1.1.11.8";
const fn t(group: u16, element: u16) -> Tag {
    Tag::new(group, element)
}
const TAG_ICC_PROFILE: Tag = t(0x0028, 0x2000);
const TAG_COLOR_SPACE: Tag = t(0x0028, 0x2002);
const TAG_PALETTE: [Tag; 9] = [
    t(0x0028, 0x1101),
    t(0x0028, 0x1102),
    t(0x0028, 0x1103),
    t(0x0028, 0x1201),
    t(0x0028, 0x1202),
    t(0x0028, 0x1203),
    t(0x0028, 0x1221),
    t(0x0028, 0x1222),
    t(0x0028, 0x1223),
];
const TAG_BLENDING_SEQUENCE: Tag = t(0x0070, 0x0402);
const TAG_RELATIVE_OPACITY: Tag = t(0x0070, 0x0403);
const TAG_BLENDING_POSITION: Tag = t(0x0070, 0x0405);
const TAG_MASK_SUBTRACTION_SEQUENCE: Tag = t(0x0028, 0x6100);
const TAG_RECOMMENDED_VIEWING_MODE: Tag = t(0x0028, 0x1090);
const TAG_FRAME_DISPLAY_SHUTTER_SEQUENCE: Tag = t(0x0018, 0x9472);
const TAG_PIXEL_INTENSITY_RELATIONSHIP_LUT_SEQUENCE: Tag = t(0x0028, 0x9422);
const TAG_PIXEL_SHIFT_SEQUENCE: Tag = t(0x0028, 0x9501);
const TAG_REGION_PIXEL_SHIFT_SEQUENCE: Tag = t(0x0028, 0x9502);
const TAG_MASK_VISIBILITY_PERCENTAGE: Tag = t(0x0028, 0x9478);
pub const NOT_READ_ICC_PROFILE: &str = "ICCProfile";
pub const NOT_READ_COLOR_SPACE: &str = "ColorSpace";
pub const NOT_READ_PALETTE: &str = "RedPaletteColorLookupTableData";
pub const NOT_READ_BLENDING: &str = "BlendingSequence";
pub const NOT_READ_RELATIVE_OPACITY: &str = "RelativeOpacity";
pub const NOT_READ_ADVANCED_BLENDING: &str = "AdvancedBlendingSequence";
pub const NOT_READ_BLENDING_DISPLAY: &str = "BlendingDisplaySequence";
pub const NOT_READ_MASK: &str = "MaskSubtractionSequence";
pub const NOT_READ_VIEWING_MODE: &str = "RecommendedViewingMode";
pub const NOT_READ_FRAME_SHUTTER: &str = "FrameDisplayShutterSequence";
pub const NOT_READ_INTENSITY_LUT: &str = "PixelIntensityRelationshipLUTSequence";
pub const NOT_READ_PIXEL_SHIFT: &str = "PixelShiftSequence";
pub const NOT_READ_REGION_PIXEL_SHIFT: &str = "RegionPixelShiftSequence";
pub const NOT_READ_MASK_VISIBILITY: &str = "MaskVisibilityPercentage";
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SoftcopyClass {
    #[default]
    Grayscale,
    Color,
    PseudoColor,
    Blending,
    XaXrfGrayscale,
    AdvancedBlending,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handling {
    Read,
    NotRead,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleSupport {
    pub module: &'static str,
    pub handling: Handling,
}
const fn read(module: &'static str) -> ModuleSupport {
    ModuleSupport {
        module,
        handling: Handling::Read,
    }
}
const fn not_read(module: &'static str) -> ModuleSupport {
    ModuleSupport {
        module,
        handling: Handling::NotRead,
    }
}
const IDENTIFICATION: ModuleSupport = read("Presentation State Identification");
const RELATIONSHIP: ModuleSupport = read("Presentation State Relationship");
const SHUTTER: ModuleSupport = read("Display Shutter");
const BITMAP_SHUTTER: ModuleSupport = read("Bitmap Display Shutter");
const OVERLAY_PLANE: ModuleSupport = read("Overlay Plane");
const OVERLAY_ACTIVATION: ModuleSupport = read("Overlay Activation");
const DISPLAYED_AREA: ModuleSupport = read("Displayed Area");
const GRAPHIC_ANNOTATION: ModuleSupport = read("Graphic Annotation");
const SPATIAL_TRANSFORMATION: ModuleSupport = read("Spatial Transformation");
const GRAPHIC_LAYER: ModuleSupport = read("Graphic Layer");
const GRAPHIC_GROUP: ModuleSupport = read("Graphic Group");
const MODALITY_LUT: ModuleSupport = read("Modality LUT");
const SOFTCOPY_VOI_LUT: ModuleSupport = read("Softcopy VOI LUT");
const SOFTCOPY_PRESENTATION_LUT: ModuleSupport = read("Softcopy Presentation LUT");
const MASK: ModuleSupport = not_read("Mask");
const ICC_PROFILE: ModuleSupport = not_read("ICC Profile");
const PALETTE: ModuleSupport = not_read("Palette Color Lookup Table");
const GRAYSCALE_MODULES: &[ModuleSupport] = &[
    IDENTIFICATION,
    RELATIONSHIP,
    MASK,
    SHUTTER,
    BITMAP_SHUTTER,
    OVERLAY_PLANE,
    OVERLAY_ACTIVATION,
    DISPLAYED_AREA,
    GRAPHIC_ANNOTATION,
    SPATIAL_TRANSFORMATION,
    GRAPHIC_LAYER,
    GRAPHIC_GROUP,
    MODALITY_LUT,
    SOFTCOPY_VOI_LUT,
    SOFTCOPY_PRESENTATION_LUT,
];
const COLOR_MODULES: &[ModuleSupport] = &[
    IDENTIFICATION,
    RELATIONSHIP,
    SHUTTER,
    BITMAP_SHUTTER,
    OVERLAY_PLANE,
    OVERLAY_ACTIVATION,
    DISPLAYED_AREA,
    GRAPHIC_ANNOTATION,
    SPATIAL_TRANSFORMATION,
    GRAPHIC_LAYER,
    GRAPHIC_GROUP,
    ICC_PROFILE,
];
const PSEUDO_COLOR_MODULES: &[ModuleSupport] = &[
    IDENTIFICATION,
    RELATIONSHIP,
    MASK,
    SHUTTER,
    BITMAP_SHUTTER,
    OVERLAY_PLANE,
    OVERLAY_ACTIVATION,
    DISPLAYED_AREA,
    GRAPHIC_ANNOTATION,
    SPATIAL_TRANSFORMATION,
    GRAPHIC_LAYER,
    GRAPHIC_GROUP,
    MODALITY_LUT,
    SOFTCOPY_VOI_LUT,
    PALETTE,
    ICC_PROFILE,
];
const BLENDING_MODULES: &[ModuleSupport] = &[
    IDENTIFICATION,
    not_read("Presentation State Blending"),
    DISPLAYED_AREA,
    GRAPHIC_ANNOTATION,
    SPATIAL_TRANSFORMATION,
    GRAPHIC_LAYER,
    GRAPHIC_GROUP,
    PALETTE,
    ICC_PROFILE,
];
const XA_XRF_MODULES: &[ModuleSupport] = &[
    IDENTIFICATION,
    RELATIONSHIP,
    not_read("XA/XRF Presentation State Mask"),
    not_read("XA/XRF Presentation State Shutter"),
    not_read("XA/XRF Presentation State Presentation"),
    SHUTTER,
    BITMAP_SHUTTER,
    OVERLAY_PLANE,
    OVERLAY_ACTIVATION,
    DISPLAYED_AREA,
    GRAPHIC_ANNOTATION,
    SPATIAL_TRANSFORMATION,
    GRAPHIC_LAYER,
    GRAPHIC_GROUP,
    SOFTCOPY_VOI_LUT,
    SOFTCOPY_PRESENTATION_LUT,
];
const ADVANCED_BLENDING_MODULES: &[ModuleSupport] = &[
    IDENTIFICATION,
    not_read("Advanced Blending Presentation State"),
    not_read("Advanced Blending Presentation State Display"),
    DISPLAYED_AREA,
    GRAPHIC_ANNOTATION,
    SPATIAL_TRANSFORMATION,
    GRAPHIC_LAYER,
    GRAPHIC_GROUP,
    ICC_PROFILE,
];
impl SoftcopyClass {
    pub const ALL: [SoftcopyClass; 6] = [
        SoftcopyClass::Grayscale,
        SoftcopyClass::Color,
        SoftcopyClass::PseudoColor,
        SoftcopyClass::Blending,
        SoftcopyClass::XaXrfGrayscale,
        SoftcopyClass::AdvancedBlending,
    ];
    pub fn of(sop_class_uid: &str) -> Option<SoftcopyClass> {
        let uid = sop_class_uid.trim_end_matches(['\0', ' ']);
        SoftcopyClass::ALL
            .into_iter()
            .find(|c| c.sop_class_uid() == uid)
    }
    pub const fn sop_class_uid(self) -> &'static str {
        match self {
            SoftcopyClass::Grayscale => GRAYSCALE_SOFTCOPY_PRESENTATION_STATE_STORAGE,
            SoftcopyClass::Color => COLOR_SOFTCOPY_PRESENTATION_STATE_STORAGE,
            SoftcopyClass::PseudoColor => PSEUDO_COLOR_SOFTCOPY_PRESENTATION_STATE_STORAGE,
            SoftcopyClass::Blending => BLENDING_SOFTCOPY_PRESENTATION_STATE_STORAGE,
            SoftcopyClass::XaXrfGrayscale => XA_XRF_GRAYSCALE_SOFTCOPY_PRESENTATION_STATE_STORAGE,
            SoftcopyClass::AdvancedBlending => ADVANCED_BLENDING_PRESENTATION_STATE_STORAGE,
        }
    }
    pub const fn name(self) -> &'static str {
        match self {
            SoftcopyClass::Grayscale => "Grayscale Softcopy Presentation State",
            SoftcopyClass::Color => "Color Softcopy Presentation State",
            SoftcopyClass::PseudoColor => "Pseudo-Color Softcopy Presentation State",
            SoftcopyClass::Blending => "Blending Softcopy Presentation State",
            SoftcopyClass::XaXrfGrayscale => "XA/XRF Grayscale Softcopy Presentation State",
            SoftcopyClass::AdvancedBlending => "Advanced Blending Presentation State",
        }
    }
    pub const fn short_name(self) -> &'static str {
        match self {
            SoftcopyClass::Grayscale => "GSPS",
            SoftcopyClass::Color => "Color PS",
            SoftcopyClass::PseudoColor => "Pseudo-Color PS",
            SoftcopyClass::Blending => "Blending PS",
            SoftcopyClass::XaXrfGrayscale => "XA/XRF PS",
            SoftcopyClass::AdvancedBlending => "Advanced Blending PS",
        }
    }
    pub const fn modules(self) -> &'static [ModuleSupport] {
        match self {
            SoftcopyClass::Grayscale => GRAYSCALE_MODULES,
            SoftcopyClass::Color => COLOR_MODULES,
            SoftcopyClass::PseudoColor => PSEUDO_COLOR_MODULES,
            SoftcopyClass::Blending => BLENDING_MODULES,
            SoftcopyClass::XaXrfGrayscale => XA_XRF_MODULES,
            SoftcopyClass::AdvancedBlending => ADVANCED_BLENDING_MODULES,
        }
    }
    pub const fn blends(self) -> bool {
        matches!(
            self,
            SoftcopyClass::Blending | SoftcopyClass::AdvancedBlending
        )
    }
    pub const fn written(self) -> bool {
        matches!(self, SoftcopyClass::Grayscale)
    }
}
#[derive(Clone, Debug)]
pub struct SoftcopyState {
    pub class: SoftcopyClass,
    pub state: State,
    pub not_read: Vec<&'static str>,
}
impl SoftcopyState {
    pub fn complete(&self) -> bool {
        self.not_read.is_empty()
    }
}
pub fn read_softcopy(obj: Option<&Object>) -> Result<SoftcopyState, Error> {
    let Some(obj) = obj else {
        return Err(invalid("dataset is missing"));
    };
    let sop_class_uid = dio::clean_uid(obj, dio::TAG_SOP_CLASS_UID);
    let Some(class) = SoftcopyClass::of(&sop_class_uid) else {
        return Err(Error::new(Kind::UnsupportedSopClass, &sop_class_uid));
    };
    let mut state = read_modules(obj, sop_class_uid)?;
    if class == SoftcopyClass::Blending {
        state.referenced_images = underlying_references(obj);
    }
    Ok(SoftcopyState {
        class,
        state,
        not_read: not_read_names(class, obj),
    })
}
fn underlying_references(obj: &Object) -> Vec<ReferencedImage> {
    let items = dio::sequence(obj, TAG_BLENDING_SEQUENCE);
    let underlying = items
        .iter()
        .find(|item| {
            dio::clean_string(item, TAG_BLENDING_POSITION).eq_ignore_ascii_case("UNDERLYING")
        })
        .or_else(|| items.first());
    let Some(item) = underlying else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for series in dio::sequence(item, TAG_REFERENCED_SERIES_SEQUENCE) {
        let series_uid = dio::clean_uid(&series, dio::TAG_SERIES_INSTANCE_UID);
        for r in dio::sequence(&series, TAG_REFERENCED_IMAGE_SEQUENCE) {
            out.push(ReferencedImage {
                series_instance_uid: series_uid.clone(),
                sop_class_uid: dio::clean_uid(&r, dio::TAG_REF_SOP_CLASS_UID),
                sop_instance_uid: dio::clean_uid(&r, dio::TAG_REF_SOP_INSTANCE_UID),
                frames: ref_frames(&r),
            });
        }
    }
    out
}
fn not_read_names(class: SoftcopyClass, obj: &Object) -> Vec<&'static str> {
    let mut names: Vec<&'static str> = Vec::new();
    let mut add = |name: &'static str, present: bool| {
        if present && !names.contains(&name) {
            names.push(name);
        }
    };
    add(NOT_READ_BLENDING, class == SoftcopyClass::Blending);
    add(
        NOT_READ_RELATIVE_OPACITY,
        class == SoftcopyClass::Blending || obj.has(TAG_RELATIVE_OPACITY),
    );
    add(
        NOT_READ_ADVANCED_BLENDING,
        class == SoftcopyClass::AdvancedBlending,
    );
    add(
        NOT_READ_BLENDING_DISPLAY,
        class == SoftcopyClass::AdvancedBlending,
    );
    add(
        NOT_READ_PALETTE,
        class == SoftcopyClass::PseudoColor || TAG_PALETTE.iter().any(|tag| obj.has(*tag)),
    );
    add(NOT_READ_ICC_PROFILE, obj.has(TAG_ICC_PROFILE));
    add(NOT_READ_COLOR_SPACE, obj.has(TAG_COLOR_SPACE));
    add(NOT_READ_MASK, obj.has(TAG_MASK_SUBTRACTION_SEQUENCE));
    add(NOT_READ_VIEWING_MODE, obj.has(TAG_RECOMMENDED_VIEWING_MODE));
    add(
        NOT_READ_FRAME_SHUTTER,
        obj.has(TAG_FRAME_DISPLAY_SHUTTER_SEQUENCE),
    );
    add(
        NOT_READ_INTENSITY_LUT,
        obj.has(TAG_PIXEL_INTENSITY_RELATIONSHIP_LUT_SEQUENCE),
    );
    add(NOT_READ_PIXEL_SHIFT, obj.has(TAG_PIXEL_SHIFT_SEQUENCE));
    add(
        NOT_READ_REGION_PIXEL_SHIFT,
        obj.has(TAG_REGION_PIXEL_SHIFT_SEQUENCE),
    );
    add(
        NOT_READ_MASK_VISIBILITY,
        obj.has(TAG_MASK_VISIBILITY_PERCENTAGE),
    );
    names
}
#[cfg(test)]
#[path = "softcopy_tests.rs"]
mod tests;
