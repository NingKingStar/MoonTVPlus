use crate::{account::account_json, api_transport::ApiError, model::encode_query};
use serde::Deserialize;
use serde_json::{Value, json};
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct User {
    pub username: String,
    pub role: String,
    pub banned: bool,
    pub tags: Vec<String>,
    #[serde(rename = "enabledApis")]
    pub enabled_apis: Vec<String>,
}
#[derive(Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Users {
    pub users: Vec<User>,
    pub page: usize,
    pub total: usize,
    pub total_pages: usize,
}
pub async fn users(base: &str, token: &str, page: usize, query: &str) -> Result<Users, ApiError> {
    serde_json::from_value(
        account_json(
            base,
            token,
            &format!(
                "api/admin/users?page={}&limit=20&search={}",
                page.max(1),
                encode_query(query)
            ),
            "GET",
            None,
        )
        .await?,
    )
    .map_err(|_| ApiError::BadResponse("账号分页格式异常".into()))
}
pub async fn user_action(
    base: &str,
    token: &str,
    action: &str,
    user: &str,
    password: &str,
) -> Result<(), ApiError> {
    if user.trim().is_empty()
        || !matches!(
            action,
            "add" | "changePassword" | "ban" | "unban" | "setAdmin" | "cancelAdmin" | "deleteUser"
        )
    {
        return Err(ApiError::BadResponse("账号或操作无效".into()));
    }
    let mut body = json!({"action":action,"targetUsername":user});
    if matches!(action, "changePassword" | "add") {
        if password.is_empty() {
            return Err(ApiError::BadResponse("请输入新密码".into()));
        }
        body["targetPassword"] = json!(password);
    }
    checked(account_json(base, token, "api/admin/user", "POST", Some(body)).await?)
}
pub(crate) fn checked(value: Value) -> Result<(), ApiError> {
    if value["ok"] == true || value["success"] == true {
        Ok(())
    } else {
        Err(ApiError::BadResponse("实例未确认管理操作".into()))
    }
}
#[derive(Default, Clone, PartialEq)]
pub struct Overview {
    pub role: String,
    pub site: String,
    pub enabled_sources: usize,
    pub enabled_live: usize,
}
pub async fn overview(base: &str, token: &str) -> Result<Overview, ApiError> {
    let result = account_json(base, token, "api/admin/config", "GET", None).await?;
    let role = result["Role"]
        .as_str()
        .filter(|s| matches!(*s, "admin" | "owner"))
        .ok_or(ApiError::Forbidden)?;
    let config = &result["Config"];
    let count = |v: &Value| {
        v.as_array().map_or(0, |rows| {
            rows.iter().filter(|r| r["disabled"] != true).count()
        })
    };
    Ok(Overview {
        role: role.into(),
        site: config["SiteConfig"]["SiteName"]
            .as_str()
            .unwrap_or_default()
            .into(),
        enabled_sources: count(&config["SourceConfig"]),
        enabled_live: count(&config["LiveConfig"]),
    })
}
#[derive(Deserialize)]
pub struct Field {
    pub group: String,
    pub key: String,
    pub label: String,
    pub kind: String,
    pub options: Vec<String>,
}
pub fn fields() -> &'static [Field] {
    static FIELDS: std::sync::LazyLock<Vec<Field>> = std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!("admin-fields.json")).expect("checked admin field schema")
    });
    &FIELDS
}
impl Field {
    pub fn encode(&self, text: &str) -> Result<Value, ApiError> {
        let invalid = || ApiError::BadResponse(format!("{} 的输入格式无效", self.label));
        match self.kind.as_str() {
            "number" => serde_json::from_str::<serde_json::Number>(text.trim())
                .map(Value::Number)
                .map_err(|_| invalid()),
            "bool" => text.parse::<bool>().map(Value::Bool).map_err(|_| invalid()),
            "enum" if !self.options.iter().any(|s| s == text) => Err(invalid()),
            "list" => Ok(json!(
                text.lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            )),
            _ => Ok(json!(text)),
        }
    }
    fn read<'a>(&self, data: &'a Value) -> &'a Value {
        self.key.split('.').fold(data, |v, k| &v[k])
    }
    fn write(&self, data: &mut Value, value: Value) {
        let mut dst = data;
        for part in self.key.split('.') {
            dst = &mut dst[part];
        }
        *dst = value;
    }
    pub fn display(&self, v: &Value) -> String {
        if v.is_null() {
            return String::new();
        }
        if self.kind == "secret" {
            return if v.as_str().unwrap_or("").is_empty() {
                String::new()
            } else {
                "••••••".into()
            };
        }
        if let Some(s) = v.as_str() {
            s.into()
        } else if let Some(rows) = v.as_array() {
            rows.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            v.to_string()
        }
    }
}
#[derive(Clone, Default, PartialEq)]
pub struct DisplayField {
    pub value: String,
    pub fingerprint: String,
}
fn fingerprint(v: &Value) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(v.to_string().as_bytes()))
}
fn group_path(group: &str) -> Result<&'static str, ApiError> {
    match group {
        "SiteConfig" => Ok("site"),
        "ThemeConfig" => Ok("theme"),
        "AIConfig" => Ok("ai"),
        "EmailConfig" => Ok("email"),
        "TelegramConfig" => Ok("telegram"),
        _ => Err(ApiError::Unsupported("未知管理分组".into())),
    }
}
async fn read_group(base: &str, token: &str, group: &str) -> Result<Value, ApiError> {
    group_path(group)?;
    let mut data = account_json(base, token, "api/admin/config", "GET", None).await?;
    if !matches!(data["Role"].as_str(), Some("owner" | "admin")) {
        return Err(ApiError::Forbidden);
    }
    Ok(data["Config"][group].take())
}
pub async fn display_group(
    base: &str,
    token: &str,
    group: &str,
) -> Result<std::collections::BTreeMap<String, DisplayField>, ApiError> {
    let value = read_group(base, token, group).await?;
    Ok(fields()
        .iter()
        .filter(|f| f.group == group)
        .map(|f| {
            let v = f.read(&value);
            (
                f.key.clone(),
                DisplayField {
                    value: f.display(v),
                    fingerprint: fingerprint(v),
                },
            )
        })
        .collect())
}
pub async fn set_field(
    base: &str,
    token: &str,
    field: &Field,
    draft: &str,
    expected: &str,
) -> Result<(), ApiError> {
    if field.group == "ThemeConfig" && field.key == "cacheVersion" {
        return Err(ApiError::Unsupported("缓存版本由实例维护".into()));
    }
    let value = field.encode(draft)?;
    let mut current = read_group(base, token, &field.group).await?;
    if fingerprint(field.read(&current)) != expected {
        return Err(ApiError::BadResponse(
            "该字段已在其他设备变更，请刷新后重新编辑".into(),
        ));
    }
    field.write(&mut current, value.clone());
    let endpoint = group_path(&field.group)?;
    let body = if matches!(endpoint, "email" | "telegram") {
        json!({"action":"save","config":current})
    } else {
        current
    };
    checked(
        account_json(
            base,
            token,
            &format!("api/admin/{endpoint}"),
            "POST",
            Some(body),
        )
        .await?,
    )?;
    let result = read_group(base, token, &field.group).await?;
    if field.read(&result) != &value {
        return Err(ApiError::BadResponse(
            "实例已接收保存，但回读值与输入不同，请刷新核对".into(),
        ));
    }
    Ok(())
}

