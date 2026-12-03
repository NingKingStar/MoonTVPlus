use super::*;
#[path = "room_display.rs"]
mod display;
use crate::rooms::{self, Socket};
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::mpsc;

type Events = mpsc::Receiver<(String, Value)>;
static CONNECTION: Mutex<Option<(u64, Arc<Socket>, Events)>> = Mutex::new(None);
#[derive(Clone, Default, PartialEq)]
pub struct RoomView {
    rooms: Vec<Value>,
    room: String,
    name: String,
    owner: bool,
    owner_id: String,
    screen_room: bool,
    sharing: bool,
    watching: bool,
    members: Vec<Value>,
    messages: Vec<Value>,
    pub follow: bool,
    busy: bool,
    online: bool,
    status: String,
    play: Value,
    pending: Option<(String, String, usize)>,
    serial: u64,
    seek: Option<(u64, f64)>,
    last_sent: u64,
    last_state: Value,
    reconnect: Option<(u8, u64)>,
    mic: bool,
    speaker: bool,
    direct: bool,
    direct_count: usize,
}
thread_local! {static SHELL:std::cell::Cell<Option<Owner>>=const{std::cell::Cell::new(None)};}
#[derive(Default)]
struct VoiceDevices {
    input: Option<(cpal::Stream, std::sync::mpsc::Receiver<Vec<u8>>)>,
    output: Option<(cpal::Stream, Arc<Mutex<crate::voice::Mixer>>)>,
    input_errors: Option<std::sync::mpsc::Receiver<String>>,
    output_errors: Option<std::sync::mpsc::Receiver<String>>,
    peer: Option<crate::room_peer::VoicePeer>,
    members: Vec<String>,
    ready: std::collections::BTreeSet<String>,
    input_name: String,
    output_name: String,
}
thread_local! {static VOICE:std::cell::RefCell<VoiceDevices>=Default::default();}
fn mute_devices() {
    VOICE.with_borrow_mut(|v| *v = Default::default());
}
fn toggle_voice(input: bool) {
    if socket().is_none() || !joined() {
        return;
    }
    let result = VOICE.with_borrow_mut(|v| -> Result<(bool, bool), String> {
        if input && v.input.is_some() {
            v.input = None;
            v.input_errors = None;
        } else if !input && v.output.is_some() {
            v.output = None;
            v.output_errors = None;
        } else {
            let (tx, rx) = std::sync::mpsc::channel();
            // Both streams report device removal through independent receivers.
            if input {
                let (send, packets) = std::sync::mpsc::sync_channel(8);
                v.input = Some((crate::voice::microphone(&v.input_name, send, tx)?, packets));
                v.input_errors = Some(rx);
            } else {
                let mix = Arc::new(Mutex::new(crate::voice::Mixer::default()));
                v.output = Some((crate::voice::speaker(&v.output_name, mix.clone(), tx)?, mix));
                v.output_errors = Some(rx);
            }
        }
        Ok((v.input.is_some(), v.output.is_some()))
    });
    match result {
        Ok((mic, speaker)) => model().update(|r| {
            r.mic = mic;
            r.speaker = speaker;
        }),
        Err(e) => message(format!("无法打开所选音频设备：{e}")),
    }
}
fn voice_tick() {
    VOICE.with_borrow_mut(|v| {
        if [&v.input_errors, &v.output_errors]
            .into_iter()
            .flatten()
            .any(|r| r.try_recv().is_ok())
        {
            *v = Default::default();
            model().update(|r| {
                r.mic = false;
                r.speaker = false;
                r.status = "音频设备已断开，重新选择后可开启".into();
            });
            return;
        }
        let room = model().get_untracked();
        let Some(s) = socket().filter(|_| !room.room.is_empty()) else {
            return;
        };
        if room.direct && (v.input.is_some() || v.output.is_some()) {
            if v.peer.is_none() {
                match crate::room_peer::VoicePeer::open(s.id.clone(), false) {
                    Ok(peer) => v.peer = Some(peer),
                    Err(_) => {
                        model().update(|r| {
                            r.direct = false;
                            r.status = "点对点组件不可用，已使用房间中转".into();
                        });
                    }
                }
            }
        } else {
            v.peer = None;
            v.ready.clear();
            v.members.clear();
        }
        if let Some(peer) = &mut v.peer {
            use crate::room_peer::{Input, Output};
            let ids: Vec<_> = room
                .members
                .iter()
                .filter_map(|m| m["id"].as_str())
                .filter(|id| *id != s.id)
                .map(str::to_owned)
                .collect();
            if ids != v.members && peer.send(Input::Members(ids.clone())) {
                v.ready.retain(|id| ids.contains(id));
                v.members = ids;
            }
            while let Ok(out) = peer.output.try_recv() {
                match out {
                    Output::Signal(k, data) => {
                        if data["targetUserId"]
                            .as_str()
                            .is_some_and(|id| v.members.iter().any(|m| m == id))
                        {
                            let _ = s.emit(k, Some(&data));
                        }
                    }
                    Output::Ready(id, value) => {
                        if value && v.members.contains(&id) {
                            v.ready.insert(id);
                        } else {
                            v.ready.remove(&id);
                        }
                    }
                    Output::Audio(id, pcm) => {
                        if v.members.contains(&id)
                            && let Some((_, mix)) = &v.output
                            && let Ok(mut m) = mix.lock()
                        {
                            m.receive_pcm(&id, &pcm);
                        }
                    }
                }
            }
        }
        if v.ready.len() != room.direct_count {
            model().update(|r| r.direct_count = v.ready.len());
        }
        let Some((_, packets)) = &v.input else {
            return;
        };
        let room = room.room;
        for bytes in packets.try_iter().take(8) {
            if let Some(peer) = &v.peer {
                let queued = peer.send(crate::room_peer::Input::Audio(bytes.clone()));
                if queued && !v.members.is_empty() && v.ready.len() == v.members.len() {
                    continue;
                }
            }
            let _ = s.emit(
                "voice:audio-chunk",
                Some(&json!({"roomId":room,"audioData":bytes,"sampleRate":crate::voice::RATE})),
            );
        }
    });
}
fn audio_controls() -> AnyElement {
    let devices = signal(None::<(Vec<String>, Vec<String>)>);
    view()
        .gap(px(5.))
        .child(
            text(move || {
                let r = model().get();
                if r.direct {
                    format!("房间语音 · {} 人已直连，其余使用中转", r.direct_count)
                } else {
                    "房间语音 · 服务器中转".into()
                }
            })
            .text_color(muted()),
        )
        .child(button(
            "切换点对点优先 / 仅服务器中转",
            Btn::Secondary,
            || model().update(|r| r.direct = !r.direct),
        ))
        .child(dynamic(move || {
            let r = model().get();
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(5.))
                .child(button(
                    if r.mic {
                        "关闭麦克风"
                    } else {
                        "开启麦克风"
                    },
                    if r.mic { Btn::Primary } else { Btn::Secondary },
                    || toggle_voice(true),
                ))
                .child(button(
                    if r.speaker {
                        "关闭房间声音"
                    } else {
                        "接听房间声音"
                    },
                    if r.speaker {
                        Btn::Primary
                    } else {
                        Btn::Secondary
                    },
                    || toggle_voice(false),
                ))
                .child(button("选择音频设备", Btn::Secondary, move || {
                    match crate::voice::devices(true)
                        .and_then(|i| crate::voice::devices(false).map(|o| (i, o)))
                    {
                        Ok(d) => devices.set(Some(d)),
                        Err(e) => message(e),
                    }
                }))
                .into_element()
        }))
        .child(dynamic(move || {
            let Some((inputs, outputs)) = devices.get() else {
                return view().into_element();
            };
            view()
                .gap(px(5.))
                .children(
                    [(true, inputs), (false, outputs)]
                        .into_iter()
                        .map(|(input, names)| {
                            let r = model().get();
                            let active = if input { r.mic } else { r.speaker };
                            let selected = VOICE.with_borrow(|v| {
                                if input {
                                    v.input_name.clone()
                                } else {
                                    v.output_name.clone()
                                }
                            });
                            view()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(5.))
                                .child(
                                    text(if input { "麦克风" } else { "扬声器" })
                                        .text_color(muted()),
                                )
                                .children(std::iter::once(String::new()).chain(names).map(|name| {
                                    button_enabled(
                                        if name.is_empty() {
                                            "系统默认".into()
                                        } else {
                                            name.clone()
                                        },
                                        if selected == name {
                                            Btn::Primary
                                        } else {
                                            Btn::Secondary
                                        },
                                        move || active,
                                        move || {
                                            VOICE.with_borrow_mut(|v| {
                                                if input {
                                                    v.input_name = name.clone()
                                                } else {
                                                    v.output_name = name.clone()
                                                }
                                            });
                                            devices.set(None);
                                        },
                                    )
                                }))
                        }),
                )
                .into_element()
        }))
        .into_element()
}
fn model() -> Signal<RoomView> {
    global::<RoomView>()
}
fn socket() -> Option<Arc<Socket>> {
    let g = state::session().get_untracked().generation;
    CONNECTION
        .lock()
        .unwrap()
        .as_ref()
        .filter(|(owner, _, _)| *owner == g)
        .map(|(_, s, _)| s.clone())
}
fn message(s: impl Into<String>) {
    model().update(|r| r.status = s.into());
}
pub fn reset() {
    close_chat_window();
    display::stop(false);
    mute_devices();
    CONNECTION.lock().unwrap().take();
    let serial = model().get_untracked().serial + 1;
    model().set(RoomView {
        serial,
        ..Default::default()
    });
}
fn recovery_key() -> String {
    format!(
        "moontv.room-recovery.{}",
        state::session().get_untracked().profile
    )
}
fn remember(join: &Value) {
    let Ok(bytes) = serde_json::to_vec(join) else {
        return;
    };
    if let Some(sealed) = crate::session_store::protect(&bytes) {
        let _ = nsh_core::storage::Storage::set_item(
            recovery_key(),
            crate::session_store::to_hex(&sealed),
        );
    }
}
fn remembered() -> Option<Value> {
    let sealed = nsh_core::storage::Storage::get_item(&recovery_key())?;
    serde_json::from_slice(&crate::session_store::unprotect(
        &crate::session_store::from_hex(&sealed)?,
    )?)
    .ok()
}
fn clear_room() {
    close_chat_window();
    display::stop(true);
    mute_devices();
    nsh_core::storage::Storage::remove_item(&recovery_key());
    model().update(|r| {
        r.mic = false;
        r.speaker = false;
        r.direct_count = 0;
        r.room.clear();
        r.name.clear();
        r.owner = false;
        r.members.clear();
        r.messages.clear();
        r.follow = false;
        r.play = Value::Null;
        r.pending = None;
        r.last_state = Value::Null;
        r.seek = None;
    });
}
async fn obtain() -> Result<Arc<Socket>, String> {
    if let Some(s) = socket() {
        return Ok(s);
    }
    let owner = state::session().get_untracked();
    let version = model().get_untracked().serial;
    let target = rooms::endpoint(&owner.base, &owner.token).await?;
    let (s, rx) = Socket::open(target).await?;
    if owner.generation != state::session().get_untracked().generation
        || model().get_untracked().serial != version
    {
        return Err("账号或连接已改变".into());
    }
    *CONNECTION.lock().unwrap() = Some((owner.generation, s.clone(), rx));
    model().update(|r| r.online = true);
    Ok(s)
}
fn action(op: &'static str, data: Value) {
    let m = model();
    if m.get_untracked().busy {
        return;
    }
    m.update(|r| {
        r.busy = true;
        r.status = "正在连接房间服务…".into();
    });
    let owner = state::session().get_untracked();
    let generation = m.get_untracked().serial;
    let shell = SHELL.with(|s| s.get()).unwrap_or_else(Owner::current);
    shell.run(||spawn(async move{
        let result=async{
            let s=obtain().await?;
            if op=="room:leave"{s.emit(op,None)?;clear_room();return Ok("已离开房间")}
            let reply=s.ask(op,(!data.is_null()).then_some(&data)).await?;
            if owner.generation!=state::session().get_untracked().generation || m.get_untracked().serial!=generation{return Err("连接已过期".into())}
            if op=="room:list"{
                let rows=reply.as_array().ok_or("房间目录响应异常")?.iter().map(|r|json!({"id":r["id"],"name":r["name"],"memberCount":r["memberCount"],"roomType":r["roomType"]})).collect();
                m.update(|r|r.rooms=rows);return Ok("已刷新公开房间")
            }
            let room=&reply["room"];let id=room["id"].as_str().ok_or("回执缺少房间编号")?.to_owned();
            let is_owner=room["ownerId"]==s.id;
            remember(&json!({"roomId":id,"password":data["password"],"userName":data["userName"],"ownerToken":if is_owner{room["ownerToken"].clone()}else{Value::Null}}));
            m.update(|r|{r.room=id;r.reconnect=None;r.name=room["name"].as_str().unwrap_or_default().into();r.owner=is_owner;r.owner_id=room["ownerId"].as_str().unwrap_or_default().into();r.screen_room=room["roomType"]=="screen";
                r.members=reply["members"].as_array().cloned().unwrap_or_else(||vec![json!({"id":s.id,"name":owner.username})]);r.play=room["currentState"].clone();r.messages.clear();r.follow=false;r.pending=None;r.last_state=Value::Null;});
            Ok("已进入房间")
        }.await;
        if owner.generation==state::session().get_untracked().generation && m.get_untracked().serial==generation {
            m.update(|r|{r.busy=false;r.status=match result{Ok(s)=>s.to_owned(),Err(e)=>e};});
        }
    }));
}
fn drain() {
    let current = model().get_untracked();
    if !current.busy
        && current.room.is_empty()
        && let Some((attempt, deadline)) = current.reconnect
        && crate::api_transport::now_ms() >= deadline
    {
        model().update(|r| {
            r.reconnect = (attempt < 3).then_some((
                attempt + 1,
                crate::api_transport::now_ms() + 2000 * (1u64 << attempt),
            ))
        });
        if let Some(saved) = remembered() {
            action("room:join", saved);
        } else {
            model().update(|r| r.reconnect = None);
        }
    }
    let (events, closed) = {
        let mut c = CONNECTION.lock().unwrap();
        let Some((_, _, rx)) = c.as_mut() else { return };
        let mut batch = vec![];
        let mut closed = false;
        while batch.len() < 64 {
            match rx.try_recv() {
                Ok(e) => batch.push(e),
                Err(mpsc::error::TryRecvError::Empty) => break,
                Err(_) => {
                    closed = true;
                    break;
                }
            }
        }
        (batch, closed)
    };
    if closed {
        let retry = if !current.room.is_empty() {
            Some((1, crate::api_transport::now_ms() + 1500))
        } else {
            current.reconnect
        };
        reset();
        model().update(|r| r.reconnect = retry);
        message(if retry.is_some() {
            "连接中断，正在尝试恢复房间"
        } else {
            "连接中断，可手动恢复上次房间"
        });
        return;
    }
    for (kind, v) in events {
        match kind.as_str() {
            "voice:offer" | "voice:answer" | "voice:ice" => VOICE.with_borrow(|d| {
                if let Some(peer) = &d.peer
                    && v["userId"]
                        .as_str()
                        .is_some_and(|id| d.members.iter().any(|m| m == id))
                {
                    peer.send(crate::room_peer::Input::Signal(kind.clone(), v));
                }
            }),
            "voice:audio-chunk" => VOICE.with_borrow(|d| {
                if v["userId"].as_str().is_some_and(|id| d.ready.contains(id)) {
                    return;
                }
                if let Some((_, mix)) = &d.output
                    && let Ok(mut m) = mix.lock()
                {
                    m.receive(&v);
                }
            }),
            "chat:message" => model().update(|r| {
                if !r.room.is_empty() && !r.messages.iter().any(|x| x["id"] == v["id"]) {
                    r.messages.push(v);
                    if r.messages.len() > 100 {
                        r.messages.remove(0);
                    }
                }
            }),
            "room:member-joined" => model().update(|r| {
                if !r.members.iter().any(|m| m["id"] == v["id"]) {
                    r.members.push(v)
                }
            }),
            "room:member-left" => model().update(|r| r.members.retain(|m| m["id"] != v)),
            "room:deleted" => {
                clear_room();
                message("房间已解散");
            }
            "play:update" | "play:change" => model().update(|r| r.play = v),
            "play:seek" => model().update(|r| {
                if let Some(t) = v.as_f64()
                    && r.play.is_object()
                {
                    r.play["currentTime"] = json!(t);
                }
            }),
            "play:pause" | "play:play" => model().update(|r| {
                if r.play.is_object() {
                    r.play["isPlaying"] = json!(kind == "play:play")
                }
            }),
            "play:owner-left" => {
                model().update(|r| {
                    r.play = Value::Null;
                    r.pending = None;
                    r.seek = None;
                });
                message("房主已离开播放页");
            }
            "screen:start" => model().update(|r| r.play = v),
            "screen:stop" => {
                display::stop(false);
                model().update(|r| r.play = Value::Null);
            }
            "screen:viewer-ready" | "screen:offer" | "screen:answer" | "screen:ice" => {
                display::incoming(&kind, v)
            }
            "live:change" => model().update(|r| r.play = v),
            _ => {}
        }
    }
    synchronize();
}
pub fn install() {
    SHELL.with(|s| s.set(Some(Owner::current())));
    set_interval(Duration::from_millis(350), drain);
    set_interval(Duration::from_millis(50), voice_tick);
    set_interval(Duration::from_millis(50), display::tick);
}
fn synchronize() {
    let room = model().get_untracked();
    if room.room.is_empty() || !room.follow {
        return;
    }
    let p = state::player().get_untracked();
    if room.owner {
        if state::route() != Route::Player {
            return;
        }
        let (Some(trace), Some(item)) = (&p.trace, p.current()) else {
            return;
        };
        let rate = crate::ui::player::stage_rate(state::settings().get_untracked().playback_rate);
        let current = json!({"type":"play","videoId":trace.id,"source":trace.source,"videoName":trace.title,"videoYear":trace.year,"episode":item.index+1,
            "currentTime":p.position,"isPlaying":p.playing,"playbackRate":rate,"url":""});
        let last = room.last_state;
        let changed = ["videoId", "source", "episode"]
            .iter()
            .any(|k| last[*k] != current[*k]);
        let now = crate::api_transport::now_ms();
        if !changed
            && last["isPlaying"] == current["isPlaying"]
            && last["playbackRate"] == current["playbackRate"]
            && now.saturating_sub(room.last_sent) < 1500
            && (p.position - last["currentTime"].as_f64().unwrap_or_default()).abs() < 3.0
        {
            return;
        }
        if let Some(s) = socket()
            && s.emit(
                if changed {
                    "play:change"
                } else {
                    "play:update"
                },
                Some(&current),
            )
            .is_ok()
        {
            model().update(|r| {
                r.last_sent = now;
                r.last_state = current;
            });
        }
        return;
    }
    let current = room.play;
    if current["type"] == "live" && current != room.last_state {
        let source = current["source"].as_str().unwrap_or_default();
        let id = current["channelId"].as_str().unwrap_or_default();
        model().update(|r| r.last_state = current.clone());
        if !source.is_empty() && !id.is_empty() {
            state::go(Route::Station(source.into(), id.into()));
        } else {
            message("房主的频道没有实例来源键，请从直播目录确认频道");
        }
        return;
    }
    if current["type"] != "play" || room.last_state == current || room.pending.is_some() {
        return;
    }
    let (Some(source), Some(id), Some(index)) = (
        current["source"].as_str(),
        current["videoId"].as_str(),
        current["episode"].as_u64().and_then(|v| v.checked_sub(1)),
    ) else {
        return;
    };
    let target = (source.to_owned(), id.to_owned(), index as usize);
    let matches = state::route() == Route::Player
        && p.trace
            .as_ref()
            .is_some_and(|t| t.id == id && t.source == source)
        && p.current().is_some_and(|item| item.index == index as usize);
    if matches {
        let pos = current["currentTime"].as_f64().unwrap_or_default().max(0.0);
        let playing = current["isPlaying"].as_bool().unwrap_or(false);

        state::player().update(|p| p.playing = playing);
        model().update(|r| {
            if (p.position - pos).abs() > if playing { 1.25 } else { 0.15 } {
                r.seek = Some((p.load_token, pos));
            }
            r.last_state = current;
        });
        return;
    }
    let owner = state::session().get_untracked();
    let room_id = room.room;
    model().update(|r| r.pending = Some(target.clone()));
    spawn(async move {
        let result =
            crate::api::detail(&owner.base, &owner.token, &target.0, &target.1, None).await;
        let latest = model().get_untracked();
        if state::session().get_untracked().generation != owner.generation
            || latest.room != room_id
            || latest.pending.as_ref() != Some(&target)
        {
            return;
        }
        model().update(|r| r.pending = None);
        if !latest.follow
            || latest.play["videoId"] != target.1
            || latest.play["source"] != target.0
            || latest.play["episode"] != target.2 + 1
        {
            return;
        }
        match result {
            Ok(c) if c.episodes.get(target.2).is_some_and(|url| !url.is_empty()) => {
                state::start_playback(&c, target.2);
                state::player().update(|p| {
                    p.resume_done = true;
                    p.playing = latest.play["isPlaying"].as_bool().unwrap_or(false);
                });
            }
            _ => model().update(|r| {
                r.follow = false;
                r.status = "当前账号无法取得房主所选片源/剧集，已停止跟播".into();
            }),
        }
    });
}
pub fn take_seek(token: u64) -> Option<f64> {
    let (id, pos) = model().get_untracked().seek?;
    model().update(|r| r.seek = None);
    (id == token).then_some(pos)
}
pub fn player_left() {
    let r = model().get_untracked();
    if !r.follow {
        return;
    }
    if r.owner
        && let Some(s) = socket()
    {
        let _ = s.emit("play:owner-leave", None);
    }
    model().update(|r| {
        r.follow = false;
        r.pending = None;
        r.seek = None;
        r.last_state = Value::Null;
    });
}
thread_local! { static CHAT_WINDOW:std::cell::RefCell<Option<nsh_core::element::desktop::WindowRef>>=Default::default(); }
fn close_chat_window() {
    let old = CHAT_WINDOW.with_borrow_mut(Option::take);
    if let Some(w) = old {
        w.close();
    }
}
fn chat_window() {
    use nsh_core::{
        desktop::WindowKind,
        element::desktop::{open_window, window},
        geometry::size,
    };
    let room = model().get_untracked().room;
    if room.is_empty() {
        return;
    }
    let result = open_window(
        window()
            .id("room-chat")
            .kind(WindowKind::Panel)
            .parent("main")
            .default_size(size(px(360.), px(440.)))
            .restore_bounds(true)
            .title("MoonTVPlus · 房间聊天")
            .content(move || {
                let draft = signal(String::new());
                let room = stored(room.clone());
                let send = move || {
                    if model().get_untracked().room == room.get() {
                        chat(draft);
                    }
                };
                view()
                    .h_full()
                    .p(px(12.))
                    .gap(px(8.))
                    .bg(bg())
                    .child(text(move || model().get().name).text_color(text_color()))
                    .child(scroll().flex_1().child(dynamic(move || {
                        let r = model().get();
                        view()
                            .gap(px(8.))
                            .children(r.messages.iter().map(|m| {
                                text(format!(
                                    "{}  {}",
                                    m["userName"].as_str().unwrap_or_default(),
                                    m["content"].as_str().unwrap_or_default()
                                ))
                                .text_color(text_color())
                            }))
                            .into_element()
                    })))
                    .child(field("消息", draft, "文字或表情", false, |_| {}, send))
                    .child(button("发送", Btn::Primary, send))
            }),
    );
    if let Some(w) = result {
        CHAT_WINDOW.with_borrow_mut(|slot| *slot = Some(w));
    } else {
        message("当前环境无法打开独立聊天窗口");
    }
}
pub fn controls() -> AnyElement {
    let draft = signal(String::new());
    view()
        .gap(px(7.0))
        .child(dynamic(|| {
            let r = model().get();
            if r.room.is_empty() {
                return text("还没有加入房间").text_color(muted()).into_element();
            }
            let label = if r.owner {
                "广播播放状态"
            } else {
                "跟随房主"
            };
            view()
                .gap(px(6.0))
                .child(text(format!("{} · {}", r.name, r.room)).text_color(text_color()))
                .child(button(
                    format!("{label} · {}", if r.follow { "开" } else { "关" }),
                    if r.follow {
                        Btn::Primary
                    } else {
                        Btn::Secondary
                    },
                    || {
                        model().update(|r| {
                            r.follow = !r.follow;
                            r.seek = None;
                            r.pending = None;
                            r.last_state = Value::Null;
                        })
                    },
                ))
                .children(r.messages.iter().rev().take(12).rev().map(|m| {
                    text(format!(
                        "{}  {}",
                        m["userName"].as_str().unwrap_or_default(),
                        m["content"].as_str().unwrap_or_default()
                    ))
                    .text_color(text_color())
                }))
                .into_element()
        }))
        .child(button("独立聊天窗口", Btn::Secondary, chat_window))
        .child(display::controls())
        .child(audio_controls())
        .child(field(
            "房间消息",
            draft,
            "文字或表情",
            false,
            |_| {},
            move || chat(draft),
        ))
        .child(button("发送", Btn::Secondary, move || chat(draft)))
        .into_element()
}
fn chat(draft: Signal<String>) {
    let text = draft.get_untracked().trim().to_owned();
    if text.is_empty() {
        return;
    }
    let Some(s) = socket().filter(|_| !model().get_untracked().room.is_empty()) else {
        message("请先加入房间");
        return;
    };
    match s.emit("chat:message", Some(&json!({"type":"text","content":text}))) {
        Ok(()) => draft.set(String::new()),
        Err(e) => message(e),
    }
}
pub fn page() -> AnyElement {
    let name = signal(String::new());
    let id = signal(String::new());
    let password = signal(String::new());
    let public = signal(true);
    let user = state::session().get_untracked().username;
    let in_room = computed(joined);
    let directory = computed(|| {
        let r = model().get();
        (r.room, r.members, r.rooms)
    });

    page_scroll(view().gap(px(9.0)).child(page_head("观影室","使用当前实例的房间服务。加入房间后可单独选择是否跟播。",vec![button("返回",Btn::Ghost,state::back)]))
        .child(text(||model().get().status).text_color(muted())).child(dynamic(move||{
            let (room,members,rooms)=directory.get();
            if !room.is_empty(){return view().gap(px(7.0)).child(text(format!("成员 · {}",members.iter().filter_map(|m|m["name"].as_str()).collect::<Vec<_>>().join("、"))).text_color(muted()))
                .child(button_enabled("离开当前房间",Btn::Secondary,||model().get().busy,||action("room:leave",Value::Null))).into_element()}
            let mut v=view().gap(px(8.0)).child(button_enabled("刷新公开房间",Btn::Primary,||model().get().busy,||action("room:list",Value::Null)));
            if let Some(saved)=remembered(){v=v.child(button_enabled("恢复上次加入的房间",Btn::Secondary,||model().get().busy,move||action("room:join",saved.clone())));}
            for rm in rooms{let target=rm["id"].as_str().unwrap_or_default().to_owned();v=v.child(button(format!("{} · {} 人",rm["name"].as_str().unwrap_or_default(),rm["memberCount"]),Btn::Secondary,move||id.set(target.clone())));}
            let join_user=user.clone();let create_user=user.clone();let screen_user=user.clone();
            v.child(field("房间编号",id,"输入或选择公开房间",false,|_|{},||{}))
                .child(field("房间密码",password,"公开房间可留空",true,|_|{},||{}))
                .child(button_enabled("加入",Btn::Primary,move||model().get().busy || id.get().trim().is_empty(),move||action("room:join",json!({"roomId":id.get_untracked().trim(),"password":password.get_untracked(),"userName":join_user}))))
                .child(field("新房间名称",name,"",false,|_|{},||{})).child(button(if public.get(){"公开房间"}else{"私密房间"},Btn::Secondary,move||public.update(|v|*v = !*v)))
                .child(button_enabled("创建同步放映室",Btn::Secondary,move||model().get().busy||name.get().trim().is_empty(),move||action("room:create",json!({"name":name.get_untracked(),"password":password.get_untracked(),"userName":create_user,"description":"","isPublic":public.get_untracked(),"roomType":"sync"}))))
                .child(button_enabled("创建屏幕共享室",Btn::Secondary,move||model().get().busy||name.get().trim().is_empty(),move||action("room:create",json!({"name":name.get_untracked(),"password":password.get_untracked(),"userName":screen_user,"description":"","isPublic":public.get_untracked(),"roomType":"screen"})))).into_element()
        })).child(dynamic(move||if in_room.get(){controls()}else{view().into_element()})))
}
pub fn joined() -> bool {
    !model().get().room.is_empty()
}

pub fn effective_rate(local: f32) -> f32 {
    let r = model().get();
    if r.follow && !r.owner && r.play["type"] == "play" {
        r.play["playbackRate"]
            .as_f64()
            .map(|v| crate::model::normalize_rate(v as f32))
            .unwrap_or(local)
    } else {
        local
    }
}
pub fn live_changed(source: &crate::live::Source, channel: &crate::live::Channel) {
    let r = model().get_untracked();
    if !r.owner || !r.follow || r.room.is_empty() {
        return;
    }
    let key = if channel.room.is_some() {
        "@web"
    } else {
        source.key.as_str()
    };
    let value = json!({"type":"live","channelId":channel.id,"channelName":channel.name,"channelUrl":"","source":key});
    if let Some(s) = socket() {
        let _ = s.emit("live:change", Some(&value));
    }
}
