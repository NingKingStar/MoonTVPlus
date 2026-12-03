//! A renderer may only read resources registered from the selected media.
//! The HTTP listener runs on the local interface routed to that renderer.
use ring::rand::{SecureRandom, SystemRandom};
use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Read, Write},
    net::{IpAddr, TcpListener, TcpStream, UdpSocket},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use url::Url;

pub struct Lease {
    pub url: String,
    alive: Arc<AtomicBool>,
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
    }
}
fn safe_http(u: &Url) -> bool {
    matches!(u.scheme(), "http" | "https") && u.username().is_empty() && u.password().is_none()
}
fn local(u: &Url) -> bool {
    match u.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback() || ip.is_unspecified(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unspecified(),
        Some(url::Host::Domain(h)) => h == "localhost" || h.ends_with(".localhost"),
        None => true,
    }
}
fn owned(u: &Url) -> bool {
    if !local(u) {
        return false;
    }
    if let Some(base) = crate::media_server::base().and_then(|b| Url::parse(&b).ok())
        && u.origin() == base.origin()
        && ["/media/", "/offline/", "/quality/"]
            .iter()
            .any(|s| u.path().starts_with(s))
    {
        return true;
    }
    u.path().starts_with("/r/") && crate::relay::is_signed_relay(u)
}
struct Server {
    prefix: String,
    urls: Mutex<(Vec<Url>, HashMap<Url, usize>)>,
    alive: Arc<AtomicBool>,
    expires: Instant,
}
impl Server {
    fn link(&self, u: Url) -> Result<String, String> {
        if !safe_http(&u) {
            return Err("媒体引用使用不支持的协议".into());
        }
        if !local(&u) {
            return Ok(u.into());
        }
        if !owned(&u) {
            return Err("这个本机地址不属于当前播放资源".into());
        }
        let mut cache = self.urls.lock().unwrap();
        let index = if let Some(&i) = cache.1.get(&u) {
            i
        } else {
            if cache.0.len() >= 16384 {
                return Err("投屏清单过大，请重新选择线路".into());
            }
            let i = cache.0.len();
            cache.0.push(u.clone());
            cache.1.insert(u, i);
            i
        };
        Ok(format!("{}/{index}", self.prefix))
    }
    fn available(&self) -> bool {
        self.alive.load(Ordering::Acquire) && Instant::now() < self.expires
    }
    fn manifest(&self, text: &str, base: &Url) -> Result<String, String> {
        let link = |p: &str| self.link(base.join(p).map_err(|_| "清单引用地址无效")?);
        let mut out = String::new();
        for line in text.lines().map(str::trim) {
            if !line.is_empty() && !line.starts_with('#') {
                out.push_str(&link(line)?);
            } else {
                let mut rest = line;
                while let Some((before, tail)) = rest.split_once("URI=\"") {
                    let (uri, after) = tail.split_once('"').ok_or("清单 URI 缺少闭合引号")?;
                    out.push_str(before);
                    out.push_str("URI=\"");
                    out.push_str(&link(uri)?);
                    out.push('"');
                    rest = after;
                }
                out.push_str(rest);
            }
            out.push('\n');
        }
        Ok(out)
    }
    fn serve(&self, mut conn: TcpStream, secret: &str) -> io::Result<()> {
        conn.set_read_timeout(Some(Duration::from_secs(3)))?;
        conn.set_write_timeout(Some(Duration::from_secs(5)))?;
        let mut req = BufReader::new((&conn).take(16384));
        let mut line = String::new();
        req.read_line(&mut line)?;
        let mut parts = line.split_whitespace();
        let m = parts.next().unwrap_or("");
        let p = parts.next().unwrap_or("");
        let id = p
            .strip_prefix(secret)
            .and_then(|tail| tail.strip_prefix('/'))
            .and_then(|i| i.parse::<usize>().ok());
        let url = id.and_then(|i| self.urls.lock().unwrap().0.get(i).cloned());
        let error = |c: &mut TcpStream, n: u16| {
            write!(
                c,
                "HTTP/1.1 {n} Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
        };
        let Some(url) = url.filter(|_| self.available() && matches!(m, "GET" | "HEAD")) else {
            return error(&mut conn, 403);
        };
        let mut upstream = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(Duration::from_secs(3))
            .timeout_read(Duration::from_secs(20))
            .build()
            .request(m, url.as_str());
        let mut header = String::new();
        loop {
            header.clear();
            if req.read_line(&mut header)? == 0 {
                return error(&mut conn, 400);
            }
            if header.trim().is_empty() {
                break;
            }
            if let Some((k, v)) = header.split_once(':')
                && k.eq_ignore_ascii_case("range")
            {
                upstream = upstream.set("Range", v.trim());
            }
        }
        let reply = match upstream.call() {
            Ok(r) => r,
            Err(ureq::Error::Status(n, _)) => return error(&mut conn, n),
            Err(_) => return error(&mut conn, 502),
        };
        let typ = reply
            .header("Content-Type")
            .unwrap_or("application/octet-stream")
            .to_owned();
        if m == "GET"
            && (typ.to_ascii_lowercase().contains("mpegurl") || url.path().ends_with(".m3u8"))
        {
            let mut bytes = Vec::new();
            reply
                .into_reader()
                .take(4 * 1024 * 1024 + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() > 4 * 1024 * 1024 {
                return error(&mut conn, 502);
            }
            let body = std::str::from_utf8(&bytes)
                .ok()
                .and_then(|t| self.manifest(t, &url).ok());
            let Some(body) = body else {
                return error(&mut conn, 502);
            };
            write!(
                conn,
                "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )?;
        } else {
            write!(
                conn,
                "HTTP/1.1 {} OK\r\nContent-Type: {typ}\r\n",
                reply.status()
            )?;
            for k in ["Content-Length", "Content-Range", "Accept-Ranges"] {
                if let Some(v) = reply.header(k) {
                    write!(conn, "{k}: {v}\r\n")?;
                }
            }
            conn.write_all(b"Connection: close\r\n\r\n")?;
            if m == "GET" {
                let mut input = reply.into_reader();
                let mut buf = [0; 32768];
                while self.available() {
                    let n = input.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    conn.write_all(&buf[..n])?;
                }
            }
        }
        Ok(())
    }
}
pub fn share(raw: &str, peer: IpAddr) -> Result<Lease, String> {
    let u = Url::parse(raw).map_err(|_| "媒体地址无效")?;
    if !safe_http(&u) {
        return Err("媒体协议无法投屏".into());
    }
    let alive = Arc::new(AtomicBool::new(true));
    if !local(&u) {
        return Ok(Lease {
            url: u.into(),
            alive,
        });
    }
    if !owned(&u) {
        return Err("仅能投送本应用提供的本机媒体".into());
    }
    let route = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    route.connect((peer, 1900)).map_err(|e| e.to_string())?;
    let listener = TcpListener::bind((route.local_addr().map_err(|e| e.to_string())?.ip(), 0))
        .map_err(|e| e.to_string())?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let mut bytes = [0u8; 24];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "无法创建临时媒体地址")?;
    let secret = format!("/{}", crate::session_store::to_hex(&bytes));
    let srv = Arc::new(Server {
        prefix: format!("http://{addr}{secret}"),
        urls: Default::default(),
        alive: alive.clone(),
        expires: Instant::now() + Duration::from_secs(7200),
    });
    let url = srv.link(u)?;
    std::thread::Builder::new()
        .name("moontv-renderer-media".into())
        .spawn(move || {
            let serving = Arc::new(AtomicUsize::new(0));
            while srv.available() {
                match listener.accept() {
                    Ok((conn, remote))
                        if remote.ip() == peer && serving.load(Ordering::Relaxed) < 8 =>
                    {
                        let srv = srv.clone();
                        let secret = secret.clone();
                        let n = serving.clone();
                        n.fetch_add(1, Ordering::Relaxed);
                        if std::thread::Builder::new()
                            .spawn(move || {
                                let _ = srv.serve(conn, &secret);
                                n.fetch_sub(1, Ordering::Relaxed);
                            })
                            .is_err()
                        {
                            serving.fetch_sub(1, Ordering::Relaxed);
                        }
                    }
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(40))
                    }
                    Err(_) => break,
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Lease { url, alive })
}
