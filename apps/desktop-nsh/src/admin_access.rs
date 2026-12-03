use crate::{account::account_json, admin, api_transport::ApiError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Group {
    pub name: String,
    pub enabled_apis: Vec<String>,
    pub permissions: Vec<String>,
}
#[derive(Clone, Default, PartialEq)]
pub struct Directory {
    pub groups: Vec<Group>,
    pub sources: Vec<(String, String)>,
}
pub async fn directory(base: &str, token: &str) -> Result<Directory, ApiError> {
    let r = account_json(base, token, "api/admin/config", "GET", None).await?;
    if !matches!(r["Role"].as_str(), Some("owner" | "admin")) {
        return Err(ApiError::Forbidden);
    }
    let cfg = &r["Config"];
    let tags = &cfg["UserConfig"]["Tags"];
    let groups = if tags.is_null() {
        Vec::new()
    } else {
        serde_json::from_value(tags.clone())
            .map_err(|_| ApiError::BadResponse("组目录格式无效".into()))?
    };
    let sources = cfg["SourceConfig"]
        .as_array()
        .ok_or_else(|| ApiError::BadResponse("片源目录格式无效".into()))?
        .iter()
        .filter_map(|s| Some((s["key"].as_str()?.into(), s["name"].as_str()?.into())))
        .collect();
    Ok(Directory { groups, sources })
}
fn conflict() -> ApiError {
    ApiError::BadResponse("权限已变化，请刷新核对后再保存".into())
}

pub async fn batch_members(
    base: &str,
    token: &str,
    names: &[String],
) -> Result<Vec<admin::User>, ApiError> {
    if names.is_empty() {
        return Err(ApiError::BadResponse("请先选择账号".into()));
    }
    let mut rows = Vec::new();
    for name in names {
        if !rows.iter().any(|r: &admin::User| &r.username == name) {
            rows.push(user(base, token, name).await?);
        }
    }
    Ok(rows)
}
pub async fn assign_batch(
    base: &str,
    token: &str,
    previous: &[admin::User],
    groups: &[String],
) -> Result<(), ApiError> {
    let names: Vec<_> = previous.iter().map(|u| u.username.clone()).collect();
    let before = batch_members(base, token, &names).await?;
    if before != previous {
        return Err(conflict());
    }
    let config = directory(base, token).await?;
    if groups
        .iter()
        .any(|name| !config.groups.iter().any(|g| &g.name == name))
    {
        return Err(conflict());
    }
    post(
        base,
        token,
        json!({"action":"batchUpdateUserGroups","usernames":names,"userGroups":groups}),
    )
    .await?;
    let after = batch_members(base, token, &names).await?;
    if after.iter().any(|u| u.tags != groups) {
        return Err(conflict());
    }
    Ok(())
}
async fn post(base: &str, token: &str, body: Value) -> Result<(), ApiError> {
    admin::checked(account_json(base, token, "api/admin/user", "POST", Some(body)).await?)
}
pub async fn change_group(
    base: &str,
    token: &str,
    before: Option<&Group>,
    new: &Group,
    remove: bool,
) -> Result<Directory, ApiError> {
    if new.name.trim().is_empty()
        || before.is_some_and(|old| old.name != new.name)
        || (remove && before.is_none())
    {
        return Err(ApiError::BadResponse("组名称无效".into()));
    }
    let current = directory(base, token).await?;
    if current.groups.iter().find(|g| g.name == new.name) != before {
        return Err(conflict());
    }
    let action = if remove {
        "delete"
    } else if before.is_some() {
        "edit"
    } else {
        "add"
    };
    post(base,token,json!({"action":"userGroup","groupAction":action,"groupName":new.name,"enabledApis":new.enabled_apis,"permissions":new.permissions})).await?;
    let actual = directory(base, token).await?;
    let saved = actual.groups.iter().find(|g| g.name == new.name);
    if saved != if remove { None } else { Some(new) } {
        return Err(conflict());
    }
    Ok(actual)
}
pub async fn user(base: &str, token: &str, name: &str) -> Result<admin::User, ApiError> {
    let mut page = 1;
    loop {
        let response = admin::users(base, token, page, name).await?;
        if let Some(u) = response.users.into_iter().find(|u| u.username == name) {
            return Ok(u);
        }
        if page >= response.total_pages {
            return Err(ApiError::BadResponse("实例中没有此账号".into()));
        }
        page += 1;
    }
}
pub async fn assign(
    base: &str,
    token: &str,
    previous: &admin::User,
    groups: bool,
    choices: &[String],
) -> Result<admin::User, ApiError> {
    let current = user(base, token, &previous.username).await?;
    if current.role != previous.role
        || if groups {
            current.tags != previous.tags
        } else {
            current.enabled_apis != previous.enabled_apis
        }
    {
        return Err(conflict());
    }
    let body = if groups {
        json!({"action":"updateUserGroups","targetUsername":previous.username,"userGroups":choices})
    } else {
        json!({"action":"updateUserApis","targetUsername":previous.username,"enabledApis":choices})
    };
    post(base, token, body).await?;
    let saved = user(base, token, &previous.username).await?;
    if (if groups {
        &saved.tags
    } else {
        &saved.enabled_apis
    }) != choices
    {
        return Err(conflict());
    }
    Ok(saved)
}
