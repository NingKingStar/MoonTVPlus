//! A scoped, session-owned loopback relay for media that the instance
//! protects with the same Bearer the API uses. It accepts only URLs on the
//! current instance's origin, only while the current session lives, and
//! rewrites HLS manifests and key/map URIs back to itself. It streams
//! binary bodies and forwards Range; it does not decode, demux, remux or
//! transcode. This is a product path, not the Node test fixture.

use std::{
    collections::{BTreeMap, HashMap},
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::Arc,
    sync::{Mutex, OnceLock},
    thread,
    time::Duration,
};

use url::Url;
mod warm;
pub use warm::{claim, prepare};

use crate::model::{encode_query, same_origin};
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};

#[derive(Clone)]
struct RelayConfig {
    /// Scheme, host and port of the instance (no path).
    origin: String,
    token: String,
    signer: MediaSigner,
    headers: Arc<BTreeMap<String, String>>,
    /// Script headers are isolated by exact origin and by header set within
    /// this login. Even two episodes at the same host may use different keys.
    scripts: Arc<Mutex<HashMap<String, ScriptScope>>>,
    warm: Arc<Mutex<warm::Cache>>,
    rule: Option<Arc<crate::ad_rules::Rule>>,
}
#[derive(Clone)]
struct ScriptScope {
    rule: Option<Arc<crate::ad_rules::Rule>>,
    origin: String,
    headers: Arc<BTreeMap<String, String>>,
}

static PORT: OnceLock<Option<u16>> = OnceLock::new();
static CONFIG: Mutex<Option<RelayConfig>> = Mutex::new(None);

/// Starts the loopback relay once. It serves nothing until a session is
/// configured.
pub fn start() -> Option<u16> {
    let value = PORT.get_or_init(|| {
        let listener = TcpListener::bind("127.0.0.1:0").ok()?;
        let port = listener.local_addr().ok()?.port();
        thread::Builder::new()
            .name("moontv-session-relay".to_owned())
            .spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else { continue };
                    let _ = thread::Builder::new()
                        .name("moontv-session-relay-conn".to_owned())
                        .spawn(move || {
                            if let Err(error) = handle(stream) {
                                log::debug!("session relay connection ended: {error}");
                            }
                        });
                }
            })
            .ok()?;
        crate::logbook::event("relay_start", serde_json::json!({"port": port}));
        Some(port)
    });
    *value
}

fn port() -> Option<u16> {
    *PORT.get()?
}
pub(crate) fn is_signed_relay(u: &Url) -> bool {
    u.host_str() == Some("127.0.0.1")
        && u.port().is_some()
        && u.port() == port()
        && resource(u.as_str()).is_some()
}

/// Makes the relay serve media for this instance and token only. Called on
/// login; the previous capability dies with the old session.
fn origin_of(base: &str) -> Option<String> {
    let url = Url::parse(base).ok()?;
    let host = url.host_str()?;
    let mut origin = format!("{}://{}", url.scheme(), host);
    if let Some(port) = url.port() {
        origin.push_str(&format!(":{port}"));
    }
    Some(origin)
}

pub fn configure(base: &str, token: &str) {
    let Some(origin) = origin_of(base) else {
        return;
    };
    let mut bytes = [0u8; 24];
    // Windows fills this local buffer with cryptographic random bytes.
    if unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.is_err() {
        clear();
        return;
    }
    let signer = MediaSigner {
        key: ring::hmac::Key::new(ring::hmac::HMAC_SHA256, &bytes),
        expires: 0,
        scope: String::new(),
    };
    *CONFIG.lock().unwrap_or_else(|e| e.into_inner()) = Some(RelayConfig {
        origin: origin.clone(),
        token: token.to_owned(),
        signer,
        headers: Default::default(),
        scripts: Default::default(),
        warm: Default::default(),
        rule: None,
    });
    crate::logbook::event("relay_session", serde_json::json!({"origin": origin}));
}

/// Keeps the current capability (in-flight media keeps working) and swaps in
/// the refreshed Bearer for the same instance origin.
pub fn update_token(base: &str, token: &str) {
    let Some(origin) = origin_of(base) else {
        return;
    };
    let mut config = CONFIG.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(config) = config.as_mut().filter(|c| c.origin == origin) {
        config.token = token.to_string();
        crate::logbook::event("relay_token", serde_json::json!({"origin": origin}));
    }
}

