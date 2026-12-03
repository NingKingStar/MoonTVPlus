use crate::model::{api_url, same_origin};
use url::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Direct,
    Proxy,
    Filter,
    Unfiltered,
}

pub fn address(
    base: &str,
    original: &str,
    source: &str,
    route: Route,
    full_proxy: bool,
) -> Result<String, String> {
    let url = Url::parse(original).map_err(|_| "片源地址格式错误")?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("不支持的媒体协议".into());
    }
    let existing = same_origin(base, original) && url.path().ends_with("/api/proxy-m3u8");
    let wrapped = existing
        || same_origin(base, original)
            && (url.path().ends_with("/api/proxy/vod/m3u8")
                || url.path().ends_with("/api/proxy/m3u8"));
    let raw = if wrapped {
        url.query_pairs()
            .find(|(k, _)| k == "url")
            .and_then(|(_, v)| Url::parse(&v).ok())
            .ok_or("原线路未提供可还原的媒体地址")?
    } else {
        url.clone()
    };
    if !matches!(raw.scheme(), "http" | "https")
        || !raw.username().is_empty()
        || raw.password().is_some()
    {
        return Err("原片源协议无效".into());
    }
    if route == Route::Direct {
        return Ok(raw.into());
    }
    let filter = matches!(route, Route::Filter | Route::Unfiltered);
    if filter && !existing && !raw.path().to_ascii_lowercase().ends_with(".m3u8") {
        return Err("仅 HLS 清单支持片段过滤".into());
    }
    let path = if filter {
        "api/proxy-m3u8"
    } else {
        "api/proxy/vod/m3u8"
    };
    let mut target = Url::parse(&api_url(base, path)).map_err(|_| "实例地址无效")?;
    {
        let mut pairs = target.query_pairs_mut();
        pairs
            .append_pair("url", raw.as_str())
            .append_pair("source", source);
        if filter {
            if full_proxy
                || url
                    .query_pairs()
                    .any(|(k, v)| k == "proxySegments" && v == "true")
            {
                pairs.append_pair("proxySegments", "true");
            }
            if route == Route::Unfiltered {
                pairs.append_pair("adblock", "false");
            }
            if existing && let Some((_, v)) = url.query_pairs().find(|(k, _)| k == "token") {
                pairs.append_pair("token", &v);
            }
        }
    }
    Ok(target.into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn existing_filter_preserves_token_no_nesting() {
        let base = "https://example.org/tv/";
        let original = "https://example.org/tv/api/proxy-m3u8?token=demo&source=a&url=https%3A%2F%2Fmedia.example%2Fa.m3u8";
        let off = address(base, original, "a", Route::Unfiltered, true).unwrap();
        let parsed = Url::parse(&off).unwrap();
        let q: std::collections::HashMap<_, _> = parsed.query_pairs().collect();
        assert_eq!(q["url"], "https://media.example/a.m3u8");
        assert_eq!(q["token"], "demo");
        assert_eq!(q["adblock"], "false");
        assert_eq!(
            address(base, &off, "a", Route::Direct, false).unwrap(),
            "https://media.example/a.m3u8"
        );
        assert!(address(base, "magnet:?xt=x", "x", Route::Direct, false).is_err());
    }
}
