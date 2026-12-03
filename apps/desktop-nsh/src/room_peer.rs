//! WebRTC room voice. The NSH event loop owns only bounded command queues.
//! Connections, SDP and SRTP are scoped to this room worker's lifetime.
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};
use tokio::sync::mpsc;
use webrtc::{
    api::{
        APIBuilder,
        media_engine::{MIME_TYPE_PCMU, MediaEngine},
        setting_engine::SettingEngine,
    },
    ice_transport::{ice_candidate::RTCIceCandidateInit, ice_server::RTCIceServer},
    media::Sample,
    peer_connection::{
        RTCPeerConnection, configuration::RTCConfiguration,
        peer_connection_state::RTCPeerConnectionState,
        sdp::session_description::RTCSessionDescription,
    },
    rtp_transceiver::rtp_codec::{RTCRtpCodecCapability, RTCRtpCodecParameters, RTPCodecType},
    track::track_local::track_local_static_sample::TrackLocalStaticSample,
};
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Voice,
    ScreenHost,
    ScreenViewer,
}
impl Mode {
    fn event(self, name: &str) -> &'static str {
        match (self == Self::Voice, name) {
            (true, "ice") => "voice:ice",
            (true, "offer") => "voice:offer",
            (true, _) => "voice:answer",
            (false, "ice") => "screen:ice",
            (false, "offer") => "screen:offer",
            (false, _) => "screen:answer",
        }
    }
}
#[derive(Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}
type FrameSlot = Arc<std::sync::Mutex<Option<Picture>>>;
pub enum Input {
    Video(Vec<u8>),
    Members(Vec<String>),
    ViewerRejoined(String),
    Signal(String, Value),
    Audio(Vec<u8>),
}
pub enum Output {
    Signal(&'static str, Value),
    Audio(String, Vec<u8>),
    Ready(String, bool),
}
pub struct VoicePeer {
    input: mpsc::Sender<Input>,
    pub output: mpsc::Receiver<Output>,
    picture: FrameSlot,
}
impl VoicePeer {
    pub fn open(id: String, local_only: bool) -> std::io::Result<Self> {
        Self::with_mode(id, local_only, Mode::Voice)
    }
    pub fn take_picture(&self) -> Option<Picture> {
        self.picture.lock().ok()?.take()
    }
    pub fn with_mode(id: String, local_only: bool, mode: Mode) -> std::io::Result<Self> {
        let picture = FrameSlot::default();
        let slot = picture.clone();
        let (input, rx) = mpsc::channel(64);
        let (tx, output) = mpsc::channel(192);
        std::thread::Builder::new()
            .name("moontv-room-webrtc".into())
            .spawn(move || {
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    rt.block_on(RoomPeers::run(id, local_only, mode, slot, rx, tx));
                }
            })?;
        Ok(Self {
            input,
            output,
            picture,
        })
    }
    pub fn send(&self, input: Input) -> bool {
        self.input.try_send(input).is_ok()
    }
}
fn capability() -> RTCRtpCodecCapability {
    RTCRtpCodecCapability {
        mime_type: MIME_TYPE_PCMU.into(),
        clock_rate: 8000,
        ..Default::default()
    }
}
fn video_cap() -> RTCRtpCodecCapability {
    RTCRtpCodecCapability {
        mime_type: "video/H264".into(),
        clock_rate: 90000,
        sdp_fmtp_line: "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f"
            .into(),
        ..Default::default()
    }
}
struct Peer {
    video: Option<Arc<TrackLocalStaticSample>>,
    pc: Arc<RTCPeerConnection>,
    audio: Arc<TrackLocalStaticSample>,
    remote: bool,
    offer_retries: u8,
    ice: Vec<RTCIceCandidateInit>,
}
struct RoomPeers {
    mode: Mode,
    picture: FrameSlot,
    id: String,
    local: bool,
    allowed: HashSet<String>,
    peers: HashMap<String, Peer>,
    early: HashMap<String, Vec<RTCIceCandidateInit>>,
    tx: mpsc::Sender<Output>,
}
impl RoomPeers {
    async fn peer(&mut self, id: &str) -> webrtc::error::Result<&mut Peer> {
        if !self.peers.contains_key(id) {
            let mut media = MediaEngine::default();
            media.register_codec(
                RTCRtpCodecParameters {
                    capability: capability(),
                    payload_type: 0,
                    ..Default::default()
                },
                RTPCodecType::Audio,
            )?;
            let mode = self.mode;
            if matches!(mode, Mode::ScreenHost | Mode::ScreenViewer) {
                media.register_codec(
                    RTCRtpCodecParameters {
                        capability: video_cap(),
                        payload_type: 102,
                        ..Default::default()
                    },
                    RTPCodecType::Video,
                )?;
            }
            let mut settings = SettingEngine::default();
            settings.set_include_loopback_candidate(self.local);
            if self.local {
                settings.set_network_types(vec![webrtc::ice::network_type::NetworkType::Udp4]);
                settings.set_ice_multicast_dns_mode(webrtc::ice::mdns::MulticastDnsMode::Disabled);
                settings.set_ip_filter(Box::new(|ip| ip.is_loopback()));
            }
            let api = APIBuilder::new()
                .with_media_engine(media)
                .with_setting_engine(settings)
                .build();
            let ice_servers = if self.local {
                vec![]
            } else {
                vec![RTCIceServer {
                    urls: vec!["stun:stun.cloudflare.com:3478".into()],
                    ..Default::default()
                }]
            };
            let pc = Arc::new(
                api.new_peer_connection(RTCConfiguration {
                    ice_servers,
                    ..Default::default()
                })
                .await?,
            );
            let audio = Arc::new(TrackLocalStaticSample::new(
                capability(),
                "voice".into(),
                "room".into(),
            ));
            let sender = pc.add_track(audio.clone()).await?;
            tokio::spawn(async move {
                let mut b = [0; 1500];
                while sender.read(&mut b).await.is_ok() {}
            });
            let video = if mode == Mode::ScreenHost {
                let track = Arc::new(TrackLocalStaticSample::new(
                    video_cap(),
                    "display".into(),
                    "room".into(),
                ));
                let sender = pc.add_track(track.clone()).await?;
                tokio::spawn(async move {
                    let mut b = [0; 1500];
                    while sender.read(&mut b).await.is_ok() {}
                });
                Some(track)
            } else {
                None
            };
            let (tx, who) = (self.tx.clone(), id.to_owned());
            pc.on_ice_candidate(Box::new(move |candidate| {
                let (tx, who) = (tx.clone(), who.clone());
                Box::pin(async move {
                    if let Some(c) = candidate.and_then(|c| c.to_json().ok()) {
                        let _ = tx.try_send(Output::Signal(
                            mode.event("ice"),
                            json!({"targetUserId":who,"candidate":c}),
                        ));
                    }
                })
            }));
            let (tx, who) = (self.tx.clone(), id.to_owned());
            pc.on_peer_connection_state_change(Box::new(move |s| {
                let _ = tx.try_send(Output::Ready(
                    who.clone(),
                    s == RTCPeerConnectionState::Connected,
                ));
                Box::pin(async {})
            }));
            let (tx, who) = (self.tx.clone(), id.to_owned());
            let slot = self.picture.clone();
            pc.on_track(Box::new(move |track, _, _| {
                let slot = slot.clone();
                let (tx, who) = (tx.clone(), who.clone());
                Box::pin(async move {
                    if track.kind() == RTPCodecType::Video {
                        if mode == Mode::ScreenViewer {
                            receive_video(track, slot).await;
                        }
                        return;
                    }
                    while let Ok((packet, _)) = track.read_rtp().await {
                        let bytes = packet
                            .payload
                            .iter()
                            .flat_map(|u| {
                                let b = decode(*u).to_le_bytes();
                                [b[0], b[1], b[0], b[1]]
                            })
                            .collect();
                        let _ = tx.try_send(Output::Audio(who.clone(), bytes));
                    }
                })
            }));
            self.peers.insert(
                id.into(),
                Peer {
                    pc,
                    audio,
                    video,
                    remote: false,
                    offer_retries: 0,
                    ice: self.early.remove(id).unwrap_or_default(),
                },
            );
        }
        Ok(self.peers.get_mut(id).expect("peer inserted"))
    }
    async fn offer(&mut self, id: &str) -> webrtc::error::Result<()> {
        let p = self.peer(id).await?;
        let offer = p.pc.create_offer(None).await?;
        let mut gathered = p.pc.gathering_complete_promise().await;
        p.pc.set_local_description(offer.clone()).await?;
        let _ = tokio::time::timeout(Duration::from_secs(3), gathered.recv()).await;
        let offer = p.pc.local_description().await.unwrap_or(offer);
        let _ = self.tx.try_send(Output::Signal(
            self.mode.event("offer"),
            json!({"targetUserId":id,"offer":offer}),
        ));
        Ok(())
    }
    async fn signal(&mut self, kind: &str, v: Value) -> webrtc::error::Result<()> {
        let Some(id) = v["userId"].as_str().filter(|id| self.allowed.contains(*id)) else {
            return Ok(());
        };
        if kind == self.mode.event("ice") {
            if let Ok(c) = serde_json::from_value::<RTCIceCandidateInit>(v["candidate"].clone()) {
                if let Some(p) = self.peers.get_mut(id) {
                    if p.remote {
                        p.pc.add_ice_candidate(c).await?;
                    } else if p.ice.len() < 48 {
                        p.ice.push(c);
                    }
                } else {
                    let q = self.early.entry(id.into()).or_default();
                    if q.len() < 48 {
                        q.push(c);
                    }
                }
            }
            return Ok(());
        }
        let offer = kind == self.mode.event("offer");
        if !offer && (kind != self.mode.event("answer") || !self.peers.contains_key(id)) {
            return Ok(());
        }
        let Ok(sdp) = serde_json::from_value::<RTCSessionDescription>(
            v[if offer { "offer" } else { "answer" }].clone(),
        ) else {
            return Ok(());
        };
        if offer
            && let Some(p) = self.peers.get(id)
            && p.pc.signaling_state()
                != webrtc::peer_connection::signaling_state::RTCSignalingState::Stable
        {
            if self.id.as_str() < id {
                return Ok(());
            }
            if let Some(old) = self.peers.remove(id) {
                old.pc.close().await?;
            }
        }
        let p = self.peer(id).await?;
        p.pc.set_remote_description(sdp).await?;
        p.remote = true;
        for c in std::mem::take(&mut p.ice) {
            let _ = p.pc.add_ice_candidate(c).await;
        }
        if offer {
            let answer = p.pc.create_answer(None).await?;
            let mut gathered = p.pc.gathering_complete_promise().await;
            p.pc.set_local_description(answer.clone()).await?;
            let _ = tokio::time::timeout(Duration::from_secs(3), gathered.recv()).await;
            let answer = p.pc.local_description().await.unwrap_or(answer);
            let _ = self.tx.try_send(Output::Signal(
                self.mode.event("answer"),
                json!({"targetUserId":id,"answer":answer}),
            ));
        }
        Ok(())
    }
    async fn run(
        id: String,
        local: bool,
        mode: Mode,
        picture: FrameSlot,
        mut rx: mpsc::Receiver<Input>,
        tx: mpsc::Sender<Output>,
    ) {
        let mut s = Self {
            id,
            local,
            mode,
            picture,
            allowed: Default::default(),
            peers: Default::default(),
            early: Default::default(),
            tx,
        };
        let mut retry = tokio::time::interval(Duration::from_secs(3));
        retry.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        retry.tick().await;
        loop {
            let cmd = tokio::select! {
                cmd=rx.recv()=>match cmd {Some(cmd)=>cmd,None=>break},
                _=retry.tick()=>{
                    for (id, peer) in &mut s.peers {
                        if !peer.remote && peer.offer_retries < 20
                            && let Some(offer)=peer.pc.local_description().await
                            && offer.sdp_type == webrtc::peer_connection::sdp::sdp_type::RTCSdpType::Offer {
                            peer.offer_retries += 1;
                            let _=s.tx.try_send(Output::Signal(mode.event("offer"),json!({"targetUserId":id,"offer":offer})));
                        }
                    }
                    continue;
                }
            };
            match cmd {
                Input::Members(ids) => {
                    let current: HashSet<_> = ids
                        .into_iter()
                        .filter(|id| !id.is_empty() && id.len() < 256 && *id != s.id)
                        .take(32)
                        .collect();
                    let removed: Vec<_> = s.allowed.difference(&current).cloned().collect();
                    let added: Vec<_> = current.difference(&s.allowed).cloned().collect();
                    s.allowed = current;
                    for id in removed {
                        s.early.remove(&id);
                        if let Some(p) = s.peers.remove(&id) {
                            let _ = p.pc.close().await;
                        }
                    }
                    for id in added {
                        if mode != Mode::ScreenHost && (mode != Mode::Voice || s.id >= id) {
                            continue;
                        }
                        let _ = s.offer(&id).await;
                    }
                }
                Input::ViewerRejoined(id) => {
                    if mode == Mode::ScreenHost && s.allowed.contains(&id) {
                        if let Some(old) = s.peers.remove(&id) {
                            let _ = old.pc.close().await;
                        }
                        s.early.remove(&id);
                        let _ = s.offer(&id).await;
                    }
                }
                Input::Signal(k, v) => {
                    if s.signal(&k, v).await.is_err() {
                        log::debug!("room peer signaling update failed");
                    }
                }
                Input::Video(bytes) => {
                    if mode == Mode::ScreenHost && bytes.len() < 4 << 20 {
                        let sample = Sample {
                            data: bytes.into(),
                            duration: Duration::from_millis(100),
                            ..Default::default()
                        };
                        for p in s.peers.values() {
                            if let Some(v) = &p.video {
                                let _ = v.write_sample(&sample).await;
                            }
                        }
                    }
                }
                Input::Audio(bytes) => {
                    let data: Vec<_> = bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|p| {
                            encode(
                                ((i32::from(i16::from_le_bytes([p[0], p[1]]))
                                    + i32::from(i16::from_le_bytes([p[2], p[3]])))
                                    / 2) as i16,
                            )
                        })
                        .collect();
                    let duration = Duration::from_secs_f64(data.len() as f64 / 8000.);
                    if !data.is_empty() {
                        let sample = Sample {
                            data: data.into(),
                            duration,
                            ..Default::default()
                        };
                        for p in s.peers.values() {
                            let _ = p.audio.write_sample(&sample).await;
                        }
                    }
                }
            }
        }
        for p in s.peers.values() {
            let _ = p.pc.close().await;
        }
    }
}
fn encode(sample: i16) -> u8 {
    let x = i32::from(sample);
    let magnitude = x.abs().min(32635) + 132;
    let exponent = (31 - magnitude.leading_zeros() - 7).min(7);
    let mantissa = (magnitude >> (exponent + 3)) & 15;
    !(((if x < 0 { 128 } else { 0 }) | (exponent as i32) << 4 | mantissa) as u8)
}
fn decode(byte: u8) -> i16 {
    let u = !byte;
    let m = (((i32::from(u & 15) << 3) + 132) << ((u >> 4) & 7)) - 132;
    (if u & 128 == 0 { m } else { -m }) as i16
}

