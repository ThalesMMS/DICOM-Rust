use super::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
pub const SPOOL_MANIFEST: &str = "job.txt";
pub const SPOOL_FORMAT: i64 = 1;
const INCOMING: &str = ".incoming-";
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JobOrigin {
    pub calling_ae_title: String,
    pub called_ae_title: String,
    pub remote_address: String,
    pub receiver: String,
}
impl JobOrigin {
    pub fn of(assoc: &crate::net::ul::Association, receiver: &str) -> JobOrigin {
        JobOrigin {
            calling_ae_title: assoc.calling_ae_title.trim().to_string(),
            called_ae_title: assoc.called_ae_title.trim().to_string(),
            remote_address: assoc
                .remote_addr()
                .map(|a| a.ip().to_canonical().to_string())
                .unwrap_or_default(),
            receiver: receiver.to_string(),
        }
    }
}
#[derive(Debug, Clone, Default)]
pub struct StoredJob {
    pub name: String,
    pub job: Job,
    pub origin: JobOrigin,
}
#[derive(Debug, Clone)]
pub struct Spool {
    root: PathBuf,
}
fn io_error(what: &str, path: &Path, e: &std::io::Error) -> Error {
    Error::Other(format!("printmgmt: {what} {}: {e}", path.display()))
}
fn manifest_error(text: &str) -> Error {
    Error::Other(format!("printmgmt: stored job manifest: {text}"))
}
fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}
fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}
#[derive(Default)]
struct Manifest {
    lines: Vec<(String, String)>,
}
impl Manifest {
    fn put(&mut self, key: impl Into<String>, value: impl AsRef<str>) {
        self.lines.push((key.into(), escape(value.as_ref())));
    }
    fn int(&mut self, key: impl Into<String>, value: i64) {
        self.lines.push((key.into(), value.to_string()));
    }
    fn flag(&mut self, key: impl Into<String>, value: bool) {
        self.int(key, i64::from(value));
    }
    fn real(&mut self, key: impl Into<String>, value: f64) {
        self.lines.push((key.into(), format!("{value:?}")));
    }
    fn text(&self) -> String {
        let mut out = String::new();
        for (k, v) in &self.lines {
            out.push_str(k);
            out.push('=');
            out.push_str(v);
            out.push('\n');
        }
        out
    }
}
struct Fields(BTreeMap<String, String>);
impl Fields {
    fn parse(text: &str) -> Result<Fields> {
        let mut map = BTreeMap::new();
        for line in text.lines() {
            if line.is_empty() {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(manifest_error("a line has no '='"));
            };
            map.insert(key.to_string(), unescape(value));
        }
        Ok(Fields(map))
    }
    fn text(&self, key: &str) -> String {
        self.0.get(key).cloned().unwrap_or_default()
    }
    fn int(&self, key: &str) -> Result<i64> {
        match self.0.get(key) {
            None => Ok(0),
            Some(v) => v
                .parse::<i64>()
                .map_err(|_| manifest_error(&format!("{key} is not a number"))),
        }
    }
    fn count(&self, key: &str, most: i64) -> Result<usize> {
        let n = self.int(key)?;
        if !(0..=most).contains(&n) {
            return Err(manifest_error(&format!("{key} is out of range")));
        }
        Ok(n as usize)
    }
    fn flag(&self, key: &str) -> Result<bool> {
        Ok(self.int(key)? != 0)
    }
    fn real(&self, key: &str) -> Result<f64> {
        match self.0.get(key) {
            None => Ok(0.0),
            Some(v) => v
                .parse::<f64>()
                .map_err(|_| manifest_error(&format!("{key} is not a number"))),
        }
    }
}
fn pixel_file(film: usize, image_box: usize) -> String {
    format!("film{:03}-box{:03}.raw", film + 1, image_box + 1)
}
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}
fn write_synced(path: &Path, data: &[u8]) -> Result<()> {
    let mut file = fs::File::create(path).map_err(|e| io_error("create", path, &e))?;
    file.write_all(data)
        .map_err(|e| io_error("write", path, &e))?;
    file.sync_all().map_err(|e| io_error("flush", path, &e))
}
fn describe(job: &Job, origin: &JobOrigin) -> (Manifest, Vec<(String, usize, usize)>) {
    let mut m = Manifest::default();
    let mut pixels = Vec::new();
    m.int("format", SPOOL_FORMAT);
    m.put("id", &job.id);
    m.put("film_session_uid", &job.film_session_uid);
    m.put("calling_ae_title", &job.calling_ae_title);
    m.put("origin.calling_ae_title", &origin.calling_ae_title);
    m.put("origin.called_ae_title", &origin.called_ae_title);
    m.put("origin.remote_address", &origin.remote_address);
    m.put("origin.receiver", &origin.receiver);
    let s = &job.session;
    m.put("session.specific_character_set", &s.specific_character_set);
    m.int("session.number_of_copies", s.number_of_copies);
    m.put("session.print_priority", &s.print_priority);
    m.put("session.medium_type", &s.medium_type);
    m.put("session.film_destination", &s.film_destination);
    m.put("session.label", &s.label);
    m.put("session.owner_id", &s.owner_id);
    m.flag("whole_session", job.whole_session);
    m.int("copies", job.copies);
    m.put(
        "requested_at_unix_nanos",
        job.requested_at.unix_nanos().to_string(),
    );
    m.int("empty_image_boxes", job.empty_image_boxes);
    m.int("image_boxes_printed", job.image_boxes_printed);
    m.int("film_boxes", job.film_boxes.len() as i64);
    for (f, film) in job.film_boxes.iter().enumerate() {
        let k = format!("film.{f}");
        m.put(format!("{k}.sop_instance_uid"), &film.sop_instance_uid);
        m.flag(format!("{k}.color"), film.color);
        m.int(format!("{k}.columns"), film.columns);
        m.int(format!("{k}.rows"), film.rows);
        m.flag(format!("{k}.printed"), film.printed);
        let p = &film.presentation;
        m.put(
            format!("{k}.annotation_display_format_id"),
            &p.annotation_display_format_id,
        );
        m.put(format!("{k}.presentation_lut_uid"), &p.presentation_lut_uid);
        m.put(format!("{k}.film_orientation"), &p.film_orientation);
        m.put(format!("{k}.film_size_id"), &p.film_size_id);
        m.put(format!("{k}.magnification_type"), &p.magnification_type);
        m.put(format!("{k}.smoothing_type"), &p.smoothing_type);
        m.put(format!("{k}.border_density"), &p.border_density);
        m.put(format!("{k}.empty_image_density"), &p.empty_image_density);
        m.put(format!("{k}.trim"), &p.trim);
        m.int(format!("{k}.min_density"), p.min_density);
        m.int(format!("{k}.max_density"), p.max_density);
        m.int(format!("{k}.illumination"), p.illumination);
        m.int(
            format!("{k}.reflected_ambient_light"),
            p.reflected_ambient_light,
        );
        m.flag(format!("{k}.min_density_set"), p.min_density_set);
        m.flag(format!("{k}.max_density_set"), p.max_density_set);
        m.flag(format!("{k}.illumination_set"), p.illumination_set);
        m.flag(
            format!("{k}.reflected_ambient_light_set"),
            p.reflected_ambient_light_set,
        );
        m.put(format!("{k}.configuration"), &p.configuration);
        m.int(format!("{k}.image_boxes"), film.image_boxes.len() as i64);
        for (b, ib) in film.image_boxes.iter().enumerate() {
            let k = format!("film.{f}.box.{b}");
            m.put(format!("{k}.sop_class_uid"), &ib.sop_class_uid);
            m.put(format!("{k}.sop_instance_uid"), &ib.sop_instance_uid);
            m.int(format!("{k}.position"), ib.position);
            m.put(format!("{k}.polarity"), &ib.polarity);
            m.put(
                format!("{k}.presentation_lut_uid"),
                &ib.presentation_lut_uid,
            );
            m.real(
                format!("{k}.requested_width_mm"),
                ib.presentation.requested_width_mm,
            );
            m.put(
                format!("{k}.decimate_crop_behavior"),
                &ib.presentation.decimate_crop_behavior,
            );
            m.put(
                format!("{k}.magnification_type"),
                &ib.presentation.magnification_type,
            );
            let plan = &ib.plan;
            m.flag(format!("{k}.plan.resolved"), plan.resolved);
            if plan.resolved {
                m.put(format!("{k}.plan.outcome"), &plan.outcome);
                m.real(
                    format!("{k}.plan.requested_width_mm"),
                    plan.requested_width_mm,
                );
                m.real(
                    format!("{k}.plan.requested_height_mm"),
                    plan.requested_height_mm,
                );
                m.real(
                    format!("{k}.plan.accepted_width_mm"),
                    plan.accepted_width_mm,
                );
                m.real(
                    format!("{k}.plan.accepted_height_mm"),
                    plan.accepted_height_mm,
                );
                m.real(format!("{k}.plan.source_left"), plan.source_left);
                m.real(format!("{k}.plan.source_top"), plan.source_top);
                m.real(format!("{k}.plan.source_right"), plan.source_right);
                m.real(format!("{k}.plan.source_bottom"), plan.source_bottom);
                m.put(
                    format!("{k}.plan.magnification_type"),
                    &plan.magnification_type,
                );
            }
            m.flag(format!("{k}.has_image"), ib.image.is_some());
            if let Some(image) = &ib.image {
                let name = pixel_file(f, b);
                m.flag(format!("{k}.image.color"), image.color);
                m.int(format!("{k}.image.rows"), image.rows);
                m.int(format!("{k}.image.columns"), image.columns);
                m.int(format!("{k}.image.bits"), image.bits);
                m.put(format!("{k}.image.photometric"), &image.photometric);
                m.int(
                    format!("{k}.image.pixel_aspect_ratio_vertical"),
                    image.pixel_aspect_ratio[0],
                );
                m.int(
                    format!("{k}.image.pixel_aspect_ratio_horizontal"),
                    image.pixel_aspect_ratio[1],
                );
                m.put(format!("{k}.image.pixel_file"), &name);
                m.int(
                    format!("{k}.image.pixel_bytes"),
                    image.pixel_data.len() as i64,
                );
                m.put(
                    format!("{k}.image.pixel_sha256"),
                    hex(&Sha256::digest(&image.pixel_data)),
                );
                pixels.push((name, f, b));
            }
        }
        m.int(
            format!("{k}.annotation_boxes"),
            film.annotation_boxes.len() as i64,
        );
        for (a, ab) in film.annotation_boxes.iter().enumerate() {
            let k = format!("film.{f}.annotation.{a}");
            m.put(format!("{k}.sop_instance_uid"), &ab.sop_instance_uid);
            m.int(format!("{k}.position"), ab.position);
            m.put(format!("{k}.text"), &ab.text);
        }
    }
    m.int("presentation_luts", job.presentation_luts.len() as i64);
    for (l, lut) in job.presentation_luts.iter().enumerate() {
        let k = format!("lut.{l}");
        m.put(format!("{k}.sop_instance_uid"), &lut.sop_instance_uid);
        m.put(format!("{k}.shape"), &lut.lut.shape);
        m.int(format!("{k}.input_bits"), lut.lut.input_bits);
        m.int(format!("{k}.output_bits"), lut.lut.output_bits);
        m.put(format!("{k}.explanation"), &lut.lut.explanation);
        let entries: Vec<String> = lut.lut.entries.iter().map(|e| e.to_string()).collect();
        m.put(format!("{k}.entries"), entries.join(","));
    }
    (m, pixels)
}
impl Spool {
    pub fn new(root: impl Into<PathBuf>) -> Spool {
        Spool { root: root.into() }
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn job_dir(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
    pub fn store(&self, job: &Job, origin: &JobOrigin) -> Result<String> {
        fs::create_dir_all(&self.root).map_err(|e| io_error("create", &self.root, &e))?;
        let nanos = job.requested_at.unix_nanos().max(0);
        let seconds = (nanos / 1_000_000_000) as i64;
        let stamp = chrono::DateTime::<chrono::Utc>::from_timestamp(seconds, 0)
            .map(|t| t.format("%Y%m%dT%H%M%S").to_string())
            .unwrap_or_else(|| "00000000T000000".to_string());
        let unique = uuid::Uuid::new_v4().simple().to_string();
        let name = format!("{stamp}-{}", unique.get(..12).unwrap_or(&unique));
        let staging = self.root.join(format!("{INCOMING}{name}"));
        fs::create_dir(&staging).map_err(|e| io_error("create", &staging, &e))?;
        let written = self.write_job(&staging, job, origin).and_then(|()| {
            let dir = self.root.join(&name);
            fs::rename(&staging, &dir).map_err(|e| io_error("install", &dir, &e))
        });
        if let Err(e) = written {
            let _ = fs::remove_dir_all(&staging);
            return Err(e);
        }
        sync_dir(&self.root);
        Ok(name)
    }
    fn write_job(&self, dir: &Path, job: &Job, origin: &JobOrigin) -> Result<()> {
        let (manifest, pixels) = describe(job, origin);
        for (name, f, b) in &pixels {
            let image = job
                .film_boxes
                .get(*f)
                .and_then(|film| film.image_boxes.get(*b))
                .and_then(|ib| ib.image.as_ref());
            if let Some(image) = image {
                write_synced(&dir.join(name), &image.pixel_data)?;
            }
        }
        write_synced(&dir.join(SPOOL_MANIFEST), manifest.text().as_bytes())?;
        sync_dir(dir);
        Ok(())
    }
    pub fn list(&self) -> Result<Vec<String>> {
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io_error("read", &self.root, &e)),
        };
        let mut names = Vec::new();
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if valid_name(&name) && entry.path().join(SPOOL_MANIFEST).is_file() {
                names.push(name);
            }
        }
        names.sort();
        Ok(names)
    }
    pub fn discard_incomplete(&self) -> Result<usize> {
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(io_error("read", &self.root, &e)),
        };
        let mut removed = 0;
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with(INCOMING) {
                let path = entry.path();
                fs::remove_dir_all(&path).map_err(|e| io_error("remove", &path, &e))?;
                removed += 1;
            }
        }
        Ok(removed)
    }
    pub fn load_header(&self, name: &str) -> Result<StoredJob> {
        self.load_with(name, false)
    }
    pub fn load(&self, name: &str) -> Result<StoredJob> {
        self.load_with(name, true)
    }
    pub fn remove(&self, name: &str) -> Result<()> {
        if !valid_name(name) {
            return Err(manifest_error("invalid job name"));
        }
        let dir = self.root.join(name);
        let gone = self.root.join(format!("{INCOMING}removed-{name}"));
        fs::rename(&dir, &gone).map_err(|e| io_error("remove", &dir, &e))?;
        fs::remove_dir_all(&gone).map_err(|e| io_error("remove", &gone, &e))
    }
    fn load_with(&self, name: &str, pixels: bool) -> Result<StoredJob> {
        if !valid_name(name) {
            return Err(manifest_error("invalid job name"));
        }
        let dir = self.root.join(name);
        let path = dir.join(SPOOL_MANIFEST);
        let text = fs::read_to_string(&path).map_err(|e| io_error("read", &path, &e))?;
        let f = Fields::parse(&text)?;
        if f.int("format")? != SPOOL_FORMAT {
            return Err(manifest_error("unknown format"));
        }
        let origin = JobOrigin {
            calling_ae_title: f.text("origin.calling_ae_title"),
            called_ae_title: f.text("origin.called_ae_title"),
            remote_address: f.text("origin.remote_address"),
            receiver: f.text("origin.receiver"),
        };
        let nanos = f
            .text("requested_at_unix_nanos")
            .parse::<i128>()
            .map_err(|_| manifest_error("requested_at_unix_nanos is not a number"))?;
        let mut job = Job {
            id: f.text("id"),
            film_session_uid: f.text("film_session_uid"),
            calling_ae_title: f.text("calling_ae_title"),
            session: FilmSessionPresentation {
                specific_character_set: f.text("session.specific_character_set"),
                number_of_copies: f.int("session.number_of_copies")?,
                print_priority: f.text("session.print_priority"),
                medium_type: f.text("session.medium_type"),
                film_destination: f.text("session.film_destination"),
                label: f.text("session.label"),
                owner_id: f.text("session.owner_id"),
            },
            whole_session: f.flag("whole_session")?,
            copies: f.int("copies")?,
            requested_at: Time::from_unix_nanos(nanos),
            empty_image_boxes: f.int("empty_image_boxes")?,
            image_boxes_printed: f.int("image_boxes_printed")?,
            ..Default::default()
        };
        for fi in 0..f.count("film_boxes", 4096)? {
            let k = format!("film.{fi}");
            let mut film = FilmBox {
                sop_instance_uid: f.text(&format!("{k}.sop_instance_uid")),
                color: f.flag(&format!("{k}.color"))?,
                columns: f.int(&format!("{k}.columns"))?,
                rows: f.int(&format!("{k}.rows"))?,
                printed: f.flag(&format!("{k}.printed"))?,
                presentation: FilmBoxPresentation {
                    annotation_display_format_id: f
                        .text(&format!("{k}.annotation_display_format_id")),
                    presentation_lut_uid: f.text(&format!("{k}.presentation_lut_uid")),
                    film_orientation: f.text(&format!("{k}.film_orientation")),
                    film_size_id: f.text(&format!("{k}.film_size_id")),
                    magnification_type: f.text(&format!("{k}.magnification_type")),
                    smoothing_type: f.text(&format!("{k}.smoothing_type")),
                    border_density: f.text(&format!("{k}.border_density")),
                    empty_image_density: f.text(&format!("{k}.empty_image_density")),
                    trim: f.text(&format!("{k}.trim")),
                    min_density: f.int(&format!("{k}.min_density"))?,
                    max_density: f.int(&format!("{k}.max_density"))?,
                    illumination: f.int(&format!("{k}.illumination"))?,
                    reflected_ambient_light: f.int(&format!("{k}.reflected_ambient_light"))?,
                    min_density_set: f.flag(&format!("{k}.min_density_set"))?,
                    max_density_set: f.flag(&format!("{k}.max_density_set"))?,
                    illumination_set: f.flag(&format!("{k}.illumination_set"))?,
                    reflected_ambient_light_set: f
                        .flag(&format!("{k}.reflected_ambient_light_set"))?,
                    configuration: f.text(&format!("{k}.configuration")),
                },
                ..Default::default()
            };
            for bi in 0..f.count(&format!("{k}.image_boxes"), MAX_IMAGE_BOXES_CEILING)? {
                let k = format!("film.{fi}.box.{bi}");
                let mut ib = ImageBox {
                    sop_class_uid: f.text(&format!("{k}.sop_class_uid")),
                    sop_instance_uid: f.text(&format!("{k}.sop_instance_uid")),
                    position: f.int(&format!("{k}.position"))?,
                    polarity: f.text(&format!("{k}.polarity")),
                    presentation_lut_uid: f.text(&format!("{k}.presentation_lut_uid")),
                    presentation: ImageBoxPresentation {
                        requested_width_mm: f.real(&format!("{k}.requested_width_mm"))?,
                        decimate_crop_behavior: f.text(&format!("{k}.decimate_crop_behavior")),
                        magnification_type: f.text(&format!("{k}.magnification_type")),
                    },
                    ..Default::default()
                };
                if f.flag(&format!("{k}.plan.resolved"))? {
                    ib.plan = PhysicalPlan {
                        resolved: true,
                        outcome: f.text(&format!("{k}.plan.outcome")),
                        requested_width_mm: f.real(&format!("{k}.plan.requested_width_mm"))?,
                        requested_height_mm: f.real(&format!("{k}.plan.requested_height_mm"))?,
                        accepted_width_mm: f.real(&format!("{k}.plan.accepted_width_mm"))?,
                        accepted_height_mm: f.real(&format!("{k}.plan.accepted_height_mm"))?,
                        source_left: f.real(&format!("{k}.plan.source_left"))?,
                        source_top: f.real(&format!("{k}.plan.source_top"))?,
                        source_right: f.real(&format!("{k}.plan.source_right"))?,
                        source_bottom: f.real(&format!("{k}.plan.source_bottom"))?,
                        magnification_type: f.text(&format!("{k}.plan.magnification_type")),
                    };
                }
                if f.flag(&format!("{k}.has_image"))? {
                    let mut image = Image {
                        color: f.flag(&format!("{k}.image.color"))?,
                        rows: f.int(&format!("{k}.image.rows"))?,
                        columns: f.int(&format!("{k}.image.columns"))?,
                        bits: f.int(&format!("{k}.image.bits"))?,
                        photometric: f.text(&format!("{k}.image.photometric")),
                        pixel_aspect_ratio: [
                            f.int(&format!("{k}.image.pixel_aspect_ratio_vertical"))?,
                            f.int(&format!("{k}.image.pixel_aspect_ratio_horizontal"))?,
                        ],
                        pixel_data: Vec::new(),
                    };
                    if pixels {
                        let file = f.text(&format!("{k}.image.pixel_file"));
                        if !valid_name(&file) {
                            return Err(manifest_error("invalid pixel file name"));
                        }
                        let path = dir.join(&file);
                        let data = fs::read(&path).map_err(|e| io_error("read", &path, &e))?;
                        if data.len() as i64 != f.int(&format!("{k}.image.pixel_bytes"))?
                            || hex(&Sha256::digest(&data))
                                != f.text(&format!("{k}.image.pixel_sha256"))
                        {
                            return Err(Error::Other(format!(
                                "printmgmt: stored pixels of {} do not match the manifest",
                                path.display()
                            )));
                        }
                        image.pixel_data = data;
                    }
                    ib.image = Some(image);
                }
                film.image_boxes.push(ib);
            }
            for ai in 0..f.count(
                &format!("{k}.annotation_boxes"),
                MAX_NATIVE_ANNOTATION_BOXES,
            )? {
                let k = format!("film.{fi}.annotation.{ai}");
                film.annotation_boxes.push(AnnotationBox {
                    sop_instance_uid: f.text(&format!("{k}.sop_instance_uid")),
                    position: f.int(&format!("{k}.position"))?,
                    text: f.text(&format!("{k}.text")),
                });
            }
            job.film_boxes.push(film);
        }
        for li in 0..f.count("presentation_luts", MAX_NATIVE_LUTS * 64)? {
            let k = format!("lut.{li}");
            let mut entries = Vec::new();
            let list = f.text(&format!("{k}.entries"));
            for part in list.split(',').filter(|p| !p.is_empty()) {
                entries.push(
                    part.parse::<u16>()
                        .map_err(|_| manifest_error("a LUT entry is not a number"))?,
                );
            }
            job.presentation_luts.push(PresentationLutInstance {
                sop_instance_uid: f.text(&format!("{k}.sop_instance_uid")),
                lut: PresentationLut {
                    shape: f.text(&format!("{k}.shape")),
                    input_bits: f.int(&format!("{k}.input_bits"))?,
                    output_bits: f.int(&format!("{k}.output_bits"))?,
                    entries,
                    explanation: f.text(&format!("{k}.explanation")),
                },
            });
        }
        Ok(StoredJob {
            name: name.to_string(),
            job,
            origin,
        })
    }
}
fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(handle) = fs::File::open(dir) {
        let _ = handle.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}
