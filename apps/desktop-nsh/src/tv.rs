use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    account::account_json,
    api_transport::{ApiError, raw, request},
    model::api_url,
};

#[derive(Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub device_id: String,
    pub device_name: String,
    #[serde(default)]
    pub title: Option<String>,
    pub current_path: String,
}

pub struct TelevisionReceiver {
    pub socket: std::sync::Arc<crate::rooms::Socket>,
    pub events: tokio::sync::mpsc::Receiver<(String, Value)>,
    id: String,
}
impl TelevisionReceiver {
    pub async fn register(base: &str, token: &str) -> Result<Self, String> {
        use ring::rand::{SecureRandom, SystemRandom};
        let mut nonce = [0; 16];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| "无法生成电视标识")?;
        let id = nonce.iter().map(|n| format!("{n:02x}")).collect::<String>();
        let endpoint = crate::rooms::Endpoint::new(base, json!({"token":token}))?;
        let (socket, events) = crate::rooms::Socket::open(endpoint).await?;
        let result=socket.ask("tv-remote:register-tv",Some(&json!({
            "deviceId":id,"deviceName":"MoonTVPlus Windows","currentPath":"/tv","title":"大屏"
        }))).await?;
        if result["success"] != true {
            return Err("实例未确认电视注册".into());
        }
        Ok(Self { socket, events, id })
    }
    pub fn state(&self, path: &str, title: &str) -> Result<(), String> {
        self.socket.emit(
            "tv-remote:tv-state",
            Some(&json!({"deviceId":self.id,"currentPath":path,"title":title})),
        )
    }
    pub fn id(&self) -> &str {
        &self.id
    }
}

pub async fn devices(base: &str, token: &str) -> Result<Vec<Device>, ApiError> {
    let mut response = account_json(base, token, "api/tv-remote/devices", "GET", None).await?;
    serde_json::from_value(response["devices"].take())
        .map_err(|_| ApiError::BadResponse("实例没有返回设备列表".into()))
}

pub async fn command(
    base: &str,
    token: &str,
    device: &str,
    text: bool,
    command: Value,
) -> Result<(), ApiError> {
    if device.is_empty() {
        return Err(ApiError::BadResponse("请先选择目标电视".into()));
    }
    let path = if text {
        "api/tv-remote/text"
    } else {
        "api/tv-remote/key"
    };
    let reply = account_json(
        base,
        token,
        path,
        "POST",
        Some(json!({"deviceId":device,"command":command})),
    )
    .await;
    match reply {
        Ok(v) if v["success"] == true => Ok(()),
        Ok(_) | Err(ApiError::Http(404)) => Err(ApiError::BadResponse(
            "电视已离线或遥控服务未启动，请刷新设备".into(),
        )),
        Err(e) => Err(e),
    }
}

pub async fn personal_subscription(
    base: &str,
    token: &str,
    reset: bool,
    ad: bool,
    content: bool,
) -> Result<String, ApiError> {
    let (endpoint, method) = if reset {
        ("api/user/tvbox-token/reset", "POST")
    } else {
        ("api/user/tvbox-token", "GET")
    };
    let result = account_json(base, token, endpoint, method, None).await?;
    let personal = result["token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::BadResponse("实例没有返回个人订阅凭据".into()))?;
    let mut link = url::Url::parse(&api_url(base, "api/tvbox/subscribe"))
        .map_err(|_| ApiError::BadResponse("实例地址无效".into()))?;
    {
        let mut pairs = link.query_pairs_mut();
        pairs.append_pair("token", personal);
        if ad {
            pairs.append_pair("adFilter", "true");
        }
        if content {
            pairs.append_pair("yellowFilter", "true");
        }
    }
    // A rejected subscription must never invalidate the user's login cookie.
    let response = raw(request(link.to_string(), ""), 20).await?;
    if response.status() != 200 {
        return Err(ApiError::BadResponse(format!(
            "个人订阅不可读取（HTTP {}），请检查实例是否启用订阅",
            response.status()
        )));
    }
    let document: Value = serde_json::from_str(response.text())
        .map_err(|_| ApiError::BadResponse("个人订阅响应格式异常".into()))?;
    if !document["sites"].is_array() || !document["lives"].is_array() {
        return Err(ApiError::BadResponse("个人订阅缺少片源或直播列表".into()));
    }
    Ok(link.to_string())
}
