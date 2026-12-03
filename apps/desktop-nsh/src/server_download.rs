use crate::{
    api_transport::{ApiError, request, send},
    model::{api_url, encode_query},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub source: String,
    pub video_id: String,
    pub episode_index: usize,
    pub title: String,
    pub status: String,
    pub progress: f64,
    #[serde(default)]
    pub error_message: Option<String>,
}
async fn call(
    base: &str,
    token: &str,
    path: &str,
    method: &str,
    body: Option<Value>,
) -> Result<Value, ApiError> {
    let mut req = request(api_url(base, path), token);
    req.method = method.into();
    if let Some(v) = body {
        req.headers
            .push(("Content-Type".into(), "application/json".into()));
        req.body = v.to_string().into_bytes();
    }
    let response = send(req, 25).await?;
    serde_json::from_str(response.text())
        .map_err(|_| ApiError::BadResponse("实例下载接口格式错误".into()))
}
pub async fn tasks(base: &str, token: &str) -> Result<Vec<Task>, ApiError> {
    serde_json::from_value(
        call(base, token, "api/offline-download", "GET", None).await?["tasks"].take(),
    )
    .map_err(|_| ApiError::BadResponse("实例任务列表字段缺失".into()))
}
pub async fn create(
    base: &str,
    token: &str,
    source: &str,
    id: &str,
    index: usize,
    title: &str,
    raw: &str,
) -> Result<(), ApiError> {
    if !safe_segment(source) || !safe_segment(id) {
        return Err(ApiError::BadResponse(
            "此片源标识不适合保存到实例目录".into(),
        ));
    }
    let u = url::Url::parse(raw)
        .map_err(|_| ApiError::Unsupported("缺少可交给实例的 HLS 地址".into()))?;
    if !matches!(u.scheme(), "http" | "https")
        || u.password().is_some()
        || !u.username().is_empty()
        || u.path().starts_with("/r/")
        || !u.path().to_lowercase().ends_with(".m3u8")
    {
        return Err(ApiError::Unsupported(
            "此任务需要来源提供可独立访问的 HLS 清单".into(),
        ));
    }
    let result = call(
        base,
        token,
        "api/offline-download",
        "POST",
        Some(
            json!({"source":source,"videoId":id,"episodeIndex":index,"title":title,"m3u8Url":raw}),
        ),
    )
    .await?;
    if result["task"]["id"].is_string() {
        Ok(())
    } else {
        Err(ApiError::BadResponse("实例未确认下载任务".into()))
    }
}
pub async fn change(base: &str, token: &str, id: &str, delete: bool) -> Result<(), ApiError> {
    if id.is_empty() {
        return Err(ApiError::BadResponse("缺少任务标识".into()));
    }
    let path = format!(
        "api/offline-download?taskId={}{}",
        encode_query(id),
        if delete { "" } else { "&action=retry" }
    );
    let method = if delete { "DELETE" } else { "PUT" };
    let v = match call(base, token, &path, method, None).await {
        Err(ApiError::Http(404)) => {
            // The server lazily restores persisted tasks on its first list request.
            if !tasks(base, token).await?.iter().any(|t| t.id == id) {
                return if delete {
                    Ok(())
                } else {
                    Err(ApiError::Http(404))
                };
            }
            call(base, token, &path, method, None).await?
        }
        result => result?,
    };
    if v["message"].is_string() || v["task"]["id"].is_string() {
        Ok(())
    } else {
        Err(ApiError::BadResponse("实例未确认任务操作".into()))
    }
}
fn safe_segment(s: &str) -> bool {
    !s.is_empty() && s != "." && s != ".." && !s.contains(['/', '\\', ':', '\0'])
}
pub fn playlist(base: &str, source: &str, id: &str, index: usize) -> Option<String> {
    if !safe_segment(source) || !safe_segment(id) {
        return None;
    }
    Some(api_url(
        base,
        &format!(
            "api/offline-download/local/{}/{}/{index}/playlist.m3u8",
            encode_query(source),
            encode_query(id)
        ),
    ))
}
