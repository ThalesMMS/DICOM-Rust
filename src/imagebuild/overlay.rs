use super::capture::{CaptureImage, CaptureKind, SecondaryCaptureRgbOptions};
use super::{Error, SECONDARY_CAPTURE_IMAGE_STORAGE, invalid};
use crate::dcmtime::ZonedTime;
use crate::derivation::{self, Derivation, DerivedCommon};
use crate::derivedio as dio;
use crate::object::{File, Tag, is_valid_uid};
use crate::seg::{self, Document, FrameMaskExtractor, RoiOptions, Segment};
use std::collections::HashMap;
pub const MAX_OVERLAY_SLICES: usize = 4096;
const TAG_SLICE_THICKNESS: Tag = Tag::new(0x0018, 0x0050);
const TAG_IMAGE_POSITION: Tag = Tag::new(0x0020, 0x0032);
const TAG_IMAGE_ORIENTATION: Tag = Tag::new(0x0020, 0x0037);
const TAG_FRAME_OF_REFERENCE_UID: Tag = Tag::new(0x0020, 0x0052);
const TAG_POSITION_REFERENCE_INDICATOR: Tag = Tag::new(0x0020, 0x1040);
const TAG_PIXEL_SPACING: Tag = Tag::new(0x0028, 0x0030);
const TAG_REFERENCED_SERIES_SEQUENCE: Tag = Tag::new(0x0008, 0x1115);
const TAG_REFERENCED_IMAGE_SEQUENCE: Tag = Tag::new(0x0008, 0x1140);
const TAG_REFERENCED_INSTANCE_SEQUENCE: Tag = Tag::new(0x0008, 0x114A);
const TAG_REFERENCED_SOP_CLASS_UID: Tag = Tag::new(0x0008, 0x1150);
const TAG_REFERENCED_SOP_INSTANCE_UID: Tag = Tag::new(0x0008, 0x1155);
const TAG_SERIES_INSTANCE_UID: Tag = Tag::new(0x0020, 0x000E);
pub const PALETTE: [[u8; 3]; 8] = [
    [255, 64, 64],
    [64, 200, 64],
    [64, 128, 255],
    [255, 200, 0],
    [200, 64, 255],
    [0, 220, 220],
    [255, 128, 0],
    [255, 96, 192],
];
pub fn segment_colour(segment: &Segment) -> [u8; 3] {
    if segment.recommended_display_cielab != [0, 0, 0] {
        let rgb = seg::dicom_cielab_to_rgb(segment.recommended_display_cielab);
        return [
            rgb[0].clamp(0, 255) as u8,
            rgb[1].clamp(0, 255) as u8,
            rgb[2].clamp(0, 255) as u8,
        ];
    }
    let n = (segment.number.max(1) - 1) as usize;
    PALETTE[n % PALETTE.len()]
}
#[derive(Clone, Copy, Debug)]
pub enum OverlayBase<'a> {
    Gray(&'a [u8]),
    Rgba(&'a [u8]),
}
#[derive(Clone, Debug)]
pub struct OverlaySource<'a> {
    pub sop_class_uid: String,
    pub sop_instance_uid: String,
    pub frame_number: i64,
    pub position: [f64; 3],
    pub base: OverlayBase<'a>,
}
#[derive(Clone, Debug, Default)]
pub struct OverlayOptions {
    pub common: DerivedCommon,
    pub study_instance_uid: String,
    pub series_instance_uid: String,
    pub sop_instance_uids: Vec<String>,
    pub series_number: i64,
    pub series_description: String,
    pub derivation_description: String,
    pub source_series_instance_uid: String,
    pub rows: i64,
    pub columns: i64,
    pub pixel_spacing: [f64; 2],
    pub orientation: [f64; 6],
    pub slice_thickness: f64,
    pub frame_of_reference_uid: String,
    pub opacity: f64,
    pub content_time: Option<ZonedTime>,
    pub device_manufacturer: String,
    pub device_model_name: String,
    pub device_software_versions: String,
}
pub struct OverlayBuilder<'a> {
    doc: &'a Document,
    opts: &'a OverlayOptions,
    extractor: FrameMaskExtractor<'a>,
    colours: HashMap<i64, [u8; 3]>,
    by_uid: HashMap<&'a str, Vec<usize>>,
    series_uid: String,
    slices: usize,
    alpha: u32,
    outline: bool,
    now: ZonedTime,
}
impl<'a> OverlayBuilder<'a> {
    pub fn with_outline(mut self, outline: bool) -> Self {
        self.outline = outline;
        self
    }
    pub fn new(
        doc: &'a Document,
        opts: &'a OverlayOptions,
        slices: usize,
    ) -> Result<OverlayBuilder<'a>, Error> {
        if slices == 0 || slices > MAX_OVERLAY_SLICES {
            return Err(invalid(format!("{slices} overlay slices")));
        }
        if opts.rows < 1
            || opts.columns < 1
            || opts.rows > i64::from(u16::MAX)
            || opts.columns > i64::from(u16::MAX)
        {
            return Err(invalid("overlay dimensions"));
        }
        if doc.rows != opts.rows || doc.columns != opts.columns {
            return Err(invalid(format!(
                "the segmentation is {}x{}, the slices {}x{}",
                doc.columns, doc.rows, opts.columns, opts.rows
            )));
        }
        if opts
            .pixel_spacing
            .iter()
            .any(|v| !v.is_finite() || *v <= 0.0)
            || opts.orientation.iter().any(|v| !v.is_finite())
        {
            return Err(invalid("overlay pixel spacing or orientation"));
        }
        if !opts.sop_instance_uids.is_empty() {
            super::validate_instance_uids(&opts.sop_instance_uids, slices)?;
        }
        for uid in [
            &opts.frame_of_reference_uid,
            &opts.source_series_instance_uid,
        ] {
            if !uid.is_empty() && !is_valid_uid(uid.as_bytes()) {
                return Err(invalid("overlay reference UID"));
            }
        }
        if !is_valid_uid(doc.sop_instance_uid.as_bytes()) {
            return Err(invalid("the segmentation has no SOP Instance UID"));
        }
        let extractor = FrameMaskExtractor::new(doc, RoiOptions::default())
            .map_err(|e| Error::other(e.to_string()))?;
        let colours = doc
            .segments
            .iter()
            .map(|s| (s.number, segment_colour(s)))
            .collect();
        let mut by_uid: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, frame) in doc.frames.iter().enumerate() {
            let uid = frame.referenced_sop_instance_uid.trim();
            if !uid.is_empty() {
                by_uid.entry(uid).or_default().push(i);
            }
        }
        let opacity = if opts.opacity == 0.0 {
            0.5
        } else {
            opts.opacity.clamp(0.0, 1.0)
        };
        let mut series_uid = opts.series_instance_uid.clone();
        if series_uid.is_empty() {
            series_uid = crate::object::inherit::new_uid();
        } else if !is_valid_uid(series_uid.as_bytes()) {
            return Err(invalid("overlay series UID"));
        }
        Ok(OverlayBuilder {
            doc,
            opts,
            extractor,
            colours,
            by_uid,
            series_uid,
            slices,
            outline: false,
            alpha: (opacity * 256.0).round() as u32,
            now: opts.content_time.unwrap_or_else(super::local_now),
        })
    }
    pub fn series_instance_uid(&self) -> &str {
        &self.series_uid
    }
    fn frames_of(&self, source: &OverlaySource<'_>) -> Vec<usize> {
        if let Some(found) = self.by_uid.get(source.sop_instance_uid.trim()) {
            let frame = source.frame_number;
            return found
                .iter()
                .copied()
                .filter(|&i| {
                    let mask = &self.doc.frames[i];
                    let referenced = mask.referenced_frame_number;
                    if frame <= 0 || referenced > 0 {
                        return frame <= 0 || referenced == frame;
                    }
                    let g = &mask.geometry;
                    g.rows == self.opts.rows
                        && g.columns == self.opts.columns
                        && [g.origin.x, g.origin.y, g.origin.z]
                            .into_iter()
                            .zip(source.position)
                            .all(|(a, b)| (a - b).abs() < 0.01)
                })
                .collect();
        }
        let o = self.opts.orientation;
        let normal = [
            o[1] * o[5] - o[2] * o[4],
            o[2] * o[3] - o[0] * o[5],
            o[0] * o[4] - o[1] * o[3],
        ];
        let along = |p: [f64; 3]| p[0] * normal[0] + p[1] * normal[1] + p[2] * normal[2];
        let at = along(source.position);
        self.doc
            .frames
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                f.referenced_sop_instance_uid.trim().is_empty()
                    && (along([
                        f.geometry.origin.x,
                        f.geometry.origin.y,
                        f.geometry.origin.z,
                    ]) - at)
                        .abs()
                        < 0.01
            })
            .map(|(i, _)| i)
            .collect()
    }
    pub fn composite(&self, source: &OverlaySource<'_>) -> Result<Vec<u8>, Error> {
        let pixels = (self.opts.rows * self.opts.columns) as usize;
        let mut rgba = Vec::with_capacity(pixels * 4);
        match source.base {
            OverlayBase::Gray(g) if g.len() == pixels => {
                for &v in g {
                    rgba.extend_from_slice(&[v, v, v, 255]);
                }
            }
            OverlayBase::Rgba(c) if c.len() == pixels * 4 => {
                for [r, g, b, _] in c.as_chunks::<4>().0 {
                    rgba.extend_from_slice(&[*r, *g, *b, 255]);
                }
            }
            _ => return Err(invalid("slice pixels do not match the overlay size")),
        }
        let mut masks = Vec::new();
        for i in self.frames_of(source) {
            let found = self
                .extractor
                .masks(&self.doc.frames[i])
                .map_err(|e| Error::other(e.to_string()))?;
            masks.extend(found);
        }
        masks.sort_by_key(|m| m.segment_number);
        let (a, keep) = (self.alpha, 256 - self.alpha);
        let columns = self.opts.columns;
        for m in &masks {
            let colour = self
                .colours
                .get(&m.segment_number)
                .copied()
                .unwrap_or(PALETTE[((m.segment_number.max(1) - 1) as usize) % PALETTE.len()]);
            m.mask.for_each_pixel(|x, y| {
                if self.outline
                    && m.mask.get(x - 1, y)
                    && m.mask.get(x + 1, y)
                    && m.mask.get(x, y - 1)
                    && m.mask.get(x, y + 1)
                {
                    return;
                }
                let at = ((y * columns + x) * 4) as usize;
                for k in 0..3 {
                    let base = u32::from(rgba[at + k]);
                    rgba[at + k] = ((base * keep + u32::from(colour[k]) * a) >> 8) as u8;
                }
            });
        }
        Ok(rgba)
    }
    pub fn slice(&self, index: usize, source: &OverlaySource<'_>) -> Result<File, Error> {
        if index >= self.slices {
            return Err(invalid(format!("overlay slice {}", index + 1)));
        }
        if !is_valid_uid(source.sop_class_uid.as_bytes())
            || !is_valid_uid(source.sop_instance_uid.as_bytes())
            || source.position.iter().any(|v| !v.is_finite())
        {
            return Err(invalid(format!("overlay source {}", index + 1)));
        }
        let rgba = self.composite(source)?;
        let frames: Vec<i64> = self
            .frames_of(source)
            .into_iter()
            .map(|i| i as i64 + 1)
            .collect();
        let mut sources = vec![derivation::Source {
            sop_class_uid: source.sop_class_uid.clone(),
            sop_instance_uid: source.sop_instance_uid.clone(),
            frames: if source.frame_number > 0 {
                vec![source.frame_number]
            } else {
                Vec::new()
            },
            ..derivation::Source::default()
        }];
        sources.push(derivation::Source {
            sop_class_uid: self.doc.sop_class_uid.clone(),
            sop_instance_uid: self.doc.sop_instance_uid.clone(),
            frames,
            ..derivation::Source::default()
        });
        let image = CaptureImage {
            kind: CaptureKind::StraightRgba,
            min_x: 0,
            min_y: 0,
            max_x: self.opts.columns,
            max_y: self.opts.rows,
            stride: self.opts.columns * 4,
            pix: rgba,
        };
        let opts = self.opts;
        let mut file = super::build_secondary_capture_rgb(
            &image,
            &SecondaryCaptureRgbOptions {
                common: opts.common.clone(),
                sop_instance_uid: opts
                    .sop_instance_uids
                    .get(index)
                    .cloned()
                    .unwrap_or_default(),
                study_instance_uid: opts.study_instance_uid.clone(),
                series_instance_uid: self.series_uid.clone(),
                series_number: opts.series_number,
                instance_number: index as i64 + 1,
                series_description: opts.series_description.clone(),
                derivation: Derivation {
                    description: opts.derivation_description.clone(),
                    sources,
                    ..Derivation::default()
                },
                content_time: Some(self.now),
                background: Some([0, 0, 0, 255]),
                burned_in_annotation: "NO".into(),
                conversion_type: "WSD".into(),
                device_manufacturer: opts.device_manufacturer.clone(),
                device_model_name: opts.device_model_name.clone(),
                device_software_versions: opts.device_software_versions.clone(),
                ..SecondaryCaptureRgbOptions::default()
            },
        )?;
        let ds = &mut file.dataset;
        ds.put(dio::ds(TAG_IMAGE_POSITION, &source.position));
        ds.put(dio::ds(TAG_IMAGE_ORIENTATION, &opts.orientation));
        ds.put(dio::ds(TAG_PIXEL_SPACING, &opts.pixel_spacing));
        if opts.slice_thickness > 0.0 && opts.slice_thickness.is_finite() {
            ds.put(dio::ds(TAG_SLICE_THICKNESS, &[opts.slice_thickness]));
        }
        if !opts.frame_of_reference_uid.is_empty() {
            ds.put(dio::ui(
                TAG_FRAME_OF_REFERENCE_UID,
                &opts.frame_of_reference_uid,
            ));
            ds.put(dio::str_elem(
                TAG_POSITION_REFERENCE_INDICATOR,
                crate::object::Vr::LO,
                "",
            ));
        }
        let reference = |class: &str, instance: &str| {
            dio::data_set(vec![
                dio::ui(TAG_REFERENCED_SOP_CLASS_UID, class),
                dio::ui(TAG_REFERENCED_SOP_INSTANCE_UID, instance),
            ])
        };
        ds.put(dio::seq(
            TAG_REFERENCED_IMAGE_SEQUENCE,
            vec![reference(&source.sop_class_uid, &source.sop_instance_uid)],
        ));
        let mut series = Vec::new();
        if !opts.source_series_instance_uid.is_empty() {
            series.push(dio::data_set(vec![
                dio::ui(TAG_SERIES_INSTANCE_UID, &opts.source_series_instance_uid),
                dio::seq(
                    TAG_REFERENCED_INSTANCE_SEQUENCE,
                    vec![reference(&source.sop_class_uid, &source.sop_instance_uid)],
                ),
            ]));
        }
        if is_valid_uid(self.doc.series_instance_uid.as_bytes()) {
            series.push(dio::data_set(vec![
                dio::ui(TAG_SERIES_INSTANCE_UID, &self.doc.series_instance_uid),
                dio::seq(
                    TAG_REFERENCED_INSTANCE_SEQUENCE,
                    vec![reference(
                        &self.doc.sop_class_uid,
                        &self.doc.sop_instance_uid,
                    )],
                ),
            ]));
        }
        if !series.is_empty() {
            ds.put(dio::seq(TAG_REFERENCED_SERIES_SEQUENCE, series));
        }
        debug_assert_eq!(
            dio::clean_uid(ds, dio::TAG_SOP_CLASS_UID),
            SECONDARY_CAPTURE_IMAGE_STORAGE
        );
        Ok(file)
    }
}
pub fn build_overlay_series(
    doc: &Document,
    sources: &[OverlaySource<'_>],
    opts: &OverlayOptions,
) -> Result<Vec<File>, Error> {
    let builder = OverlayBuilder::new(doc, opts, sources.len())?;
    sources
        .iter()
        .enumerate()
        .map(|(i, s)| {
            builder
                .slice(i, s)
                .map_err(|e| e.wrap(&format!("slice {}", i + 1)))
        })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::Value;
    use crate::roi::RasterMask;
    use crate::seg::Frame;
    const CT: &str = "1.2.840.10008.5.1.4.1.1.2";
    fn doc(slices: usize, n: i64) -> Document {
        let mut frames = Vec::new();
        for z in 0..slices {
            let mut mask = RasterMask::new(n, n);
            if z % 2 == 0 {
                mask.set_run(1, 1, 3);
            }
            frames.push(Frame {
                segment_number: 1,
                slice_index: z as i64,
                referenced_sop_instance_uid: format!("1.2.3.4.{}", z + 1),
                mask: Some(mask),
                ..Frame::default()
            });
            let mut other = RasterMask::new(n, n);
            other.set(0, 0, true);
            frames.push(Frame {
                segment_number: 2,
                slice_index: z as i64,
                referenced_sop_instance_uid: format!("1.2.3.4.{}", z + 1),
                mask: Some(other),
                ..Frame::default()
            });
        }
        Document {
            sop_class_uid: seg::SEGMENTATION_STORAGE.into(),
            sop_instance_uid: "1.2.3.9.1".into(),
            series_instance_uid: "1.2.3.9".into(),
            rows: n,
            columns: n,
            segmentation_type: "BINARY".into(),
            segments: vec![
                Segment {
                    number: 1,
                    label: "one".into(),
                    ..Segment::default()
                },
                Segment {
                    number: 2,
                    label: "two".into(),
                    recommended_display_cielab: seg::rgb_to_dicom_cielab([0, 0, 255]),
                    ..Segment::default()
                },
            ],
            frames,
            ..Document::default()
        }
    }
    fn opts(n: i64) -> OverlayOptions {
        OverlayOptions {
            study_instance_uid: "1.2.3".into(),
            series_instance_uid: "1.2.3.8".into(),
            series_number: 963,
            series_description: "overlay".into(),
            source_series_instance_uid: "1.2.3.4".into(),
            rows: n,
            columns: n,
            pixel_spacing: [0.7, 0.8],
            orientation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            slice_thickness: 2.5,
            frame_of_reference_uid: "1.2.3.5".into(),
            opacity: 1.0,
            ..OverlayOptions::default()
        }
    }
    fn pixel(file: &File, n: i64, x: i64, y: i64) -> [u8; 3] {
        let Some(Value::Raw(data)) = file.dataset.get(Tag::PIXEL_DATA).map(|e| &e.value) else {
            panic!("no pixel data");
        };
        let at = ((y * n + x) * 3) as usize;
        [data[at], data[at + 1], data[at + 2]]
    }
    #[test]
    fn enhanced_masks_without_frame_numbers_follow_their_plane() {
        let mut seg = doc(1, 4);
        for f in &mut seg.frames {
            f.geometry.rows = 4;
            f.geometry.columns = 4;
            f.geometry.origin.z = 2.5;
        }
        seg.frames[1].referenced_frame_number = 3;
        let options = opts(4);
        let builder = OverlayBuilder::new(&seg, &options, 3).unwrap();
        let source = |frame: i64| OverlaySource {
            sop_class_uid: CT.into(),
            sop_instance_uid: "1.2.3.4.1".into(),
            frame_number: frame,
            position: [0., 0., (frame - 1) as f64 * 2.5],
            base: OverlayBase::Gray(&[100; 16]),
        };
        assert!(builder.frames_of(&source(1)).is_empty());
        assert_eq!(builder.frames_of(&source(2)), [0]);
        assert_eq!(builder.frames_of(&source(3)), [1]);
    }
    #[test]
    fn every_slice_keeps_its_place_and_references_the_slice_the_series_and_the_seg() {
        let n = 4;
        let grey = vec![100u8; (n * n) as usize];
        let doc = doc(800, n);
        let sources: Vec<OverlaySource<'_>> = (0..800)
            .map(|z| OverlaySource {
                sop_class_uid: CT.into(),
                sop_instance_uid: format!("1.2.3.4.{}", z + 1),
                frame_number: 0,
                position: [0.0, 0.0, z as f64 * 2.5],
                base: OverlayBase::Gray(&grey),
            })
            .collect();
        let o = opts(n);
        let files = build_overlay_series(&doc, &sources, &o).unwrap();
        assert_eq!(files.len(), 800);
        let last = &files[799];
        let ds = &last.dataset;
        assert_eq!(
            ds.get_floats(TAG_IMAGE_POSITION).unwrap(),
            vec![0.0, 0.0, 1997.5]
        );
        assert_eq!(
            ds.get_floats(TAG_IMAGE_ORIENTATION).unwrap(),
            vec![1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
        );
        assert_eq!(ds.get_floats(TAG_PIXEL_SPACING).unwrap(), vec![0.7, 0.8]);
        assert_eq!(dio::clean_uid(ds, TAG_FRAME_OF_REFERENCE_UID), "1.2.3.5");
        assert_eq!(dio::clean_uid(ds, TAG_SERIES_INSTANCE_UID), "1.2.3.8");
        assert_eq!(dio::int(ds, Tag::new(0x0020, 0x0013)), 800);
        let refs = dio::sequence(ds, TAG_REFERENCED_IMAGE_SEQUENCE);
        assert_eq!(
            dio::clean_uid(&refs[0], TAG_REFERENCED_SOP_INSTANCE_UID),
            "1.2.3.4.800"
        );
        let series = dio::sequence(ds, TAG_REFERENCED_SERIES_SEQUENCE);
        let uids: Vec<String> = series
            .iter()
            .map(|s| dio::clean_uid(s, TAG_SERIES_INSTANCE_UID))
            .collect();
        assert_eq!(uids, vec!["1.2.3.4", "1.2.3.9"]);
        let derived = dio::sequence(ds, Tag::new(0x0008, 0x2112));
        let sources: Vec<String> = derived
            .iter()
            .map(|s| dio::clean_uid(s, TAG_REFERENCED_SOP_INSTANCE_UID))
            .collect();
        assert_eq!(sources, vec!["1.2.3.4.800", "1.2.3.9.1"]);
        assert_eq!(pixel(&files[0], n, 1, 1), PALETTE[0]);
        assert_eq!(pixel(&files[1], n, 1, 1), [100, 100, 100]);
        let blue = pixel(&files[1], n, 0, 0);
        assert!(blue[2] > 200 && blue[0] < 40, "{blue:?}");
        assert_eq!(pixel(&files[0], n, 3, 3), [100, 100, 100]);
    }
    #[test]
    fn half_opacity_mixes_the_colour_with_the_grey() {
        let n = 4;
        let grey = vec![0u8; 16];
        let doc = doc(1, n);
        let mut o = opts(n);
        o.opacity = 0.5;
        let b = OverlayBuilder::new(&doc, &o, 1).unwrap();
        let rgba = b
            .composite(&OverlaySource {
                sop_class_uid: CT.into(),
                sop_instance_uid: "1.2.3.4.1".into(),
                frame_number: 0,
                position: [0.0; 3],
                base: OverlayBase::Gray(&grey),
            })
            .unwrap();
        let at = (5 * 4) as usize;
        assert_eq!(&rgba[at..at + 3], &[127, 32, 32]);
    }
    #[test]
    fn a_grid_that_differs_or_too_many_slices_are_refused() {
        let doc = doc(1, 4);
        assert!(OverlayBuilder::new(&doc, &opts(5), 1).is_err());
        assert!(OverlayBuilder::new(&doc, &opts(4), MAX_OVERLAY_SLICES + 1).is_err());
        assert!(OverlayBuilder::new(&doc, &opts(4), 0).is_err());
    }
    #[test]
    fn frames_without_a_referenced_image_are_found_by_position() {
        let n = 4;
        let mut doc = doc(2, n);
        for f in &mut doc.frames {
            f.referenced_sop_instance_uid.clear();
            f.geometry.origin.z = f.slice_index as f64 * 3.0;
        }
        let o = opts(n);
        let b = OverlayBuilder::new(&doc, &o, 2).unwrap();
        let grey = vec![10u8; 16];
        let at = |z: f64| {
            b.composite(&OverlaySource {
                sop_class_uid: CT.into(),
                sop_instance_uid: "1.2.3.4.77".into(),
                frame_number: 0,
                position: [0.0, 0.0, z],
                base: OverlayBase::Gray(&grey),
            })
            .unwrap()
        };
        assert_eq!(&at(0.0)[20..23], &PALETTE[0]);
        assert_eq!(&at(3.0)[20..23], &[10, 10, 10]);
    }
}
