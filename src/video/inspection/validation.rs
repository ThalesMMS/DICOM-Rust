use super::{Cine, Codec, Error, Header, Kind, Stream};
use crate::object::{File, Object, Tag, Vr};
fn syntax(uid: &str) -> Result<u8, Error> {
    if !crate::transfer::is_video_transfer_syntax(uid) {
        return Err(Error::bare(Kind::NotVideoTransferSyntax));
    }
    uid.strip_prefix("1.2.840.10008.1.2.4.")
        .and_then(|s| s.split('.').next())
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| Error::bare(Kind::NotVideoTransferSyntax))
}
pub(super) fn codec(uid: &str) -> Result<Codec, Error> {
    match syntax(uid)? {
        100 | 101 => Ok(Codec::Mpeg2),
        102..=106 => Ok(Codec::Avc),
        107 | 108 => Ok(Codec::Hevc),
        _ => Err(Error::bare(Kind::NotVideoTransferSyntax)),
    }
}
fn bd_format(h: Header) -> bool {
    let Some(rate) = h.fps else {
        return false;
    };
    let Some(progressive) = h.progressive else {
        return false;
    };
    let at = |fps: f64| (rate - fps).abs() < 0.005;
    let film = at(24.) || at(24000. / 1001.);
    match (h.width, h.height, progressive) {
        (1920 | 1440, 1080, true) => film,
        (1920 | 1440, 1080, false) | (720, 480, false) => {
            at(30000. / 1001.) || (h.height == 1080 && at(25.))
        }
        (720, 576, false) => at(25.),
        (1280, 720, true) => film || at(50.) || at(60000. / 1001.),
        _ => false,
    }
}
fn mpeg2(h: Header, syntax: u8, out: &mut Vec<String>) {
    if let Some(p) = h.profile
        && p != 4
    {
        let profile = match p {
            1 => "High",
            2 => "Spatially Scalable",
            3 => "SNR Scalable",
            5 => "Simple",
            _ => "Unknown",
        };
        out.push(format!("MPEG-2 profile {profile}, expected Main"));
    }
    let (limit, expected) = if syntax == 100 {
        (8, "Main")
    } else {
        (4, "High")
    };
    if let Some(l) = h.level
        && l < limit
    {
        let level = match l {
            4 => "High",
            6 => "High 1440",
            _ => "Unknown",
        };
        out.push(format!(
            "MPEG-2 level {level}, expected at most {expected} Level"
        ));
    }
}
fn avc(h: Header, syntax: u8, out: &mut Vec<String>) {
    if let Some(p) = h.profile
        && p != 100
        && !(syntax == 106 && p == 128)
    {
        let expected = if syntax == 106 {
            "High (100) or Stereo High (128)"
        } else {
            "High (100)"
        };
        let profile = match p {
            66 => "Baseline",
            77 => "Main",
            88 => "Extended",
            110 => "High 10",
            122 => "High 4:2:2",
            128 => "Stereo High",
            244 => "High 4:4:4 Predictive",
            _ => "Unknown",
        };
        out.push(format!(
            "H.264 profile {profile} ({p}), expected {expected}"
        ));
    }
    let max = if syntax <= 103 { 41 } else { 42 };
    if let Some(level) = h.level
        && level > max
    {
        out.push(format!(
            "H.264 level {}.{} (level_idc {level}), expected at most 4.{}",
            level / 10,
            level % 10,
            max % 10
        ));
    }
    if syntax == 103 && !bd_format(h) {
        let scan = match h.progressive {
            Some(true) => "progressive",
            Some(false) => "interlaced",
            None => "unknown scan",
        };
        let rate = h
            .fps
            .map_or_else(|| "unknown".to_owned(), |r| format!("{r:.3}"));
        out.push(format!("Blu-ray format {}x{} at {rate} frames/s {scan}, expected 1920x1080, 1440x1080, 1280x720 or SD at a compatible rate",h.width,h.height));
    }
}
fn hevc(h: Header, syntax: u8, out: &mut Vec<String>) {
    if let Some(p) = h.profile
        && p != 1
        && !(syntax == 108 && p == 2)
    {
        let profile = match p {
            2 => "Main 10",
            3 => "Main Still Picture",
            _ => "Unknown",
        };
        let expected = if syntax == 108 {
            "Main (1) or Main 10 (2)"
        } else {
            "Main (1)"
        };
        out.push(format!("HEVC profile {profile} ({p}), expected {expected}"));
    }
    if let Some(level) = h.level
        && level > 153
    {
        out.push(format!(
            "HEVC level {}.{} (level_idc {level}), expected at most 5.1",
            level / 30,
            level % 30 / 3
        ));
    }
}
impl Stream<'_> {
    pub fn warnings(&self, uid: &str) -> Result<Vec<String>, Error> {
        if codec(uid)? != self.codec {
            return Err(Error::bare(Kind::CodecProfile));
        }
        let mut out = Vec::new();
        let syntax = syntax(uid)?;
        match self.codec {
            Codec::Mpeg2 => mpeg2(self.header, syntax, &mut out),
            Codec::Avc => avc(self.header, syntax, &mut out),
            Codec::Hevc => hevc(self.header, syntax, &mut out),
        }
        Ok(out)
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Conditions {
    pub specimen: Option<bool>,
    pub extraction: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Diagnostic {
    Warning(String),
    Undetermined(Tag),
    Missing(Tag),
    Invalid(Tag),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Incomplete,
    Failed,
}
pub struct Report<'a> {
    pub stream: Stream<'a>,
    pub codestream_passed: bool,
    pub diagnostics: Vec<Diagnostic>,
}
impl Report<'_> {
    pub fn outcome(&self) -> Outcome {
        let mut outcome = Outcome::Passed;
        for item in &self.diagnostics {
            match item {
                Diagnostic::Warning(_) => {}
                Diagnostic::Undetermined(_) => outcome = Outcome::Incomplete,
                Diagnostic::Missing(_) | Diagnostic::Invalid(_) => return Outcome::Failed,
            }
        }
        outcome
    }
}
const SOP: Tag = Tag::new(8, 0x16);
const MODALITY: Tag = Tag::new(8, 0x60);
const VECTOR: Tag = Tag::new(0x18, 0x1065);
const SCALAR: Tag = Tag::new(0x18, 0x1063);
const POINTER: Tag = Tag::new(0x28, 9);
const SPECIMEN: Tag = Tag::new(0x40, 0x560);
const EXTRACTION: Tag = Tag::new(8, 0x1164);
const LOSSY: Tag = Tag::new(0x28, 0x2110);
fn issue(ds: &Object, tag: Tag) -> Diagnostic {
    if ds.get(tag).is_none() {
        Diagnostic::Missing(tag)
    } else {
        Diagnostic::Invalid(tag)
    }
}
fn conditional(ds: &Object, tag: Tag, required: Option<bool>, out: &mut Vec<Diagnostic>) {
    if ds.get(tag).is_none() {
        match required {
            None => out.push(Diagnostic::Undetermined(tag)),
            Some(true) => out.push(Diagnostic::Missing(tag)),
            Some(false) => {}
        }
        return;
    }
    let valid = ds.get_sequence(tag).is_some_and(|items| {
        !items.is_empty()
            && items.iter().all(|item| {
                if tag == SPECIMEN {
                    item.get_uid(Tag::new(0x40, 0x554)).is_some()
                        && item
                            .get_string(Tag::new(0x40, 0x551))
                            .is_some_and(|s| !s.is_empty())
                } else {
                    item.get_uid(Tag::new(8, 0x1167)).is_some()
                        && [0x1161, 0x1162, 0x1163]
                            .iter()
                            .any(|&id| item.get(Tag::new(8, id)).is_some())
                }
            })
    });
    if !valid {
        out.push(Diagnostic::Invalid(tag));
    }
}
fn check_timing(ds: &Object, n: usize, out: &mut Vec<Diagnostic>) {
    let cine = Cine::read(ds);
    let vector = ds.get(VECTOR).is_some();
    let timing = if vector { VECTOR } else { SCALAR };
    if (vector && cine.increments.len() != n)
        || (!vector && cine.interval.is_none())
        || cine.seconds(n).is_none_or(|seconds| !seconds.is_finite())
    {
        out.push(issue(ds, timing));
    }
    let expected = crate::derivedio::uint16_bytes(&[timing.group, timing.element]);
    if ds.get(POINTER).is_none_or(|e| e.header.vr != Vr::AT)
        || ds.get_raw(POINTER).as_deref() != Some(expected.as_slice())
    {
        out.push(issue(ds, POINTER));
    }
}
pub fn validate(file: &File, conditions: Conditions) -> Result<Report<'_>, Error> {
    let stream = Stream::from_file(file)?;
    let ds = &file.dataset;
    let mut diagnostics = Vec::new();
    let n = stream.pictures.len();
    for (tag, expected) in [
        (Tag::new(0x28, 8), n as i64),
        (Tag::new(0x28, 16), i64::from(stream.header.height)),
        (Tag::new(0x28, 17), i64::from(stream.header.width)),
    ] {
        if ds.get_int(tag).ok() != Some(expected) {
            diagnostics.push(issue(ds, tag));
        }
    }
    let codestream_passed = diagnostics.is_empty();
    diagnostics.extend(
        stream
            .warnings(file.transfer_syntax.uid)?
            .into_iter()
            .map(Diagnostic::Warning),
    );
    let modality = match ds.get_uid(SOP).as_deref() {
        Some("1.2.840.10008.5.1.4.1.1.77.1.1.1") => Some("ES"),
        Some("1.2.840.10008.5.1.4.1.1.77.1.2.1") => Some("GM"),
        Some("1.2.840.10008.5.1.4.1.1.77.1.4.1") => Some("XC"),
        _ => None,
    };
    if modality.is_none() {
        diagnostics.push(issue(ds, SOP));
    } else if ds.get_string(MODALITY).as_deref() != modality {
        diagnostics.push(issue(ds, MODALITY));
    }
    if ds.get_string(LOSSY).as_deref() != Some("01") {
        diagnostics.push(issue(ds, LOSSY));
    }
    for id in [0x1050, 0x1051, 0x3010] {
        let tag = Tag::new(0x28, id);
        if ds.get(tag).is_some() {
            diagnostics.push(Diagnostic::Invalid(tag));
        }
    }
    check_timing(ds, n, &mut diagnostics);
    conditional(ds, SPECIMEN, conditions.specimen, &mut diagnostics);
    conditional(ds, EXTRACTION, conditions.extraction, &mut diagnostics);
    Ok(Report {
        stream,
        codestream_passed,
        diagnostics,
    })
}
