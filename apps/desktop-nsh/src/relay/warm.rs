//! Short-lived forward buffer for an explicit next-episode request. Entries
//! share the authenticated relay's lifetime and exact script-header scope.
use super::*;
use std::{
    io::Cursor,
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

#[derive(Default)]
pub(super) struct Cache {
    episode: Option<(String, String)>,
    parts: HashMap<(String, String), Part>,
}
#[derive(Clone)]
struct Part {
    bytes: Arc<[u8]>,
    mime: String,
    until: Instant,
}
pub(super) fn life(response: &ureq::Response) -> Duration {
    let mut seconds = 60u64;
    if response.header("Vary").is_some()
        || response.header("Expires").is_some()
        || response
            .header("Pragma")
            .is_some_and(|s| s.eq_ignore_ascii_case("no-cache"))
    {
        return Duration::ZERO;
    }
    for value in response.all("Cache-Control") {
        for field in value.split(',').map(str::trim) {
            let rule = field.to_ascii_lowercase();
            if matches!(rule.as_str(), "no-store" | "no-cache" | "must-revalidate")
                || rule.starts_with("no-cache=")
            {
                return Duration::ZERO;
            }
            if let Some(v) = rule.strip_prefix("max-age=") {
                seconds = seconds.min(v.trim_matches('"').parse().unwrap_or(0));
            }
        }
    }
    Duration::from_secs(
        seconds.saturating_sub(
            response
                .header("Age")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0),
        ),
    )
}
pub fn claim(original: &str) -> Option<String> {
    let c = CONFIG.lock().ok()?.clone()?;
    let cache = c.warm.lock().ok()?;
    if !cache.parts.values().any(|p| p.until > Instant::now()) {
        return None;
    }
    cache
        .episode
        .as_ref()
        .filter(|(o, _)| o == original)
        .map(|(_, r)| r.clone())
}
pub fn prepare(original: &str, count: usize, cancel: &AtomicBool) -> Option<usize> {
    if cancel.load(Ordering::Acquire) {
        return None;
    }
    let upstream = resource(original)?;
    let parsed = Url::parse(original).ok()?;
    let link = if is_signed_relay(&parsed) {
        original.into()
    } else {
        url(original)
            .or_else(|| script_url(original, &BTreeMap::from([("accept".into(), "*/*".into())])))?
    };
    let mut config = CONFIG.lock().ok()?.clone()?;
    let link_url = Url::parse(&link).ok()?;
    select_scope(&mut config, &link_url)?;
    if !same_origin(&upstream, &config.origin) {
        return None;
    }
    let get_list = |url: &str| {
        let r = fetch(&config, url, None, 0).ok()?;
        if r.status != 200 {
            return None;
        }
        let base = Url::parse(&r.final_url).ok()?;
        let mut data = vec![];
        let mut reader = r.body;
        let mut header = [0; 7];
        reader.read_exact(&mut header).ok()?;
        if &header != b"#EXTM3U" {
            return None;
        }
        data.extend(header);
        reader.take(524288).read_to_end(&mut data).ok()?;
        (data.len() < 524288).then_some((base, String::from_utf8(data).ok()?))
    };
    let (mut base, mut list) = get_list(&upstream)?;
    if list.contains("#EXT-X-STREAM-INF:") {
        let variant = crate::quality::variants(&list, &base)
            .ok()?
            .into_iter()
            .min_by_key(|v| v.bandwidth)?;
        let variant = variant.manifest.lines().last()?;
        if cancel.load(Ordering::Acquire) || !same_origin(variant, &config.origin) {
            return None;
        }
        (base, list) = get_list(variant)?;
    }
    if !list.contains("#EXT-X-ENDLIST") || list.contains("#EXT-X-BYTERANGE") {
        return None;
    }
    let mut cache = Cache::default();
    let mut total = 0;
    for path in list
        .lines()
        .map(str::trim)
        .filter(|p| !p.is_empty() && !p.starts_with('#'))
        .take(count.min(8))
    {
        if cancel.load(Ordering::Acquire) {
            return None;
        }
        let target = base.join(path).ok()?;
        if !same_origin(target.as_str(), &config.origin)
            || !target.username().is_empty()
            || target.password().is_some()
        {
            break;
        }
        let r = fetch(&config, target.as_str(), None, 0).ok()?;
        if r.status != 200
            || r.cache_life.is_zero()
            || r.content_type.to_ascii_lowercase().contains("text/html")
        {
            break;
        }
        let cap = (24 * 1024 * 1024 - total).min(6 * 1024 * 1024);
        if cap == 0
            || r.content_length
                .as_ref()
                .and_then(|l| l.parse::<usize>().ok())
                .is_some_and(|n| n > cap)
        {
            break;
        }
        let until = Instant::now() + r.cache_life;
        let mut bytes = vec![];
        r.body.take(cap as u64 + 1).read_to_end(&mut bytes).ok()?;
        if bytes.is_empty() || bytes.len() > cap {
            break;
        }
        total += bytes.len();
        cache.parts.insert(
            (config.signer.scope.clone(), target.into()),
            Part {
                bytes: bytes.into(),
                mime: r.content_type,
                until,
            },
        );
    }
    let n = cache.parts.len();
    if n == 0 || cancel.load(Ordering::Acquire) {
        return None;
    }
    cache.episode = Some((original.into(), link));
    let mut slot = config.warm.lock().ok()?;
    if cancel.load(Ordering::Acquire) {
        return None;
    }
    *slot = cache;
    Some(n)
}
pub(super) fn get(config: &RelayConfig, url: &str, range: Option<&str>) -> Option<Fetched> {
    let part = config
        .warm
        .lock()
        .ok()?
        .parts
        .get(&(config.signer.scope.clone(), url.into()))
        .cloned()?;
    if part.until <= Instant::now() {
        return None;
    }
    let len = part.bytes.len() as u64;
    let (start, end) = match range {
        Some(r) => crate::media_server::parse_range(r, len)?,
        None => (0, len - 1),
    };
    let mut body = Cursor::new(part.bytes);
    body.set_position(start);
    let length = end - start + 1;
    Some(Fetched {
        status: if range.is_some() { 206 } else { 200 },
        content_type: part.mime,
        content_length: Some(length.to_string()),
        content_range: range.map(|_| format!("bytes {start}-{end}/{len}")),
        accept_ranges: Some("bytes".into()),
        final_url: url.into(),
        body: Box::new(body.take(length)),
        cache_life: Duration::ZERO,
    })
}