pub type StoredCallback = Arc<dyn Fn(&str, &Job, &JobOrigin) + Send + Sync>;
pub struct SpoolBackend {
    spool: Spool,
    origin: JobOrigin,
    status: PrinterStatus,
    on_stored: Option<StoredCallback>,
}
impl SpoolBackend {
    pub fn new(spool: Spool, origin: JobOrigin) -> SpoolBackend {
        let name = origin.receiver.clone();
        SpoolBackend {
            spool,
            origin,
            status: PrinterStatus {
                status: PRINTER_NORMAL.into(),
                info: "NORMAL".into(),
                name,
                manufacturer: "dicom-rust".into(),
                manufacturer_model_name: "dicom-rust spool backend".into(),
            },
            on_stored: None,
        }
    }
    pub fn with_printer_status(mut self, status: PrinterStatus) -> SpoolBackend {
        self.status = status;
        self
    }
    pub fn with_stored_callback(mut self, callback: StoredCallback) -> SpoolBackend {
        self.on_stored = Some(callback);
        self
    }
}
impl Backend for SpoolBackend {
    fn native_capabilities(&self) -> Option<(bool, bool)> {
        Some((true, true))
    }
    fn honors_physical_image_box_plans(&self) -> Option<bool> {
        Some(true)
    }
    fn print(&self, ctx: &Ctx, job: &Job) -> Result<()> {
        ctx_err(ctx)?;
        let name = self.spool.store(job, &self.origin)?;
        if let Some(callback) = &self.on_stored {
            callback(&name, job, &self.origin);
        }
        Ok(())
    }
    fn printer_status(&self, ctx: &Ctx) -> Result<PrinterStatus> {
        ctx_err(ctx)?;
        Ok(self.status.clone())
    }
}
