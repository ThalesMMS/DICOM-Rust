use super::client::{
    LimitedBody, RegistryError, has_registry_error, registry_status, text_child, transport_error,
};
use super::manifest::DICOM_MEDIA_TYPE;
use super::metadata::Code;
use super::wire::{
    self, MAX_SOAP_BYTES, NS_RIM, NS_RS, NS_XDS, NS_XOP, Node, element, envelope, marshal,
    new_message_id, parse_xml, read_mtom, response_body,
};
use super::{Client, Error, Operation, PatientId, ctx_err, trim_unicode_space};
use crate::net::dicomweb::http::{HttpRequest, RedirectCheck, send};
use crate::net::dicomweb::mimeheader::parse_media_type;
use crate::net::dicomweb::multipart::{ByteRead, SliceReader};
use crate::net::dicomweb::urlrules;
use crate::net::ul::Ctx;
use crate::object::is_valid_uid;
use crate::sr::KEY_OBJECT_SELECTION_DOCUMENT_STORAGE;
use std::io::Read;
pub const STATUS_SUCCESS: &str = wire::STATUS_SUCCESS;
pub const STATUS_PARTIAL: &str = wire::STATUS_PARTIAL;
pub const STATUS_FAILURE: &str = wire::STATUS_FAILURE;
pub const APPROVED: &str = "urn:oasis:names:tc:ebxml-regrep:StatusType:Approved";
pub const FIND_DOCUMENTS: &str = "urn:uuid:14d4debf-8f97-4251-9a74-a90016b0af0d";
const NS_QUERY: &str = "urn:oasis:names:tc:ebxml-regrep:xsd:query:3.0";
const ACTION_QUERY: &str = "urn:ihe:iti:2007:RegistryStoredQuery";
const ACTION_QUERY_RESPONSE: &str = "urn:ihe:iti:2007:RegistryStoredQueryResponse";
const ACTION_RETRIEVE_DOCUMENT: &str = "urn:ihe:iti:2007:RetrieveDocumentSet";
const ACTION_RETRIEVE_DOCUMENT_RESPONSE: &str = "urn:ihe:iti:2007:RetrieveDocumentSetResponse";
const ACTION_CROSS_QUERY: &str = "urn:ihe:iti:2007:CrossGatewayQuery";
const ACTION_CROSS_QUERY_RESPONSE: &str = "urn:ihe:iti:2007:CrossGatewayQueryResponse";
const ACTION_CROSS_RETRIEVE: &str = "urn:ihe:iti:2007:CrossGatewayRetrieve";
const ACTION_CROSS_RETRIEVE_RESPONSE: &str = "urn:ihe:iti:2007:CrossGatewayRetrieveResponse";
const SCHEME_PATIENT_ID: &str = "urn:uuid:58a6f841-87b3-4a3e-92fd-a8ffeff98427";
const SCHEME_UNIQUE_ID: &str = "urn:uuid:2e82c1f6-a085-4c72-9da3-8640a32e42ab";
const SCHEME_FORMAT_CODE: &str = "urn:uuid:a09d5840-386c-46f2-b5ad-9c3699a4309d";
const DCM_UID_SCHEME: &str = "1.2.840.10008.2.6.1";
const STUDY_REFERENCE_SUFFIX: &str = "^^^^urn:ihe:iti:xds:2016:studyInstanceUID";
const MAX_ENTRIES: usize = 4096;
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentEntry {
    pub entry_uuid: String,
    pub unique_id: String,
    pub repository_uid: String,
    pub home_community_id: String,
    pub patient: PatientId,
    pub source_patient: String,
    pub mime_type: String,
    pub status: String,
    pub format_code: Code,
    pub title: String,
    pub creation_time: String,
    pub study_uids: Vec<String>,
}
impl DocumentEntry {
    pub fn is_manifest(&self) -> bool {
        self.status == APPROVED
            && self.mime_type == DICOM_MEDIA_TYPE
            && self.format_code.value == KEY_OBJECT_SELECTION_DOCUMENT_STORAGE
            && self.format_code.scheme == DCM_UID_SCHEME
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QueryResult {
    pub status: String,
    pub entries: Vec<DocumentEntry>,
    pub errors: Vec<RegistryError>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentResult {
    pub status: String,
    pub data: Option<Vec<u8>>,
    pub errors: Vec<RegistryError>,
}
fn slot_node(name: &str, value: &str) -> Node {
    element(NS_RIM, "Slot", "", &[("name", name)]).with(vec![
        element(NS_RIM, "ValueList", "", &[]).with(vec![element(NS_RIM, "Value", value, &[])]),
    ])
}
pub fn manifest_query_xml(patient: &PatientId, home: &str) -> Vec<u8> {
    marshal(&query_body(patient, true, home))
}
fn query_body(patient: &PatientId, manifests_only: bool, home: &str) -> Node {
    let mut slots = vec![
        slot_node("$XDSDocumentEntryPatientId", &format!("'{}'", patient.cx())),
        slot_node("$XDSDocumentEntryStatus", &format!("('{APPROVED}')")),
    ];
    if manifests_only {
        slots.push(slot_node(
            "$XDSDocumentEntryFormatCode",
            &format!("('{KEY_OBJECT_SELECTION_DOCUMENT_STORAGE}^^{DCM_UID_SCHEME}')"),
        ));
    }
    element(NS_QUERY, "AdhocQueryRequest", "", &[]).with(vec![
        element(
            NS_QUERY,
            "ResponseOption",
            "",
            &[
                ("returnComposedObjects", "true"),
                ("returnType", "LeafClass"),
            ],
        ),
        if home.is_empty() {
            element(NS_RIM, "AdhocQuery", "", &[("id", FIND_DOCUMENTS)]).with(slots)
        } else {
            element(
                NS_RIM,
                "AdhocQuery",
                "",
                &[("id", FIND_DOCUMENTS), ("home", home)],
            )
            .with(slots)
        },
    ])
}
fn slot_values<'a>(node: &'a Node, name: &str) -> Vec<&'a str> {
    node.children_named(NS_RIM, "Slot")
        .filter(|s| s.attr("name") == name)
        .flat_map(|s| s.children_named(NS_RIM, "ValueList"))
        .flat_map(|l| l.children_named(NS_RIM, "Value"))
        .map(|v| trim_unicode_space(&v.text))
        .collect()
}
fn one_slot(node: &Node, name: &str) -> Result<String, Error> {
    match slot_values(node, name).as_slice() {
        [] => Ok(String::new()),
        [one] => Ok((*one).to_string()),
        _ => Err(Error::Protocol),
    }
}
fn external_id<'a>(node: &'a Node, scheme: &str) -> Result<&'a str, Error> {
    let mut found = node
        .children_named(NS_RIM, "ExternalIdentifier")
        .filter(|e| e.attr("identificationScheme") == scheme);
    match (found.next(), found.next()) {
        (Some(e), None) => Ok(e.attr("value")),
        _ => Err(Error::Protocol),
    }
}
fn entry_of(node: &Node) -> Result<DocumentEntry, Error> {
    let patient =
        PatientId::from_cx(external_id(node, SCHEME_PATIENT_ID)?).ok_or(Error::Identity)?;
    let unique_id = external_id(node, SCHEME_UNIQUE_ID)?.to_string();
    let repository_uid = one_slot(node, "repositoryUniqueId")?;
    if !is_valid_uid(unique_id.as_bytes()) || !is_valid_uid(repository_uid.as_bytes()) {
        return Err(Error::Protocol);
    }
    let mut format_code = Code::default();
    let mut formats = node
        .children_named(NS_RIM, "Classification")
        .filter(|c| c.attr("classificationScheme") == SCHEME_FORMAT_CODE);
    if let Some(format) = formats.next() {
        format_code = Code {
            value: format.attr("nodeRepresentation").to_string(),
            scheme: one_slot(format, "codingScheme")?,
            meaning: format
                .children_named(NS_RIM, "Name")
                .flat_map(|n| n.children_named(NS_RIM, "LocalizedString"))
                .map(|l| l.attr("value").to_string())
                .next()
                .unwrap_or_default(),
        };
    }
    if formats.next().is_some() {
        return Err(Error::Protocol);
    }
    let study_uids = slot_values(node, "urn:ihe:iti:xds:2013:referenceIdList")
        .into_iter()
        .filter_map(|v| v.strip_suffix(STUDY_REFERENCE_SUFFIX))
        .filter(|uid| is_valid_uid(uid.as_bytes()))
        .map(str::to_string)
        .collect();
    Ok(DocumentEntry {
        entry_uuid: node.attr("id").to_string(),
        unique_id,
        repository_uid,
        home_community_id: node.attr("home").to_string(),
        patient,
        source_patient: one_slot(node, "sourcePatientId")?,
        mime_type: node.attr("mimeType").to_string(),
        status: node.attr("status").to_string(),
        format_code,
        title: node
            .children_named(NS_RIM, "Name")
            .flat_map(|n| n.children_named(NS_RIM, "LocalizedString"))
            .map(|l| l.attr("value").to_string())
            .next()
            .unwrap_or_default(),
        creation_time: one_slot(node, "creationTime")?,
        study_uids,
    })
}
impl Client {
    fn exchange_plain(
        &self,
        ctx: &Ctx,
        url: &urlrules::Url,
        endpoint: &str,
        action: &str,
        response_action: &str,
        body: Node,
    ) -> Result<Node, Error> {
        let msg = new_message_id();
        let wire = wire::secured_soap(
            &envelope(action, endpoint, &msg, body),
            self.assertion(endpoint)?.as_deref(),
        )?;
        if wire.len() as i64 > MAX_SOAP_BYTES {
            return Err(Error::Limit);
        }
        let exchange_ctx = ctx.with_timeout(self.http.timeout);
        let mut reader = SliceReader::new(&wire);
        let request = HttpRequest {
            method: "POST",
            url,
            headers: vec![
                (
                    "Content-Type".into(),
                    format!("application/soap+xml; charset=UTF-8; action=\"{action}\""),
                ),
                (
                    "Accept".into(),
                    "application/soap+xml, multipart/related".into(),
                ),
            ],
            body: Some(&mut reader as &mut dyn ByteRead),
            https: (url.scheme == "https").then_some(&self.http.https),
            identity: self.http.identity.as_ref(),
        };
        let mut response =
            send(request, RedirectCheck::NoFollow, &exchange_ctx).map_err(transport_error)?;
        if response.status_code != 200 {
            return Err(Error::PeerStatus(response.status_code));
        }
        let content_type = response.header.get("Content-Type").to_string();
        let media = parse_media_type(&content_type).map_err(|_| Error::Protocol)?;
        let mut limited = LimitedBody {
            body: &mut response.body,
            n: MAX_SOAP_BYTES + 1,
        };
        let root = if media.media_type == "multipart/related" {
            let (root, parts) = read_mtom(&content_type, &mut limited, self.limits, 1)?;
            if !parts.is_empty() {
                return Err(Error::Protocol);
            }
            root
        } else if media.media_type == "application/soap+xml" {
            let mut data = Vec::new();
            limited
                .read_to_end(&mut data)
                .map_err(|e| Error::Other(e.to_string()))?;
            if data.len() as i64 > MAX_SOAP_BYTES {
                return Err(Error::Limit);
            }
            parse_xml(&data)?
        } else {
            return Err(Error::Protocol);
        };
        response_body(root, response_action, &msg)
    }
    pub fn find_documents(
        &self,
        ctx: &Ctx,
        patient: &PatientId,
        manifests_only: bool,
    ) -> Result<QueryResult, Error> {
        ctx_err(ctx)?;
        let Some(registry) = self.registry.as_ref() else {
            return Err(Error::Mapping);
        };
        self.stored_query(
            ctx,
            registry,
            &self.registry_text,
            (ACTION_QUERY, ACTION_QUERY_RESPONSE, Operation::Query),
            patient,
            manifests_only,
            "",
        )
    }
    pub fn cross_gateway_query(
        &self,
        ctx: &Ctx,
        home_community_id: &str,
        patient: &PatientId,
        manifests_only: bool,
    ) -> Result<QueryResult, Error> {
        ctx_err(ctx)?;
        let Some(gateway) = self.gateways.iter().find(|g| g.home == home_community_id) else {
            return Err(Error::Mapping);
        };
        let answer = self.stored_query(
            ctx,
            &gateway.query,
            &gateway.query_text,
            (
                ACTION_CROSS_QUERY,
                ACTION_CROSS_QUERY_RESPONSE,
                Operation::CrossGatewayQuery,
            ),
            patient,
            manifests_only,
            home_community_id,
        )?;
        if answer
            .entries
            .iter()
            .any(|e| e.home_community_id != home_community_id)
        {
            return Err(Error::Identity);
        }
        Ok(answer)
    }
    #[allow(clippy::too_many_arguments)]
    fn stored_query(
        &self,
        ctx: &Ctx,
        url: &urlrules::Url,
        endpoint: &str,
        (action, response_action, op): (&str, &str, Operation),
        patient: &PatientId,
        manifests_only: bool,
        home: &str,
    ) -> Result<QueryResult, Error> {
        if !patient.is_valid() {
            return Err(Error::Mapping);
        }
        self.authorized(ctx, op, &[])?;
        let root = self.exchange_plain(
            ctx,
            url,
            endpoint,
            action,
            response_action,
            query_body(patient, manifests_only, home),
        )?;
        if !root.name.is(NS_QUERY, "AdhocQueryResponse") {
            return Err(Error::Protocol);
        }
        let (status, errors) = registry_status(&root)?;
        let mut entries = Vec::new();
        for list in root.children_named(NS_RIM, "RegistryObjectList") {
            for node in &list.children {
                if !node.name.is(NS_RIM, "ExtrinsicObject") {
                    continue;
                }
                if entries.len() >= MAX_ENTRIES {
                    return Err(Error::Limit);
                }
                let entry = entry_of(node)?;
                if entry.patient != *patient {
                    return Err(Error::Identity);
                }
                entries.push(entry);
            }
        }
        if status == STATUS_FAILURE && !entries.is_empty() {
            return Err(Error::Protocol);
        }
        ctx_err(ctx)?;
        Ok(QueryResult {
            status,
            entries,
            errors,
        })
    }
    pub fn retrieve_document(
        &self,
        ctx: &Ctx,
        entry: &DocumentEntry,
    ) -> Result<DocumentResult, Error> {
        ctx_err(ctx)?;
        self.retrieve_from(
            ctx,
            &self.repository,
            &self.repository_text,
            (
                ACTION_RETRIEVE_DOCUMENT,
                ACTION_RETRIEVE_DOCUMENT_RESPONSE,
                Operation::RetrieveDocument,
            ),
            entry,
        )
    }
    pub fn cross_gateway_retrieve(
        &self,
        ctx: &Ctx,
        entry: &DocumentEntry,
    ) -> Result<DocumentResult, Error> {
        ctx_err(ctx)?;
        let Some(gateway) = self
            .gateways
            .iter()
            .find(|g| !entry.home_community_id.is_empty() && g.home == entry.home_community_id)
        else {
            return Err(Error::Mapping);
        };
        self.retrieve_from(
            ctx,
            &gateway.retrieve,
            &gateway.retrieve_text,
            (
                ACTION_CROSS_RETRIEVE,
                ACTION_CROSS_RETRIEVE_RESPONSE,
                Operation::CrossGatewayRetrieve,
            ),
            entry,
        )
    }
    fn retrieve_from(
        &self,
        ctx: &Ctx,
        url: &urlrules::Url,
        endpoint: &str,
        (action, response_action, op): (&str, &str, Operation),
        entry: &DocumentEntry,
    ) -> Result<DocumentResult, Error> {
        if !is_valid_uid(entry.unique_id.as_bytes())
            || !is_valid_uid(entry.repository_uid.as_bytes())
        {
            return Err(Error::Mapping);
        }
        self.authorized(ctx, op, &[])?;
        let mut request = vec![
            element(NS_XDS, "RepositoryUniqueId", &entry.repository_uid, &[]),
            element(NS_XDS, "DocumentUniqueId", &entry.unique_id, &[]),
        ];
        if !entry.home_community_id.is_empty() {
            request.insert(
                0,
                element(NS_XDS, "HomeCommunityId", &entry.home_community_id, &[]),
            );
        }
        let body = element(NS_XDS, "RetrieveDocumentSetRequest", "", &[]).with(vec![
            element(NS_XDS, "DocumentRequest", "", &[]).with(request),
        ]);
        let msg = new_message_id();
        let (root, mut parts) = self.exchange(
            ctx,
            url,
            endpoint,
            action,
            response_action,
            &msg,
            body,
            &[],
            2,
        )?;
        if !root.name.is(NS_XDS, "RetrieveDocumentSetResponse") {
            return Err(Error::Protocol);
        }
        let registry = root.one(NS_RS, "RegistryResponse")?;
        let (status, errors) = registry_status(registry)?;
        let mut responses = root.children_named(NS_XDS, "DocumentResponse");
        let (response, extra) = (responses.next(), responses.next());
        if extra.is_some() {
            return Err(Error::Protocol);
        }
        let Some(response) = response else {
            if status == STATUS_SUCCESS || !has_registry_error(&errors) || !parts.is_empty() {
                return Err(Error::Protocol);
            }
            return Ok(DocumentResult {
                status,
                data: None,
                errors,
            });
        };
        let home = response
            .children_named(NS_XDS, "HomeCommunityId")
            .next()
            .map(|h| trim_unicode_space(&h.text).to_string());
        if text_child(response, NS_XDS, "RepositoryUniqueId")? != entry.repository_uid
            || text_child(response, NS_XDS, "DocumentUniqueId")? != entry.unique_id
            || home.as_ref().is_some_and(|h| *h != entry.home_community_id)
            || (op == Operation::CrossGatewayRetrieve && home.is_none())
        {
            return Err(Error::Identity);
        }
        if text_child(response, NS_XDS, "mimeType")? != DICOM_MEDIA_TYPE {
            return Err(Error::Protocol);
        }
        let document = response.one(NS_XDS, "Document")?;
        let include = document.one(NS_XOP, "Include")?;
        let Some(cid) = include.attr("href").strip_prefix("cid:") else {
            return Err(Error::Protocol);
        };
        let Some(at) = parts.iter().position(|p| p.id == cid) else {
            return Err(Error::Protocol);
        };
        let part = parts.swap_remove(at);
        if part.media_type != DICOM_MEDIA_TYPE || !parts.is_empty() {
            return Err(Error::Protocol);
        }
        ctx_err(ctx)?;
        Ok(DocumentResult {
            status,
            data: Some(part.data),
            errors,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_cross_gateway_query_names_the_community() {
        let p = PatientId {
            id: "P1".into(),
            issuer_oid: "1.2.3".into(),
        };
        let local = String::from_utf8(marshal(&query_body(&p, true, ""))).unwrap();
        assert!(!local.contains("home="));
        let cross = String::from_utf8(marshal(&query_body(&p, true, "urn:oid:1.9"))).unwrap();
        assert!(cross.contains(r#"home="urn:oid:1.9""#), "{cross}");
        assert!(crate::net::xdsi::valid_home_community_id("urn:oid:1.9"));
        assert!(!crate::net::xdsi::valid_home_community_id("1.9"));
        assert!(!crate::net::xdsi::valid_home_community_id("urn:oid:"));
        assert!(!crate::net::xdsi::valid_home_community_id("urn:oid:1..9"));
    }
    #[test]
    fn cx_round_trip_and_refusals() {
        let p = PatientId {
            id: "P1".into(),
            issuer_oid: "1.2.3".into(),
        };
        assert_eq!(PatientId::from_cx(&p.cx()), Some(p));
        assert_eq!(PatientId::from_cx("P1^^^HOSP"), None);
        assert_eq!(PatientId::from_cx("P1^^^&notanoid&ISO"), None);
    }
    #[test]
    fn an_entry_is_read_from_its_registry_form() {
        let entry = element(
            NS_RIM,
            "ExtrinsicObject",
            "",
            &[
                ("id", "urn:uuid:1"),
                ("mimeType", DICOM_MEDIA_TYPE),
                ("status", APPROVED),
                ("home", "urn:oid:1.9"),
            ],
        )
        .with(vec![
            slot_node("repositoryUniqueId", "1.2.7"),
            slot_node("creationTime", "20260102101500"),
            slot_node(
                "urn:ihe:iti:xds:2013:referenceIdList",
                &format!("1.2.4{STUDY_REFERENCE_SUFFIX}"),
            ),
            element(
                NS_RIM,
                "Classification",
                "",
                &[
                    ("classificationScheme", SCHEME_FORMAT_CODE),
                    ("nodeRepresentation", KEY_OBJECT_SELECTION_DOCUMENT_STORAGE),
                ],
            )
            .with(vec![slot_node("codingScheme", DCM_UID_SCHEME)]),
            element(
                NS_RIM,
                "ExternalIdentifier",
                "",
                &[
                    ("identificationScheme", SCHEME_PATIENT_ID),
                    ("value", "P1^^^&1.2.3&ISO"),
                ],
            ),
            element(
                NS_RIM,
                "ExternalIdentifier",
                "",
                &[
                    ("identificationScheme", SCHEME_UNIQUE_ID),
                    ("value", "1.2.5"),
                ],
            ),
        ]);
        let e = entry_of(&entry).unwrap();
        assert!(e.is_manifest());
        assert_eq!(e.patient.issuer_oid, "1.2.3");
        assert_eq!(e.study_uids, ["1.2.4"]);
        assert_eq!(e.home_community_id, "urn:oid:1.9");
        let body = String::from_utf8(marshal(&query_body(&e.patient, true, ""))).unwrap();
        assert!(body.contains("P1^^^&amp;1.2.3&amp;ISO"), "{body}");
        assert!(body.contains(FIND_DOCUMENTS));
    }
}
