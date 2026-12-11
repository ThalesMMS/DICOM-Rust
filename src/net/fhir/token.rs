use super::Error;
use crate::net::dicomweb::HttpsOptions;
use crate::net::dicomweb::http::{HttpRequest, round_trip};
use crate::net::dicomweb::mimeheader::parse_media_type;
use crate::net::dicomweb::multipart::{ByteRead, ReadErr, SliceReader};
use crate::net::dicomweb::oidc::b64_encode;
use crate::net::dicomweb::oidc::json::Fields;
use crate::net::dicomweb::urlrules::{self, Url, Values};
use crate::net::ul::Ctx;
use p384::ecdsa::signature::Signer;
use p384::ecdsa::{Signature, SigningKey};
use std::fmt;
use std::time::Duration;
const MAX_ANSWER_BYTES: usize = 1 << 20;
pub const CLIENT_ASSERTION_TYPE: &str = "urn:ietf:params:oauth:client-assertion-type:jwt-bearer";
pub const MAX_ASSERTION_SECONDS: i64 = 300;
#[derive(Clone, Debug, Default)]
pub struct TokenOptions {
    pub timeout: Duration,
    pub root_certificates_der: Option<Vec<Vec<u8>>>,
    pub allow_loopback_http: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SmartConfiguration {
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub revocation_endpoint: String,
    pub capabilities: Vec<String>,
    pub grant_types_supported: Vec<String>,
    pub code_challenge_methods_supported: Vec<String>,
    pub token_endpoint_auth_signing_alg_values_supported: Vec<String>,
}
#[derive(Clone, PartialEq, Eq, Default)]
pub struct TokenResponse {
    pub access_token: String,
    pub token_type: String,
    pub expires_in: i64,
    pub scope: String,
    pub patient: String,
    pub encounter: String,
    pub raw: Vec<u8>,
}
impl fmt::Debug for TokenResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenResponse")
            .field("token_type", &self.token_type)
            .field("expires_in", &self.expires_in)
            .field("scope", &self.scope)
            .field("patient", &self.patient)
            .field("encounter", &self.encounter)
            .finish_non_exhaustive()
    }
}
fn is_loopback_literal(host: &str) -> bool {
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(a)) => a.is_loopback(),
        Ok(std::net::IpAddr::V6(a)) => a.is_loopback(),
        Err(_) => false,
    }
}
fn endpoint(raw: &str, options: &TokenOptions) -> Result<Url, Error> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 8 << 10 || raw.bytes().any(|b| b <= b' ' || b == 127) {
        return Err(Error::Endpoint);
    }
    let u = urlrules::parse(raw).map_err(|_| Error::Endpoint)?;
    if u.hostname().is_empty() || u.user.is_some() || !u.fragment.is_empty() {
        return Err(Error::Endpoint);
    }
    match u.scheme.as_str() {
        "https" => Ok(u),
        "http" if options.allow_loopback_http && is_loopback_literal(u.hostname()) => Ok(u),
        _ => Err(Error::Endpoint),
    }
}
fn https(options: &TokenOptions) -> HttpsOptions {
    HttpsOptions {
        root_certificates_der: options.root_certificates_der.clone().unwrap_or_default(),
        system_roots: options.root_certificates_der.is_none(),
        insecure_skip_verify: false,
    }
}
fn exchange(
    ctx: &Ctx,
    method: &str,
    url: &Url,
    body: Option<&[u8]>,
    options: &TokenOptions,
) -> Result<Vec<u8>, Error> {
    let timeout = if options.timeout.is_zero() {
        Duration::from_secs(30)
    } else {
        options.timeout
    };
    let ctx = ctx.with_timeout(timeout);
    if let Some(kind) = ctx.err() {
        return Err(Error::Context(kind));
    }
    let tls = https(options);
    let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
    if body.is_some() {
        headers.push((
            "Content-Type".into(),
            "application/x-www-form-urlencoded".into(),
        ));
    }
    let mut reader = body.map(SliceReader::new);
    let mut request = HttpRequest {
        method,
        url,
        headers,
        body: reader.as_mut().map(|r| r as &mut dyn ByteRead),
        https: (url.scheme == "https").then_some(&tls),
        identity: None,
    };
    let failed = |ctx: &Ctx| ctx.err().map_or(Error::Transport, Error::Context);
    let mut response = round_trip(&mut request, &ctx).map_err(|_| failed(&ctx))?;
    let status = response.status_code;
    if !(200..300).contains(&status) {
        return Err(Error::HttpStatus(status));
    }
    let json = parse_media_type(response.header.get("Content-Type"))
        .is_ok_and(|m| m.media_type == "application/json");
    if !json {
        return Err(Error::Response);
    }
    let mut data = Vec::new();
    let mut buf = vec![0u8; 16 << 10];
    while data.len() <= MAX_ANSWER_BYTES {
        let (n, err) = response.body.read(&mut buf);
        data.extend_from_slice(&buf[..n]);
        match err {
            None => {}
            Some(ReadErr::Eof) => break,
            Some(_) => return Err(failed(&ctx)),
        }
    }
    if data.len() > MAX_ANSWER_BYTES {
        return Err(Error::Limit);
    }
    Ok(data)
}
pub fn smart_configuration(
    ctx: &Ctx,
    fhir_base: &str,
    options: &TokenOptions,
) -> Result<SmartConfiguration, Error> {
    let base = fhir_base.trim().trim_end_matches('/');
    let url = endpoint(&format!("{base}/.well-known/smart-configuration"), options)?;
    if !url.raw_query.is_empty() {
        return Err(Error::Endpoint);
    }
    let data = exchange(ctx, "GET", &url, None, options)?;
    let names = [
        "authorization_endpoint",
        "token_endpoint",
        "revocation_endpoint",
        "capabilities",
        "grant_types_supported",
        "code_challenge_methods_supported",
        "token_endpoint_auth_signing_alg_values_supported",
    ];
    let f = Fields::new(&data, &names).ok_or(Error::Response)?;
    let list = |i| {
        f.strings(i)
            .ok_or(Error::Response)
            .map(Option::unwrap_or_default)
    };
    let config = SmartConfiguration {
        authorization_endpoint: f.string(0).ok_or(Error::Response)?,
        token_endpoint: f.string(1).ok_or(Error::Response)?,
        revocation_endpoint: f.string(2).ok_or(Error::Response)?,
        capabilities: list(3)?,
        grant_types_supported: list(4)?,
        code_challenge_methods_supported: list(5)?,
        token_endpoint_auth_signing_alg_values_supported: list(6)?,
    };
    endpoint(&config.token_endpoint, options)?;
    if !config.authorization_endpoint.is_empty() {
        endpoint(&config.authorization_endpoint, options)?;
    }
    Ok(config)
}
fn token_response(data: Vec<u8>) -> Result<TokenResponse, Error> {
    let names = [
        "access_token",
        "token_type",
        "expires_in",
        "scope",
        "patient",
        "encounter",
    ];
    let f = Fields::new(&data, &names).ok_or(Error::Response)?;
    let r = TokenResponse {
        access_token: f.string(0).ok_or(Error::Response)?,
        token_type: f.string(1).ok_or(Error::Response)?,
        expires_in: f.int(2).ok_or(Error::Response)?,
        scope: f.string(3).ok_or(Error::Response)?,
        patient: f.string(4).ok_or(Error::Response)?,
        encounter: f.string(5).ok_or(Error::Response)?,
        raw: Vec::new(),
    };
    if r.access_token.is_empty() || !r.token_type.eq_ignore_ascii_case("bearer") {
        return Err(Error::Response);
    }
    Ok(TokenResponse { raw: data, ..r })
}
pub fn request_authorization_code_token(
    ctx: &Ctx,
    token_endpoint: &str,
    client_id: &str,
    code: &str,
    redirect_uri: &str,
    code_verifier: &str,
    options: &TokenOptions,
) -> Result<TokenResponse, Error> {
    let url = endpoint(token_endpoint, options)?;
    if code.is_empty() || client_id.is_empty() || code_verifier.is_empty() {
        return Err(Error::Request);
    }
    let mut form = Values::new();
    form.set("grant_type", "authorization_code");
    form.set("code", code);
    form.set("redirect_uri", redirect_uri);
    form.set("client_id", client_id);
    form.set("code_verifier", code_verifier);
    token_response(exchange(
        ctx,
        "POST",
        &url,
        Some(form.encode().as_bytes()),
        options,
    )?)
}
pub fn request_client_credentials_token(
    ctx: &Ctx,
    token_endpoint: &str,
    scopes: &str,
    client_assertion: &str,
    options: &TokenOptions,
) -> Result<TokenResponse, Error> {
    let url = endpoint(token_endpoint, options)?;
    if scopes.trim().is_empty() || client_assertion.is_empty() {
        return Err(Error::Request);
    }
    let mut form = Values::new();
    form.set("grant_type", "client_credentials");
    form.set("scope", scopes.trim());
    form.set("client_assertion_type", CLIENT_ASSERTION_TYPE);
    form.set("client_assertion", client_assertion);
    token_response(exchange(
        ctx,
        "POST",
        &url,
        Some(form.encode().as_bytes()),
        options,
    )?)
}
#[derive(Clone)]
pub struct BackendKey(SigningKey);
impl fmt::Debug for BackendKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BackendKey(P-384)")
    }
}
fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
impl BackendKey {
    pub fn generate() -> Result<BackendKey, Error> {
        use rand_core::{OsRng, RngCore};
        for _ in 0..16 {
            let mut scalar = [0u8; 48];
            OsRng
                .try_fill_bytes(&mut scalar)
                .map_err(|_| Error::Options)?;
            if let Ok(key) = BackendKey::from_scalar(&scalar) {
                return Ok(key);
            }
        }
        Err(Error::Options)
    }
    pub fn from_scalar(scalar: &[u8]) -> Result<BackendKey, Error> {
        let secret = p384::SecretKey::from_slice(scalar).map_err(|_| Error::Options)?;
        Ok(BackendKey(SigningKey::from(&secret)))
    }
    pub fn scalar(&self) -> Vec<u8> {
        self.0.to_bytes().to_vec()
    }
    pub fn public_jwk(&self, kid: &str) -> String {
        let point = self.0.verifying_key().to_sec1_point(false);
        let bytes = point.as_bytes();
        let (x, y) = bytes
            .get(1..)
            .unwrap_or_default()
            .split_at(48.min(bytes.len().saturating_sub(1)));
        format!(
            "{{\"kty\":\"EC\",\"crv\":\"P-384\",\"alg\":\"ES384\",\"use\":\"sig\",\"key_ops\":[\"verify\"],\"kid\":{},\"x\":\"{}\",\"y\":\"{}\"}}",
            json_string(kid),
            b64_encode(x),
            b64_encode(y)
        )
    }
    pub fn client_assertion(
        &self,
        client_id: &str,
        audience: &str,
        kid: &str,
        jti: &str,
        now: i64,
        lifetime: i64,
    ) -> Result<String, Error> {
        if client_id.is_empty() || audience.is_empty() || jti.is_empty() {
            return Err(Error::Request);
        }
        let lifetime = lifetime.clamp(1, MAX_ASSERTION_SECONDS);
        let header = format!(
            "{{\"alg\":\"ES384\",\"typ\":\"JWT\",\"kid\":{}}}",
            json_string(kid)
        );
        let claims = format!(
            "{{\"iss\":{c},\"sub\":{c},\"aud\":{a},\"exp\":{e},\"jti\":{j}}}",
            c = json_string(client_id),
            a = json_string(audience),
            e = now.saturating_add(lifetime),
            j = json_string(jti)
        );
        let signing_input = format!(
            "{}.{}",
            b64_encode(header.as_bytes()),
            b64_encode(claims.as_bytes())
        );
        let signature: Signature = self.0.sign(signing_input.as_bytes());
        Ok(format!(
            "{signing_input}.{}",
            b64_encode(&signature.to_bytes())
        ))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use p384::ecdsa::VerifyingKey;
    use p384::ecdsa::signature::Verifier;
    fn b64_decode(s: &str) -> Vec<u8> {
        let mut std = s.replace('-', "+").replace('_', "/");
        while !std.len().is_multiple_of(4) {
            std.push('=');
        }
        crate::dicomjson::sizedparse::base64_decode(std.as_bytes(), true).unwrap()
    }
    #[test]
    fn a_client_assertion_is_an_es384_jwt_its_public_key_verifies() {
        let key = BackendKey::generate().unwrap();
        let again = BackendKey::from_scalar(&key.scalar()).unwrap();
        assert_eq!(again.scalar(), key.scalar());
        let jwt = key
            .client_assertion("viewer", "https://ehr.example/token", "k1", "j1", 1000, 900)
            .unwrap();
        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3);
        let header = String::from_utf8(b64_decode(parts[0])).unwrap();
        assert_eq!(header, r#"{"alg":"ES384","typ":"JWT","kid":"k1"}"#);
        let claims = String::from_utf8(b64_decode(parts[1])).unwrap();
        assert_eq!(
            claims,
            r#"{"iss":"viewer","sub":"viewer","aud":"https://ehr.example/token","exp":1300,"jti":"j1"}"#
        );
        let jwk = key.public_jwk("k1");
        let field = |name: &str| {
            let at = jwk.find(&format!("\"{name}\":\"")).unwrap() + name.len() + 4;
            b64_decode(&jwk[at..at + jwk[at..].find('"').unwrap()])
        };
        let mut point = vec![4u8];
        point.extend(field("x"));
        point.extend(field("y"));
        assert_eq!(point.len(), 97);
        let verifying = VerifyingKey::from_sec1_bytes(&point).unwrap();
        let signature = Signature::from_slice(&b64_decode(parts[2])).unwrap();
        let input = format!("{}.{}", parts[0], parts[1]);
        verifying.verify(input.as_bytes(), &signature).unwrap();
        assert!(jwk.contains(r#""crv":"P-384""#) && !jwk.contains("\"d\""));
    }
    #[test]
    fn endpoints_are_https_or_loopback() {
        let o = TokenOptions {
            allow_loopback_http: true,
            ..TokenOptions::default()
        };
        assert!(endpoint("https://ehr.example/token", &TokenOptions::default()).is_ok());
        assert!(endpoint("http://127.0.0.1:8080/token", &o).is_ok());
        assert!(endpoint("http://127.0.0.1:8080/token", &TokenOptions::default()).is_err());
        assert!(endpoint("http://ehr.example/token", &o).is_err());
        assert!(endpoint("https://user@ehr.example/token", &o).is_err());
        assert!(BackendKey::from_scalar(&[0u8; 48]).is_err());
    }
}
