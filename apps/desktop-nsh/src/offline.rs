//! A profile-owned offline episode contains a self-contained VOD manifest (or
//! MP4) and verified objects. Network addresses are never written into it.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File},
    io::{self, BufReader, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use url::Url;

type Result<T> = std::result::Result<T, String>;
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct Episode {
    pub source: String,
    pub id: String,
    pub index: usize,
    pub title: String,
    pub episode: String,
    pub source_name: String,
    pub year: String,
    pub total: usize,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct Task {
    pub episode: Episode,
    pub phase: String,
    pub message: String,
    pub objects: usize,
    pub bytes: u64,
    pub entry: String,
    pub sizes: BTreeMap<String, u64>,
}
static RUNNING: LazyLock<Mutex<HashMap<PathBuf, Arc<AtomicBool>>>> =
    LazyLock::new(Default::default);
static ACTIVE: Mutex<usize> = Mutex::new(0);
static AVAILABLE: std::sync::Condvar = std::sync::Condvar::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub mode: Destination,
    pub parallel: usize,
    pub segments: usize,
    pub timeout: u64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Destination {
    Browser,
    Filesystem,
    #[default]
    Indexeddb,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            mode: Destination::default(),
            parallel: 2,
            segments: 1,
            timeout: 35,
        }
    }
}
pub fn options(profile: &str) -> Options {
    fs::read(root(profile).join("options.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
pub fn set_options(profile: &str, v: Options) -> Result<()> {
    if !(1..=10).contains(&v.parallel)
        || !(1..=32).contains(&v.segments)
        || !(10..=300).contains(&v.timeout)
    {
        return Err("下载设置超出范围".into());
    }
    let dir = root(profile);
    fs::create_dir_all(&dir).map_err(io_error)?;
    atomic(
        &dir.join("options.json"),
        &serde_json::to_vec(&v).map_err(|_| "无法写入下载设置")?,
    )
}
pub fn directory(profile: &str) -> Result<PathBuf> {
    let p = root(profile);
    fs::create_dir_all(&p).map_err(io_error)?;
    Ok(p)
}
fn digest(s: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(s))
}
fn root(profile: &str) -> PathBuf {
    let base = if crate::visual_preview::isolated() {
        crate::visual_preview::data_dir()
    } else {
        std::env::var_os("MOONTV_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os("LOCALAPPDATA")
                    .map(PathBuf::from)
                    .unwrap_or_else(std::env::temp_dir)
                    .join("MoonTVPlus")
                    .join("nsh")
            })
    };
    base.join("offline").join(digest(profile))
}
fn dir(profile: &str, e: &Episode) -> PathBuf {
    root(profile).join(digest(
        serde_json::to_vec(&(&e.source, &e.id, e.index)).unwrap_or_default(),
    ))
}
fn io_error(e: io::Error) -> String {
    format!("本机文件读写失败 · {}", e.kind())
}
fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let temp = path.with_extension("writing");
    fs::write(&temp, bytes).map_err(io_error)?;
    fs::rename(temp, path).map_err(io_error)
}
fn write_task(p: &Path, t: &Task) -> Result<()> {
    atomic(
        &p.join("task.json"),
        &serde_json::to_vec(t).map_err(|_| "无法保存任务")?,
    )
}
fn read_task(p: &Path) -> Option<Task> {
    serde_json::from_reader(BufReader::new(File::open(p.join("task.json")).ok()?)).ok()
}
pub fn tasks(profile: &str) -> Vec<Task> {
    let mut rows = vec![];
    if let Ok(items) = fs::read_dir(root(profile)) {
        for item in items.flatten() {
            let p = item.path();
            if let Some(mut t) = read_task(&p)
                && dir(profile, &t.episode) == p
            {
                if matches!(t.phase.as_str(), "等待" | "下载中")
                    && !RUNNING.lock().unwrap().contains_key(&p)
                {
                    t.phase = "已暂停".into();
                }
                rows.push(t);
            }
        }
    }
    rows.sort_by(|a, b| {
        a.episode
            .title
            .cmp(&b.episode.title)
            .then(a.episode.index.cmp(&b.episode.index))
    });
    rows
}
pub fn pause(profile: &str, e: &Episode) {
    if let Some(stop) = RUNNING.lock().unwrap().get(&dir(profile, e)) {
        stop.store(true, Ordering::Release);
    }
}
pub fn pause_all() {
    for stop in RUNNING.lock().unwrap().values() {
        stop.store(true, Ordering::Release);
    }
}
pub fn remove(profile: &str, e: &Episode) -> Result<()> {
    let p = dir(profile, e);
    let active = RUNNING.lock().unwrap();
    if active.contains_key(&p) {
        return Err("请先暂停并等待当前写入结束".into());
    }
    if read_task(&p).is_none() {
        return Err("任务不存在".into());
    }
    GRANTS.lock().unwrap().retain(|_, v| v.dir != p);
    fs::remove_dir_all(p).map_err(io_error)
}
#[derive(Serialize, Deserialize)]
struct DownloadSource {
    url: String,
    headers: BTreeMap<String, String>,
}
pub fn start(profile: &str, e: Episode, source: Option<&str>) -> Result<()> {
    start_with(profile, e, source, options(profile))
}
pub fn start_with(profile: &str, e: Episode, source: Option<&str>, prefs: Options) -> Result<()> {
    let p = dir(profile, &e);
    let export_to = if prefs.mode == Destination::Filesystem {
        Some(export::chosen_directory(profile).ok_or("请先在本机下载中选择导出目录")?)
    } else {
        None
    };
    let owner_profile = profile.to_owned();
    let mut jobs = RUNNING.lock().unwrap();
    if jobs.contains_key(&p) {
        return Err("本集已经在下载队列中".into());
    }
    if jobs.len() >= 64 {
        return Err("队列已有 64 项，请等待或暂停部分任务".into());
    }
    fs::create_dir_all(&p).map_err(io_error)?;
    if let Some(source) = source {
        let (url, headers) = crate::relay::download_source(source).ok_or("当前媒体地址不能下载")?;
        let data =
            serde_json::to_vec(&DownloadSource { url, headers }).map_err(|_| "下载地址无效")?;
        let sealed = crate::session_store::protect(&data).ok_or("Windows 无法加密下载地址")?;
        atomic(&p.join("source.bin"), &sealed)?;
    }
    let raw = fs::read(p.join("source.bin")).map_err(io_error)?;
    let data = crate::session_store::unprotect(&raw).ok_or("请回到播放页重新获取下载地址")?;
    let source = if data.first() == Some(&b'{') {
        serde_json::from_slice(&data).map_err(|_| "下载地址无效")?
    } else {
        // Older encrypted descriptors contained just the upstream URL.
        DownloadSource {
            url: String::from_utf8(data).map_err(|_| "下载地址无效")?,
            headers: BTreeMap::new(),
        }
    };
    let task = Task {
        episode: e,
        phase: "等待".into(),
        ..Default::default()
    };
    write_task(&p, &task)?;
    GRANTS.lock().unwrap().retain(|_, grant| grant.dir != p);
    let stop = Arc::new(AtomicBool::new(false));
    jobs.insert(p.clone(), stop.clone());
    let running = p.clone();
    std::thread::Builder::new()
        .name("moontv-offline".into())
        .spawn(move || {
            let mut task = task;
            let mut slots = ACTIVE.lock().unwrap();
            while *slots >= prefs.parallel.clamp(1, 10) && !stop.load(Ordering::Acquire) {
                slots = AVAILABLE
                    .wait_timeout(slots, Duration::from_millis(200))
                    .unwrap()
                    .0;
            }
            *slots += 1;
            drop(slots);
            let mut download = Download {
                p: &p,
                task: &mut task,
                stop: &stop,
                source: &source,
                timeout: prefs.timeout.clamp(10, 300),
                segments: prefs.segments.clamp(1, 32),
                publish_progress: true,
                stack: HashSet::new(),
                seen: HashMap::new(),
            };
            let result = download.fetch_episode(&source.url);
            match result {
                Ok(file) if !stop.load(Ordering::Acquire) => {
                    task.entry = file;
                    task.phase = "已完成".into();
                    task.message.clear();
                }
                _ if stop.load(Ordering::Acquire) => {
                    task.phase = "已暂停".into();
                    task.message = "已保存完整分片".into();
                }
                Err(error) => {
                    task.phase = "失败".into();
                    task.message = error;
                }
                Ok(_) => {
                    task.phase = "已暂停".into();
                }
            }
            if write_task(&p, &task).is_ok()
                && task.phase == "已完成"
                && let Some(dest) = export_to
            {
                task.message = match export::copy_to_directory(&owner_profile, &task.episode, &dest)
                {
                    Ok(name) => format!("已导出 {name}"),
                    Err(err) => format!("缓存完整，导出失败，可手动另存 · {err}"),
                };
                let _ = write_task(&p, &task);
            }
            *ACTIVE.lock().unwrap() -= 1;
            AVAILABLE.notify_all();
            RUNNING.lock().unwrap().remove(&p);
        })
        .map_err(|e| {
            jobs.remove(&running);
            io_error(e)
        })?;
    Ok(())
}
pub fn complete(profile: &str, e: &Episode) -> Option<(PathBuf, String)> {
    let p = dir(profile, e);
    let t = read_task(&p)?;
    if t.phase != "已完成"
        || !t.sizes.contains_key(&t.entry)
        || t.sizes.iter().any(|(name, size)| {
            !safe_name(name)
                || *size == 0
                || fs::metadata(p.join(name)).map(|m| m.len()).ok() != Some(*size)
        })
    {
        return None;
    }
    Some((p, t.entry))
}
fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || b == b'.' || b.is_ascii_lowercase())
        && !name.contains("..")
}
struct Download<'a> {
    source: &'a DownloadSource,
    p: &'a Path,
    task: &'a mut Task,
    timeout: u64,
    segments: usize,
    publish_progress: bool,
    stop: &'a AtomicBool,
    stack: HashSet<String>,
    seen: HashMap<String, String>,
}
impl Download<'_> {
    fn check(&self) -> Result<()> {
        if self.stop.load(Ordering::Acquire) {
            Err("已暂停".into())
        } else {
            Ok(())
        }
    }
    fn request(&self, url: &str) -> Result<ureq::Response> {
        self.check()?;
        let target = if !self.source.headers.is_empty()
            && crate::model::same_origin(url, &self.source.url)
        {
            crate::relay::script_url(url, &self.source.headers)
                .ok_or("片源请求凭据已失效，请重新连接")?
        } else {
            crate::relay::url(url).unwrap_or_else(|| url.into())
        };
        crate::api_transport::proxy_agent_builder(&target)
            .timeout(Duration::from_secs(self.timeout))
            .build()
            .get(&target)
            .call()
            .map_err(|e| match e {
                ureq::Error::Status(n, _) => format!("媒体请求失败 · HTTP {n}"),
                _ => "连接媒体失败或超时".into(),
            })
    }
    fn fetch_episode(&mut self, url: &str) -> Result<String> {
        self.task.phase = "下载中".into();
        write_task(self.p, self.task)?;
        let response = self.request(url)?;
        let base = Url::parse(response.get_url()).map_err(|_| "媒体地址格式异常")?;
        let mut incoming = response.into_reader();
        let mut prefix = [0u8; 8];
        incoming.read_exact(&mut prefix).map_err(io_error)?;
        let reader = io::Cursor::new(prefix).chain(incoming);
        if prefix.starts_with(b"#EXTM3U") {
            self.manifest(&base, reader)
        } else {
            if &prefix[4..] != b"ftyp" {
                return Err("当前资源不是可保存的 MP4 或 HLS 点播".into());
            }
            self.store("episode.mp4", reader)?;
            Ok("episode.mp4".into())
        }
    }
    fn store(&mut self, name: &str, mut reader: impl Read) -> Result<()> {
        let path = self.p.join(name);
        let temp = self.p.join(format!("{name}.partial"));
        let mut out = File::create(&temp).map_err(io_error)?;
        let mut hash = Sha256::new();
        let mut bytes = 0u64;
        let mut buf = vec![0; 128 * 1024];
        loop {
            self.check()?;
            let n = reader.read(&mut buf).map_err(io_error)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(io_error)?;
            hash.update(&buf[..n]);
            bytes += n as u64;
        }
        if bytes == 0 {
            return Err("上游返回空媒体文件".into());
        }
        out.sync_data().map_err(io_error)?;
        drop(out);
        fs::rename(temp, path).map_err(io_error)?;
        atomic(
            &self.p.join(format!("{name}.hash")),
            format!("{:x}", hash.finalize()).as_bytes(),
        )?;
        self.record(name, bytes)
    }
    fn record(&mut self, name: &str, bytes: u64) -> Result<()> {
        if self.task.sizes.insert(name.into(), bytes).is_none() {
            self.task.objects += 1;
            self.task.bytes += bytes;
            // The final manifest always commits the entire size map. Limit
            // intermediate state writes for long VOD playlists.
            if self.publish_progress
                && (self.task.objects < 4 || self.task.objects.is_multiple_of(16))
            {
                write_task(self.p, self.task)?;
            }
        }
        Ok(())
    }
    fn cached(&mut self, name: &str) -> bool {
        let Ok(expected) = fs::read_to_string(self.p.join(format!("{name}.hash"))) else {
            return false;
        };
        let Ok(mut file) = File::open(self.p.join(name)) else {
            return false;
        };
        let mut hasher = Sha256::new();
        let Ok(bytes) = io::copy(&mut file, &mut hasher) else {
            return false;
        };
        bytes > 0
            && expected == format!("{:x}", hasher.finalize())
            && self.record(name, bytes).is_ok()
    }
    fn object(&mut self, base: &Url, uri: &str, ext: &str) -> Result<String> {
        self.check()?;
        let ref_url = base.join(uri).map_err(|_| "媒体子资源地址异常")?;
        let raw = crate::relay::resource(ref_url.as_str()).ok_or("不支持的媒体子资源协议")?;
        let key = format!("{raw}\n{ext}");
        if let Some(name) = self.seen.get(&key) {
            return Ok(name.clone());
        }
        let name = format!("{}.{}", digest(&raw), ext);
        let file = if ext == "m3u8" {
            if self.stack.len() >= 5 || !self.stack.insert(raw.clone()) {
                return Err("播放清单嵌套过深或循环引用".into());
            }
            let response = self.request(&raw)?;
            let actual = Url::parse(response.get_url()).map_err(|_| "清单地址异常")?;
            let out = self.manifest(&actual, response.into_reader())?;
            self.stack.remove(&raw);
            out
        } else {
            if !self.cached(&name) {
                let response = self.request(&raw)?;
                self.store(&name, response.into_reader())?;
            }
            name
        };
        self.seen.insert(key, file.clone());
        Ok(file)
    }
    fn parallel_segments(&mut self, base: &Url, data: &str) -> Result<()> {
        if self.segments <= 1 {
            return Ok(());
        }
        let mut unique = HashSet::new();
        let mut pending = Vec::new();
        for uri in data
            .lines()
            .map(str::trim)
            .filter(|p| !p.is_empty() && !p.starts_with('#'))
        {
            let address = base.join(uri).map_err(|_| "分片地址无效")?;
            let raw = crate::relay::resource(address.as_str()).ok_or("不支持的媒体子资源协议")?;
            let ext = if data.contains("#EXT-X-MAP:") {
                "m4s"
            } else if uri.split('?').next().unwrap_or("").ends_with(".vtt") {
                "vtt"
            } else {
                "ts"
            };
            if unique.insert((raw.clone(), ext)) {
                pending.push((raw, ext));
            }
        }
        let (source, p, stop, timeout) = (self.source, self.p, self.stop, self.timeout);
        for batch in pending.chunks(self.segments) {
            self.check()?;
            let rows = std::thread::scope(|scope| -> Result<Vec<_>> {
                let mut workers = vec![];
                for (raw, ext) in batch {
                    workers.push(
                        std::thread::Builder::new()
                            .name("moontv-offline-segment".into())
                            .spawn_scoped(scope, move || -> Result<_> {
                                let mut sizes = Task::default();
                                let mut transfer = Download {
                                    source,
                                    p,
                                    stop,
                                    timeout,
                                    segments: 1,
                                    publish_progress: false,
                                    task: &mut sizes,
                                    stack: Default::default(),
                                    seen: Default::default(),
                                };
                                let name = format!("{}.{}", digest(raw), ext);
                                if !transfer.cached(&name) {
                                    let response = transfer.request(raw)?;
                                    transfer.store(&name, response.into_reader())?;
                                }
                                let bytes = sizes.sizes[&name];
                                Ok((format!("{raw}\n{ext}"), name, bytes))
                            })
                            .map_err(io_error)?,
                    );
                }
                workers
                    .into_iter()
                    .map(|w| w.join().map_err(|_| "分片任务中断")?)
                    .collect()
            })?;
            for (key, name, bytes) in rows {
                self.record(&name, bytes)?;
                self.seen.insert(key, name);
            }
        }
        Ok(())
    }
    fn manifest(&mut self, base: &Url, reader: impl Read) -> Result<String> {
        let mut data = String::new();
        reader
            .take(4 * 1024 * 1024 + 1)
            .read_to_string(&mut data)
            .map_err(io_error)?;
        if data.len() > 4 * 1024 * 1024 || !data.trim_start().starts_with("#EXTM3U") {
            return Err("清单格式或长度异常".into());
        }
        let master = data.lines().any(|l| l.starts_with("#EXT-X-STREAM-INF:"));
        if !master && !data.lines().any(|l| l.trim() == "#EXT-X-ENDLIST") {
            return Err("只支持已经结束的点播清单".into());
        }
        if !master
            && !data
                .lines()
                .any(|l| l.contains("URI=") && !l.starts_with("#EXT-X-MAP:"))
        {
            self.parallel_segments(base, &data)?;
        }
        let mut output = String::new();
        let mut variant = false;
        for line in data.lines().map(str::trim) {
            self.check()?;
            if line.is_empty() {
                continue;
            }
            let line = if let Some((prefix, rest)) = line.split_once("URI=\"") {
                let (uri, end) = rest.split_once('"').ok_or("子资源地址没有结束引号")?;
                let ext = if line.starts_with("#EXT-X-KEY:")
                    || line.starts_with("#EXT-X-SESSION-KEY:")
                {
                    if !line.contains("METHOD=AES-128")
                        || line.contains("KEYFORMAT=") && !line.contains("KEYFORMAT=\"identity\"")
                    {
                        return Err("此加密格式不支持离线保存".into());
                    }
                    "key"
                } else if line.starts_with("#EXT-X-MAP:") {
                    "mp4"
                } else if master
                    && (line.starts_with("#EXT-X-MEDIA:")
                        || line.starts_with("#EXT-X-I-FRAME-STREAM-INF:"))
                {
                    "m3u8"
                } else {
                    return Err("清单包含未支持的外部资源".into());
                };
                let file = self.object(base, uri, ext)?;
                format!("{prefix}URI=\"{file}\"{end}")
            } else if line.starts_with('#') {
                if line.starts_with("#EXT-X-STREAM-INF:") {
                    variant = true;
                }
                line.into()
            } else {
                let ext = if variant {
                    variant = false;
                    "m3u8"
                } else if data.contains("#EXT-X-MAP:") {
                    "m4s"
                } else if line.split('?').next().unwrap_or("").ends_with(".vtt") {
                    "vtt"
                } else {
                    "ts"
                };
                self.object(base, line, ext)?
            };
            output.push_str(&line);
            output.push('\n');
        }
        let name = format!("{}.m3u8", digest(&output));
        self.store(&name, output.as_bytes())?;
        Ok(name)
    }
}

