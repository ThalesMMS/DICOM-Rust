use super::library_storage_sop_class_uids;
use crate::dictionary::uid::{self, StorageCategory};
use crate::net::{dimse, ul};
use crate::object::transfer;
use std::collections::HashSet;
fn common_image(class: &str) -> bool {
    uid::lookup_storage_sop_class(class).is_some_and(|s| {
        matches!(s.modality, "CT" | "MR" | "US" | "CR" | "DX" | "PT" | "NM")
            || matches!(
                s.keyword,
                "SecondaryCaptureImageStorage" | "XRayAngiographicImageStorage"
            )
    })
}
#[derive(Clone, Debug)]
pub struct StorageOffers {
    pub classes: Vec<String>,
    pub images: HashSet<String>,
}
impl StorageOffers {
    pub fn viewer() -> Self {
        let images: HashSet<String> = uid::storage_sop_classes()
            .iter()
            .filter(|s| s.category == StorageCategory::Image && !s.retired)
            .map(|s| s.uid.to_owned())
            .collect();
        let mut classes: Vec<_> = library_storage_sop_class_uids()
            .into_iter()
            .map(str::to_owned)
            .chain(images.iter().cloned())
            .collect();
        classes.sort_unstable();
        classes.dedup();
        Self { classes, images }
    }
    pub fn propose(
        &self,
        models: &[&str],
        syntaxes: &[String],
        study: &HashSet<String>,
    ) -> dimse::Result<dimse::CGetProposal> {
        let limit = ul::MAX_PRESENTATION_CONTEXTS;
        if models.len() > 2
            || models.len() + self.classes.len() > limit
            || models.iter().any(|&m| {
                !matches!(
                    m,
                    dimse::STUDY_ROOT_GET_SOP_CLASS_UID | dimse::PATIENT_ROOT_GET_SOP_CLASS_UID
                )
            })
            || models.len() == 2 && models[0] == models[1]
        {
            return Err(dimse::Error::new(
                "invalid C-GET models or too many primary contexts",
            ));
        }
        let (primary, roles) =
            dimse::build_study_root_c_get_presentation_contexts(&self.classes, syntaxes)?;
        let mut native = vec![];
        let mut compressed = vec![];
        for id in syntaxes {
            let syntax = transfer::lookup(id)
                .filter(|s| s.supported && !s.stored_only_rtv())
                .ok_or_else(|| dimse::Error::new("unsupported C-GET transfer syntax"))?;
            if syntax.encapsulated {
                compressed.push(id.clone());
            } else {
                native.push(id.clone());
            }
        }
        if native.is_empty() {
            return Err(dimse::Error::new("C-GET requires a native transfer syntax"));
        }
        let mut contexts = Vec::with_capacity(limit);
        let mut offer = |class: &str, syn: &[String]| {
            if contexts.len() < limit {
                contexts.push(ul::PresentationContext {
                    id: (contexts.len() * 2 + 1) as u8,
                    abstract_syntax_uid: class.to_owned(),
                    transfer_syntax_uids: syn.to_vec(),
                });
            }
        };
        for model in models {
            offer(model, &native);
        }
        for context in primary.into_iter().skip(1) {
            let class = context.abstract_syntax_uid;
            offer(
                &class,
                if self.images.contains(&class) {
                    &native
                } else {
                    &context.transfer_syntax_uids
                },
            );
        }
        if !compressed.is_empty() {
            let images = || self.classes.iter().filter(|s| self.images.contains(*s));
            for syntax in &compressed {
                for class in images().filter(|s| study.contains(*s)) {
                    offer(class, std::slice::from_ref(syntax));
                }
            }
            for common in [true, false] {
                for class in images().filter(|s| !study.contains(*s) && common_image(s) == common) {
                    offer(class, &compressed);
                }
            }
        }
        Ok((contexts, roles))
    }
}
