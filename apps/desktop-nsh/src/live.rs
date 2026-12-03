use crate::{
    api_transport::{ApiError, request, send},
    model::{api_url, encode_query},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

#[derive(Clone, Default, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Source {
    pub key: String,
    pub name: String,
    pub proxy_mode: String,
}
#[derive(Clone, Default, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Channel {
    pub id: String,
    #[serde(skip)]
    pub room: Option<WebRoom>,
    pub tvg_id: String,
    pub name: String,
    pub logo: String,
    pub group: String,
    pub url: String,
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Program {
    pub title: String,
    pub start: String,
    pub end: String,
}

/// XMLTV dates without a zone are UTC. Keep malformed upstream dates visible.
fn guide_time(raw: &str) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    let mut parts = raw.split_whitespace();
    let date = parts.next()?;
    let zone = parts.next().unwrap_or("+0000");
    chrono::DateTime::parse_from_str(&format!("{date} {zone}"), "%Y%m%d%H%M%S %z").ok()
}
pub fn guide_text(programs: &[Program], now: i64) -> String {
    let mut programs: Vec<_> = programs
        .iter()
        .map(|row| (guide_time(&row.start), guide_time(&row.end), row))
        .collect();
    programs.sort_by_key(|(start, _, _)| start.map(|dt| dt.timestamp()).unwrap_or(i64::MAX));
    let mut next = true;
    programs
        .into_iter()
        .filter_map(|(start, end, row)| {
            let (Some(start), Some(end)) = (start, end) else {
                return Some(format!("{} – {}  {}", row.start, row.end, row.title));
            };
            if now >= end.timestamp() {
                return None;
            }
            let status = if now >= start.timestamp() {
                "正在播出 · "
            } else if next {
                next = false;
                "接下来 · "
            } else {
                ""
            };
            Some(format!(
                "{status}{} – {}  {}",
                start.format("%m-%d %H:%M"),
                end.format("%H:%M %:z"),
                row.title
            ))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

async fn get(base: &str, token: &str, path: &str) -> Result<Value, ApiError> {
    let response = send(request(api_url(base, path), token), 20).await?;
    let v: Value = serde_json::from_str(response.text())
        .map_err(|_| ApiError::BadResponse("直播接口返回的内容异常".into()))?;
    if v["success"] != true {
        return Err(ApiError::BadResponse("直播请求未成功".into()));
    }
    Ok(v)
}
fn rows<T: DeserializeOwned>(v: Value) -> Result<Vec<T>, ApiError> {
    serde_json::from_value(v).map_err(|_| ApiError::BadResponse("直播列表缺少所需字段".into()))
}
pub async fn sources(base: &str, token: &str) -> Result<Vec<Source>, ApiError> {
    rows(get(base, token, "api/live/sources").await?["data"].take())
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebRoom {
    pub key: String,
    pub name: String,
    pub platform: String,
    pub room_id: String,
}

pub async fn rooms(base: &str, token: &str) -> Result<Vec<Channel>, ApiError> {
    if crate::api::server_config(base).await?["WebLiveEnabled"] != true {
        return Err(ApiError::Unsupported("实例尚未启用网络直播".into()));
    }
    let response = send(request(api_url(base, "api/web-live/sources"), token), 20).await?;
    let rooms: Vec<WebRoom> = serde_json::from_str(response.text())
        .map_err(|_| ApiError::BadResponse("直播间列表格式异常".into()))?;
    Ok(rooms
        .into_iter()
        .map(|r| Channel {
            id: r.key.clone(),
            name: r.name.clone(),
            group: r.platform.clone(),
            room: Some(r),
            ..Default::default()
        })
        .collect())
}

async fn room_media(base: &str, token: &str, room: &WebRoom) -> Result<String, ApiError> {
    let path = format!(
        "api/web-live/stream?platform={}&roomId={}",
        encode_query(&room.platform),
        encode_query(&room.room_id)
    );
    let response = send(request(api_url(base, &path), token), 30).await?;
    let data: Value = serde_json::from_str(response.text())
        .map_err(|_| ApiError::BadResponse("直播地址格式异常".into()))?;
    let path = data["url"]
        .as_str()
        .filter(|s| s.starts_with("/api/web-live/proxy/"))
        .ok_or_else(|| ApiError::BadResponse("实例没有提供直播代理地址".into()))?;
    let target = api_url(base, path);
    Ok(crate::relay::url(&target).unwrap_or(target))
}

pub async fn channels(base: &str, token: &str, key: &str) -> Result<Vec<Channel>, ApiError> {
    rows(
        get(
            base,
            token,
            &format!("api/live/channels?source={}", encode_query(key)),
        )
        .await?["data"]
            .take(),
    )
}
pub async fn programs(
    base: &str,
    token: &str,
    key: &str,
    id: &str,
) -> Result<Vec<Program>, ApiError> {
    if id.is_empty() {
        return Ok(vec![]);
    }
    let response = get(
        base,
        token,
        &format!(
            "api/live/epg?source={}&tvgId={}",
            encode_query(key),
            encode_query(id)
        ),
    )
    .await?;
    let parsed: Vec<Program> = rows(response["data"]["programs"].clone())?;
    let address = response["data"]["epgUrl"].as_str().unwrap_or("");
    if !parsed.is_empty() || address.is_empty() {
        return Ok(parsed);
    }
    let url =
        url::Url::parse(address).map_err(|_| ApiError::BadResponse("节目单地址无效".into()))?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(ApiError::Unsupported("不支持该节目单地址".into()));
    }
    let id = id.to_owned();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("moontv-epg".into())
        .spawn(move || {
            let _ = sender.send(fetch_guide(url.as_str(), &id));
        })
        .map_err(|_| ApiError::Network("无法读取节目单".into()))?;
    receiver
        .await
        .map_err(|_| ApiError::Network("节目单读取已停止".into()))?
}
/// Some Node instances return the XMLTV URL but an empty parsed schedule.
fn fetch_guide(url: &str, id: &str) -> Result<Vec<Program>, ApiError> {
    use std::io::{BufRead, Read};
    const LIMIT: u64 = 16 * 1024 * 1024;
    let response = crate::api_transport::proxy_agent_builder(url)
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .get(url)
        .call()
        .map_err(|_| ApiError::Network("无法下载频道节目单".into()))?;
    let mut stream = std::io::BufReader::new(response.into_reader().take(LIMIT + 1));
    let gzip = stream
        .fill_buf()
        .map_err(|_| ApiError::Network("节目单下载中断".into()))?
        .starts_with(&[0x1f, 0x8b]);
    let reader: Box<dyn Read> = if gzip {
        Box::new(flate2::read::GzDecoder::new(stream))
    } else {
        Box::new(stream)
    };
    let mut body = Vec::new();
    reader
        .take(LIMIT + 1)
        .read_to_end(&mut body)
        .map_err(|_| ApiError::BadResponse("节目单下载或解压失败".into()))?;
    if body.len() as u64 > LIMIT {
        return Err(ApiError::BadResponse("节目单超过 16 MiB".into()));
    }
    parse_xmltv(&body, id)
}
fn parse_xmltv(body: &[u8], id: &str) -> Result<Vec<Program>, ApiError> {
    #[derive(Deserialize)]
    struct Guide {
        #[serde(default)]
        channel: Vec<Station>,
        #[serde(default)]
        programme: Vec<Broadcast>,
    }
    #[derive(Deserialize)]
    struct Station {
        #[serde(rename = "@id")]
        id: String,
        #[serde(rename = "display-name", default)]
        names: Vec<String>,
    }
    #[derive(Deserialize)]
    struct Broadcast {
        #[serde(rename = "@channel")]
        channel: String,
        #[serde(rename = "@start", default)]
        start: String,
        #[serde(rename = "@stop", default)]
        stop: String,
        #[serde(default)]
        title: Vec<String>,
    }
    let guide: Guide = quick_xml::de::from_reader(body)
        .map_err(|_| ApiError::BadResponse("XMLTV 节目单格式异常".into()))?;
    let ids = guide
        .channel
        .iter()
        .filter(|r| r.names.iter().any(|n| n == id))
        .map(|r| r.id.as_str())
        .collect::<std::collections::HashSet<_>>();
    Ok(guide
        .programme
        .into_iter()
        .filter(|r| r.channel == id || ids.contains(r.channel.as_str()))
        .filter_map(|r| {
            Some(Program {
                title: r.title.into_iter().find(|s| !s.trim().is_empty())?,
                start: r.start,
                end: r.stop,
            })
        })
        .collect())
}

pub async fn media(
    base: &str,
    token: &str,
    source: &Source,
    channel: &Channel,
) -> Result<String, ApiError> {
    if let Some(room) = &channel.room {
        return room_media(base, token, room).await;
    }
    let url = url::Url::parse(&channel.url)
        .map_err(|_| ApiError::BadResponse("频道地址格式异常".into()))?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(ApiError::Unsupported("不支持该频道地址协议".into()));
    }
    let params = format!(
        "url={}&moontv-source={}",
        encode_query(url.as_str()),
        encode_query(&source.key)
    );
    let target = if source.proxy_mode == "direct" {
        url.to_string()
    } else {
        let v = get(base, token, &format!("api/live/precheck?{params}")).await?;
        match v["type"].as_str() {
            Some("m3u8") => api_url(
                base,
                &format!(
                    "api/proxy/m3u8?{params}{}",
                    if source.proxy_mode == "m3u8-only" {
                        "&allowCORS=true"
                    } else {
                        ""
                    }
                ),
            ),
            Some("mp4" | "flv") => url.to_string(),
            _ => return Err(ApiError::Unsupported("预检未识别媒体格式".into())),
        }
    };
    Ok(crate::relay::url(&target).unwrap_or(target))
}

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChannelLibrary {
    #[serde(default)]
    pub save_history: bool,
    pub favorites: Vec<(String, String)>,
    pub recent: Vec<(String, String)>,
}
impl ChannelLibrary {
    fn key(profile: &str) -> String {
        format!("moontv.nsh.channels.v1.{profile}")
    }
    pub fn load(profile: &str) -> Self {
        nsh_core::storage::Storage::get_item(&Self::key(profile))
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, profile: &str) -> bool {
        serde_json::to_string(self)
            .is_ok_and(|s| nsh_core::storage::Storage::set_item(Self::key(profile), s).is_ok())
    }
    pub fn visit(&mut self, key: (String, String)) {
        self.recent.retain(|k| k != &key);
        self.recent.insert(0, key);
        self.recent.truncate(50);
    }
}

pub fn station_key(source: &str, channel: &str) -> Option<(String, String)> {
    let s = source.strip_prefix("live_")?;
    let c = channel.strip_prefix("live_")?;
    if s.is_empty() || c.is_empty() {
        None
    } else {
        Some((s.into(), c.into()))
    }
}
pub fn favorite(source: &Source, c: &Channel) -> crate::model::FavoriteEntry {
    let station = format!("live_{}", source.key);
    let id = format!("live_{}", c.id);
    crate::model::FavoriteEntry {
        key: format!("{station}+{id}"),
        source: station,
        id,
        title: c.name.clone(),
        source_name: source.name.clone(),
        poster: c.logo.clone(),
        total_episodes: 1,
        saved_at: crate::api_transport::now_ms(),
        wire: serde_json::json!({"origin":"live"}),
        ..Default::default()
    }
}
