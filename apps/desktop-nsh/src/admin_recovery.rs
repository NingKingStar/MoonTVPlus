use crate::{
    account::account_json,
    api_transport::{self, ApiError},
    model::api_url,
    session_store,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Reload,
    Reset,
    Restore,
    Migrate,
}
impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::Reload => "重载配置",
            Self::Reset => "重置配置",
            Self::Restore => "恢复配置",
            Self::Migrate => "迁移旧账号",
        }
    }
}
async fn read_config(base: &str, token: &str, migration: bool) -> Result<Value, ApiError> {
    let path = if migration {
        "api/admin/config?legacyUsers=1"
    } else {
        "api/admin/config"
    };
    let r = account_json(base, token, path, "GET", None).await?;
    if r["Role"] != "owner" {
        return Err(ApiError::Forbidden);
    }
    if !r["Config"].is_object() {
        return Err(ApiError::BadResponse("配置读取不完整".into()));
    }
    if migration && r["legacyCredentialMigration"].as_bool() != Some(true) {
        return Err(ApiError::BadResponse(
            "此实例未提供可核验的旧账号迁移".into(),
        ));
    }
    Ok(r["Config"].clone())
}
async fn config(base: &str, token: &str) -> Result<Value, ApiError> {
    read_config(base, token, false).await
}
fn digest(c: &Value) -> String {
    format!("{:x}", Sha256::digest(c.to_string().as_bytes()))
}
pub async fn preview(base: &str, token: &str) -> Result<String, ApiError> {
    Ok(digest(&config(base, token).await?))
}
pub async fn migration_preview(base: &str, token: &str) -> Result<String, ApiError> {
    let c = read_config(base, token, true).await?;
    if !c["UserConfig"]["Users"]
        .as_array()
        .is_some_and(|users| users.iter().any(|u| u["role"] != "owner"))
    {
        return Err(ApiError::BadResponse("没有需要迁移的旧账号".into()));
    }
    Ok(format!("legacy:{}", digest(&c)))
}
pub async fn backup(
    base: &str,
    token: &str,
    profile: &str,
    expected: &str,
) -> Result<String, ApiError> {
    let legacy = expected.strip_prefix("legacy:");
    let current = read_config(base, token, legacy.is_some()).await?;
    if digest(&current) != legacy.unwrap_or(expected) {
        return Err(ApiError::BadResponse("配置已有变化，请重新预览".into()));
    }
    let bytes = json!({"instance":base,"profile":profile,"config":current}).to_string();
    session_store::protect(bytes.as_bytes())
        .map(|b| session_store::to_hex(&b))
        .ok_or(ApiError::BadResponse("Windows 未能保护配置副本".into()))
}
fn recover(blob: &str, base: &str, profile: &str) -> Result<Value, ApiError> {
    let r: Value = session_store::from_hex(blob)
        .and_then(|b| session_store::unprotect(&b))
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or(ApiError::BadResponse("无法解密本机配置副本".into()))?;
    if r["instance"] != base || r["profile"] != profile || !r["config"].is_object() {
        return Err(ApiError::BadResponse("配置副本不属于当前实例和账号".into()));
    }
    Ok(r["config"].clone())
}
pub async fn execute(
    base: &str,
    token: &str,
    profile: &str,
    action: Action,
    expected: &str,
    sealed: Option<&str>,
) -> Result<(), ApiError> {
    let current = read_config(base, token, action == Action::Migrate).await?;
    let expected = expected.strip_prefix("legacy:").unwrap_or(expected);
    if digest(&current) != expected {
        return Err(ApiError::BadResponse("实例配置已变化，请重新预览".into()));
    }
    let path = match action {
        Action::Reload => "api/admin/reload",
        Action::Reset => "api/admin/reset",
        Action::Restore => "api/admin/config",
        Action::Migrate => "api/admin/migrate-users",
    };
    let mut req = api_transport::request(api_url(base, path), token);
    req.replay = false;
    if action != Action::Reload {
        let saved = recover(
            sealed.ok_or_else(|| ApiError::BadResponse("需要本机加密副本".into()))?,
            base,
            profile,
        )?;
        if action == Action::Restore {
            req.method = "POST".into();
            req.headers
                .push(("Content-Type".into(), "application/json".into()));
            req.body = saved.to_string().into_bytes();
        } else if saved != current {
            return Err(ApiError::BadResponse("副本与当前配置不一致".into()));
        }
    }
    let mut expected_users = Vec::new();
    if action == Action::Migrate {
        req.method = "POST".into();
        let rows = current["UserConfig"]["Users"]
            .as_array()
            .ok_or_else(|| ApiError::BadResponse("旧账号列表缺失".into()))?;
        req.headers
            .push(("Content-Type".into(), "application/json".into()));
        req.body = json!({"users": rows}).to_string().into_bytes();
        for row in rows.iter().filter(|r| r["role"] != "owner") {
            let user: crate::admin::User = serde_json::from_value(row.clone())
                .map_err(|_| ApiError::BadResponse("旧账号字段无法读取".into()))?;
            if user.username.is_empty() || !matches!(user.role.as_str(), "admin" | "user") {
                return Err(ApiError::BadResponse("存在无法核对角色的旧账号".into()));
            }
            let mut page = 1;
            let existing = loop {
                let r = crate::admin::users(base, token, page, &user.username).await?;
                if let Some(e) = r.users.into_iter().find(|u| u.username == user.username) {
                    break Some(e);
                }
                if page >= r.total_pages {
                    break None;
                }
                page += 1;
            };
            if let Some(mut existing) = existing {
                existing.banned |= user.banned;
                expected_users.push(existing);
            } else {
                expected_users.push(user);
            }
        }
        if expected_users.is_empty() {
            return Err(ApiError::BadResponse("没有需要迁移的旧账号".into()));
        }
    }
    let response = api_transport::send(req, 30).await?;
    crate::admin::checked(
        serde_json::from_str(response.text())
            .map_err(|_| ApiError::BadResponse("实例未返回管理操作回执".into()))?,
    )?;
    let now = config(base, token).await?;
    if action == Action::Restore && recover(sealed.unwrap_or_default(), base, profile)? != now {
        return Err(ApiError::BadResponse(
            "实例已执行恢复，但回读与备份不同，请检查配置自检结果".into(),
        ));
    }
    for user in expected_users {
        let read = crate::admin_access::user(base, token, &user.username).await?;
        if read != user {
            return Err(ApiError::BadResponse(format!(
                "{} 的迁移结果与预览不同，请核对加密副本",
                user.username
            )));
        }
    }
    Ok(())
}
