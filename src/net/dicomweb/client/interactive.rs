use super::super::clientx::{
    SearchPage, StoreBatchLimits, plan_store_batches, search_warns_more_results,
};
use super::*;
pub mod adaptive;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Fixed,
    Automatic,
    Probe,
}
pub struct Session {
    client: Client,
    mode: Mode,
}
pub struct Failure {
    pub cause: Box<ClientError>,
    pub status: i64,
    pub retry_after: Option<String>,
    pub reason: String,
    pub log_reason: String,
}
impl std::fmt::Debug for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Failure")
            .field("status", &self.status)
            .field("metadata", &self.log_reason)
            .finish_non_exhaustive()
    }
}
impl From<ClientError> for Failure {
    fn from(cause: ClientError) -> Self {
        let status = match &cause {
            ClientError::Web(e) => e.status_code,
            _ => 0,
        };
        Self {
            cause: Box::new(cause),
            status,
            retry_after: None,
            reason: String::new(),
            log_reason: String::new(),
        }
    }
}
impl Failure {
    pub fn message(&self) -> String {
        if self.status < 400 {
            return "DICOMweb request failed.".into();
        }
        let mut message = format!("DICOMweb returned HTTP {}.", self.status);
        if matches!(self.status, 429 | 503) {
            message.push_str(" The node is busy.");
        }
        if !self.reason.is_empty() {
            message.push_str(" The node said: ");
            message.extend(self.reason.chars().take(300));
            if self.reason.chars().count() > 300 {
                message.push('…');
            }
        }
        message
    }
}
pub enum BatchState {
    Sent(StoreResult),
    Rejected(Failure),
    NotSent { busy_status: i64 },
}
impl std::fmt::Debug for BatchState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sent(reply) => f
                .debug_tuple("Sent")
                .field(&reply.response.status_code)
                .finish(),
            Self::Rejected(error) => f.debug_tuple("Rejected").field(error).finish(),
            Self::NotSent { busy_status } => f.debug_tuple("NotSent").field(busy_status).finish(),
        }
    }
}
#[derive(Debug)]
pub struct Batch {
    pub range: std::ops::Range<usize>,
    pub state: BatchState,
}
impl Batch {
    pub fn message(&self) -> String {
        match &self.state {
            BatchState::Sent(result)
                if result.failed.as_ref().is_some_and(|rows| !rows.is_empty()) =>
            {
                "Some instances were not stored.".into()
            }
            BatchState::Sent(_) => "Stored.".into(),
            BatchState::Rejected(f) => f.message(),
            BatchState::NotSent { busy_status } => {
                format!("Not sent. The node is busy (HTTP {busy_status}).")
            }
        }
    }
}
impl Client {
    pub fn interactive(&self, mode: Mode) -> Session {
        let mut client = self.clone();
        client.options.retry = if mode == Mode::Fixed {
            Some(RetryPolicy {
                max_attempts: 3,
                max_backoff: Nanos(60_000_000_000),
                retry_status_codes: Some(vec![429, 503]),
                ..RetryPolicy::default()
            })
        } else {
            None
        };
        Session { client, mode }
    }
}
impl Session {
    fn refused(&self, reply: &Response) -> Failure {
        let mut failure = Failure::from(status_error(reply));
        let raw = reply.header.get("Retry-After").trim();
        if !raw.is_empty() && raw.len() <= 64 && retry_after(&reply.header).is_some() {
            failure.retry_after = Some(raw.to_owned());
        }
        let code = reply.header.get("X-DICOMweb-Error-Code").trim();
        let warning = reply.header.get("Warning").trim();
        let mut summary = Vec::new();
        let mut visible = Vec::new();
        if !code.is_empty() {
            if code.len() <= 64
                && code
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
                && code.as_bytes()[0].is_ascii_digit()
            {
                summary.push(format!("error code {code}"));
            } else {
                summary.push(format!("error code of {} characters", code.chars().count()));
            }
            visible.push(format!("error code {code}"));
        }
        if !warning.is_empty() {
            summary.push(warning_summary(warning));
            visible.push(format!("Warning: {warning}"));
        }
        if !reply.body.is_empty()
            && reply
                .header
                .get("Content-Type")
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("text/plain")
        {
            let body = String::from_utf8_lossy(&reply.body[..reply.body.len().min(8192)]);
            visible.push(body.into_owned());
        }
        failure.log_reason = summary.join("; ");
        if self.client.options.bearer_token_source.is_some()
            || self.client.options.api_key.is_some()
            || !self.client.options.basic_username.is_empty()
        {
            failure.log_reason.clear();
            return failure;
        }
        let token = &self.client.options.bearer_token;
        let origin = urlrules::parse(&self.client.endpoint.base_url).ok();
        let clean = |text: &str| {
            let mut result = Vec::new();
            for line in text.lines() {
                let line = line.trim();
                if let Some((key, _)) = line.split_once(':')
                    && [
                        "Authorization",
                        "Proxy-Authorization",
                        "Cookie",
                        "Set-Cookie",
                    ]
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(key.trim()))
                {
                    result.push(format!("{}: [redacted]", key.trim()));
                } else {
                    result.push(line.to_owned());
                }
            }
            let mut out = result
                .join(" ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !token.is_empty() {
                out = out.replace(token, "[redacted]");
            }
            if let Some(url) = &origin
                && !url.hostname().is_empty()
            {
                out = out
                    .replace(&url.host, "[redacted]")
                    .replace(url.hostname(), "[redacted]");
            }
            out.retain(|c| !c.is_control());
            out
        };
        if let Some(body) =
            visible.get(usize::from(!code.is_empty()) + usize::from(!warning.is_empty()))
        {
            let length = clean(body).chars().take(4096).count();
            if length > 0 {
                summary.push(format!(
                    "a body of {length} character{}",
                    if length == 1 { "" } else { "s" }
                ));
            }
        }
        failure.log_reason = clean(&summary.join("; "));
        failure.reason = visible
            .iter()
            .map(|s| clean(s))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("; ");
        let mut cut = failure.reason.len().min(4096);
        while !failure.reason.is_char_boundary(cut) {
            cut -= 1;
        }
        failure.reason.truncate(cut);
        failure
    }
    pub fn studies(&self, ctx: &Ctx, params: &Values) -> Result<SearchPage, Failure> {
        let c = &self.client;
        c.validate_metadata_response_options()?;
        let url = c
            .endpoint
            .study_search_url(params)
            .map_err(ClientError::Web)?;
        let url = self.resolve(url, &c.endpoint.qido_path, "studies")?;
        let (resp, _) = c.do_get_accepts(ctx, &url, &[c.metadata_accept_header()])?;
        if !(200..300).contains(&resp.status_code) {
            return Err(self.refused(&resp));
        }
        let datasets = if resp.status_code == 204 {
            Vec::new()
        } else {
            c.datasets_from_metadata_response(ctx, &resp, false)
                .map_err(|e| decode_error(&resp, e))?
                .unwrap_or_default()
        };
        let warnings = resp.header.values("Warning").to_vec();
        Ok(SearchPage {
            datasets,
            offset: 0,
            more_results: search_warns_more_results(&warnings),
            warnings,
        })
    }
    pub fn retrieve(
        &self,
        ctx: &Ctx,
        study: &str,
        options: &RetrieveOptions,
        handle: &mut dyn FnMut(PartStream<'_>) -> Result<(), ClientError>,
    ) -> Result<(), Failure> {
        let c = &self.client;
        if !crate::object::is_valid_uid(study.as_bytes()) {
            return Err(request_failure("invalid study UID").into());
        }
        let url = c.endpoint.study_url(study).map_err(ClientError::Web)?;
        let url = self.resolve(url, &c.endpoint.wado_path, &format!("studies/{study}"))?;
        c.limits()?;
        let mut http = c.do_accept_get(ctx, &url, &retrieve_object_accepts(options))?;
        if !(200..300).contains(&http.status_code) {
            let (resp, _) = c.buffer_response(&url, http);
            return Err(self.refused(&resp));
        }
        let resp = response_from_http(&url.string(), &http);
        let mut policy = DICOM_OBJECT_POLICY;
        policy.require_multipart = true;
        c.stream_object_parts(&resp, &mut http.body, &policy, handle)?;
        if http.status_code == 206 {
            return Err(self.refused(&resp));
        }
        Ok(())
    }
    pub fn send(
        &self,
        ctx: &Ctx,
        files: &mut [StoreInstance],
        limits: StoreBatchLimits,
    ) -> Result<Vec<Batch>, Failure> {
        let ends = plan_store_batches(files, limits);
        let url = self
            .client
            .endpoint
            .store_studies_url()
            .map_err(ClientError::Web)?;
        let url = self.resolve(url, &self.client.endpoint.stow_path, "studies")?;
        let mut batches = Vec::new();
        let mut blocked = None;
        let mut start = 0;
        let settings = RetrySettings::from(self.client.options.retry.as_ref())
            .map_err(|e| request_failure(&e))?;
        for end in ends {
            let range = start..end;
            start = end;
            if let Some(busy_status) = blocked {
                batches.push(Batch {
                    range,
                    state: BatchState::NotSent { busy_status },
                });
                continue;
            }
            let payload = &mut files[range.clone()];
            let replayable = payload.iter().all(|item| {
                item.open.is_some() || (item.reader.is_none() && !item.data.is_empty())
            });
            let mut attempt = 1;
            let state = loop {
                if let Some(reason) = sleep_context(ctx, 0) {
                    return Err(context_request_error("", &reason).into());
                }
                let (result, error) = self.client.store_instances_at(ctx, &url, payload);
                let Some(error) = error else {
                    break BatchState::Sent(result);
                };
                let status = result.response.status_code;
                let busy = matches!(status, 429 | 503)
                    && matches!(&error,ClientError::Web(e) if e.kind==ErrorKind::HttpStatus);
                let delay = retry_after(&result.response.header)
                    .unwrap_or(0)
                    .max(settings.backoff(attempt));
                if busy
                    && replayable
                    && self.mode == Mode::Fixed
                    && attempt < settings.attempts
                    && delay <= settings.max
                    && result.stored.is_none()
                    && result.failed.is_none()
                {
                    if let Some(err) = sleep_context(ctx, delay) {
                        return Err(transport_error_text("", err).into());
                    }
                    attempt += 1;
                    continue;
                }
                if busy {
                    blocked = Some(status);
                }
                let failure = if matches!(&error,ClientError::Web(e) if matches!(e.kind,ErrorKind::HttpStatus|ErrorKind::AuthStatus))
                {
                    self.refused(&result.response)
                } else {
                    Failure::from(error)
                };
                break BatchState::Rejected(failure);
            };
            batches.push(Batch { range, state });
        }
        Ok(batches)
    }
}
pub fn relative_path(input: &str) -> Result<String, ClientError> {
    let input = input.trim();
    let invalid = || request_failure("invalid DICOMweb service path");
    if input.starts_with("//") {
        return Err(invalid());
    }
    let path = input.trim_matches('/');
    if path.is_empty() {
        return Ok(String::new());
    }
    let safe = |b: u8| b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@".contains(&b);
    for component in path.split('/') {
        if component.is_empty() || !component.bytes().all(|b| safe(b) || b == b'%') {
            return Err(invalid());
        }
        let mut url = urlrules::parse("https://example.invalid").map_err(|_| invalid())?;
        url.set_path(component).map_err(|_| invalid())?;
        if matches!(url.path.as_str(), "." | "..") || !url.path.bytes().all(safe) {
            return Err(invalid());
        }
    }
    Ok(path.to_owned())
}
pub fn warning_summary(value: &str) -> String {
    let prefix = if value.starts_with("299 ") {
        if value.to_ascii_lowercase().contains("fuzzymatching") {
            "Warning 299 (fuzzy matching not supported)"
        } else if search_warns_more_results(&[value.into()]) {
            "Warning 299 (more results than the node returned)"
        } else {
            "Warning 299"
        }
    } else {
        "Warning"
    };
    format!("{prefix}, {} characters", value.chars().count())
}
impl Session {
    fn resolve(&self, mut url: Url, service: &str, resource: &str) -> Result<Url, ClientError> {
        let path = relative_path(service)?;
        let base = self.client.endpoint.service_base()?;
        let joined = super::super::endpoint::join_url_path(&base.escaped_path(), &path, resource);
        url.set_path(&joined)
            .map_err(|_| request_failure("invalid DICOMweb service path"))?;
        Ok(url)
    }
    pub fn all_studies(
        &self,
        ctx: &Ctx,
        params: &Values,
        limit: usize,
    ) -> Result<(Vec<Dataset>, Vec<String>), Failure> {
        let mut params = params.clone();
        let mut result = Vec::new();
        let mut warnings = std::collections::BTreeSet::new();
        let mut ids = std::collections::BTreeSet::new();
        while result.len() < limit {
            let step = 100.min(limit - result.len());
            params.set("limit", &step.to_string());
            params.set("offset", &result.len().to_string());
            let page = self.studies(ctx, &params)?;
            for warning in &page.warnings {
                warnings.insert(warning_summary(warning));
            }
            let count = page.datasets.len();
            if count == 0 {
                break;
            }
            for dataset in page.datasets {
                let uid = element_string(&dataset, "0020000D");
                if !crate::object::is_valid_uid(uid.as_bytes()) || !ids.insert(uid) {
                    return Err(ClientError::SearchPagination.into());
                }
                result.push(dataset);
                if result.len() == limit {
                    break;
                }
            }
            if count < step && !page.more_results {
                break;
            }
        }
        Ok((result, warnings.into_iter().collect()))
    }
}
pub struct SendReport {
    pub summary: String,
    pub status: String,
    shown: Vec<String>,
    logged: Vec<String>,
}
impl SendReport {
    pub fn from_batches(files: &[StoreInstance], batches: &[Batch]) -> Self {
        let mut shown = Vec::new();
        let mut logged = Vec::new();
        let mut first = None;
        let mut stored = 0;
        for batch in batches {
            for i in batch.range.clone() {
                let Some(file) = files.get(i) else { continue };
                let uid = &file.sop_instance_uid;
                let name = std::path::Path::new(&file.path)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy();
                let (display, key) = if crate::object::is_valid_uid(uid.as_bytes()) {
                    (uid.clone(), uid.clone())
                } else {
                    (
                        name.to_string(),
                        format!(
                            "file {} <name of {} characters>",
                            i + 1,
                            name.chars().count()
                        ),
                    )
                };
                let (message, log) = match &batch.state {
                    BatchState::NotSent { .. } => (batch.message(), "Not sent.".into()),
                    BatchState::Rejected(f) if f.status != 0 => {
                        (f.message(), format!("HTTP {}.", f.status))
                    }
                    BatchState::Rejected(_) => (
                        "Could not send the DICOM file.".into(),
                        "Could not send the DICOM file.".into(),
                    ),
                    BatchState::Sent(out) => {
                        let issue = out
                            .failed
                            .iter()
                            .flatten()
                            .find(|s| s.sop_instance_uid == *uid)
                            .map(|s| format!("Failure reason 0x{:04X}", s.failure_reason))
                            .or_else(|| {
                                out.stored
                                    .iter()
                                    .flatten()
                                    .find(|s| s.sop_instance_uid == *uid && s.warning_reason != 0)
                                    .map(|s| format!("Warning 0x{:04X}", s.warning_reason))
                            });
                        if let Some(reason) = issue {
                            (reason.clone(), reason)
                        } else if out
                            .stored
                            .iter()
                            .flatten()
                            .any(|s| s.sop_instance_uid == *uid)
                        {
                            stored += 1;
                            continue;
                        } else {
                            (
                                "No storage acknowledgement.".into(),
                                "No storage acknowledgement.".into(),
                            )
                        }
                    }
                };
                first.get_or_insert_with(|| message.clone());
                shown.push(format!("{display}: {message}"));
                logged.push(format!("{key}: {log}"));
            }
        }
        let summary = format!("{stored} of {} stored.", files.len());
        let status = first
            .map(|why| format!("{summary} {why}"))
            .unwrap_or_else(|| summary.clone());
        Self {
            summary,
            status,
            shown,
            logged,
        }
    }
    fn details(&self, list: &[String], limit: usize) -> String {
        let mut out = self.summary.clone();
        for line in list.iter().take(limit) {
            out.push_str("\n  ");
            out.push_str(line);
        }
        if list.len() > limit {
            out.push_str(&format!("\n  … and {} more", list.len() - limit));
        }
        out
    }
    pub fn alert(&self, limit: usize) -> String {
        self.details(&self.shown, limit)
    }
    pub fn log(&self, limit: usize) -> String {
        self.details(&self.logged, limit)
    }
}
