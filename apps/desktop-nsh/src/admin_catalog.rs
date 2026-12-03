use crate::{account::account_json, api_transport::ApiError};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Source,
    Live,
    Room,
    Category,
}
impl Kind {
    pub const ALL: [Self; 4] = [Self::Source, Self::Live, Self::Room, Self::Category];
    pub fn name(self) -> &'static str {
        match self {
            Self::Source => "点播片源",
            Self::Live => "电视直播源",
            Self::Room => "网络直播间",
            Self::Category => "自定义分类",
        }
    }
    fn group(self) -> &'static str {
        match self {
            Self::Source => "SourceConfig",
            Self::Live => "LiveConfig",
            Self::Room => "WebLiveConfig",
            Self::Category => "CustomCategories",
        }
    }
    fn endpoint(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Live => "live",
            Self::Room => "web-live",
            Self::Category => "category",
        }
    }
    pub fn fields(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Source => &[
                ("key", "来源键"),
                ("name", "显示名称"),
                ("api", "接口地址"),
                ("detail", "详情地址（可选）"),
            ],
            Self::Live => &[
                ("key", "来源键"),
                ("name", "频道源名称"),
                ("url", "播放列表地址"),
                ("epg", "XMLTV 节目单（可选）"),
                ("ua", "User-Agent（可选）"),
            ],
            Self::Room => &[
                ("name", "直播间名称"),
                ("platform", "平台"),
                ("roomId", "房间号"),
            ],
            Self::Category => &[
                ("name", "分类名称"),
                ("type", "分类类型"),
                ("query", "查询标签"),
            ],
        }
    }
    fn key(self, v: &Value) -> String {
        if self == Self::Category {
            format!("{}:{}", value(v, "query"), value(v, "type"))
        } else {
            value(v, "key").into()
        }
    }
}
pub fn value<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

pub async fn list(base: &str, token: &str, kind: Kind) -> Result<Vec<Value>, ApiError> {
    let mut data = account_json(base, token, "api/admin/config", "GET", None).await?;
    if !matches!(data["Role"].as_str(), Some("owner" | "admin")) {
        return Err(ApiError::Forbidden);
    }
    let mut rows = data["Config"][kind.group()].take();
    if kind == Kind::Source
        && let Some(entries) = rows.as_array_mut()
    {
        for r in entries {
            for (flag, group) in [
                ("nativeSpecial", "SpecialSourceApis"),
                ("nativeClientAd", "ClientAdSourceApis"),
            ] {
                r[flag] = json!(
                    data["Config"][group]
                        .as_array()
                        .is_some_and(|keys| keys.contains(&r["key"]))
                );
            }
        }
    }
    if rows.is_null() {
        return Ok(vec![]);
    }
    rows.as_array()
        .cloned()
        .ok_or_else(|| ApiError::BadResponse("管理目录格式异常".into()))
}
pub async fn change(
    base: &str,
    token: &str,
    kind: Kind,
    before: &[Value],
    index: Option<usize>,
    op: &str,
    draft: &Value,
) -> Result<(), ApiError> {
    let latest = list(base, token, kind).await?;
    let stale = || ApiError::BadResponse("目录已变化，请刷新后重新选择".into());
    let selected = index.map(|i| before.get(i).ok_or_else(stale)).transpose()?;
    if let Some(old) = selected
        && latest.iter().find(|v| kind.key(v) == kind.key(old)) != Some(old)
    {
        return Err(stale());
    }
    let mut body = json!({"action":op});
    if let Some(row) = selected {
        if kind == Kind::Category {
            body["query"] = row["query"].clone();
            body["type"] = row["type"].clone();
        } else {
            body["key"] = row["key"].clone();
        }
    } else if op != "add" {
        return Err(stale());
    }
    match op {
        "add" | "edit" => {
            if op == "edit"
                && (kind == Kind::Category || selected.is_none_or(|r| r["from"] == "config"))
            {
                return Err(ApiError::Forbidden);
            }
            if kind == Kind::Source && op == "edit" {
                body["action"] = json!("update");
            }
            for &(key, label) in kind.fields() {
                if key == "key" && op == "edit" {
                    continue;
                }
                let text = value(draft, key).trim();
                if text.is_empty() && !matches!(key, "ua" | "epg" | "detail") {
                    return Err(ApiError::BadResponse(format!("请填写{label}")));
                }
                if !text.is_empty()
                    && matches!(key, "api" | "url" | "detail" | "epg")
                    && !url::Url::parse(text).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
                {
                    return Err(ApiError::BadResponse(format!("{label}需要 HTTP(S) 地址")));
                }
                if (key == "platform" && !matches!(text, "bilibili" | "douyin" | "huya"))
                    || (key == "type" && !matches!(text, "movie" | "tv"))
                {
                    return Err(ApiError::BadResponse(format!("{label}无效")));
                }
                body[key] = json!(text);
            }
        }
        "up" | "down" => {
            let i = index.ok_or_else(stale)?;
            let mut keys = latest.iter().map(|r| kind.key(r)).collect::<Vec<_>>();
            if !keys.iter().cloned().eq(before.iter().map(|r| kind.key(r))) {
                return Err(stale());
            }
            let j = if op == "up" {
                i.checked_sub(1)
            } else {
                i.checked_add(1)
            }
            .filter(|j| *j < keys.len())
            .ok_or_else(stale)?;
            keys.swap(i, j);
            body["action"] = json!("sort");
            body[if kind == Kind::Room { "keys" } else { "order" }] = json!(keys);
        }
        "delete" if selected.is_some_and(|r| r["from"] != "config") => {}
        "enable" | "disable" => {}
        "toggle_proxy_mode" | "toggle_special_source" if kind == Kind::Source => {}
        "toggle_client_ad" if kind == Kind::Source => {
            let key = selected.ok_or_else(stale)?.get("key").ok_or_else(stale)?;
            let keys: Vec<&Value> = latest
                .iter()
                .filter(|r| (r["nativeClientAd"] == true) != (&r["key"] == key))
                .map(|r| &r["key"])
                .collect();
            body = json!({"action":"set_client_ad_sources","keys":keys});
        }
        "update_weight" if kind == Kind::Source => {
            let weight = draft["weight"]
                .as_u64()
                .or_else(|| draft["weight"].as_str()?.parse().ok())
                .filter(|n| *n <= 100)
                .ok_or_else(|| ApiError::BadResponse("权重请输入 0 到 100 的整数".into()))?;
            body["weight"] = json!(weight);
        }
        "set_proxy_mode"
            if kind == Kind::Live
                && matches!(value(draft, "proxyMode"), "full" | "m3u8-only" | "direct") =>
        {
            body["proxyMode"] = draft["proxyMode"].clone()
        }
        _ => return Err(ApiError::Unsupported("不支持此目录操作".into())),
    }
    super::admin::checked(
        account_json(
            base,
            token,
            &format!("api/admin/{}", kind.endpoint()),
            "POST",
            Some(body),
        )
        .await?,
    )
}

