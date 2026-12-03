use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    api_transport::{ApiError, request, send},
    model::api_url,
};

pub(crate) async fn account_json(
    base: &str,
    token: &str,
    path: &str,
    method: &str,
    body: Option<Value>,
) -> Result<Value, ApiError> {
    account_json_timeout(base, token, path, method, body, 20).await
}

pub(crate) async fn account_json_timeout(
    base: &str,
    token: &str,
    path: &str,
    method: &str,
    body: Option<Value>,
    seconds: u64,
) -> Result<Value, ApiError> {
    let mut req = request(api_url(base, path), token);
    req.method = method.into();
    if let Some(body) = body {
        req.headers
            .push(("Content-Type".into(), "application/json".into()));
        req.body = body.to_string().into_bytes();
    }
    let response = send(req, seconds).await?;
    serde_json::from_str(response.text())
        .map_err(|_| ApiError::BadResponse("账号接口响应格式异常".into()))
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EmailSettings {
    pub email: String,
    pub email_notifications: bool,
}

pub async fn email_settings(base: &str, token: &str) -> Result<EmailSettings, ApiError> {
    serde_json::from_value(account_json(base, token, "api/user/email-settings", "GET", None).await?)
        .map_err(|_| ApiError::BadResponse("邮箱设置字段缺失".into()))
}
pub async fn save_email(
    base: &str,
    token: &str,
    settings: &EmailSettings,
) -> Result<EmailSettings, ApiError> {
    let result = account_json(
        base,
        token,
        "api/user/email-settings",
        "POST",
        Some(json!(settings)),
    )
    .await?;
    if result["success"] != true {
        return Err(ApiError::BadResponse("实例未确认保存".into()));
    }
    email_settings(base, token).await
}

pub async fn change_password(base: &str, token: &str, password: &str) -> Result<(), ApiError> {
    let result = account_json(
        base,
        token,
        "api/change-password",
        "POST",
        Some(json!({"newPassword":password})),
    )
    .await?;
    if result["ok"] == true {
        Ok(())
    } else {
        Err(ApiError::BadResponse("实例未确认修改密码".into()))
    }
}

#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub token_id: String,
    pub device_info: String,
    pub alias: Option<String>,
    pub last_used: u64,
    pub is_current: bool,
}
pub async fn devices(base: &str, token: &str) -> Result<Vec<Device>, ApiError> {
    let mut result = account_json(base, token, "api/auth/devices", "GET", None).await?;
    let mut rows: Vec<Device> = serde_json::from_value(result["devices"].take())
        .map_err(|_| ApiError::BadResponse("设备列表格式异常".into()))?;
    rows.sort_by_key(|d| (!d.is_current, std::cmp::Reverse(d.last_used)));
    Ok(rows)
}
pub async fn rename_device(base: &str, token: &str, id: &str, alias: &str) -> Result<(), ApiError> {
    account_json(
        base,
        token,
        "api/auth/devices",
        "PUT",
        Some(json!({"tokenId":id,"alias":alias})),
    )
    .await?;
    Ok(())
}
pub async fn revoke_device(base: &str, token: &str, id: &str) -> Result<(), ApiError> {
    if id.is_empty() {
        return Err(ApiError::BadResponse("设备标识缺失".into()));
    }
    let response = account_json(
        base,
        token,
        "api/auth/devices",
        "DELETE",
        Some(json!({"tokenId":id})),
    )
    .await?;
    if response["ok"] == true {
        Ok(())
    } else {
        Err(ApiError::BadResponse("实例未确认撤销设备".into()))
    }
}
pub async fn managed_devices(
    base: &str,
    token: &str,
    username: &str,
    id: Option<&str>,
) -> Result<Vec<Device>, ApiError> {
    if username.is_empty() {
        return Err(ApiError::BadResponse("目标用户名为空".into()));
    }
    let path = "api/admin/user-devices";
    if let Some(id) = id {
        if id.is_empty() {
            return Err(ApiError::BadResponse("设备标识为空".into()));
        }
        let reply = account_json(
            base,
            token,
            path,
            "DELETE",
            Some(json!({"username":username,"tokenId":id})),
        )
        .await?;
        if reply["ok"] != true {
            return Err(ApiError::BadResponse("实例未确认撤销设备".into()));
        }
    }
    let mut response = account_json(
        base,
        token,
        &format!("{path}?username={}", crate::model::encode_query(username)),
        "GET",
        None,
    )
    .await?;
    let mut rows: Vec<Device> = serde_json::from_value(response["devices"].take())
        .map_err(|_| ApiError::BadResponse("设备列表格式异常".into()))?;
    rows.sort_by_key(|d| (!d.is_current, std::cmp::Reverse(d.last_used)));
    Ok(rows)
}

