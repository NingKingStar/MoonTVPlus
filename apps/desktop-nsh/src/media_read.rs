//! Read-only media operations run outside the playback engine. The worker can
//! terminate a stalled decoder without pausing, seeking or replacing playback.
use serde::Deserialize;
use std::{
    io::Read,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, &'static str>;
pub type Cancel = Arc<AtomicBool>;
fn executable(name: &str) -> Result<PathBuf> {
    let dir = std::env::var_os("MOONTV_MEDIA_TOOLS_TEST")
        .filter(|_| cfg!(debug_assertions))
        .map(PathBuf::from)
        .or_else(|| {
            Some(
                std::env::current_exe()
                    .ok()?
                    .parent()?
                    .join("runtime/media"),
            )
        })
        .ok_or("无法定位媒体组件")?;
    dir.join(name)
        .canonicalize()
        .map_err(|_| "缺少媒体读取组件，请使用完整试用目录")
}
fn read_media(
    name: &str,
    url: &str,
    before: &[&str],
    after: &[&str],
    limit: usize,
    seconds: u64,
    cancel: &Cancel,
) -> Result<Vec<u8>> {
    if cancel.load(Ordering::Relaxed) {
        return Err("已取消读取");
    }
    let parsed = url::Url::parse(url).map_err(|_| "该媒体地址不可读取")?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err("仅支持播放器的 HTTP(S) 媒体地址");
    }
    let exe = executable(name)?;
    let mut command = Command::new(&exe);
    if parsed.scheme() == "https" {
        command.args(["-tls_verify", "1"]);
    }
    let mut child = command
        .current_dir(exe.parent().ok_or("媒体组件目录无效")?)
        .creation_flags(0x08000000)
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "http,https,tcp,tls,crypto",
            "-rw_timeout",
            "8000000",
            "-probesize",
            "6000000",
            "-analyzeduration",
            "5000000",
        ])
        .args(before)
        .args(["-i", url])
        .args(after)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "无法启动媒体读取组件")?;
    let pipe = child.stdout.take().expect("stdout piped");
    let reader = std::thread::Builder::new().spawn(move || {
        let mut bytes = vec![];
        pipe.take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let Ok(reader) = reader else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("无法读取媒体输出");
    };
    let start = Instant::now();
    let result = loop {
        if cancel.load(Ordering::Relaxed) {
            break Err("已取消读取");
        }
        if start.elapsed() > Duration::from_secs(seconds) {
            break Err("媒体读取超时");
        }
        match child.try_wait() {
            Ok(Some(s)) => break Ok(s.success()),
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(_) => break Err("无法读取媒体状态"),
        }
    };
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let bytes = reader
        .join()
        .ok()
        .and_then(|r| r.ok())
        .ok_or("媒体数据读取中断")?;
    if bytes.len() > limit {
        return Err("媒体输出超出大小限制");
    }
    if !result? {
        return Err("解码器未能读取此媒体");
    }
    Ok(bytes)
}
#[derive(Clone, PartialEq, Deserialize)]
pub struct EmbeddedTrack {
    pub index: u32,
    codec_name: String,
    #[serde(default)]
    tags: std::collections::BTreeMap<String, String>,
}
impl EmbeddedTrack {
    pub fn label(&self) -> String {
        let bits = [self.tags.get("title"), self.tags.get("language")]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(" · ");
        format!("字幕轨 {} · {} {}", self.index, self.codec_name, bits)
    }
    pub fn supported(&self) -> bool {
        matches!(
            self.codec_name.as_str(),
            "hdmv_pgs_subtitle"
                | "ass"
                | "ssa"
                | "subrip"
                | "webvtt"
                | "mov_text"
                | "text"
                | "ttml"
        )
    }
}
pub fn tracks(url: &str, cancel: &Cancel) -> Result<Vec<EmbeddedTrack>> {
    #[derive(Deserialize)]
    struct Probe {
        streams: Vec<EmbeddedTrack>,
    }
    let bytes = read_media(
        "ffprobe.exe",
        url,
        &[],
        &[
            "-select_streams",
            "s",
            "-show_entries",
            "stream=index,codec_name:stream_tags=title,language",
            "-of",
            "json",
        ],
        262144,
        18,
        cancel,
    )?;
    serde_json::from_slice::<Probe>(&bytes)
        .map(|p| p.streams)
        .map_err(|_| "媒体轨道信息无效")
}
pub fn subtitle(
    url: &str,
    track: &EmbeddedTrack,
    cancel: &Cancel,
) -> Result<crate::subtitles::Track> {
    if !track.supported() {
        return Err("尚不支持该容器字幕编码");
    }
    let (codec, format, limit) = match track.codec_name.as_str() {
        "hdmv_pgs_subtitle" => ("copy", "sup", crate::pgs::LIMIT),
        "ass" | "ssa" => ("ass", "ass", 2 << 20),
        _ => ("srt", "srt", 2 << 20),
    };
    let bytes = read_media(
        "ffmpeg.exe",
        url,
        &[],
        &[
            "-map",
            &format!("0:{}", track.index),
            "-c:s",
            codec,
            "-f",
            format,
            "pipe:1",
        ],
        limit,
        120,
        cancel,
    )?;
    match format {
        "sup" => crate::subtitles::Track::from_pgs(track.label(), &bytes),
        "ass" => crate::subtitles::Track::from_ass(track.label(), &bytes),
        _ => crate::subtitles::Track::from_bytes(track.label(), &bytes, false),
    }
}
pub fn frame(url: &str, at: f64, thumbnail: bool, cancel: &Cancel) -> Result<Vec<u8>> {
    if !at.is_finite() || at < 0. {
        return Err("媒体时间无效");
    }
    let scale = if thumbnail {
        "scale=192:108:force_original_aspect_ratio=decrease,pad=192:108:(ow-iw)/2:(oh-ih)/2"
    } else {
        "null"
    };
    let (codec, format, limit) = if thumbnail {
        ("rawvideo", "rawvideo", 192 * 108 * 4)
    } else {
        ("bmp", "image2pipe", 64 << 20)
    };
    let bytes = read_media(
        "ffmpeg.exe",
        url,
        &["-ss", &format!("{at:.3}")],
        &[
            "-map",
            "0:v:0",
            "-frames:v",
            "1",
            "-vf",
            scale,
            "-threads",
            "1",
            "-pix_fmt",
            "rgba",
            "-c:v",
            codec,
            "-f",
            format,
            "pipe:1",
        ],
        limit,
        20,
        cancel,
    )?;
    if !thumbnail {
        let frame = image::load_from_memory_with_format(&bytes, image::ImageFormat::Bmp)
            .map_err(|_| "目标时间没有可读取的视频帧")?;
        let mut out = std::io::Cursor::new(Vec::new());
        frame
            .write_to(&mut out, image::ImageFormat::Png)
            .map_err(|_| "无法编码为 PNG")?;
        return Ok(out.into_inner());
    }
    if bytes.len() != limit {
        return Err("目标时间没有可读取的视频帧");
    }
    Ok(bytes)
}