/// Ends the session's relay; requests with the old capability are refused.
pub fn clear() {
    crate::quality::clear();
    *CONFIG.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// A relay URL for `upstream` when it is on the current instance's origin.
pub fn url(upstream: &str) -> Option<String> {
    let port = port()?;
    let config = CONFIG.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    let parsed = Url::parse(upstream).ok()?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    if !same_origin(upstream, &config.origin) {
        return None;
    }
    Some(config.signer.url(port, upstream))
}

pub fn script_url(upstream: &str, headers: &BTreeMap<String, String>) -> Option<String> {
    scoped_url(upstream, headers, None)
}
pub fn filter_url(
    upstream: &str,
    headers: &BTreeMap<String, String>,
    source: &str,
    code: String,
    version: u64,
) -> Option<String> {
    if code.len() > 256 * 1024 {
        return None;
    }
    scoped_url(
        upstream,
        headers,
        Some(Arc::new(crate::ad_rules::Rule {
            source: source.into(),
            code,
            version,
        })),
    )
}
fn scoped_url(
    upstream: &str,
    headers: &BTreeMap<String, String>,
    rule: Option<Arc<crate::ad_rules::Rule>>,
) -> Option<String> {
    if rule.is_none() && headers.is_empty() {
        return resource(upstream).map(|s| url(&s).unwrap_or(s));
    }
    let port = port()?;
    let mut c = CONFIG.lock().ok()?.clone()?;
    let parsed = Url::parse(upstream).ok()?;
    if !matches!(parsed.scheme(), "http" | "https")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return None;
    }
    let origin = parsed.origin().ascii_serialization();
    let mut filtered = BTreeMap::new();
    for (name, value) in headers {
        let n = name.to_ascii_lowercase();
        if n.len() > 128
            || value.len() > 8192
            || !n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            || value.bytes().any(|b| b < 32 || b == 127)
        {
            return None;
        }
        if matches!(
            n.as_str(),
            "user-agent"
                | "referer"
                | "origin"
                | "authorization"
                | "cookie"
                | "accept"
                | "accept-language"
        ) || n.starts_with("x-")
        {
            filtered.insert(n, value.clone());
        }
    }
    let encoded = serde_json::to_vec(&(
        &origin,
        &filtered,
        rule.as_ref().map(|r| (&r.source, r.version, &r.code)),
    ))
    .ok()?;
    let digest = ring::hmac::sign(&c.signer.key, &encoded);
    let scope: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    let mut entries = c.scripts.lock().ok()?;
    if entries.len() >= 4096 && !entries.contains_key(&scope) {
        return None;
    }
    entries.entry(scope.clone()).or_insert_with(|| ScriptScope {
        rule,
        origin,
        headers: Arc::new(filtered),
    });
    c.signer.scope = scope;
    Some(c.signer.url(port, upstream))
}
fn select_scope(config: &mut RelayConfig, url: &Url) -> Option<()> {
    let scope = url
        .query_pairs()
        .find(|(n, _)| n == "s")
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default();
    if scope.is_empty() {
        return Some(());
    }
    let script = config.scripts.lock().ok()?.get(&scope)?.clone();
    if !same_origin(&script.origin, &config.origin) {
        config.token.clear();
    }
    config.rule = script.rule;
    config.origin = script.origin;
    config.headers = script.headers;
    config.signer.scope = scope;
    Some(())
}

#[derive(Clone)]
struct MediaSigner {
    key: ring::hmac::Key,
    expires: u64,
    scope: String,
}
impl MediaSigner {
    fn payload(&self, upstream: &str) -> String {
        format!("{}\n{}\n{upstream}", self.expires, self.scope)
    }
    fn url(&self, port: u16, upstream: &str) -> String {
        let tag = ring::hmac::sign(&self.key, self.payload(upstream).as_bytes());
        let hex: String = tag.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        format!(
            "http://127.0.0.1:{port}/r/{hex}?e={}&s={}&u={}",
            self.expires,
            self.scope,
            encode_query(upstream)
        )
    }
    fn verify(&self, tag: &str, upstream: &str) -> bool {
        if self.expires != 0 && crate::api_transport::now_ms() >= self.expires {
            return false;
        }
        if tag.len() != 64 || !tag.bytes().all(|b| b.is_ascii_hexdigit()) {
            return false;
        }
        let mut bytes = [0u8; 32];
        for (i, b) in bytes.iter_mut().enumerate() {
            let Ok(v) = u8::from_str_radix(&tag[i * 2..i * 2 + 2], 16) else {
                return false;
            };
            *b = v;
        }
        ring::hmac::verify(&self.key, self.payload(upstream).as_bytes(), &bytes).is_ok()
    }
}