async fn receive_video(track: Arc<webrtc::track::track_remote::TrackRemote>, slot: FrameSlot) {
    use openh264::formats::YUVSource;
    use webrtc::rtp::{codecs::h264::H264Packet, packetizer::Depacketizer};
    let Ok(mut decoder) = openh264::decoder::Decoder::new() else {
        return;
    };
    let mut dep = H264Packet::default();
    let mut frame = Vec::new();
    let mut sequence = None::<u16>;
    let mut time = None;
    let mut lost = false;
    while let Ok((packet, _)) = track.read_rtp().await {
        if time != Some(packet.header.timestamp) {
            time = Some(packet.header.timestamp);
            frame.clear();
            lost = false;
            dep = H264Packet::default();
        }
        if sequence.is_some_and(|s| s.wrapping_add(1) != packet.header.sequence_number) {
            lost = true;
        }
        sequence = Some(packet.header.sequence_number);
        if !lost {
            if let Ok(part) = dep.depacketize(&packet.payload)
                && frame.len() + part.len() <= 4 << 20
            {
                frame.extend(part);
            } else {
                lost = true;
            }
        }
        if packet.header.marker
            && !lost
            && !frame.is_empty()
            && let Ok(Some(yuv)) = decoder.decode(&frame)
        {
            let (w, h) = yuv.dimensions();
            if w > 0 && h > 0 && w <= 3840 && h <= 2160 {
                let mut rgba = vec![0; w * h * 4];
                yuv.write_rgba8(&mut rgba);
                if let Ok(mut latest) = slot.lock() {
                    *latest = Some(Picture {
                        width: w as u32,
                        height: h as u32,
                        rgba: rgba.into(),
                    });
                }
            }
        }
    }
}