/// Dropping the awaiting UI task also interrupts its decoder.
pub async fn background<T: Send + 'static>(
    cancel: Cancel,
    work: impl FnOnce(&Cancel) -> Result<T> + Send + 'static,
) -> Result<T> {
    struct Guard(Cancel);
    impl Drop for Guard {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    let _guard = Guard(cancel.clone());
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("moontv-media-reader".into())
        .spawn(move || {
            let _ = tx.send(work(&cancel));
        })
        .map_err(|_| "无法启动读取任务")?;
    rx.await.unwrap_or(Err("媒体读取已结束"))
}

pub fn save_png(dest: &std::path::Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let parent = dest.parent().ok_or("无法定位保存目录")?;
    let mut tmp = None;
    for n in 0..128 {
        let path = parent.join(format!(".moontv-frame-{}-{n}.tmp", std::process::id()));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(f) => {
                tmp = Some((path, f));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => break,
        }
    }
    let (path, mut file) = tmp.ok_or("无法创建临时图像文件")?;
    let write = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    if write.and_then(|_| std::fs::rename(&path, dest)).is_err() {
        let _ = std::fs::remove_file(path);
        return Err("图像保存失败，请检查磁盘与目录权限");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn container_track_thumbnail_and_original_frame_are_read_independently() {
        let Some(runtime) = std::env::var_os("MOONTV_MEDIA_TOOLS_TEST") else {
            return;
        };
        let dir = std::env::temp_dir().join(format!(
            "moontv-media-{}-{}",
            std::process::id(),
            crate::api_transport::now_ms()
        ));
        std::fs::create_dir(&dir).unwrap();
        let root = PathBuf::from(std::env::var_os("MOONTV_MEDIA_DIR").unwrap());
        let srt = dir.join("fixture.srt");
        std::fs::write(&srt,"1\n00:00:00,200 --> 00:00:01,000\n第一段字幕\n\n2\n00:00:01,200 --> 00:00:02,500\n第二段字幕\n").unwrap();
        let ffmpeg = PathBuf::from(runtime).join("ffmpeg.exe");
        let result = Command::new(ffmpeg)
            .creation_flags(0x08000000)
            .args(["-v", "error", "-i"])
            .arg(root.join("clip.mp4"))
            .arg("-i")
            .arg(srt)
            .args([
                "-map",
                "0:v:0",
                "-map",
                "1:s:0",
                "-c:v",
                "copy",
                "-c:s",
                "mov_text",
                "-metadata:s:s:0",
                "language=zho",
                "-t",
                "3",
                "-movflags",
                "+faststart",
            ])
            .arg(dir.join("fixture.mp4"))
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let url = format!(
            "{}/fixture.mp4",
            crate::media_server::listen_at(dir.clone()).unwrap()
        );
        let cancel = Cancel::default();
        let list = tracks(&url, &cancel).unwrap();
        assert_eq!(list.len(), 1);
        assert!(list[0].label().contains("zho"));
        let track = subtitle(&url, &list[0], &cancel).unwrap();
        assert_eq!(track.at(0.4), "第一段字幕");
        assert_eq!(track.at(1.6), "第二段字幕");
        assert!(track.at(2.8).is_empty());
        let first = frame(&url, 0.4, true, &cancel).unwrap();
        let later = frame(&url, 1.6, true, &cancel).unwrap();
        assert_ne!(first, later);
        assert_eq!(first, frame(&url, 0.4, true, &cancel).unwrap());
        let png = frame(&url, 1.6, false, &cancel).unwrap();
        let dest = dir.join("current.png");
        save_png(&dest, &png).unwrap();
        assert_eq!(std::fs::read(dest).unwrap(), png);
        cancel.store(true, Ordering::Relaxed);
        assert!(frame(&url, 0., true, &cancel).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