#[derive(Debug, Clone, PartialEq)]
pub struct LiveOptions {
    pub interval: u64,
    pub rooms: bool,
}
async fn config(base: &str, token: &str) -> Result<Value, ApiError> {
    let mut v = account_json(base, token, "api/admin/config", "GET", None).await?;
    if !matches!(v["Role"].as_str(), Some("owner" | "admin")) || !v["Config"].is_object() {
        return Err(ApiError::Forbidden);
    }
    Ok(v["Config"].take())
}
fn options(c: &Value) -> LiveOptions {
    LiveOptions {
        interval: c["LiveRefreshIntervalHours"]
            .as_u64()
            .filter(|n| *n > 0)
            .unwrap_or(12),
        rooms: c["WebLiveEnabled"].as_bool().unwrap_or(false),
    }
}
pub async fn live_options(base: &str, token: &str) -> Result<LiveOptions, ApiError> {
    Ok(options(&config(base, token).await?))
}
pub enum LiveChange {
    Interval(u64),
    Rooms(bool),
    Refresh,
}
pub async fn change_live_options(
    base: &str,
    token: &str,
    previous: &LiveOptions,
    change: LiveChange,
) -> Result<(LiveOptions, String), ApiError> {
    let mut c = config(base, token).await?;
    let now = options(&c);
    let (path, body) = match change {
        LiveChange::Interval(n) if n > 0 && now.interval == previous.interval => {
            c["LiveRefreshIntervalHours"] = json!(n);
            ("api/admin/config", c)
        }
        LiveChange::Rooms(on) if now.rooms == previous.rooms => (
            "api/admin/web-live",
            json!({"action":"toggleEnabled","enabled":on}),
        ),
        LiveChange::Refresh => ("api/admin/live/refresh", json!({})),
        _ => {
            return Err(ApiError::BadResponse(
                "数值无效或配置已更新，请重新读取".into(),
            ));
        }
    };
    crate::admin::checked(crate::admin::post_once(base, token, path, body).await?)?;
    let saved = config(base, token).await?;
    let opts = options(&saved);
    let message = match change {
        LiveChange::Interval(n) if opts.interval == n => "已保存刷新周期".into(),
        LiveChange::Rooms(on) if opts.rooms == on => "直播间开关已保存".into(),
        LiveChange::Refresh => {
            let rows = saved["LiveConfig"]
                .as_array()
                .ok_or_else(|| ApiError::BadResponse("无法读取频道数".into()))?;
            let enabled: Vec<_> = rows.iter().filter(|r| r["disabled"] != true).collect();
            let empty = enabled
                .iter()
                .filter(|r| r["channelNumber"].as_u64().unwrap_or(0) == 0)
                .count();
            format!(
                "已刷新 {} 个启用源，其中 {empty} 个未读到频道",
                enabled.len()
            )
        }
        _ => return Err(ApiError::BadResponse("回读结果与目标不同".into())),
    };
    Ok((opts, message))
}
