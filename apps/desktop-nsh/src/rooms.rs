use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};
use url::Url;
use windows::{
    Foundation::{TypedEventHandler, Uri},
    Networking::Sockets::{
        MessageWebSocket, MessageWebSocketMessageReceivedEventArgs, SocketMessageType,
    },
    Storage::Streams::DataWriter,
    core::HSTRING,
};
type Result<T> = std::result::Result<T, String>;
type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>;
#[derive(Clone)]
pub struct Endpoint {
    url: String,
    auth: Value,
}
impl Endpoint {
    pub fn new(base: &str, auth: Value) -> Result<Self> {
        let mut u = Url::parse(base).map_err(|_| "观影室地址无效")?;
        let scheme = match u.scheme() {
            "https" | "wss" => "wss",
            "http" | "ws" => "ws",
            _ => return Err("不支持的观影室协议".into()),
        };
        if !u.username().is_empty() || u.password().is_some() || u.host().is_none() {
            return Err("观影室地址无效".into());
        }
        u.set_scheme(scheme).map_err(|_| "观影室协议无效")?;
        u.set_path("/socket.io/");
        u.set_fragment(None);
        u.set_query(Some("EIO=4&transport=websocket"));
        Ok(Self {
            url: u.into(),
            auth,
        })
    }
}
pub async fn endpoint(base: &str, token: &str) -> Result<Endpoint> {
    let config = crate::api::server_config(base)
        .await
        .map_err(|e| e.message())?;
    let room = &config["WatchRoom"];
    if room["enabled"] != true {
        return Err("此实例未启用观影室".into());
    }
    if room["serverType"] != "external" {
        return Endpoint::new(base, json!({}));
    }
    let target = room["externalServerUrl"]
        .as_str()
        .ok_or("实例缺少外部房间地址")?;
    let data = crate::account::account_json(base, token, "api/watch-room-auth", "GET", None)
        .await
        .map_err(|e| e.message())?;
    let mut auth = json!({});
    for (field, key) in [("externalServerAuth", "token"), ("externalAppId", "appId")] {
        if let Some(v) = data[field].as_str().filter(|v| !v.is_empty()) {
            auth[key] = json!(v);
        }
    }
    Endpoint::new(target, auth)
}
pub struct Socket {
    socket: MessageWebSocket,
    out: mpsc::Sender<String>,
    pending: Pending,
    next: AtomicU64,
    pub id: String,
}
impl Drop for Socket {
    fn drop(&mut self) {
        let _ = self.socket.CloseWithStatus(1000, &HSTRING::from("leave"));
        self.pending.lock().unwrap().clear();
    }
}
fn win(e: windows::core::Error) -> String {
    format!("Windows 观影室连接失败（{}）", e.code())
}
async fn send(writer: &DataWriter, frame: &str) -> Result<()> {
    writer.WriteString(&HSTRING::from(frame)).map_err(win)?;
    tokio::time::timeout(Duration::from_secs(8), writer.StoreAsync().map_err(win)?)
        .await
        .map_err(|_| "发送超时")?
        .map_err(win)?;
    Ok(())
}
fn parse_packet(data: &str) -> Option<(Option<u64>, Value)> {
    let pos = data.find('[')?;
    Some((
        if pos == 0 {
            None
        } else {
            Some(data[..pos].parse().ok()?)
        },
        serde_json::from_str(&data[pos..]).ok()?,
    ))
}
impl Socket {
    pub async fn open(target: Endpoint) -> Result<(Arc<Self>, mpsc::Receiver<(String, Value)>)> {
        let socket = MessageWebSocket::new().map_err(win)?;
        let ctrl = socket.Control().map_err(win)?;
        ctrl.SetMessageType(SocketMessageType::Utf8).map_err(win)?;
        ctrl.SetMaxMessageSize(1024 * 1024).map_err(win)?;
        let (raw_tx, mut raw_rx) = mpsc::channel::<Option<String>>(256);
        let on_frame = raw_tx.clone();
        let overflow = socket.clone();
        let event =
            TypedEventHandler::<MessageWebSocket, MessageWebSocketMessageReceivedEventArgs>::new(
                move |_, args| {
                    if let Some(args) = args.as_ref() {
                        let reader = args.GetDataReader()?;
                        let len = reader.UnconsumedBufferLength()?;
                        let message = reader.ReadString(len)?.to_string_lossy();
                        if on_frame.try_send(Some(message)).is_err() {
                            let _ = overflow.CloseWithStatus(1009, &HSTRING::from("capacity"));
                        }
                    }
                    Ok(())
                },
            );
        let received = socket.MessageReceived(&event).map_err(win)?;
        let close = socket
            .Closed(&TypedEventHandler::new(move |_, _| {
                let _ = raw_tx.try_send(None);
                Ok(())
            }))
            .map_err(win)?;
        let uri = Uri::CreateUri(&HSTRING::from(target.url)).map_err(win)?;
        let writer =
            DataWriter::CreateDataWriter(&socket.OutputStream().map_err(win)?).map_err(win)?;
        let handshake = async {
            socket.ConnectAsync(&uri).map_err(win)?.await.map_err(win)?;
            let first = raw_rx.recv().await.flatten().ok_or("连接已结束")?;
            if !first.starts_with('0') {
                return Err("服务未提供 Engine.IO v4".to_owned());
            }
            send(&writer, &format!("40{}", target.auth)).await?;
            loop {
                let message = raw_rx.recv().await.flatten().ok_or("服务拒绝了房间连接")?;
                if let Some(s) = message.strip_prefix("40") {
                    let payload: Value = serde_json::from_str(s).map_err(|_| "握手响应无效")?;
                    return payload["sid"]
                        .as_str()
                        .map(str::to_owned)
                        .ok_or("握手缺少连接编号".into());
                }
                if message == "2" {
                    send(&writer, "3").await?;
                }
                if message.starts_with("44") {
                    return Err("房间服务鉴权失败".into());
                }
            }
        };
        let id = match tokio::time::timeout(Duration::from_secs(12), handshake).await {
            Ok(Ok(id)) => id,
            err => {
                let _ = socket.RemoveMessageReceived(received);
                let _ = socket.RemoveClosed(close);
                let _ = socket.Close();
                return Err(err
                    .ok()
                    .and_then(|r| r.err())
                    .unwrap_or_else(|| "房间握手超时".into()));
            }
        };
        let (out, mut outgoing) = mpsc::channel::<String>(96);
        let (events, rx) = mpsc::channel(128);
        let pending: Pending = Default::default();
        let responses = pending.clone();
        let transport = socket.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(10));
            loop {
                tokio::select! {
                    packet=raw_rx.recv()=>{
                        let Some(Some(frame))=packet else{break};
                        if frame=="2"{if send(&writer,"3").await.is_err(){break}continue}
                        if frame=="1" || frame=="41"{break}
                        if let Some(data)=frame.strip_prefix("43") && let Some((Some(id),v))=parse_packet(data){
                            if let Some(reply)=responses.lock().unwrap().remove(&id){let _=reply.send(v[0].clone());}
                        }else if let Some(data)=frame.strip_prefix("42") && let Some((_,v))=parse_packet(data) && let Some(name)=v[0].as_str()
                            && events.try_send((name.into(),v[1].clone())).is_err(){break}
                    }
                    frame=outgoing.recv()=>{let Some(frame)=frame else{break};if send(&writer,&frame).await.is_err(){break}}
                    _=tick.tick()=>{if send(&writer,"42[\"heartbeat\"]").await.is_err(){break}}
                }
            }
            let _ = transport.RemoveMessageReceived(received);
            let _ = transport.RemoveClosed(close);
            let _ = transport.Close();
            responses.lock().unwrap().clear();
        });
        Ok((
            Arc::new(Self {
                socket,
                out,
                pending,
                next: AtomicU64::new(1),
                id,
            }),
            rx,
        ))
    }
    pub fn emit(&self, event: &str, data: Option<&Value>) -> Result<()> {
        let mut args = vec![json!(event)];
        args.extend(data.cloned());
        self.out
            .try_send(format!("42{}", Value::Array(args)))
            .map_err(|_| "连接已结束或发送队列已满".into())
    }
    pub async fn ask(&self, event: &str, data: Option<&Value>) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        let mut args = vec![json!(event)];
        args.extend(data.cloned());
        self.pending.lock().unwrap().insert(id, tx);
        let result = async {
            self.out
                .try_send(format!("42{id}{}", Value::Array(args)))
                .map_err(|_| "连接已结束或发送队列已满")?;
            tokio::time::timeout(Duration::from_secs(12), rx)
                .await
                .map_err(|_| "房间回执超时")?
                .map_err(|_| "房间已断开".to_owned())
        }
        .await;
        self.pending.lock().unwrap().remove(&id);
        let value = result?;
        if value["success"] == false {
            return Err(value["error"].as_str().unwrap_or("房间操作失败").into());
        }
        Ok(value)
    }
}