pub fn resource(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let own_relay =
        url.host_str() == Some("127.0.0.1") && url.port().is_some() && url.port() == port();
    let config = CONFIG.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if !own_relay && !config.as_ref().is_some_and(|c| same_origin(raw, &c.origin)) {
        return Some(raw.into());
    }
    let mut config = config?;
    let upstream = if own_relay {
        select_scope(&mut config, &url)?;
        let upstream = url.query_pairs().find(|(k, _)| k == "u")?.1.into_owned();
        config.signer.expires = url.query_pairs().find(|(k, _)| k == "e")?.1.parse().ok()?;
        if !config
            .signer
            .verify(url.path().strip_prefix("/r/")?, &upstream)
        {
            return None;
        }
        upstream
    } else {
        raw.into()
    };
    Some(upstream)
}

/// Only expose source-supplied headers to the profile-scoped encrypted
/// download descriptor. The instance bearer is obtained at request time.
pub(crate) fn download_source(raw: &str) -> Option<(String, BTreeMap<String, String>)> {
    let clean = resource(raw)?;
    let link = Url::parse(raw).ok()?;
    if link.host_str() == Some("127.0.0.1") && link.port().is_some() && link.port() == port() {
        let mut config = CONFIG.lock().ok()?.clone()?;
        select_scope(&mut config, &link)?;
        return Some((clean, config.headers.as_ref().clone()));
    }
    Some((clean, BTreeMap::new()))
}

pub fn external_url(raw: &str) -> Option<String> {
    let upstream = resource(raw)?;
    let config = CONFIG.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let parsed = Url::parse(raw).ok()?;
    if parsed.host_str() == Some("127.0.0.1") && parsed.port() == port() {
        let mut c = config.clone()?;
        select_scope(&mut c, &parsed)?;
        c.signer.expires = crate::api_transport::now_ms() + 2 * 60 * 60 * 1000;
        return Some(c.signer.url(port()?, &upstream));
    }
    let Some(mut config) = config.filter(|c| same_origin(&upstream, &c.origin)) else {
        return Some(upstream);
    };
    config.signer.expires = crate::api_transport::now_ms() + 2 * 60 * 60 * 1000;
    Some(config.signer.url(port()?, &upstream))
}

fn handle(mut stream: TcpStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(30)))?;
    let peer = stream.try_clone()?;
    let mut reader = BufReader::new(peer);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    if method != "GET" && method != "HEAD" {
        return respond(&mut stream, 405, "Method Not Allowed", &[]);
    }
    let mut range = None;
    for _ in 0..64 {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("range")
        {
            range = Some(value.trim().to_owned());
        }
    }
    let Ok(url) = Url::parse(&format!("http://127.0.0.1{target}")) else {
        return respond(&mut stream, 400, "Bad Request", &[]);
    };
    let segments: Vec<&str> = url.path_segments().map(|s| s.collect()).unwrap_or_default();
    let Some(capability) = segments.get(1) else {
        return respond(&mut stream, 404, "Not Found", &[]);
    };
    let Some(upstream) = url
        .query_pairs()
        .find_map(|(key, value)| (key == "u").then(|| value.into_owned()))
    else {
        return respond(&mut stream, 400, "Bad Request", &[]);
    };
    let config = CONFIG.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let Some(mut config) = config else {
        return respond(&mut stream, 403, "No session", &[]);
    };
    let Some(expires) = url
        .query_pairs()
        .find(|(k, _)| k == "e")
        .and_then(|(_, v)| v.parse().ok())
    else {
        return respond(&mut stream, 403, "Invalid media link", &[]);
    };
    if select_scope(&mut config, &url).is_none() {
        return respond(&mut stream, 403, "Unknown media scope", &[]);
    }
    config.signer.expires = expires;
    if segments.first() != Some(&"r")
        || segments.len() != 2
        || !config.signer.verify(capability, &upstream)
    {
        return respond(&mut stream, 403, "Expired session", &[]);
    }
    let parsed = match Url::parse(&upstream) {
        Ok(url) if matches!(url.scheme(), "http" | "https") => url,
        _ => return respond(&mut stream, 400, "Bad upstream", &[]),
    };
    if parsed.username() != ""
        || parsed.password().is_some()
        || !same_origin(&upstream, &config.origin)
    {
        return respond(&mut stream, 403, "Out of scope", &[]);
    }
    if let Some(hit) = warm::get(&config, &upstream, range.as_deref()) {
        return relay_body(&mut stream, method, hit, &config);
    }
    let result = fetch(&config, &upstream, range.as_deref(), 0);
    match result {
        Ok(fetched) => relay_body(&mut stream, method, fetched, &config),
        Err(error) => {
            crate::logbook::event(
                "relay_error",
                serde_json::json!({"url": crate::logbook::safe_url(&upstream), "why": error}),
            );
            respond(&mut stream, 502, "Upstream failed", &[])
        }
    }
}

