use crate::{account::account_json, api_transport::ApiError};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Document {
    pub content: String,
    pub url: String,
    pub proxy: String,
    pub automatic: bool,
    pub last: String,
}
pub async fn load(base: &str, token: &str) -> Result<Document, ApiError> {
    let response = account_json(base, token, "api/admin/config", "GET", None).await?;
    if response["Role"] != "owner" {
        return Err(ApiError::Forbidden);
    }
    let c = &response["Config"];
    let subscription = &c["ConfigSubscribtion"];
    Ok(Document {
        content: match &c["ConfigFile"] {
            Value::Null => String::new(),
            Value::String(content) => content.clone(),
            _ => return Err(ApiError::BadResponse("配置原文字段格式异常".into())),
        },
        url: subscription["URL"].as_str().unwrap_or_default().into(),
        proxy: subscription["Proxy"].as_str().unwrap_or_default().into(),
        automatic: subscription["AutoUpdate"] == true,
        last: subscription["LastCheck"]
            .as_str()
            .unwrap_or_default()
            .into(),
    })
}
pub fn validate(data: &str) -> Result<(), ApiError> {
    let doc: Value = serde_json::from_str(data).map_err(|e| {
        ApiError::BadResponse(format!("JSON 第 {} 行，第 {} 列有误", e.line(), e.column()))
    })?;
    if !doc.is_object() {
        return Err(ApiError::BadResponse("根节点应为配置对象".into()));
    }
    Ok(())
}
fn address(raw: &str) -> bool {
    url::Url::parse(raw).is_ok_and(|u| matches!(u.scheme(), "https" | "http") && u.host().is_some())
}
pub async fn fetch(base: &str, token: &str, url: &str, proxy: &str) -> Result<String, ApiError> {
    if !address(url) || (!proxy.is_empty() && !address(proxy)) {
        return Err(ApiError::BadResponse(
            "请输入 HTTP 或 HTTPS 订阅与代理地址".into(),
        ));
    }
    let data = account_json(
        base,
        token,
        "api/admin/config_subscription/fetch",
        "POST",
        Some(json!({"url":url,"proxy":proxy})),
    )
    .await?;
    let content = data["configContent"]
        .as_str()
        .ok_or_else(|| ApiError::BadResponse("订阅未返回配置内容".into()))?;
    validate(content)?;
    Ok(content.into())
}
pub async fn save(
    base: &str,
    token: &str,
    before: &Document,
    after: &Document,
) -> Result<Document, ApiError> {
    validate(&after.content)?;
    if (!after.url.is_empty() && !address(&after.url))
        || (!after.proxy.is_empty() && !address(&after.proxy))
    {
        return Err(ApiError::BadResponse("订阅或代理地址格式错误".into()));
    }
    if load(base, token).await? != *before {
        return Err(ApiError::BadResponse(
            "配置或订阅已变化，请重新读取后合并草稿".into(),
        ));
    }
    super::admin::checked(account_json(base,token,"api/admin/config_file","POST",Some(json!({
        "configFile":after.content,"subscriptionUrl":after.url,"autoUpdate":after.automatic,"proxy":after.proxy,"lastCheckTime":before.last
    }))).await?)?;
    load(base, token).await
}
