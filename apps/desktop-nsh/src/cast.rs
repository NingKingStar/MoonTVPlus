use quick_xml::de::from_str;
use serde::Deserialize;
use std::{
    collections::HashSet,
    io::Read,
    net::{IpAddr, SocketAddr, UdpSocket},
    time::{Duration, Instant},
};
use url::Url;

const AV: &str = "urn:schemas-upnp-org:service:AVTransport:";
#[derive(Clone, Debug, PartialEq)]
pub struct Renderer {
    pub name: String,
    control: Url,
    service: String,
    pub ip: IpAddr,
}
#[derive(Deserialize)]
struct Description {
    device: Device,
    #[serde(rename = "URLBase")]
    base: Option<String>,
}
#[derive(Deserialize)]
struct Device {
    #[serde(rename = "friendlyName")]
    name: String,
    #[serde(rename = "serviceList", default)]
    services: Services,
    #[serde(rename = "deviceList", default)]
    devices: Devices,
}
#[derive(Default, Deserialize)]
struct Devices {
    #[serde(default)]
    device: Vec<Device>,
}
#[derive(Default, Deserialize)]
struct Services {
    #[serde(default)]
    service: Vec<Service>,
}
#[derive(Deserialize)]
struct Service {
    #[serde(rename = "serviceType")]
    kind: String,
    #[serde(rename = "controlURL")]
    control: String,
}
fn bounded(r: ureq::Response) -> Result<String, String> {
    let mut s = String::new();
    r.into_reader()
        .take(512 * 1024 + 1)
        .read_to_string(&mut s)
        .map_err(|_| "设备响应不是有效 XML")?;
    if s.len() > 512 * 1024 {
        return Err("设备响应过大".into());
    }
    Ok(s)
}
fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(4))
        .build()
}
fn local_url(u: &Url, ip: IpAddr) -> bool {
    matches!(u.scheme(), "http" | "https")
        && u.username().is_empty()
        && u.password().is_none()
        && u.host().is_some_and(|h| match h {
            url::Host::Ipv4(v) => IpAddr::V4(v) == ip,
            url::Host::Ipv6(v) => IpAddr::V6(v) == ip,
            _ => false,
        })
}
fn describe(location: &Url, ip: IpAddr) -> Option<Renderer> {
    if !local_url(location, ip) {
        return None;
    }
    let xml = bounded(agent().get(location.as_str()).call().ok()?).ok()?;
    let root: Description = from_str(&xml).ok()?;
    let base = root
        .base
        .and_then(|u| location.join(&u).ok())
        .filter(|u| local_url(u, ip))
        .unwrap_or_else(|| location.clone());
    let mut stack = vec![root.device];
    while let Some(d) = stack.pop() {
        for svc in d.services.service {
            if svc
                .kind
                .strip_prefix(AV)
                .and_then(|v| v.parse::<u16>().ok())
                .is_none()
            {
                continue;
            }
            if let Ok(control) = base.join(&svc.control)
                && local_url(&control, ip)
            {
                return Some(Renderer {
                    name: d.name,
                    service: svc.kind,
                    control,
                    ip,
                });
            }
        }
        stack.extend(d.devices.device);
    }
    None
}
fn scan(target: SocketAddr, wait: Duration) -> Result<Vec<Renderer>, String> {
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    socket
        .set_read_timeout(Some(Duration::from_millis(180)))
        .map_err(|e| e.to_string())?;
    let request = format!(
        "M-SEARCH * HTTP/1.1\r\nHOST: {target}\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: urn:schemas-upnp-org:device:MediaRenderer:1\r\n\r\n"
    );
    socket
        .send_to(request.as_bytes(), target)
        .map_err(|e| e.to_string())?;
    let end = Instant::now() + wait;
    let mut locations = HashSet::new();
    let mut buf = [0; 8192];
    while Instant::now() < end && locations.len() < 32 {
        match socket.recv_from(&mut buf) {
            Ok((len, peer)) => {
                let s = String::from_utf8_lossy(&buf[..len]);
                if !s
                    .lines()
                    .next()
                    .is_some_and(|l| l.starts_with("HTTP/1.1 200") || l.starts_with("HTTP/1.0 200"))
                {
                    continue;
                }
                if let Some(u) = s
                    .lines()
                    .filter_map(|l| l.split_once(':'))
                    .find(|(k, _)| k.eq_ignore_ascii_case("location"))
                    .and_then(|(_, v)| Url::parse(v.trim()).ok())
                    && local_url(&u, peer.ip())
                {
                    locations.insert((u, peer.ip()));
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    let mut rows = Vec::new();
    std::thread::scope(|scope| {
        let jobs: Vec<_> = locations
            .into_iter()
            .map(|(u, ip)| scope.spawn(move || describe(&u, ip)))
            .collect();
        for job in jobs {
            if let Ok(Some(r)) = job.join()
                && !rows.contains(&r)
            {
                rows.push(r);
            }
        }
    });
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(rows)
}
pub async fn discover() -> Result<Vec<Renderer>, String> {
    tokio::task::spawn_blocking(|| {
        scan(
            SocketAddr::from(([239, 255, 255, 250], 1900)),
            Duration::from_millis(2400),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}
#[derive(Clone, Debug)]
pub enum Command {
    Load(String),
    Play,
    Pause,
    Stop,
    Seek(u64),
    Status,
}
impl Renderer {
    pub async fn command(&self, cmd: Command) -> Result<String, String> {
        let d = self.clone();
        tokio::task::spawn_blocking(move || d.control(cmd))
            .await
            .map_err(|e| e.to_string())?
    }
    fn control(&self, cmd: Command) -> Result<String, String> {
        match cmd {
            Command::Load(uri) => {
                self.call(
                    "SetAVTransportURI",
                    &[("CurrentURI", &uri), ("CurrentURIMetaData", "")],
                )?;
                self.control(Command::Play)
            }
            Command::Status => {
                let xml = self.call("GetTransportInfo", &[])?;
                #[derive(Deserialize)]
                struct Envelope {
                    #[serde(rename = "Body")]
                    body: Body,
                }
                #[derive(Deserialize)]
                struct Body {
                    #[serde(rename = "GetTransportInfoResponse")]
                    info: Info,
                }
                #[derive(Deserialize)]
                struct Info {
                    #[serde(rename = "CurrentTransportState")]
                    state: String,
                }
                Ok(from_str::<Envelope>(&xml)
                    .map_err(|_| "设备未返回播放状态")?
                    .body
                    .info
                    .state)
            }
            Command::Seek(s) => {
                let t = format!("{:02}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60);
                self.call("Seek", &[("Unit", "REL_TIME"), ("Target", &t)])?;
                Ok(format!("设备已接受跳转 {t}"))
            }
            command => {
                let (name, args): (&str, &[(&str, &str)]) = match command {
                    Command::Play => ("Play", &[("Speed", "1")]),
                    Command::Pause => ("Pause", &[]),
                    Command::Stop => ("Stop", &[]),
                    _ => unreachable!(),
                };
                self.call(name, args)?;
                Ok(format!("设备已接受 {name}"))
            }
        }
    }
    fn call(&self, name: &str, args: &[(&str, &str)]) -> Result<String, String> {
        let args = args
            .iter()
            .map(|(k, v)| format!("<{k}>{}</{k}>", quick_xml::escape::escape(*v)))
            .collect::<String>();
        let body = format!(
            r#"<?xml version="1.0"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/"><s:Body><u:{name} xmlns:u="{}"><InstanceID>0</InstanceID>{args}</u:{name}></s:Body></s:Envelope>"#,
            self.service
        );
        let res = agent()
            .post(self.control.as_str())
            .set("Content-Type", "text/xml; charset=utf-8")
            .set("SOAPACTION", &format!("\"{}#{name}\"", self.service))
            .send_string(&body)
            .map_err(|e| match e {
                ureq::Error::Status(n, _) => format!("设备拒绝 {name}（HTTP {n}）"),
                _ => format!("无法连接 {}，请重新查找设备", self.name),
            })?;
        bounded(res)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::{Arc, Mutex},
    };
    #[test]
    fn loopback_renderer_discovery_transport_and_range_media() {
        let http = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/device.xml", http.local_addr().unwrap());
        let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
        let target = udp.local_addr().unwrap();
        let discovery = std::thread::spawn(move || {
            let mut b = [0; 1024];
            let (n, src) = udp.recv_from(&mut b).unwrap();
            assert!(String::from_utf8_lossy(&b[..n]).contains("ssdp:discover"));
            udp.send_to(
                format!("HTTP/1.1 200 OK\r\nLOCATION: {url}\r\n\r\n").as_bytes(),
                src,
            )
            .unwrap();
        });
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let server = std::thread::spawn(move || {
            for _ in 0..7 {
                let (mut tcp, _) = http.accept().unwrap();
                let mut r = BufReader::new(tcp.try_clone().unwrap());
                let mut first = String::new();
                r.read_line(&mut first).unwrap();
                let mut len = 0;
                let mut action = String::new();
                loop {
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some((k, v)) = line.split_once(':') {
                        if k.eq_ignore_ascii_case("Content-Length") {
                            len = v.trim().parse().unwrap();
                        } else if k.eq_ignore_ascii_case("soapaction") {
                            action = v.trim().to_owned();
                        }
                    }
                }
                let mut bytes = vec![0; len];
                r.read_exact(&mut bytes).unwrap();
                let body = String::from_utf8(bytes).unwrap();
                let answer = if first.starts_with("GET") {
                    format!(
                        "<root><device><friendlyName>回环电视</friendlyName><serviceList><service><serviceType>{AV}1</serviceType><controlURL>/control</controlURL></service></serviceList></device></root>"
                    )
                } else {
                    let action = action
                        .split('#')
                        .nth(1)
                        .unwrap()
                        .trim_end_matches('"')
                        .to_owned();
                    if action == "SetAVTransportURI" {
                        let u = body
                            .split("<CurrentURI>")
                            .nth(1)
                            .unwrap()
                            .split("</")
                            .next()
                            .unwrap();
                        let r = ureq::get(u).set("Range", "bytes=0-31").call().unwrap();
                        assert_eq!(r.status(), 206);
                        let mut frame = Vec::new();
                        r.into_reader().read_to_end(&mut frame).unwrap();
                        assert_eq!(frame.len(), 32);
                    }
                    if action == "Seek" {
                        assert!(body.contains("<Target>00:01:09</Target>"));
                    }
                    log.lock().unwrap().push(action);
                    "<s:Envelope xmlns:s='urn:example'><s:Body><u:GetTransportInfoResponse xmlns:u='urn:example'><CurrentTransportState>PAUSED_PLAYBACK</CurrentTransportState></u:GetTransportInfoResponse></s:Body></s:Envelope>".into()
                };
                write!(
                    tcp,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    answer.len(),
                    answer
                )
                .unwrap();
            }
        });
        let found = scan(target, Duration::from_millis(240)).unwrap();
        discovery.join().unwrap();
        let d = &found[0];
        assert_eq!(d.name, "回环电视");
        let base = crate::media_server::start().expect("demo media");
        let share = crate::cast_media::share(&format!("{base}/clip.mp4"), d.ip).unwrap();
        d.control(Command::Load(share.url.clone())).unwrap();
        d.control(Command::Pause).unwrap();
        d.control(Command::Seek(69)).unwrap();
        assert_eq!(d.control(Command::Status).unwrap(), "PAUSED_PLAYBACK");
        d.control(Command::Stop).unwrap();
        server.join().unwrap();
        assert_eq!(
            seen.lock().unwrap().as_slice(),
            [
                "SetAVTransportURI",
                "Play",
                "Pause",
                "Seek",
                "GetTransportInfo",
                "Stop"
            ]
        );
        let u = share.url.clone();
        drop(share);
        assert!(ureq::get(&u).call().is_err());
    }
}
