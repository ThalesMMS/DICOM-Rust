use super::support::*;
use dicom_rust::dsig::{
    self, CertPool, Kind, MacAlgorithm, Signature, TimestampInfo, TimestampOptions,
    TimestampTrustOptions, X509Certificate,
};
use dicom_rust::object::{self, File};
use dicom_rust::textfmt::quote;
use sha2::{Digest, Sha256};
fn read(data: &[u8]) -> Result<File, String> {
    object::read_file(data).map_err(|(_, e)| format!("read: {e}"))
}
fn text(err: &dsig::Error) -> String {
    quote(&err.to_string())
}
fn names(err: &dsig::Error, kinds: &[(Kind, &str)]) -> String {
    let names: Vec<&str> = kinds
        .iter()
        .filter(|(kind, _)| err.is(*kind))
        .map(|(_, name)| *name)
        .collect();
    format!("[{}]", names.join(" "))
}
fn time(info: &TimestampInfo) -> String {
    let fraction = format!("{:09}", info.time.timestamp_subsec_nanos());
    let fraction = fraction.trim_end_matches('0');
    let dot = if fraction.is_empty() { "" } else { "." };
    format!("{}{dot}{fraction}Z", info.time.format("%Y-%m-%dT%H:%M:%S"))
}
fn details(info: &TimestampInfo) -> String {
    let hash = match info.hash_algorithm {
        MacAlgorithm::Sha1 => "SHA1",
        MacAlgorithm::Sha256 => "SHA256",
        MacAlgorithm::Sha384 => "SHA384",
        MacAlgorithm::Sha512 => "SHA512",
        _ => "other",
    };
    let nonce = info
        .nonce
        .as_ref()
        .map_or_else(|| "none".to_string(), ToString::to_string);
    let raw = &info.certificate.raw;
    format!(
        "time={} accuracy={} policy={} serial={} nonce={nonce} hash={hash} cert={}:{} included={}",
        time(info),
        info.accuracy_nanos,
        info.policy,
        info.serial_number,
        raw.len(),
        hex::encode(&Sha256::digest(raw)[..8]),
        info.certificate_included,
    )
}
fn timestamp(
    data: Vec<u8>,
    path: String,
    uid: String,
    kind: String,
    token: Vec<u8>,
    certificates: Vec<u8>,
) -> Result<String, String> {
    let file = read(&data)?;
    let certificates =
        dsig::parse_certificates(&certificates).ok_or("unreadable authority certificates")?;
    let mut sig: Signature = dsig::signatures(file.dataset.elements())
        .into_iter()
        .find(|s| s.path == path && s.uid == uid)
        .ok_or("no such signature")?;
    sig.certified_timestamp_type = kind;
    sig.certified_timestamp = token;
    let result = dsig::verify_timestamp(
        &sig,
        &TimestampOptions {
            certificates: certificates.clone(),
        },
    );
    let trusted = dsig::verify_timestamp_trusted(
        &sig,
        &TimestampTrustOptions {
            certificates,
            ..Default::default()
        },
    );
    let (info, err) = match &result {
        Ok(info) => (Some(info), None),
        Err((info, err)) => (info.as_deref(), Some(err)),
    };
    let (trusted_info, trusted_err) = match &trusted {
        Ok(t) => (Some(t), None),
        Err((t, err)) => (t.as_deref(), Some(err)),
    };
    if trusted_info.map(|t| &t.info) != info
        || trusted_info.is_some_and(|t| t.trusted || !t.chains.is_empty())
        || trusted_err.map(ToString::to_string) != err.map(ToString::to_string)
    {
        return Err(format!("the two checks differ: {result:?} {trusted:?}"));
    }
    let outcome = err.map_or_else(
        || "ok".to_string(),
        |err| {
            let kinds = names(
                err,
                &[
                    (Kind::Unsupported, "unsupported"),
                    (Kind::NoTimestamp, "none"),
                    (Kind::TimestampInvalid, "invalid"),
                    (Kind::TimestampUntrusted, "untrusted"),
                ],
            );
            format!("{kinds} {}", text(err))
        },
    );
    let info = info.map_or_else(
        || "info=none".to_string(),
        |info| format!("info {} trusted=false chains=0", details(info)),
    );
    Ok(format!("  timestamp={outcome}\n  {info}\n"))
}
fn trusted_timestamp(
    data: Vec<u8>,
    roots: Option<Vec<Vec<u8>>>,
    at: String,
) -> Result<String, String> {
    let file = read(&data)?;
    let mut opts = TimestampTrustOptions {
        time: Some(chrono::DateTime::parse_from_rfc3339(&at).map_err(|e| e.to_string())?),
        ..Default::default()
    };
    if let Some(roots) = roots {
        let mut pool = CertPool::new();
        for der in &roots {
            pool.add(X509Certificate::parse(der).ok_or("unreadable authority")?);
        }
        opts.roots = Some(pool);
    }
    let mut out = String::new();
    for (i, sig) in dsig::signatures(file.dataset.elements()).iter().enumerate() {
        out.push_str(&format!("SIG {i} {} {}\n", sig.path, quote(&sig.uid)));
        let result = dsig::verify_timestamp_trusted(sig, &opts);
        let (stamp, outcome) = match &result {
            Ok(t) => (Some(t), "ok".to_string()),
            Err((t, err)) => {
                let kinds = names(
                    err,
                    &[
                        (Kind::Unsupported, "unsupported"),
                        (Kind::NoTimestamp, "no-timestamp"),
                        (Kind::TimestampInvalid, "timestamp-invalid"),
                        (Kind::TimestampUntrusted, "timestamp-untrusted"),
                        (Kind::X509UnknownAuthority, "x509-unknown-authority"),
                        (Kind::X509CertificateInvalid(1), "x509-invalid-1"),
                    ],
                );
                (t.as_deref(), format!("{kinds} {}", text(err)))
            }
        };
        out.push_str(&format!("  timestamp={outcome}\n"));
        let Some(stamp) = stamp else {
            out.push_str("    info=none\n");
            continue;
        };
        let authority = X509Certificate::parse(&stamp.info.certificate.raw)
            .map(|c| dsig::x509_names(&[c]).join(""))
            .ok_or("unreadable authority certificate")?;
        let chains = if stamp.trusted {
            let chains: Vec<String> = stamp
                .chains
                .iter()
                .map(|chain| format!("[{}]", dsig::x509_names(chain).join(" > ")))
                .collect();
            format!("[{}]", chains.join(" "))
        } else {
            "none".to_string()
        };
        out.push_str(&format!(
            "    info time={} tsa={authority} trusted={} chains={chains}\n",
            time(&stamp.info),
            stamp.trusted
        ));
    }
    Ok(out)
}
pub fn call(name: &str, args: &[serde_json::Value]) -> Result<serde_json::Value, String> {
    let out = match name {
        "timestamp" => timestamp(
            arg(args, 0)?,
            arg(args, 1)?,
            arg(args, 2)?,
            arg(args, 3)?,
            arg(args, 4)?,
            arg(args, 5)?,
        ),
        "trusted_timestamp" => trusted_timestamp(arg(args, 0)?, arg(args, 1)?, arg(args, 2)?),
        _ => Err(format!("no function `{name}`")),
    }?;
    Ok(serde_json::Value::from(out))
}
