use crate::{
    api_transport::{ApiError, request, send},
    model::{api_url, encode_query},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub preload: bool,
    pub disable_auto: bool,
    pub hide_heatmap: bool,
    pub episode_limit: u32,
    pub opacity: f32,
    pub size: u8,
    pub seconds: u8,
    pub lanes: u8,
    pub scroll: bool,
    pub top: bool,
    pub bottom: bool,
    pub simplify: bool,
    pub max_count: u8,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            preload: false,
            disable_auto: true,
            hide_heatmap: false,
            episode_limit: 5000,
            opacity: 0.85,
            size: 18,
            seconds: 7,
            lanes: 4,
            scroll: true,
            top: true,
            bottom: true,
            simplify: false,
            max_count: 12,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Comment {
    pub at: f64,
    pub mode: u8,
    pub color: u32,
    pub message: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub id: i64,
    pub title: String,
}
fn choices(v: &Value, id: &str, title: &str) -> Vec<Choice> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            Some(Choice {
                id: r[id].as_i64()?,
                title: r[title].as_str()?.to_owned(),
            })
        })
        .collect()
}
async fn query(
    base: &str,
    token: &str,
    path: &str,
    body: Option<Value>,
) -> Result<Value, ApiError> {
    let mut req = request(api_url(base, path), token);
    if let Some(body) = body {
        req.method = "POST".into();
        req.headers
            .push(("Content-Type".into(), "application/json".into()));
        req.body = body.to_string().into_bytes();
    }
    let response = send(req, 30).await?;
    let data: Value = serde_json::from_str(response.text())
        .map_err(|_| ApiError::BadResponse("弹幕接口格式错误".into()))?;
    if data["success"] == false {
        return Err(ApiError::BadResponse("实例弹幕服务未能完成请求".into()));
    }
    Ok(data)
}
pub async fn search(base: &str, token: &str, title: &str) -> Result<Vec<Choice>, ApiError> {
    Ok(choices(
        &query(
            base,
            token,
            &format!("api/danmaku/search?keyword={}", encode_query(title)),
            None,
        )
        .await?["animes"],
        "animeId",
        "animeTitle",
    ))
}
pub async fn episodes(base: &str, token: &str, id: i64) -> Result<Vec<Choice>, ApiError> {
    Ok(choices(
        &query(
            base,
            token,
            &format!("api/danmaku/episodes?animeId={id}"),
            None,
        )
        .await?["bangumi"]["episodes"],
        "episodeId",
        "episodeTitle",
    ))
}
pub async fn matched(base: &str, token: &str, title: &str) -> Result<Vec<Choice>, ApiError> {
    Ok(choices(
        &query(
            base,
            token,
            "api/danmaku/match",
            Some(json!({"fileName":title})),
        )
        .await?["matches"],
        "episodeId",
        "episodeTitle",
    ))
}
pub async fn comments(base: &str, token: &str, id: i64) -> Result<Vec<Comment>, ApiError> {
    let data = query(
        base,
        token,
        &format!("api/danmaku/comment?episodeId={id}"),
        None,
    )
    .await?;
    let rows = data["comments"]
        .as_array()
        .ok_or_else(|| ApiError::BadResponse("弹幕响应缺少列表".into()))?;
    let mut comments: Vec<_> = rows
        .iter()
        .filter_map(|r| {
            let mut fields = r["p"].as_str()?.split(',');
            let at: f64 = fields.next()?.parse().ok()?;
            if !at.is_finite() || at < 0.0 {
                return None;
            }
            let mode = fields.next()?.parse().unwrap_or(1);
            let color = fields
                .nth(1)
                .and_then(|s| s.parse().ok())
                .unwrap_or(0xffffff)
                & 0xffffff;
            let message = r["m"].as_str()?.trim();
            if message.is_empty() {
                return None;
            }
            Some(Comment {
                at,
                mode,
                color,
                message: message.chars().take(200).collect(),
            })
        })
        .collect();
    comments.sort_by(|a, b| a.at.total_cmp(&b.at));
    Ok(comments)
}
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct Rule {
    pub keyword: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

pub fn compile_rules(rows: &[Rule]) -> Result<regex::RegexSet, ApiError> {
    let patterns = rows
        .iter()
        .filter(|r| r.enabled && !r.keyword.is_empty())
        .map(|r| {
            if r.kind == "regex" {
                r.keyword.clone()
            } else {
                regex::escape(&r.keyword)
            }
        });
    regex::RegexSetBuilder::new(patterns)
        .size_limit(2 * 1024 * 1024)
        .build()
        .map_err(|_| ApiError::BadResponse("正则表达式无效或过滤规则过大".into()))
}
pub async fn rules(base: &str, token: &str) -> Result<Vec<Rule>, ApiError> {
    let mut v = query(base, token, "api/danmaku-filter", None).await?;
    serde_json::from_value(v["rules"].take())
        .map_err(|_| ApiError::BadResponse("过滤规则格式异常".into()))
}
pub async fn save_rules(base: &str, token: &str, rows: &[Rule]) -> Result<(), ApiError> {
    compile_rules(rows)?;
    let v = query(
        base,
        token,
        "api/danmaku-filter",
        Some(json!({"rules":rows})),
    )
    .await?;
    if v["success"] == true {
        Ok(())
    } else {
        Err(ApiError::BadResponse("实例未确认规则保存".into()))
    }
}