struct Fetched {
    status: u16,
    content_type: String,
    content_length: Option<String>,
    content_range: Option<String>,
    accept_ranges: Option<String>,
    final_url: String,
    body: Box<dyn Read + Send>,
    cache_life: Duration,
}

fn fetch(
    config: &RelayConfig,
    upstream: &str,
    range: Option<&str>,
    depth: u8,
) -> Result<Fetched, String> {
    if depth > 2 {
        return Err("too many redirects".to_owned());
    }
    let agent = crate::api_transport::proxy_agent_builder(upstream)
        .redirects(0)
        .timeout(Duration::from_secs(20))
        .build();
    let mut request = agent
        .get(upstream)
        .set("User-Agent", "MoonTVPlus-NSH/0.2 (Windows)")
        .set("Accept", "*/*");
    if !config.token.is_empty() && !config.headers.contains_key("authorization") {
        request = request.set("Authorization", &format!("Bearer {}", config.token));
    }
    for (name, value) in config.headers.iter() {
        request = request.set(name, value);
    }
    if let Some(range) = range {
        request = request.set("Range", range);
    }
    let response = match request.call() {
        Ok(response) => response,
        Err(ureq::Error::Status(_, response)) => response,
        Err(ureq::Error::Transport(error)) => {
            return Err(format!("upstream transport: {:?}", error.kind()));
        }
    };
    let status = response.status();
    let content_type = response
        .header("Content-Type")
        .unwrap_or("application/octet-stream")
        .to_owned();
    let location = response.header("Location").map(str::to_owned);
    if (300..400).contains(&status) {
        if let Some(location) = &location {
            let target = Url::parse(upstream)
                .ok()
                .and_then(|base| base.join(location).ok())
                .map(|url| url.to_string())
                .ok_or_else(|| "bad redirect".to_owned())?;
            if same_origin(&target, &config.origin) {
                return fetch(config, &target, range, depth + 1);
            }
            return Err(format!(
                "redirect outside instance: {}",
                crate::logbook::safe_url(&target)
            ));
        }
        return Err("redirect without location".to_owned());
    }
    Ok(Fetched {
        status,
        content_type,
        content_length: response.header("Content-Length").map(str::to_owned),
        content_range: response.header("Content-Range").map(str::to_owned),
        accept_ranges: response.header("Accept-Ranges").map(str::to_owned),
        final_url: upstream.to_owned(),
        cache_life: warm::life(&response),
        body: Box::new(response.into_reader()),
    })
}

