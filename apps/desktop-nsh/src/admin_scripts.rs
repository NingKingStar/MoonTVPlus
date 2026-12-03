use crate::{
    account::account_json,
    api_transport::{self, ApiError},
    model::api_url,
};
use serde_json::{Value, json};
const ENDPOINT: &str = "api/admin/source-script";
pub const HOOKS: [&str; 5] = [
    "getSources",
    "search",
    "recommend",
    "detail",
    "resolvePlayUrl",
];
pub async fn list(base: &str, token: &str) -> Result<(Vec<Value>, String), ApiError> {
    let mut r = account_json(base, token, ENDPOINT, "GET", None).await?;
    let entries = r["items"]
        .take()
        .as_array()
        .cloned()
        .ok_or_else(|| ApiError::BadResponse("片源脚本目录格式异常".into()))?;
    Ok((entries, r["template"].as_str().unwrap_or_default().into()))
}
pub async fn update(
    base: &str,
    token: &str,
    previous: &[Value],
    mut body: Value,
) -> Result<Value, ApiError> {
    let latest = list(base, token).await?.0;
    let action = body["action"].as_str().unwrap_or_default();
    let entries: Vec<&Value> = if action == "import" {
        body["items"]
            .as_array()
            .ok_or_else(|| ApiError::BadResponse("导入应为脚本数组".into()))?
            .iter()
            .collect()
    } else {
        vec![&body]
    };
    if entries.is_empty() {
        return Err(ApiError::BadResponse("尚未选择脚本".into()));
    }
    for record in entries {
        let by_id = record["id"].as_str().is_some_and(|v| !v.is_empty()) && action != "import";
        let field = if by_id { "id" } else { "key" };
        let matches = |r: &&Value| r[field] == record[field];
        let old = previous.iter().find(matches);
        if latest.iter().find(matches) != old
            || ((action == "delete" || action == "toggle_enabled") && old.is_none())
        {
            return Err(ApiError::BadResponse(
                "实例脚本已变化，请重新读取后核对".into(),
            ));
        }
        if matches!(action, "save" | "import")
            && ["key", "name", "code"]
                .iter()
                .any(|k| record[*k].as_str().is_none_or(|v| v.trim().is_empty()))
        {
            return Err(ApiError::BadResponse("脚本必须包含键、名称和代码".into()));
        }
        if action == "save" && !by_id && old.is_some() {
            return Err(ApiError::BadResponse(
                "同名键已存在，请从列表选择编辑".into(),
            ));
        }
    }
    let response = account_json(base, token, ENDPOINT, "POST", Some(body.take())).await?;
    if response["ok"] != true {
        return Err(ApiError::BadResponse("实例没有确认脚本变更".into()));
    }
    Ok(response)
}
pub async fn test(
    base: &str,
    token: &str,
    script: &Value,
    hook: &str,
    payload: &str,
    config: &str,
) -> Result<Value, ApiError> {
    if !HOOKS.contains(&hook) {
        return Err(ApiError::BadResponse("未知钩子".into()));
    }
    let parse = |s: &str| {
        serde_json::from_str::<Value>(s)
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| ApiError::BadResponse("参数和配置均须为 JSON 对象".into()))
    };
    let mut req = api_transport::request(api_url(base, ENDPOINT), token);
    req.method = "POST".into();
    req.headers
        .push(("Content-Type".into(), "application/json".into()));
    req.body=serde_json::to_vec(&json!({"action":"test","hook":hook,"payload":parse(payload)?,"configValues":parse(config)?,"key":script["key"],"name":script["name"],"code":script["code"]})).unwrap();
    let response = api_transport::send_with_status(req, 35).await?;
    if !matches!(response.status(), 200 | 400) {
        return Err(api_transport::status_error(response.status(), None));
    }
    serde_json::from_str(response.text())
        .map_err(|_| ApiError::BadResponse("脚本测试结果格式异常".into()))
}
