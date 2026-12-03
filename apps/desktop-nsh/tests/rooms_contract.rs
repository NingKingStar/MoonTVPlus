use moontv_native::rooms::{Endpoint, Socket};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::mpsc;
async fn event(rx: &mut mpsc::Receiver<(String, Value)>, name: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some((kind, v)) = rx.recv().await {
            if kind == name {
                return v;
            }
        }
        panic!("room closed before event");
    })
    .await
    .unwrap()
}
#[test]
fn two_native_members_and_a_reconnecting_owner() {
    let Ok(base) = std::env::var("MOONTV_ROOM_FIXTURE") else {
        return;
    };
    let _ = env_logger::try_init();
    assert!(base.starts_with("http://127.0.0.1:"));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async{
        let target=Endpoint::new(&base,json!({})).unwrap();
        let (owner,mut a)=Socket::open(target.clone()).await.unwrap();
        let (guest,mut b)=Socket::open(target.clone()).await.unwrap();
        let create=owner.ask("room:create",Some(&json!({"name":"私人放映室","description":"","password":"fixture","isPublic":false,"roomType":"sync","userName":"房主"}))).await.unwrap();
        let room=&create["room"];assert_eq!(room["ownerId"],owner.id);
        let mut join=json!({"roomId":room["id"],"password":"wrong","userName":"观众"});
        assert!(guest.ask("room:list",None).await.unwrap().as_array().unwrap().is_empty());
        assert!(guest.ask("room:join",Some(&join)).await.is_err());
        join["password"]=json!("fixture");
        assert_eq!(guest.ask("room:join",Some(&join)).await.unwrap()["members"].as_array().unwrap().len(),2);
        guest.emit("chat:message",Some(&json!({"type":"text","content":"晚上好 🌙"}))).unwrap();
        assert_eq!(event(&mut a,"chat:message").await["content"],"晚上好 🌙");
        assert_eq!(event(&mut b,"chat:message").await["content"],"晚上好 🌙");
        guest.emit("voice:audio-chunk",Some(&json!({"roomId":room["id"],"sampleRate":16000,"audioData":[0,192,0,64]}))).unwrap();
        let pcm=event(&mut a,"voice:audio-chunk").await;
        assert_eq!(pcm["userId"],guest.id);assert!(moontv_native::voice::Mixer::default().receive(&pcm));
        direct_voice(&owner,&guest,&mut a,&mut b).await;
        direct_screen(&owner,&guest,&mut a,&mut b).await;
        let state=json!({"type":"play","currentTime":8.25,"isPlaying":false,"playbackRate":1.5,"videoId":"fixture","source":"sample","episode":2,"videoName":"双端样片","url":""});
        owner.emit("play:change",Some(&state)).unwrap();
        assert_eq!(event(&mut b,"play:change").await["currentTime"],8.25);
        owner.emit("play:seek",Some(&json!(11.5))).unwrap();
        assert_eq!(event(&mut b,"play:seek").await,11.5);
        drop(owner);
        let (back,_)=Socket::open(target).await.unwrap();
        join["ownerToken"]=room["ownerToken"].clone();join["userName"]=json!("房主");
        let restored=back.ask("room:join",Some(&join)).await.unwrap();
        assert_eq!(restored["room"]["ownerId"],back.id);
        guest.emit("room:leave",None).unwrap();
    });
}

