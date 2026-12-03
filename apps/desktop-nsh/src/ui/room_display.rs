use super::*;
use crate::{
    display_capture::Capture,
    room_peer::{Input, Mode, Output, VoicePeer},
};
use std::{cell::RefCell, time::Instant};
#[derive(Clone, Default, PartialEq)]
struct DisplayFrame(Option<nsh_core::element::ImageSrc>);
struct Display {
    peer: VoicePeer,
    capture: Option<Capture>,
    room: String,
    // Keep the last independent frame for a viewer joining a static desktop.
    last: Option<Vec<u8>>,
    sent: Instant,
    announced: bool,
    with_audio: bool,
    input: Option<(
        cpal::Stream,
        std::sync::mpsc::Receiver<Vec<u8>>,
        std::sync::mpsc::Receiver<String>,
    )>,
    speaker: Option<(
        cpal::Stream,
        Arc<Mutex<crate::voice::Mixer>>,
        std::sync::mpsc::Receiver<String>,
    )>,
    members: Vec<String>,
}
thread_local! {static DISPLAY:RefCell<Option<Display>>=const{RefCell::new(None)};}
pub(super) fn stop(notify: bool) {
    let active = DISPLAY.with_borrow_mut(Option::take);
    if let Some(d) = active {
        if notify
            && d.announced
            && d.capture.is_some()
            && let Some(s) = socket()
        {
            let _ = s.emit("screen:stop", None);
        }
        drop(d);
        global::<DisplayFrame>().set(DisplayFrame::default());
        model().update(|r| {
            r.sharing = false;
            r.watching = false;
        });
    }
}
fn start(with_audio: bool) -> Result<(), String> {
    let r = model().get_untracked();
    let s = socket().ok_or("尚未进入房间")?;
    if !r.screen_room || r.room.is_empty() {
        return Err("请先进入屏幕共享室".into());
    }
    if !r.owner && r.play["type"] != "screen" {
        return Err("房主尚未开始共享".into());
    }
    stop(true);
    let mut d = Display {
        peer: VoicePeer::with_mode(
            s.id.clone(),
            false,
            if r.owner {
                Mode::ScreenHost
            } else {
                Mode::ScreenViewer
            },
        )
        .map_err(|e| e.to_string())?,
        capture: None,
        room: r.room,
        last: None,
        sent: Instant::now(),
        announced: false,
        with_audio,
        input: None,
        speaker: None,
        members: vec![],
    };
    if r.owner {
        d.capture = Some(Capture::pick().map_err(|e| e.to_string())?);
    } else {
        d.members.push(r.owner_id);
        d.peer.send(Input::Members(d.members.clone()));
        if with_audio {
            let mix = Arc::new(Mutex::new(crate::voice::Mixer::default()));
            let (tx, rx) = std::sync::mpsc::channel();
            d.speaker = Some((crate::voice::speaker("", mix.clone(), tx)?, mix, rx));
        }
        s.emit("screen:viewer-ready", None)?;
    }
    DISPLAY.with_borrow_mut(|v| *v = Some(d));
    model().update(|v| {
        v.sharing = r.owner;
        v.watching = !r.owner;
    });
    Ok(())
}
pub(super) fn incoming(kind: &str, v: Value) {
    DISPLAY.with_borrow_mut(|slot| {
        let Some(d) = slot else { return };
        let r = model().get_untracked();
        let Some(id) = v["userId"].as_str() else {
            return;
        };
        if r.room != d.room {
            return;
        }
        if kind == "screen:viewer-ready" && r.owner && r.members.iter().any(|m| m["id"] == id) {
            if !d.members.iter().any(|m| m == id) {
                d.members.push(id.into());
                d.peer.send(Input::Members(d.members.clone()));
            } else {
                d.peer.send(Input::ViewerRejoined(id.into()));
            }
        } else if d.members.iter().any(|m| m == id) {
            d.peer.send(Input::Signal(kind.into(), v));
        }
    });
}
pub(super) fn tick() {
    let ended=DISPLAY.with_borrow_mut(|slot|->Option<String>{
        let d=slot.as_mut()?;let s=socket()?;let r=model().get_untracked();
        if r.room!=d.room{return Some("已离开共享室".into());}
        if let Some(capture)=&d.capture{
            if let Ok(reason)=capture.ended.try_recv(){return Some(reason);}
            let n=d.members.len();d.members.retain(|u|r.members.iter().any(|m|m["id"]==*u));
            if n!=d.members.len(){d.peer.send(Input::Members(d.members.clone()));}
            let frame=capture.frames.try_iter().last();
            let fresh=frame.is_some();if fresh{d.last=frame;}
            if !d.announced && d.last.is_some(){
                if d.with_audio{
                    let (tx,rx)=std::sync::mpsc::sync_channel(8);let (err,errors)=std::sync::mpsc::channel();
                    match crate::voice::system_audio(tx,err){Ok(input)=>d.input=Some((input,rx,errors)),Err(e)=>return Some(e)}
                }
                if let Err(e)=s.emit("screen:start",Some(&json!({"type":"screen","status":"sharing","ownerName":state::session().get_untracked().username,"hasAudio":d.input.is_some(),"startedAt":crate::api_transport::now_ms()}))){return Some(e);}
                d.announced=true;
            }
            if let Some(bytes)=&d.last && !d.members.is_empty()&&(fresh||d.sent.elapsed()>=Duration::from_millis(900)){d.peer.send(Input::Video(bytes.clone()));d.sent=Instant::now();}
            if let Some((_,packets,errors))=&d.input{
                if errors.try_recv().is_ok(){return Some("共享音频设备已断开".into());}
                for bytes in packets.try_iter().take(8){d.peer.send(Input::Audio(bytes));}
            }
        }
        while let Ok(out)=d.peer.output.try_recv(){match out{
            Output::Signal(k,v)=>{if v["targetUserId"].as_str().is_some_and(|u|d.members.iter().any(|m|m==u)){let _=s.emit(k,Some(&v));}}
            Output::Audio(id,bytes)=>{if let Some((_,m,err))=&d.speaker{
                if err.try_recv().is_ok(){return Some("播放共享声音的设备已断开".into());}
                if let Ok(mut mix)=m.lock(){mix.receive_pcm(&id,&bytes);}
            }}
            Output::Ready(_,_)=>()
        }}
        if let Some(f)=d.peer.take_picture(){global::<DisplayFrame>().set(DisplayFrame(Some(nsh_core::element::ImageSrc::rgba(f.width,f.height,f.rgba))));}
        None
    });
    if let Some(reason) = ended {
        stop(true);
        message(reason);
    }
}
pub(super) fn controls() -> AnyElement {
    let audio = signal(false);
    let r = model().get_untracked();
    if !r.screen_room {
        return view().into_element();
    }
    let active = computed(|| {
        let r = model().get();
        r.sharing || r.watching
    });
    view()
        .gap(px(6.))
        .child(dynamic(move || {
            if active.get() {
                return button("停止屏幕共享 / 离开收看", Btn::Secondary, || {
                    stop(true)
                });
            }
            view()
                .gap(px(5.))
                .child(button(
                    if audio.get() {
                        if r.owner {
                            "系统声音 · 开"
                        } else {
                            "接听声音 · 开"
                        }
                    } else {
                        "声音 · 关"
                    },
                    Btn::Secondary,
                    move || audio.update(|v| *v = !*v),
                ))
                .child(button_enabled(
                    if r.owner {
                        "选择要共享的窗口或屏幕"
                    } else {
                        "收看房主屏幕"
                    },
                    Btn::Primary,
                    move || !r.owner && model().get().play["type"] != "screen",
                    move || {
                        if let Err(e) = start(audio.get_untracked()) {
                            message(e);
                        }
                    },
                ))
                .into_element()
        }))
        .child(dynamic(|| match global::<DisplayFrame>().get().0 {
            Some(frame) => image(frame)
                .w_full()
                .h(px(300.))
                .object_fit(ResizeMode::Contain)
                .into_element(),
            None => view().into_element(),
        }))
        .into_element()
}
