use crate::{
    api,
    api_transport::{ApiError, raw, request},
    discover::{self, Day, Item, Query},
    model::{api_url, encode_query},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use url::Url;

pub const DATA: &[(&str, &str)] = &[
    ("direct", "实例"),
    ("origin", "直连"),
    ("cmliussss-cdn-tencent", "腾讯 CDN"),
    ("cmliussss-cdn-ali", "阿里 CDN"),
    ("cors-proxy-zwei", "Zwei"),
    ("cors-anywhere", "CORS Anywhere"),
    ("custom", "自定义"),
];
pub const ANIME: &[(&str, &str)] = &[
    ("server-proxy", "实例"),
    ("direct", "直连"),
    ("sakura", "桜色"),
    ("custom-baseurl", "自定义"),
];
pub const IMAGES: &[(&str, &str)] = &[
    ("direct", "原图"),
    ("server", "实例"),
    ("img3", "img3"),
    ("cmliussss-cdn-tencent", "腾讯 CDN"),
    ("cmliussss-cdn-ali", "阿里 CDN"),
    ("custom", "自定义"),
];
pub const GROUPS: &[(&str, &str, &str, Choices)] = &[
    (
        "豆瓣数据",
        "doubanDataSource",
        "doubanDataSourceBackup",
        DATA,
    ),
    (
        "番组数据",
        "animeDataSource",
        "animeDataSourceBackup",
        ANIME,
    ),
    (
        "豆瓣图片",
        "doubanImageProxyType",
        "doubanImageProxyTypeBackup",
        IMAGES,
    ),
];
type Choices = &'static [(&'static str, &'static str)];
pub const URLS: &[(&str, &str)] = &[
    ("豆瓣数据代理", "doubanProxyUrl"),
    ("豆瓣备用代理", "doubanProxyUrlBackup"),
    ("番组 API 根地址", "animeCustomBaseUrl"),
    ("番组图片根地址", "animeImageBaseUrl"),
    ("豆瓣图片代理", "doubanImageProxyUrl"),
    ("豆瓣备用图片代理", "doubanImageProxyUrlBackup"),
    ("TMDB 图片根地址", "tmdbImageBaseUrl"),
];
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Channels(BTreeMap<String, String>);
impl Channels {
    pub fn get(&self, key: &str) -> &str {
        self.0.get(key).map(String::as_str).unwrap_or_else(|| {
            GROUPS
                .iter()
                .find(|(_, a, b, _)| key == *a || key == *b)
                .map_or("", |g| g.3[0].0)
        })
    }
    pub fn set(&mut self, key: &str, value: &str) -> Result<bool, ApiError> {
        let allowed = if let Some(group) = GROUPS.iter().find(|(_, a, b, _)| key == *a || key == *b)
        {
            group.3.iter().any(|(v, _)| *v == value)
        } else if URLS.iter().any(|(_, k)| *k == key) {
            value.is_empty()
                || public_url(value).is_some_and(|u| {
                    u.fragment().is_none()
                        && u.query()
                            .is_none_or(|q| q.ends_with('=') && !q.contains('&'))
                })
        } else {
            return Ok(false);
        };
        if !allowed {
            return Err(ApiError::BadResponse(format!(
                "渠道字段 {key} 无效，请填写 HTTP(S) 地址或选择受支持的渠道"
            )));
        }
        self.0.insert(key.into(), value.into());
        Ok(true)
    }
    pub fn values(&self) -> impl Iterator<Item = (String, String)> + '_ {
        GROUPS
            .iter()
            .flat_map(|(_, a, b, _)| [*a, *b])
            .chain(URLS.iter().map(|(_, k)| *k))
            .map(|k| (k.into(), self.get(k).into()))
    }
}
fn public_url(s: &str) -> Option<Url> {
    let u = Url::parse(s).ok()?;
    (matches!(u.scheme(), "http" | "https")
        && u.host().is_some()
        && u.username().is_empty()
        && u.password().is_none())
    .then_some(u)
}
async fn public_json(url: String) -> Result<Value, ApiError> {
    let r = raw(request(url, ""), 15).await?;
    if !(200..300).contains(&r.status()) {
        return Err(ApiError::Http(r.status()));
    }
    serde_json::from_str(r.text())
        .map_err(|_| ApiError::BadResponse("渠道没有返回有效 JSON".into()))
}
fn target(q: &Query) -> Option<Url> {
    let mut url = Url::parse("https://m.douban.com").ok()?;
    match q {
        Query::Categories {
            kind,
            category,
            type_,
            start,
            limit,
        } => {
            url.set_path(&format!("/rexxar/api/v2/subject/recent_hot/{kind}"));
            url.query_pairs_mut()
                .append_pair("start", &start.to_string())
                .append_pair("limit", &limit.to_string())
                .append_pair("category", category)
                .append_pair("type", type_);
        }
        Query::Recommends {
            kind,
            category,
            format,
            label,
            region,
            year,
            platform,
            sort,
            start,
            limit,
        } => {
            let clean = |s: &String| if s == "all" { String::new() } else { s.clone() };
            let category = clean(category);
            let form = clean(format);
            let region = clean(region);
            let mut selected = json!({"类型":category});
            if !form.is_empty() {
                selected["形式"] = json!(form);
            }
            if !region.is_empty() {
                selected["地区"] = json!(region);
            }
            let tags = [
                if category.is_empty() { form } else { category },
                clean(label),
                region,
                clean(year),
                clean(platform),
            ]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(",");
            url.set_path(&format!("/rexxar/api/v2/{kind}/recommend"));
            let mut pairs = url.query_pairs_mut();
            pairs
                .append_pair("refresh", "0")
                .append_pair("start", &start.to_string())
                .append_pair("count", &limit.to_string())
                .append_pair("selected_categories", &selected.to_string())
                .append_pair("uncollect", "false")
                .append_pair("score_range", "0,10")
                .append_pair("tags", &tags);
            if !sort.is_empty() && sort != "T" {
                pairs.append_pair("sort", sort);
            }
        }
        Query::Calendar => return None,
    }
    Some(url)
}
fn domain(mode: &str, prefix: &str) -> Option<String> {
    match mode {
        "cmliussss-cdn-tencent" => Some(format!("{prefix}.cmliussss.net")),
        "cmliussss-cdn-ali" => Some(format!("{prefix}.cmliussss.com")),
        _ => None,
    }
}
fn lookup(mode: &str, custom: &str, mut url: Url) -> Option<String> {
    if let Some(cdn) = domain(mode, "m.douban") {
        url.set_host(Some(&cdn)).ok()?;
        return Some(url.into());
    }
    match mode {
        "origin" => Some(url.into()),
        "cors-anywhere" => Some(format!("https://cors-anywhere.com/{url}")),
        "cors-proxy-zwei" => Some(format!(
            "https://ciao-cors.is-an.org/{}",
            encode_query(url.as_str())
        )),
        "custom" => public_url(custom).map(|_| format!("{custom}{}", encode_query(url.as_str()))),
        _ => None,
    }
}
pub async fn movies(
    base: &str,
    token: &str,
    q: &Query,
    c: &Channels,
) -> Result<Vec<Item>, ApiError> {
    let mut first = None;
    let mut error = ApiError::BadResponse("豆瓣渠道不可用".into());
    for (method, key) in [
        ("doubanDataSource", "doubanProxyUrl"),
        ("doubanDataSourceBackup", "doubanProxyUrlBackup"),
    ] {
        let mode = c.get(method);
        let identity = (mode, if mode == "custom" { c.get(key) } else { "" });
        if first == Some(identity) {
            continue;
        }
        first = Some(identity);
        let result = if mode == "direct" {
            api::discover(base, token, q).await
        } else if let Some(url) = target(q).and_then(|u| lookup(mode, c.get(key), u)) {
            public_json(url).await.and_then(|v|{
                let items=v["items"].as_array().ok_or_else(||ApiError::BadResponse("豆瓣渠道缺少作品列表".into()))?;
                let list:Vec<_>=items.iter().filter(|r|!matches!(q,Query::Recommends{..})||matches!(r["type"].as_str(),Some("tv"|"movie"))).map(|r|{
                    let year=r["year"].as_str().map(str::to_owned).or_else(||r["year"].as_i64().map(|n|n.to_string())).or_else(||r["card_subtitle"].as_str()?.split(|c:char|!c.is_ascii_digit()).find(|s|s.len()==4).map(str::to_owned));
                    json!({"id":r["id"],"title":r["title"],"poster":r["pic"]["normal"].as_str().or(r["pic"]["large"].as_str()),"rate":r["rating"]["value"],"year":year})
                }).collect();
                discover::parse_list(base,&json!({"list":list})).map_err(ApiError::BadResponse)
            })
        } else {
            Err(ApiError::BadResponse("请先填写自定义豆瓣数据地址".into()))
        };
        match result {
            Ok(v) => return Ok(v),
            Err(e) if e.is_auth() && mode == "direct" => return Err(e),
            Err(e) => error = e,
        }
    }
    Err(error)
}
pub async fn calendar(base: &str, token: &str, c: &Channels) -> Result<Vec<Day>, ApiError> {
    let mut first = None;
    let mut error = ApiError::BadResponse("番组渠道不可用".into());
    for key in ["animeDataSource", "animeDataSourceBackup"] {
        let mode = c.get(key);
        if first == Some(mode) {
            continue;
        }
        first = Some(mode);
        let result = if mode == "server-proxy" {
            api::bangumi_calendar(base, token).await
        } else {
            let root = match mode {
                "sakura" => "https://api.bangumi.lol",
                "custom-baseurl" => c.get("animeCustomBaseUrl"),
                _ => "https://api.bgm.tv",
            };
            if public_url(root).is_none() {
                Err(ApiError::BadResponse("请先填写番组 API 根地址".into()))
            } else {
                public_json(format!("{}/calendar", root.trim_end_matches('/')))
                    .await
                    .and_then(|v| discover::parse_calendar(base, &v).map_err(ApiError::BadResponse))
            }
        };
        match result {
            Ok(v) => return Ok(v),
            Err(e) if e.is_auth() && mode == "server-proxy" => return Err(e),
            Err(e) => error = e,
        }
    }
    Err(error)
}
pub fn artwork(base: &str, original: &str, c: &Channels) -> Vec<String> {
    let Some(url) = public_url(original) else {
        return vec![original.into()];
    };
    if url.query().is_some() || url.fragment().is_some() {
        return vec![original.into()];
    }
    let host = url.host_str().unwrap_or("");
    let douban = host
        .strip_suffix(".doubanio.com")
        .and_then(|s| s.strip_prefix("img"))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    let mut result = Vec::new();
    let mut add = |s: String| {
        if !result.contains(&s) {
            result.push(s)
        }
    };
    if douban {
        for (key, proxy) in [
            ("doubanImageProxyType", "doubanImageProxyUrl"),
            ("doubanImageProxyTypeBackup", "doubanImageProxyUrlBackup"),
        ] {
            let mode = c.get(key);
            if mode == "server" {
                add(api_url(
                    base,
                    &format!("api/image-proxy?url={}", encode_query(original)),
                ));
            } else if mode == "custom" {
                let prefix = c.get(proxy);
                if public_url(prefix).is_some() {
                    add(format!("{prefix}{}", encode_query(original)));
                }
            } else {
                let mut u = url.clone();
                if let Some(h) = domain(mode, "img.doubanio")
                    .or_else(|| (mode == "img3").then(|| "img3.doubanio.com".into()))
                {
                    let _ = u.set_host(Some(&h));
                }
                add(u.into());
            }
        }
    } else if matches!(host, "lain.bgm.tv" | "lain.bangumi.lol") {
        for k in ["animeDataSource", "animeDataSourceBackup"] {
            let mode = c.get(k);
            if mode == "server-proxy" {
                add(api_url(
                    base,
                    &format!("api/image-proxy?url={}", encode_query(original)),
                ));
            } else {
                let root = match mode {
                    "sakura" => "https://lain.bangumi.lol",
                    "custom-baseurl" => c.get("animeImageBaseUrl"),
                    _ => "https://lain.bgm.tv",
                };
                if public_url(root).is_some() {
                    add(format!("{}{}", root.trim_end_matches('/'), url.path()));
                }
            }
        }
    } else if host == "image.tmdb.org" && !c.get("tmdbImageBaseUrl").is_empty() {
        let prefix = c.get("tmdbImageBaseUrl").trim_end_matches('/');
        if public_url(prefix).is_some() {
            add(format!("{prefix}{}", url.path()));
        }
    }
    add(original.into());
    if douban && public_url(base).is_some() {
        add(api_url(
            base,
            &format!("api/image-proxy?url={}", encode_query(original)),
        ));
    }
    result
}

pub fn prefetch_posters<'a>(base: &str, c: &Channels, urls: impl IntoIterator<Item = &'a str>) {
    let targets: Vec<String> = urls
        .into_iter()
        .filter(|u| !u.trim().is_empty())
        .filter_map(|u| artwork(base, u, c).into_iter().next())
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
        .take(24)
        .collect();
    if targets.is_empty() {
        return;
    }
    nsh_core::prelude::spawn(async move {
        for url in targets {
            let _ = nsh_core::prelude::prefetch_image(url).await;
        }
    });
}