fn relay_body(
    stream: &mut TcpStream,
    method: &str,
    mut fetched: Fetched,
    config: &RelayConfig,
) -> std::io::Result<()> {
    let is_manifest = fetched
        .content_type
        .to_ascii_lowercase()
        .contains("mpegurl");
    let mut headers = vec![
        (
            "Accept-Ranges".to_owned(),
            fetched
                .accept_ranges
                .clone()
                .unwrap_or_else(|| "bytes".to_owned()),
        ),
        ("Cache-Control".to_owned(), "no-cache".to_owned()),
        ("Access-Control-Allow-Origin".to_owned(), "*".to_owned()),
    ];
    if is_manifest {
        let mut bytes = Vec::new();
        fetched
            .body
            .take(4 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > 4 * 1024 * 1024 {
            return respond(stream, 502, "Manifest too large", &[]);
        }
        let text = String::from_utf8_lossy(&bytes);
        let filtered = config
            .rule
            .as_ref()
            .map(|r| crate::ad_rules::apply(r, &text));
        let rewritten = rewrite_manifest(
            filtered.as_deref().unwrap_or(&text),
            &fetched.final_url,
            &config.signer,
            &config.origin,
        );
        let body = rewritten.into_bytes();
        headers.push((
            "Content-Type".to_owned(),
            "application/vnd.apple.mpegurl".to_owned(),
        ));
        headers.push(("Content-Length".to_owned(), body.len().to_string()));
        write_head(stream, fetched.status, &headers)?;
        if method != "HEAD" && fetched.status < 400 {
            stream.write_all(&body)?;
        }
        return Ok(());
    }
    headers.push(("Content-Type".to_owned(), fetched.content_type.clone()));
    if let Some(length) = &fetched.content_length {
        headers.push(("Content-Length".to_owned(), length.clone()));
    }
    if let Some(range) = &fetched.content_range {
        headers.push(("Content-Range".to_owned(), range.clone()));
    }
    write_head(stream, fetched.status, &headers)?;
    if method == "HEAD" {
        return Ok(());
    }
    if fetched.status >= 400 {
        return Ok(());
    }
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = fetched.body.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        stream.write_all(&buffer[..read])?;
    }
    Ok(())
}

fn rewrite_manifest(text: &str, base: &str, signer: &MediaSigner, origin: &str) -> String {
    let mut out = String::with_capacity(text.len() + 256);
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if trimmed.starts_with('#') {
            out.push_str(&rewrite_tag_uris(trimmed, base, signer, origin));
            out.push('\n');
        } else {
            match relay_for(trimmed, base, signer, origin) {
                Some(url) => out.push_str(&url),
                None => out.push_str(trimmed),
            }
            out.push('\n');
        }
    }
    out
}

fn rewrite_tag_uris(line: &str, base: &str, signer: &MediaSigner, origin: &str) -> String {
    let mut out = String::with_capacity(line.len() + 128);
    let mut rest = line;
    while let Some(index) = rest.find("URI=\"") {
        out.push_str(&rest[..index + 5]);
        let after = &rest[index + 5..];
        if let Some(end) = after.find('"') {
            let value = &after[..end];
            match relay_for(value, base, signer, origin) {
                Some(url) => out.push_str(&url),
                None => out.push_str(value),
            }
            out.push('"');
            rest = &after[end + 1..];
        } else {
            out.push_str(after);
            return out;
        }
    }
    out.push_str(rest);
    out
}

/// Resolves a manifest URI. Same-origin URIs go through the relay with the
/// session's Bearer; other origins stay absolute and are loaded by the
/// player directly, so the instance token is never sent to a third party.
fn relay_for(value: &str, base: &str, signer: &MediaSigner, origin: &str) -> Option<String> {
    let absolute = if value.starts_with("//") {
        format!("{}:{value}", Url::parse(base).ok()?.scheme())
    } else if value.starts_with("http://") || value.starts_with("https://") {
        value.to_owned()
    } else {
        Url::parse(base).ok()?.join(value).ok()?.to_string()
    };
    let parsed = Url::parse(&absolute).ok()?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return None;
    }
    if same_origin(&absolute, origin) {
        let port = port()?;
        Some(signer.url(port, &absolute))
    } else {
        Some(absolute)
    }
}

fn write_head(
    stream: &mut TcpStream,
    status: u16,
    headers: &[(String, String)],
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        416 => "Range Not Satisfiable",
        _ => "Upstream",
    };
    let mut head = format!("HTTP/1.1 {status} {reason}\r\nConnection: close\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())
}

fn respond(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    _headers: &[(&str, String)],
) -> std::io::Result<()> {
    let body = reason.as_bytes();
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)
}
