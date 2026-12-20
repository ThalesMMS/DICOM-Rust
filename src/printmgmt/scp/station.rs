use super::*;
use dimse::{N_ACTION_RQ, N_CREATE_RQ, N_DELETE_RQ, N_GET_RQ, N_SET_RQ};
use std::{collections::VecDeque, sync::Weak};
pub mod ingress;
pub const CONFIG: &str = "1.2.840.10008.5.1.1.16.376";
pub const CONFIG_INSTANCE: &str = "1.2.840.10008.5.1.1.17.376";
#[derive(Clone)]
pub struct Profile {
    pub width: usize,
    pub resident: usize,
    pub films: usize,
    pub pending: usize,
    pub collation: bool,
    pub keep_jobs: bool,
    pub max_density: u16,
    pub device_status: Option<fn(&NormalizedRequest) -> u16>,
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            width: 4096,
            resident: 512 << 20,
            films: 16,
            pending: 8,
            collation: true,
            keep_jobs: false,
            max_density: 300,
            device_status: None,
        }
    }
}
#[derive(Default)]
pub struct Printer {
    state: Mutex<Device>,
}
#[derive(Default)]
struct Device {
    current: Option<PrinterStatus>,
    subscribers: Vec<Weak<Mutex<Option<PrinterStatus>>>>,
}
impl Printer {
    pub fn publish(&self, status: PrinterStatus) {
        let mut device = self.state.lock().unwrap();
        device.current = Some(status.clone());
        device.subscribers.retain(|weak| {
            if let Some(sub) = weak.upgrade() {
                *sub.lock().unwrap() = Some(status.clone());
                true
            } else {
                false
            }
        });
    }
}
pub struct Pending {
    pub snapshot: Job,
    progress: Mutex<Progress>,
}
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub printing: bool,
    pub cancelled: bool,
    pub failed: bool,
    pub completed: Vec<usize>,
}
impl Pending {
    pub fn progress(&self) -> Progress {
        self.progress.lock().unwrap().clone()
    }
}
struct Queue {
    max: usize,
    jobs: Mutex<VecDeque<Arc<Pending>>>,
    printer: Arc<Printer>,
}
impl Backend for Queue {
    fn print(&self, _: &Ctx, job: &Job) -> Result<()> {
        let mut jobs = self.jobs.lock().unwrap();
        if jobs.len() >= self.max {
            return Err(Kind::QueueFull.into());
        }
        jobs.push_back(Arc::new(Pending {
            snapshot: job.clone(),
            progress: Mutex::default(),
        }));
        Ok(())
    }
    fn native_capabilities(&self) -> Option<(bool, bool)> {
        Some((true, false))
    }
    fn printer_status(&self, _: &Ctx) -> Result<PrinterStatus> {
        Ok(self
            .printer
            .state
            .lock()
            .unwrap()
            .current
            .clone()
            .unwrap_or_else(|| PrinterStatus {
                status: PRINTER_NORMAL.into(),
                info: "NORMAL".into(),
                ..Default::default()
            }))
    }
}
#[derive(Default)]
struct State {
    images: HashMap<String, (usize, u16, Option<u16>)>,
    subscribed: Option<Arc<Mutex<Option<PrinterStatus>>>>,
    closed: bool,
}
pub struct Station {
    profile: Profile,
    binding: Binding,
    queue: Arc<Queue>,
    state: Mutex<State>,
}
impl Station {
    pub fn new(
        printer: Arc<Printer>,
        profile: Profile,
        calling: &str,
        accepted: &[AcceptedContext],
    ) -> Result<Arc<Self>> {
        if profile.width == 0 || profile.films > 4096 || profile.pending > 4096 {
            return Err(Kind::InvalidAttributes.into());
        }
        let queue = Arc::new(Queue {
            max: profile.pending,
            jobs: Default::default(),
            printer,
        });
        let lut = accepted
            .iter()
            .any(|pc| pc.abstract_syntax_uid == PRESENTATION_LUT_SOP_CLASS_UID);
        let service = Service::new(
            Some(queue.clone()),
            ServiceOptions {
                limits: Limits {
                    max_film_boxes: profile.films.max(1) as i64,
                    ..Default::default()
                },
                native: lut.then_some(NativeServiceOptions {
                    presentation_lut: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
        )?;
        let binding = service.bind(None);
        {
            let mut b = binding.lock();
            b.calling = calling.trim().into();
            if lut {
                b.native_contexts
                    .insert(PRESENTATION_LUT_SOP_CLASS_UID.into());
            }
        }
        Ok(Arc::new(Self {
            profile,
            binding,
            queue,
            state: Mutex::default(),
        }))
    }
    pub fn pending(&self) -> Vec<Arc<Pending>> {
        self.queue.jobs.lock().unwrap().iter().cloned().collect()
    }
    pub fn deliver(&self, mut output: impl FnMut(&Job, usize) -> bool) -> bool {
        let job = {
            let jobs = self.queue.jobs.lock().unwrap();
            let Some(job) = jobs.front() else {
                return false;
            };
            let mut progress = job.progress.lock().unwrap();
            if progress.printing {
                return false;
            }
            progress.printing = true;
            job.clone()
        };
        for i in 0..job.snapshot.film_boxes.len() {
            if job.progress.lock().unwrap().cancelled {
                break;
            }
            let ok = output(&job.snapshot, i);
            let mut progress = job.progress.lock().unwrap();
            if !ok {
                progress.failed = true;
                break;
            }
            progress.completed.push(i);
        }
        let mut jobs = self.queue.jobs.lock().unwrap();
        job.progress.lock().unwrap().printing = false;
        jobs.pop_front();
        true
    }
    pub fn release(&self) {
        let mut state = self.state.lock().unwrap();
        state.closed = true;
        state.subscribed = None;
        state.images.clear();
        self.binding.close();
        if !self.profile.keep_jobs {
            self.queue.jobs.lock().unwrap().retain(|job| {
                let mut progress = job.progress.lock().unwrap();
                progress.cancelled = true;
                progress.printing
            });
        }
    }
    pub fn density(&self, uid: &str) -> Option<u16> {
        self.state.lock().unwrap().images.get(uid)?.2
    }
    pub fn event(&self, message_id: u16) -> Option<(NormalizedRequest, Object)> {
        let state = self.state.lock().unwrap();
        let status = state.subscribed.as_ref()?.lock().unwrap().take()?;
        let type_id = match status.status.as_str() {
            PRINTER_NORMAL => 1,
            PRINTER_WARNING => 2,
            _ => 3,
        };
        Some((
            NormalizedRequest {
                command_field: dimse::N_EVENT_REPORT_RQ,
                message_id,
                type_id,
                sop_class_uid: PRINTER_SOP_CLASS_UID.into(),
                sop_instance_uid: PRINTER_SOP_INSTANCE_UID.into(),
                command_data_set_type: dimse::DATA_SET_PRESENT,
                ..Default::default()
            },
            Object::from_elements(vec![
                text(TAG_PRINTER_STATUS, Vr::CS, &status.status),
                text(TAG_PRINTER_STATUS_INFO, Vr::CS, &status.info),
            ]),
        ))
    }
    pub fn options(self: &Arc<Self>) -> NormalizedScpOptions {
        let station = self.clone();
        let handle: dimse::NormalizedHandler =
            Arc::new(move |ctx, req, ds| station.dispatch(ctx, req, ds));
        NormalizedScpOptions {
            presentation_context_policy: Some(Arc::new(|pc, class| {
                if allowed_command(&pc.abstract_syntax_uid, class)
                    || (class == CONFIG && pc.abstract_syntax_uid == CONFIG)
                {
                    Ok(())
                } else {
                    Err(dimse::normalized_presentation_context_error(
                        pc.id,
                        &pc.abstract_syntax_uid,
                        class,
                    ))
                }
            })),
            create_handler: Some(handle.clone()),
            set_handler: Some(handle.clone()),
            action_handler: Some(handle.clone()),
            delete_handler: Some(handle.clone()),
            get_handler: Some(handle),
            max_data_set_bytes: self.binding.normalized_options().max_data_set_bytes,
            ..Default::default()
        }
    }
    fn dispatch(&self, ctx: &Ctx, req: &NormalizedRequest, ds: Option<&Object>) -> HandlerOut {
        let mut state = self.state.lock().unwrap();
        let status = |code| {
            let (mut out, e) = ok_reply(code, None, String::new(), None);
            if req.command_field == N_ACTION_RQ {
                out.response.type_id = Some(req.type_id);
            }
            (out, e)
        };
        if state.closed {
            return status(STATUS_PROCESSING_FAILURE);
        }
        let device = self.profile.device_status.map_or(0, |f| f(req));
        if device != 0 && device >> 12 != 0xb {
            return status(device);
        }
        let class = req.sop_class_uid.as_str();
        let uid = &req.sop_instance_uid;
        let mut alert = device;
        let mut out = match (req.command_field, class) {
            (N_GET_RQ, CONFIG) => {
                if uid != CONFIG_INSTANCE {
                    return status(STATUS_NO_SUCH_SOP_INSTANCE);
                }
                let config = sequence_of(
                    tag(0x2000, 0x1e),
                    vec![DataSet {
                        elements: vec![us(TAG_MAX_DENSITY, self.profile.max_density.into())],
                        item_offset: None,
                    }],
                );
                ok_reply(
                    0,
                    None,
                    String::new(),
                    Some(Object::from_elements(vec![config])),
                )
            }
            (N_GET_RQ, FILM_SESSION_SOP_CLASS_UID) => {
                let binding = self.binding.lock();
                if let Some(s) = &binding.session
                    && &s.uid == uid
                {
                    ok_reply(
                        0,
                        None,
                        String::new(),
                        Some(build_film_session(&s.presentation)),
                    )
                } else {
                    status(STATUS_NO_SUCH_SOP_INSTANCE)
                }
            }
            (N_GET_RQ, _) => {
                let result = self.binding.get(ctx, req);
                if result.0.response.status == 0 && state.subscribed.is_none() {
                    let sub = Arc::new(Mutex::new(None));
                    let mut device = self.queue.printer.state.lock().unwrap();
                    device.subscribers.retain(|s| s.strong_count() != 0);
                    device.subscribers.push(Arc::downgrade(&sub));
                    state.subscribed = Some(sub);
                }
                result
            }
            (N_CREATE_RQ, FILM_SESSION_SOP_CLASS_UID) if ds.is_none() => {
                status(STATUS_MISSING_ATTRIBUTE)
            }
            (N_CREATE_RQ, PRESENTATION_LUT_SOP_CLASS_UID)
                if !self.binding.lock().supports_lut() =>
            {
                status(0x0118)
            }
            (N_CREATE_RQ, FILM_BOX_SOP_CLASS_UID) => {
                let count = self
                    .binding
                    .lock()
                    .session
                    .as_ref()
                    .map_or(0, |s| s.boxes.len());
                if count >= self.profile.films {
                    return status(STATUS_RESOURCE_LIMITATION);
                }
                if count != 0 && !self.profile.collation {
                    return status(0xc616);
                }
                let mut data = ds.cloned();
                if let Some(ref mut d) = data
                    && let Ok((value, true)) = uint16_of(d, TAG_MAX_DENSITY)
                    && value > i64::from(self.profile.max_density)
                {
                    d.put(us(TAG_MAX_DENSITY, self.profile.max_density.into()));
                    alert = 0xb605;
                }
                self.binding.create(ctx, req, data.as_ref())
            }
            (N_CREATE_RQ, _) => self.binding.create(ctx, req, ds),
            (N_DELETE_RQ, _) => {
                let result = self.binding.delete(req);
                if result.0.response.status == 0
                    && matches!(class, FILM_SESSION_SOP_CLASS_UID | FILM_BOX_SOP_CLASS_UID)
                {
                    let binding = self.binding.lock();
                    state.images.retain(|key, _| {
                        binding.session.as_ref().is_some_and(|s| {
                            s.boxes.iter().any(|film| {
                                film.image_boxes
                                    .iter()
                                    .any(|image| image.sop_instance_uid == *key)
                            })
                        })
                    });
                }
                result
            }
            (N_SET_RQ, GRAYSCALE_IMAGE_BOX_UID | COLOR_IMAGE_BOX_UID) => {
                let Some(d) = ds else {
                    return self.binding.set(ctx, req, ds);
                };
                let Some(film_columns) = self
                    .binding
                    .lock()
                    .session
                    .as_ref()
                    .and_then(|s| s.boxes.last())
                    .filter(|film| {
                        film.image_boxes
                            .iter()
                            .any(|image| &image.sop_instance_uid == uid)
                    })
                    .map(|film| film.columns as usize)
                else {
                    return status(STATUS_NO_SUCH_SOP_INSTANCE);
                };
                let sequence = if class == GRAYSCALE_IMAGE_BOX_UID {
                    TAG_BASIC_GRAYSCALE_IMAGE_SEQUENCE
                } else {
                    TAG_BASIC_COLOR_IMAGE_SEQUENCE
                };
                let mut data = d.clone();
                let density = match uint16_of(d, TAG_MAX_DENSITY) {
                    Ok((value, true)) => {
                        data.remove(TAG_MAX_DENSITY);
                        if value > i64::from(self.profile.max_density) {
                            alert = 0xb605;
                        }
                        Some((value as u16).min(self.profile.max_density))
                    }
                    Ok(_) => None,
                    Err(e) => return error_reply(e, None),
                };
                let kind = d
                    .get_string(TAG_REQUESTED_DECIMATE_CROP)
                    .unwrap_or_default();
                if !matches!(kind.trim(), "" | CROP | DECIMATE | FAIL) {
                    return status(STATUS_INVALID_ATTRIBUTE_VALUE);
                }
                data.remove(TAG_REQUESTED_DECIMATE_CROP);
                let mut rgb = 0;
                let mut fit = 0;
                if let Some(items) = d.get_sequence(sequence)
                    && let Some(image) = items.first()
                {
                    let dimensions = |tag| {
                        image
                            .get_int(tag)
                            .ok()
                            .and_then(|n| usize::try_from(n).ok())
                            .unwrap_or(0)
                    };
                    let w = dimensions(TAG_COLUMNS);
                    let h = dimensions(TAG_ROWS);
                    rgb = w.saturating_mul(h).saturating_mul(3);
                    let remaining = state
                        .images
                        .iter()
                        .filter(|(key, _)| *key != uid)
                        .fold(self.profile.resident, |r, (_, i)| r.saturating_sub(i.0));
                    if rgb > remaining {
                        return status(STATUS_INSUFFICIENT_PRINTER_MEMORY);
                    }
                    if w > self.profile.width / film_columns.max(1) {
                        fit = match kind.trim() {
                            FAIL => return status(0xc603),
                            CROP => 0xb609,
                            DECIMATE => 0xb60a,
                            _ => 0xb604,
                        };
                    }
                }
                let result = self.binding.set(ctx, req, Some(&data));
                if matches!(
                    result.0.response.status,
                    STATUS_SUCCESS | STATUS_ATTRIBUTE_LIST_ERROR
                ) {
                    state.images.insert(uid.clone(), (rgb, fit, density));
                    if fit != 0 {
                        alert = fit;
                    }
                }
                result
            }
            (N_SET_RQ, _) => self.binding.set(ctx, req, ds),
            (N_ACTION_RQ, _) => {
                {
                    let binding = self.binding.lock();
                    if let Some(session) = &binding.session {
                        if class == FILM_SESSION_SOP_CLASS_UID
                            && uid == &session.uid
                            && !self.profile.collation
                        {
                            return status(0xb601);
                        }
                        if let Some(warning) = session
                            .boxes
                            .iter()
                            .filter(|film| {
                                class == FILM_SESSION_SOP_CLASS_UID || &film.sop_instance_uid == uid
                            })
                            .flat_map(|film| &film.image_boxes)
                            .filter_map(|image| state.images.get(&image.sop_instance_uid))
                            .map(|entry| entry.1)
                            .find(|fit| *fit != 0)
                        {
                            alert = warning;
                        }
                    }
                }
                self.binding.action(ctx, req)
            }
            _ => status(dimse::STATUS_UNRECOGNIZED_OPERATION),
        };
        if alert != 0 && out.0.response.status == 0 {
            out.0.response.status = alert;
        }
        out
    }
}
