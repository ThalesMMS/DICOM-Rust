use super::*;
use crate::net::ul::{
    self, AcceptOptions, AdmissionHandler, Association, AssociationServer,
    AssociationServerMetrics, AssociationServerOptions, Nanos, RejectionCallback, SaturationPolicy,
};
use std::net::SocketAddr;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
const VERIFICATION_SOP_CLASS_UID: &str = "1.2.840.10008.1.1";
const IMPLICIT_VR_LITTLE_ENDIAN: &str = "1.2.840.10008.1.2";
const EXPLICIT_VR_LITTLE_ENDIAN: &str = "1.2.840.10008.1.2.1";
pub type BackendFactory = Arc<dyn Fn(&Association) -> Arc<dyn Backend> + Send + Sync>;
#[derive(Clone, Default)]
pub struct PrintListenerOptions {
    pub address: String,
    #[cfg(feature = "tls")]
    pub tls_config: Option<ul::TlsServerConfig>,
    pub ae_title: String,
    pub require_matching_called_ae: bool,
    pub admission: Option<AdmissionHandler>,
    pub on_rejection: Option<RejectionCallback>,
    pub service: ServiceOptions,
    pub max_associations: i64,
    pub idle_timeout: Nanos,
    pub context: Option<Ctx>,
}
struct Done {
    result: Mutex<Option<ul::Result<()>>>,
    signal: Condvar,
}
pub struct PrintListener {
    server: Arc<AssociationServer>,
    listener: Arc<ul::Listener>,
    done: Arc<Done>,
    address: Option<SocketAddr>,
    ae_title: String,
}
impl PrintListener {
    pub fn start(options: PrintListenerOptions, backends: BackendFactory) -> Result<PrintListener> {
        let probe = Service::new(Some(Arc::new(CapabilityProbe)), options.service.clone())?;
        let mut abstract_syntaxes = probe.supported_abstract_syntaxes();
        abstract_syntaxes.push(VERIFICATION_SOP_CLASS_UID.to_string());
        let listener = ul::listen(ul::ListenOptions {
            address: options.address.clone(),
            context: options.context.clone(),
            ..Default::default()
        })
        .map(Arc::new)
        .map_err(|e| Error::Dimse(e.into()))?;
        let service_options = options.service.clone();
        let handler: ul::AssociationHandler = Arc::new(move |ctx: &Ctx, assoc: &Association| {
            let service = Service::new(Some(backends(assoc)), service_options.clone())
                .map_err(|e| ul::Error::other(e.to_string()))?;
            let binding = service.bind(Some(assoc));
            let result =
                dimse::serve_association(Some(ctx), assoc, &binding.association_scp_options());
            binding.close();
            result.map_err(|e| e.to_ul())
        });
        let accept = AcceptOptions {
            ae_title: options.ae_title.clone(),
            supported_abstract_syntaxes: abstract_syntaxes,
            supported_transfer_syntaxes: vec![
                EXPLICIT_VR_LITTLE_ENDIAN.to_string(),
                IMPLICIT_VR_LITTLE_ENDIAN.to_string(),
            ],
            require_matching_called_ae: options.require_matching_called_ae,
            #[cfg(feature = "tls")]
            tls_config: options.tls_config.clone(),
            admission: options.admission.clone(),
            on_association_rejection: options.on_rejection.clone(),
            idle_timeout: options.idle_timeout,
            context: options.context.clone(),
            ..Default::default()
        };
        let server = match AssociationServer::new(
            listener.clone(),
            AssociationServerOptions {
                accept,
                max_concurrent_associations: options.max_associations,
                saturation_policy: SaturationPolicy::Reject,
                handler: Some(handler),
                on_accept_error: None,
            },
        ) {
            Ok(server) => Arc::new(server),
            Err(e) => {
                listener.close();
                return Err(Error::Dimse(e.into()));
            }
        };
        let done = Arc::new(Done {
            result: Mutex::new(None),
            signal: Condvar::new(),
        });
        let (serving, finished, ctx) = (server.clone(), done.clone(), options.context.clone());
        std::thread::spawn(move || {
            let result = serving.serve(ctx.as_ref());
            *finished.result.lock().unwrap() = Some(result);
            finished.signal.notify_all();
        });
        Ok(PrintListener {
            address: listener.local_addr(),
            server,
            listener,
            done,
            ae_title: options.ae_title,
        })
    }
    pub fn local_addr(&self) -> Option<SocketAddr> {
        self.address
    }
    pub fn ae_title(&self) -> &str {
        &self.ae_title
    }
    pub fn running(&self) -> bool {
        self.done.result.lock().unwrap().is_none()
    }
    pub fn metrics(&self) -> AssociationServerMetrics {
        self.server.snapshot()
    }
    pub fn stop(&self, grace: Duration) {
        let ctx = Ctx::background().with_timeout(grace);
        let _ = self.server.shutdown(Some(&ctx));
        self.listener.close();
        let mut result = self.done.result.lock().unwrap();
        let deadline = std::time::Instant::now() + grace + Duration::from_secs(2);
        while result.is_none() {
            let now = std::time::Instant::now();
            if now >= deadline {
                break;
            }
            result = self
                .done
                .signal
                .wait_timeout(result, deadline - now)
                .unwrap()
                .0;
        }
    }
}
struct CapabilityProbe;
impl Backend for CapabilityProbe {
    fn native_capabilities(&self) -> Option<(bool, bool)> {
        Some((true, true))
    }
    fn honors_physical_image_box_plans(&self) -> Option<bool> {
        Some(true)
    }
    fn print(&self, _: &Ctx, _: &Job) -> Result<()> {
        Err(Kind::NativeUnsupported.into())
    }
    fn printer_status(&self, _: &Ctx) -> Result<PrinterStatus> {
        Err(Kind::NativeUnsupported.into())
    }
}
