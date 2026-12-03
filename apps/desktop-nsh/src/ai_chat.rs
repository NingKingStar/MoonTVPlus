use crate::{
    api_transport::{self, ApiError},
    model::api_url,
    search_stream::Decoder,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{io::Read, time::Duration};
use tokio::sync::mpsc::{self, Receiver, Sender};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Message {
    pub role: String,
    pub content: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<Tool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub compressed_summaries: Vec<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Tool {
    pub name: String,
    pub args: Value,
    pub result: String,
    pub ok: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unmatched: bool,
}
pub enum Event {
    Text(String),
    Tool(Value),
    Summary(String),
    Done,
    Failure(String),
}
pub fn apply(message: &mut Message, event: Event) {
    match event {
        Event::Text(delta) => message.content.push_str(&delta),
        Event::Summary(text) => {
            message.tool_calls.clear();
            message.compressed_summaries.push(text);
        }
        Event::Tool(v) => {
            let name = v["name"].as_str().unwrap_or_default();
            if v["status"] == "start" {
                let repeated = message
                    .tool_calls
                    .iter_mut()
                    .filter(|t| t.name == name && t.ok.is_none())
                    .map(|t| t.unmatched = true)
                    .count()
                    > 0;
                message.tool_calls.push(Tool {
                    unmatched: repeated,
                    name: name.into(),
                    args: v["args"].clone(),
                    ..Default::default()
                });
            } else if let Some(row) = message
                .tool_calls
                .iter_mut()
                .find(|t| t.name == name && t.ok.is_none())
            {
                if row.unmatched {
                    row.args = Value::Null;
                }
                row.result = v["result"].as_str().unwrap_or_default().into();
                row.ok = Some(v["ok"] == true);
            }
        }
        _ => {}
    }
}

fn event(payload: &str) -> Result<Option<Event>, ApiError> {
    if payload.trim() == "[DONE]" {
        return Ok(Some(Event::Done));
    }
    let v: Value = serde_json::from_str(payload)
        .map_err(|_| ApiError::BadResponse("问片数据格式异常".into()))?;
    Ok(if let Some(err) = v["error"].as_str() {
        Some(Event::Failure(err.into()))
    } else if let Some(text) = v["text"].as_str() {
        Some(Event::Text(text.into()))
    } else if v["type"] == "tool" {
        Some(Event::Tool(v))
    } else if v["type"] == "context_compressed" {
        v["summary"].as_str().map(|s| Event::Summary(s.into()))
    } else {
        None
    })
}

pub fn open(
    base: &str,
    seed: &str,
    message: &str,
    context: Option<Value>,
    history: &[Message],
) -> Result<Receiver<Event>, ApiError> {
    // The instance emits parallel results by name only. Never replay a result
    // against guessed arguments when concurrent calls shared a tool name.
    let mut history = history.to_vec();
    for m in &mut history {
        m.tool_calls
            .retain(|tool| !tool.unmatched && tool.ok.is_some());
    }
    let body = json!({"message":message,"context":context,"history":history}).to_string();
    if body.len() > 2 * 1024 * 1024 {
        return Err(ApiError::BadResponse(
            "对话已超过 2 MiB，请开始新对话".into(),
        ));
    }
    let (tx, rx) = mpsc::channel(32);
    let base = base.to_owned();
    let seed = seed.to_owned();
    std::thread::Builder::new()
        .name("moontv-ai".into())
        .spawn(move || {
            if let Err(e) = receive(&base, &seed, &body, &tx) {
                let _ = tx.blocking_send(Event::Failure(e.message()));
            }
        })
        .map_err(|_| ApiError::Network("无法启动问片".into()))?;
    Ok(rx)
}
fn receive(base: &str, seed: &str, body: &str, tx: &Sender<Event>) -> Result<(), ApiError> {
    let token = api_transport::media_token(base, seed, None)?;
    if tx.is_closed() {
        return Ok(());
    }
    let url = api_url(base, "api/ai/chat");
    let agent = api_transport::proxy_agent_builder(&url)
        .redirects(0)
        .timeout(Duration::from_secs(120))
        .build();
    let response = agent
        .post(&url)
        .set("User-Agent", api_transport::USER_AGENT)
        .set("Authorization", &format!("Bearer {token}"))
        .set("Content-Type", "application/json")
        .set("Accept", "text/event-stream,application/json")
        .send_string(body)
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => api_transport::status_error(code, None),
            _ => ApiError::Network("无法连接问片服务".into()),
        })?;
    let sse = response
        .header("Content-Type")
        .is_some_and(|t| t.to_ascii_lowercase().contains("text/event-stream"));
    let mut reader = response.into_reader();
    const LIMIT: usize = 2 * 1024 * 1024;
    if !sse {
        let mut bytes = Vec::new();
        reader
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| ApiError::Network("问片响应中断".into()))?;
        if bytes.len() > LIMIT {
            return Err(ApiError::BadResponse("问片响应过大".into()));
        }
        let v: Value = serde_json::from_slice(&bytes)
            .map_err(|_| ApiError::BadResponse("问片响应格式异常".into()))?;
        let text = v["content"]
            .as_str()
            .ok_or_else(|| ApiError::BadResponse("缺少回答".into()))?;
        let _ = tx.blocking_send(Event::Text(text.into()));
        if let Some(s) = v["compressedSummary"].as_str() {
            let _ = tx.blocking_send(Event::Summary(s.into()));
        }
        let _ = tx.blocking_send(Event::Done);
        return Ok(());
    }
    let mut decoder = Decoder::new();
    let mut chunk = [0u8; 8192];
    let mut total = 0;
    while !tx.is_closed() {
        let n = reader
            .read(&mut chunk)
            .map_err(|_| ApiError::Network("问片流读取中断".into()))?;
        total += n;
        if total > LIMIT {
            return Err(ApiError::BadResponse("单次回答过大".into()));
        }
        let frames = if n == 0 {
            decoder.finish().into_iter().collect()
        } else {
            decoder.push(&chunk[..n])
        };
        for frame in frames {
            if let Some(ev) = event(&frame.data)? {
                let stop = matches!(ev, Event::Done | Event::Failure(_));
                if tx.blocking_send(ev).is_err() || stop {
                    return Ok(());
                }
            }
        }
        if n == 0 {
            return Err(ApiError::Network("问片流提前结束".into()));
        }
    }
    Ok(())
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Access {
    pub home: bool,
    pub details: bool,
    pub player: bool,
}
impl Access {
    pub fn from_config(v: &Value) -> Self {
        Self {
            player: v["AIEnabled"] == true && v["AIEnablePlayPageEntry"] == true,
            home: v["AIEnabled"] == true && v["AIEnableHomepageEntry"] == true,
            details: v["AIEnabled"] == true && v["AIEnableVideoCardEntry"] == true,
        }
    }
}