pub(crate) async fn post_once(
    base: &str,
    token: &str,
    path: &str,
    body: Value,
) -> Result<Value, ApiError> {
    let mut req = crate::api_transport::request(crate::model::api_url(base, path), token);
    req.method = "POST".into();
    req.replay = false;
    req.headers
        .push(("Content-Type".into(), "application/json".into()));
    req.body = body.to_string().into_bytes();
    let response = crate::api_transport::send(req, 30).await?;
    serde_json::from_str(response.text())
        .map_err(|_| ApiError::BadResponse("实例回执格式异常".into()))
}

pub async fn test_delivery(
    base: &str,
    token: &str,
    group: &str,
    target: &str,
) -> Result<(), ApiError> {
    let target = target.trim();
    let (path, body) = match group {
        "EmailConfig" => {
            if !target.contains('@')
                || target
                    .chars()
                    .any(|c| c.is_whitespace() || matches!(c, ',' | ';' | '<' | '>'))
            {
                return Err(ApiError::BadResponse("请输入单个收件邮箱".into()));
            }
            let config = read_group(base, token, group).await?;
            (
                "api/admin/email",
                json!({"action":"test","config":config,"testEmail":target}),
            )
        }
        "TelegramConfig" => {
            if target.is_empty()
                || target.len() > 128
                || !target
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '@' | '_' | '-'))
            {
                return Err(ApiError::BadResponse("请输入有效的 Chat ID".into()));
            }
            (
                "api/admin/telegram",
                json!({"action":"test","testChatId":target}),
            )
        }
        _ => return Err(ApiError::Unsupported("未知通知渠道".into())),
    };
    checked(post_once(base, token, path, body).await?)
}
pub async fn register_webhook(base: &str, token: &str) -> Result<(), ApiError> {
    checked(
        post_once(
            base,
            token,
            "api/admin/telegram",
            json!({"action":"set_webhook","origin":base.trim_end_matches('/')}),
        )
        .await?,
    )
}
const DISCOVERY_KEYS: [(&str, &str); 4] = [
    ("issuer", "OIDCIssuer"),
    ("authorization_endpoint", "OIDCAuthorizationEndpoint"),
    ("token_endpoint", "OIDCTokenEndpoint"),
    ("userinfo_endpoint", "OIDCUserInfoEndpoint"),
];
#[derive(Clone, PartialEq)]
pub struct Discovery {
    pub endpoints: Vec<(String, String)>,
    snapshot: String,
}
fn valid_provider_url(value: &str) -> bool {
    url::Url::parse(value).is_ok_and(|u| {
        u.has_host()
            && u.username().is_empty()
            && u.password().is_none()
            && u.fragment().is_none()
            && (u.scheme() == "https"
                || (u.scheme() == "http"
                    && matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))))
    })
}
pub async fn discover(base: &str, token: &str, issuer: &str) -> Result<Discovery, ApiError> {
    let issuer = issuer.trim().trim_end_matches('/');
    if !valid_provider_url(issuer) || issuer.contains('?') {
        return Err(ApiError::BadResponse("签发者需要有效的 HTTPS 地址".into()));
    }
    let snapshot = fingerprint(&read_group(base, token, "SiteConfig").await?);
    let data = post_once(
        base,
        token,
        "api/admin/oidc-discover",
        json!({"issuerUrl":issuer}),
    )
    .await?;
    if data["issuer"].as_str() != Some(issuer) {
        return Err(ApiError::BadResponse("返回的签发者与输入不同".into()));
    }
    let mut endpoints = Vec::new();
    for (name, key) in DISCOVERY_KEYS {
        let value = data[name]
            .as_str()
            .filter(|v| valid_provider_url(v))
            .ok_or_else(|| ApiError::BadResponse("提供方返回的端点不可用".into()))?;
        endpoints.push((key.into(), value.into()));
    }
    Ok(Discovery {
        endpoints,
        snapshot,
    })
}
pub async fn apply_discovery(
    base: &str,
    token: &str,
    discovery: &Discovery,
) -> Result<(), ApiError> {
    let mut site = read_group(base, token, "SiteConfig").await?;
    if fingerprint(&site) != discovery.snapshot {
        return Err(ApiError::BadResponse("站点设置有变化，请重新发现".into()));
    }
    for (key, value) in &discovery.endpoints {
        site[key] = json!(value);
    }
    checked(post_once(base, token, "api/admin/site", site).await?)?;
    let saved = read_group(base, token, "SiteConfig").await?;
    if discovery
        .endpoints
        .iter()
        .any(|(key, v)| saved[key].as_str() != Some(v))
    {
        return Err(ApiError::BadResponse("实例回读的端点与发现结果不同".into()));
    }
    Ok(())
}