#[derive(Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BotSettings {
    pub can_manage: bool,
    pub enabled: bool,
    pub problems: Vec<String>,
    pub bot_username: String,
    pub binding: Option<BotBinding>,
}
#[derive(Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BotBinding {
    pub telegram_username: Option<String>,
    pub notifications_enabled: bool,
}
#[derive(Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BindingCode {
    pub code: String,
    pub deep_link: String,
    pub expires_at: u64,
}
pub async fn bot_settings(base: &str, token: &str) -> Result<BotSettings, ApiError> {
    serde_json::from_value(account_json(base, token, "api/telegram/bind", "GET", None).await?)
        .map_err(|_| ApiError::BadResponse("机器人绑定状态格式异常".into()))
}
pub async fn manage_binding(
    base: &str,
    token: &str,
    notifications: Option<bool>,
) -> Result<(), ApiError> {
    let (method, body) = match notifications {
        Some(value) => ("PUT", Some(json!({"notificationsEnabled": value}))),
        None => ("DELETE", None),
    };
    account_json(base, token, "api/telegram/bind", method, body).await?;
    Ok(())
}

pub async fn binding_code(base: &str, token: &str) -> Result<BindingCode, ApiError> {
    let invalid = || ApiError::BadResponse("绑定码或链接异常".into());
    let code: BindingCode =
        serde_json::from_value(account_json(base, token, "api/telegram/bind", "POST", None).await?)
            .map_err(|_| invalid())?;
    let url = url::Url::parse(&code.deep_link).map_err(|_| invalid())?;
    if code.code.len() != 6
        || !code.code.bytes().all(|c| c.is_ascii_digit())
        || url.scheme() != "https"
        || url.host_str() != Some("t.me")
        || !url.username().is_empty()
        || url.password().is_some()
        || code.expires_at <= crate::api_transport::now_ms()
    {
        return Err(invalid());
    }
    Ok(code)
}

pub async fn register(
    base: &str,
    user: &str,
    password: &str,
    invite: &str,
) -> Result<(), ApiError> {
    let config = crate::api::server_config(base).await?;
    if config["StorageType"] == "localstorage" || config["EnableRegistration"] != true {
        return Err(ApiError::Unsupported("此实例未开放账号注册".into()));
    }
    if config["RegistrationRequireTurnstile"] == true {
        return Err(ApiError::Unsupported(
            "此实例要求在实例注册页完成人机验证".into(),
        ));
    }
    if !(3..=20).contains(&user.len())
        || !user.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
    {
        return Err(ApiError::BadResponse(
            "用户名须为 3–20 位字母、数字或下划线".into(),
        ));
    }
    if password.encode_utf16().count() < 6 {
        return Err(ApiError::BadResponse("密码至少需要 6 个字符".into()));
    }
    if config["RequireRegistrationInviteCode"] == true && invite.trim().is_empty() {
        return Err(ApiError::BadResponse("此实例要求邀请码".into()));
    }
    let result = account_json(
        base,
        "",
        "api/register",
        "POST",
        Some(json!({"username":user,"password":password,"inviteCode":invite.trim()})),
    )
    .await
    .map_err(|e| match e {
        ApiError::Http(409) => ApiError::BadResponse("用户名已存在或不可用".into()),
        ApiError::Http(400) => ApiError::BadResponse("注册被拒绝，请检查邀请码与账号格式".into()),
        other => other,
    })?;
    if result["ok"] == true {
        Ok(())
    } else {
        Err(ApiError::BadResponse("实例未确认注册".into()))
    }
}

