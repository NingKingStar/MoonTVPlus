use crate::{account::account_json, api_transport::ApiError};
use serde::Deserialize;
use serde_json::json;

pub const SOURCES: [(&str, &str); 4] = [
    ("acgrip", "ACG.RIP"),
    ("mikan", "蜜柑"),
    ("dmhy", "动漫花园"),
    ("nyaa", "Nyaa"),
];

#[derive(Clone, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Resource {
    pub title: String,
    pub pub_date: String,
    pub link: String,
    pub torrent_url: String,
}

pub fn public_link(raw: &str, magnet: bool) -> Option<String> {
    let url = url::Url::parse(raw).ok()?;
    let web = matches!(url.scheme(), "http" | "https")
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none();
    let torrent = magnet
        && url.scheme() == "magnet"
        && url
            .query_pairs()
            .any(|(k, v)| k == "xt" && (v.starts_with("urn:btih:") || v.starts_with("urn:btmh:")));
    (web || torrent).then(|| url.to_string())
}

pub struct Page {
    pub rows: Vec<Resource>,
    pub more: bool,
}
pub async fn search(
    base: &str,
    token: &str,
    source: usize,
    keyword: &str,
    page: u32,
) -> Result<Page, ApiError> {
    let Some(&(key, _)) = SOURCES.get(source) else {
        return Err(ApiError::BadResponse("未知资源类型".into()));
    };
    if !(1..=1000).contains(&page) || (source != 0 && page != 1) || keyword.trim().is_empty() {
        return Err(ApiError::BadResponse(
            "资源查询需要有效的关键词和页码".into(),
        ));
    }
    let mut data = account_json(
        base,
        token,
        &format!("api/acg/{key}"),
        "POST",
        Some(json!({"keyword":keyword.trim(),"page":page})),
    )
    .await?;
    if !data["error"].is_null() {
        return Err(ApiError::BadResponse("资源服务返回错误，请稍后重试".into()));
    }
    let entries = data["items"]
        .as_array_mut()
        .ok_or_else(|| ApiError::BadResponse("资源服务未返回列表".into()))?;
    let more = source == 0 && !entries.is_empty() && page < 1000;
    let rows = entries
        .iter_mut()
        .take(500)
        .filter_map(|r| serde_json::from_value::<Resource>(r.take()).ok())
        .filter(|r| !r.title.trim().is_empty())
        .collect();
    Ok(Page { rows, more })
}