#[derive(Clone)]
struct Grant {
    profile: String,
    dir: PathBuf,
    files: HashSet<String>,
}
static GRANTS: LazyLock<Mutex<HashMap<String, Grant>>> = LazyLock::new(Default::default);
pub fn reset() {
    pause_all();
    GRANTS.lock().unwrap().clear();
}
pub fn playback(profile: &str, e: &Episode) -> Option<String> {
    let path = dir(profile, e);
    // Avoid reading remote metadata or mounting a half-written download.
    if !path.join("task.json").is_file() {
        return None;
    }
    let (folder, entry) = complete(profile, e)?;
    let base = crate::media_server::start()?;
    let mut grants = GRANTS.lock().ok()?;
    let existing = grants
        .iter()
        .find(|(_, v)| v.profile == profile && v.dir == folder)
        .map(|(key, _)| key.clone());
    let key = if let Some(key) = existing {
        key
    } else {
        use windows::Win32::Security::Cryptography::{
            BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
        };
        let mut random = [0u8; 24];
        unsafe { BCryptGenRandom(None, &mut random, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
            .ok()
            .ok()?;
        let key = digest(random);
        grants.insert(
            key.clone(),
            Grant {
                profile: profile.into(),
                dir: folder,
                files: read_task(&path)?.sizes.into_keys().collect(),
            },
        );
        key
    };
    Some(format!(
        "{}/offline/{key}/{entry}",
        base.strip_suffix("/media")?
    ))
}
pub(crate) fn resolve_file(relative: &str) -> Option<PathBuf> {
    let (key, file) = relative.split_once('/')?;
    let grants = GRANTS.lock().ok()?;
    let grant = grants.get(key)?;
    if !safe_name(file) || !grant.files.contains(file) {
        return None;
    }
    let root = grant.dir.canonicalize().ok()?;
    let path = root.join(file).canonicalize().ok()?;
    (path.starts_with(&root) && path.is_file()).then_some(path)
}

#[path = "offline_export.rs"]
pub mod export;