#[derive(Clone, PartialEq)]
pub struct Challenge {
    pub chat: crate::ai_chat::Access,
    pub token: String,
    pub link: String,
    pub expires: u64,
    pub telegram: bool,
    pub storage: String,
    pub downloads: bool,
    pub tv_mode: bool,
}

pub async fn create_challenge(base: &str, telegram: bool) -> Result<Challenge, ApiError> {
    let config = crate::api::server_config(base).await?;
    if telegram && config["EnableTelegramLogin"] != true {
        return Err(ApiError::Unsupported("此实例未启用 Telegram 登录".into()));
    }
    let path = if telegram {
        "api/telegram/login/create"
    } else {
        "api/auth/qr/create"
    };
    let data = account_json(base, "", path, "POST", None).await?;
    let invalid = || ApiError::BadResponse("实例返回了无效的登录挑战".into());
    let token = data["token"]
        .as_str()
        .filter(|v| !v.is_empty())
        .ok_or_else(invalid)?
        .to_owned();
    let link = if telegram {
        let link =
            url::Url::parse(data["deepLink"].as_str().unwrap_or("")).map_err(|_| invalid())?;
        if link.scheme() != "https"
            || link.host_str() != Some("t.me")
            || !link.username().is_empty()
            || link.password().is_some()
        {
            return Err(invalid());
        }
        link.to_string()
    } else {
        // The instance may see a private reverse-proxy host. Use the same public base the user chose.
        api_url(
            base,
            &format!("qr-login?token={}", crate::model::encode_query(&token)),
        )
    };
    Ok(Challenge {
        chat: crate::ai_chat::Access::from_config(&config),
        token,
        link,
        telegram,
        expires: data["expiresAt"].as_u64().ok_or_else(invalid)?,
        downloads: config["EnableOfflineDownload"] == true,
        tv_mode: config["TVModeEnabled"].as_bool().unwrap_or(true),
        storage: config["StorageType"].as_str().ok_or_else(invalid)?.into(),
    })
}
pub async fn cancel_challenge(base: &str, challenge: &Challenge) -> Result<(), ApiError> {
    if !challenge.telegram {
        account_json(
            base,
            "",
            "api/auth/qr/cancel",
            "POST",
            Some(json!({"token":challenge.token})),
        )
        .await?;
    }
    Ok(())
}
pub enum LoginStatus {
    Waiting(bool),
    Confirmed(crate::api::Login),
    Ended,
}
pub async fn poll_challenge(base: &str, c: &Challenge) -> Result<LoginStatus, ApiError> {
    let path = if c.telegram {
        "api/telegram/login/status"
    } else {
        "api/auth/qr/status"
    };
    let reply = send(
        request(
            api_url(
                base,
                &format!("{path}?token={}", crate::model::encode_query(&c.token)),
            ),
            "",
        ),
        15,
    )
    .await?;
    let data: Value = serde_json::from_str(reply.text())
        .map_err(|_| ApiError::BadResponse("登录状态格式异常".into()))?;
    match data["status"].as_str() {
        Some("pending") => Ok(LoginStatus::Waiting(false)),
        Some("scanned") => Ok(LoginStatus::Waiting(true)),
        Some("expired" | "used" | "cancelled") => Ok(LoginStatus::Ended),
        Some("confirmed") => {
            let raw = reply.auth_cookie.ok_or(ApiError::Unauthorized)?;
            let token = if crate::api_transport::token_metadata(&raw).is_some() {
                raw
            } else {
                percent_encoding::percent_decode_str(&raw)
                    .decode_utf8()
                    .map_err(|_| ApiError::Unauthorized)?
                    .into_owned()
            };
            let username = crate::api_transport::token_metadata(&token)
                .and_then(|v| {
                    v["username"]
                        .as_str()
                        .filter(|v| !v.is_empty())
                        .map(str::to_owned)
                })
                .ok_or(ApiError::Unauthorized)?;
            Ok(LoginStatus::Confirmed(crate::api::Login {
                chat: c.chat,
                username,
                token,
                storage: c.storage.clone(),
                server_downloads: c.downloads,
                tv_mode: c.tv_mode,
            }))
        }
        _ => Err(ApiError::BadResponse("实例未返回可识别的登录状态".into())),
    }
}