async fn direct_voice(
    a: &Socket,
    b: &Socket,
    ar: &mut mpsc::Receiver<(String, Value)>,
    br: &mut mpsc::Receiver<(String, Value)>,
) {
    use moontv_native::room_peer::{Input, Output, VoicePeer};
    let mut ap = VoicePeer::open(a.id.clone(), true).unwrap();
    let mut bp = VoicePeer::open(b.id.clone(), true).unwrap();
    ap.send(Input::Members(vec![b.id.clone()]));
    bp.send(Input::Members(vec![a.id.clone()]));
    let mut missed_first_offer = false;
    let mut atob = false;
    let mut btoa = false;
    let raw: Vec<_> = (0..320)
        .flat_map(|i| if i % 40 < 20 { 11000i16 } else { -11000 }.to_le_bytes())
        .collect();
    let mut tick = tokio::time::interval(Duration::from_millis(20));
    tokio::time::timeout(Duration::from_secs(15),async{
        while !atob || !btoa{
            tokio::select!{
                Some((k,v))=ar.recv()=>{if k.starts_with("voice:"){ap.send(Input::Signal(k,v));}}
                Some((k,v))=br.recv()=>{if k.starts_with("voice:"){bp.send(Input::Signal(k,v));}}
                Some(out)=ap.output.recv()=>match out {
                    Output::Signal(k,v)=>{if k=="voice:offer" && !missed_first_offer {missed_first_offer=true;}else{a.emit(k,Some(&v)).unwrap();}},
                    Output::Audio(id,pcm)=>{assert_eq!(id,b.id);btoa=has_signal(&pcm);}
                    Output::Ready(_,_)=>{}
                },
                Some(out)=bp.output.recv()=>match out{
                    Output::Signal(k,v)=>{if k=="voice:offer" && !missed_first_offer {missed_first_offer=true;}else{b.emit(k,Some(&v)).unwrap();}},
                    Output::Audio(id,pcm)=>{assert_eq!(id,a.id);atob=has_signal(&pcm);}
                    Output::Ready(_,_)=>{}
                },
                _=tick.tick()=>{ap.send(Input::Audio(raw.clone()));bp.send(Input::Audio(raw.clone()));}
            }
        }
    }).await.expect("two loopback DTLS/SRTP tracks carry actual decoded audio");
}
fn has_signal(pcm: &[u8]) -> bool {
    let samples: Vec<_> = pcm
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(i16::from_le_bytes)
        .collect();
    samples.iter().any(|v| *v > 9000) && samples.iter().any(|v| *v < -9000)
}

async fn direct_screen(
    a: &Socket,
    b: &Socket,
    ar: &mut mpsc::Receiver<(String, Value)>,
    br: &mut mpsc::Receiver<(String, Value)>,
) {
    use moontv_native::room_peer::{Input, Mode, Output, VoicePeer};
    use openh264::{
        encoder::Encoder,
        formats::{RgbSliceU8, YUVBuffer},
    };
    let mut host = VoicePeer::with_mode(a.id.clone(), true, Mode::ScreenHost).unwrap();
    let mut viewer = VoicePeer::with_mode(b.id.clone(), true, Mode::ScreenViewer).unwrap();
    viewer.send(Input::Members(vec![a.id.clone()]));
    host.send(Input::Members(vec![b.id.clone()]));
    let rgb = [209u8, 55, 32].repeat(64 * 48);
    let yuv = YUVBuffer::from_rgb_source(RgbSliceU8::new(&rgb, (64, 48)));
    let encoded = Encoder::new().unwrap().encode(&yuv).unwrap().to_vec();
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    tokio::time::timeout(Duration::from_secs(15),async {
        loop {
            tokio::select! {
                Some((k,v))=ar.recv()=>{if k.starts_with("screen:"){host.send(Input::Signal(k,v));}}
                Some((k,v))=br.recv()=>{if k.starts_with("screen:"){viewer.send(Input::Signal(k,v));}}
                Some(out)=host.output.recv()=>{if let Output::Signal(k,v)=out{a.emit(k,Some(&v)).unwrap();}}
                Some(out)=viewer.output.recv()=>{if let Output::Signal(k,v)=out{b.emit(k,Some(&v)).unwrap();}}
                _=tick.tick()=>{
                    if let Some(frame)=viewer.take_picture() {
                        assert_eq!((frame.width,frame.height),(64,48));
                        assert!(frame.rgba.as_chunks::<4>().0.iter().all(|p|p[0]>170 && p[1]<90 && p[2]<80));
                        break;
                    }
                    host.send(Input::Video(encoded.clone()));
                }
            }
        }
    }).await.expect("received and decoded the synthetic H264 desktop through SRTP");
}
