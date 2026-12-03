use crate::quality;
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    time::{Duration, Instant},
};
use url::Url;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Criterion {
    Speed,
    Resolution,
    #[default]
    Balanced,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub automatic: bool,
    pub criterion: Criterion,
    pub thorough: bool,
    pub timeout_ms: u32,
    pub speed_weight: u8,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            automatic: true,
            criterion: Criterion::Balanced,
            thorough: false,
            timeout_ms: 4000,
            speed_weight: 60,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub kbps: f64,
    pub latency_ms: u64,
    pub height: Option<u32>,
}
impl Sample {
    pub fn score(&self, o: Options, max_speed: f64, max_height: u32) -> f64 {
        let w = match o.criterion {
            Criterion::Speed => 1.0,
            Criterion::Resolution => 0.0,
            Criterion::Balanced => f64::from(o.speed_weight.min(100)) / 100.0,
        };
        w * self.kbps / max_speed.max(1.0)
            + (1.0 - w) * f64::from(self.height.unwrap_or(0)) / f64::from(max_height.max(1))
    }
}
fn fetch(url: &str, bytes: usize, timeout: Duration) -> Result<ureq::Response, String> {
    let uri = Url::parse(url).map_err(|_| "媒体地址无效")?;
    if !matches!(uri.scheme(), "https" | "http")
        || !uri.username().is_empty()
        || uri.password().is_some()
    {
        return Err("不支持此媒体地址".into());
    }
    crate::api_transport::proxy_agent_builder(url)
        .timeout(timeout)
        .build()
        .get(url)
        .set("Range", &format!("bytes=0-{}", bytes - 1))
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(n, _) => format!("HTTP {n}"),
            _ => "超时或连接失败".into(),
        })
}
fn measure(mut url: String, thorough: bool, timeout_ms: u32) -> Result<Sample, String> {
    let start = Instant::now();
    let mut height = None;
    let timeout = Duration::from_millis(u64::from(timeout_ms.clamp(4000, 30000)));
    let cap = if thorough { 512 * 1024 } else { 64 * 1024 };
    for _ in 0..5 {
        let remaining = timeout
            .checked_sub(start.elapsed())
            .filter(|t| !t.is_zero())
            .ok_or("采样超时")?;
        let begin = Instant::now();
        let response = fetch(&url, cap, remaining)?;
        let address = Url::parse(response.get_url()).map_err(|_| "响应地址异常")?;
        let mime = response
            .header("Content-Type")
            .unwrap_or_default()
            .to_lowercase();
        let mut bytes = vec![];
        response
            .into_reader()
            .take(cap as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| "读取媒体失败")?;
        if bytes.starts_with(b"#EXTM3U") {
            let text = std::str::from_utf8(&bytes).map_err(|_| "清单编码异常")?;
            if text.contains("#EXT-X-STREAM-INF:") {
                let top = quality::variants(text, &address)?
                    .into_iter()
                    .max_by_key(|v| v.bandwidth)
                    .ok_or("主清单无可用视频")?;
                height = top.height;
                url = top.manifest.lines().last().ok_or("缺少子清单")?.into();
            } else {
                let segment = text
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty() && !l.starts_with('#'))
                    .ok_or("清单未返回媒体分片")?;
                url = address.join(segment).map_err(|_| "分片地址无效")?.into();
            }
            continue;
        }
        if bytes.is_empty()
            || mime.contains("text/html")
            || mime.contains("json")
            || bytes.starts_with(b"<!DOCTYPE")
        {
            return Err("响应不是可采样的媒体".into());
        }
        let elapsed = begin.elapsed().as_secs_f64().max(0.001);
        return Ok(Sample {
            kbps: bytes.len() as f64 * 8.0 / elapsed / 1000.0,
            latency_ms: start.elapsed().as_millis() as u64,
            height,
        });
    }
    Err("清单嵌套超过采样上限".into())
}
pub async fn sample(url: String, thorough: bool, timeout_ms: u32) -> Result<Sample, String> {
    tokio::task::spawn_blocking(move || measure(url, thorough, timeout_ms))
        .await
        .map_err(|_| "测速任务中断")?
}
