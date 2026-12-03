use ring::rand::{SecureRandom, SystemRandom};
use std::{
    collections::HashMap,
    io::Read,
    sync::{LazyLock, Mutex},
    time::Duration,
};
use url::Url;

#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    pub label: String,
    pub bandwidth: u64,
    pub height: Option<u32>,
    pub manifest: String,
}
static MANIFESTS: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Default::default);

fn absolute(base: &Url, path: &str) -> Result<String, String> {
    let url = base.join(path).map_err(|_| "主清单地址无效")?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("清单含不支持的媒体地址".into());
    }
    Ok(url.into())
}
fn absolute_tags(base: &Url, line: &str) -> Result<String, String> {
    let Some((before, tail)) = line.split_once("URI=\"") else {
        return Ok(line.into());
    };
    let Some((uri, after)) = tail.split_once('"') else {
        return Err("媒体组地址格式异常".into());
    };
    Ok(format!("{before}URI=\"{}\"{after}", absolute(base, uri)?))
}
pub fn variants(body: &str, base: &Url) -> Result<Vec<Variant>, String> {
    let mut common = String::new();
    let mut rows = Vec::new();
    let mut next = None;
    for line in body.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(info) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            next = Some(info);
            continue;
        }
        if line.starts_with("#EXT-X-I-FRAME-STREAM-INF:") {
            continue;
        }
        if line.starts_with('#') {
            common.push_str(&absolute_tags(base, line)?);
            common.push('\n');
            continue;
        }
        if let Some(info) = next.take() {
            rows.push((info, absolute(base, line)?));
        } else {
            return Ok(vec![]);
        }
    }
    if !common.starts_with("#EXTM3U") || next.is_some() {
        return Err("主清单不完整".into());
    }
    rows.into_iter()
        .take(64)
        .enumerate()
        .map(|(i, (info, url))| {
            let attribute = |k: &str| info.split(',').find_map(|a| a.trim().strip_prefix(k));
            let bandwidth = attribute("BANDWIDTH=")
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or_default();
            let label = match (attribute("RESOLUTION="), bandwidth) {
                (Some(size), b) if b > 0 => format!("{size} · {} kb/s", b / 1000),
                (Some(size), _) => size.into(),
                (None, b) if b > 0 => format!("{} kb/s", b / 1000),
                _ => format!("线路 {}", i + 1),
            };
            Ok(Variant {
                label,
                bandwidth,
                height: attribute("RESOLUTION=")
                    .and_then(|s| s.split_once('x'))
                    .and_then(|(_, h)| h.parse().ok()),
                manifest: format!("{common}#EXT-X-STREAM-INF:{info}\n{url}\n"),
            })
        })
        .collect()
}
pub async fn inspect(url: String) -> Result<Vec<Variant>, String> {
    tokio::task::spawn_blocking(move || {
        let response = crate::api_transport::proxy_agent_builder(&url)
            .timeout(Duration::from_secs(12))
            .build()
            .get(&url)
            .call()
            .map_err(|_| "无法读取当前清单")?;
        let address = Url::parse(response.get_url()).map_err(|_| "当前地址无效")?;
        let mut stream = response.into_reader();
        let mut prefix = [0; 7];
        if stream.read_exact(&mut prefix).is_err() || &prefix != b"#EXTM3U" {
            return Ok(vec![]);
        }
        let mut data = prefix.to_vec();
        stream
            .take(1024 * 1024 + 1)
            .read_to_end(&mut data)
            .map_err(|_| "清单读取失败")?;
        if data.len() > 1024 * 1024 {
            return Err("清单过大".into());
        }
        variants(
            std::str::from_utf8(&data).map_err(|_| "清单编码异常")?,
            &address,
        )
    })
    .await
    .map_err(|_| "清单读取任务中断")?
}
pub fn activate(v: &Variant) -> Result<String, String> {
    let root = crate::media_server::start().ok_or("本地媒体服务不可用")?;
    let mut key = [0u8; 24];
    SystemRandom::new()
        .fill(&mut key)
        .map_err(|_| "无法创建播放地址")?;
    let id = key.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let mut manifests = MANIFESTS.lock().unwrap();
    manifests.clear();
    manifests.insert(format!("{id}.m3u8"), v.manifest.clone());
    Ok(format!(
        "{}/quality/{id}.m3u8",
        root.trim_end_matches("/media")
    ))
}
pub(crate) fn manifest(id: &str) -> Option<String> {
    MANIFESTS.lock().ok()?.get(id).cloned()
}
pub(crate) fn clear() {
    MANIFESTS.lock().unwrap().clear()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_variant_preserves_audio_and_resolves_paths() {
        let base = Url::parse("http://localhost:1000/dir/master.m3u8").unwrap();
        let list=variants("#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",URI=\"../aud/list.m3u8\"\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=1280x720,AUDIO=\"a\"\n720/list.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=400000\n480/list.m3u8",&base).unwrap();
        assert_eq!(list.len(), 2);
        assert!(
            list[0]
                .manifest
                .contains("http://localhost:1000/aud/list.m3u8")
        );
        assert!(
            list[0]
                .manifest
                .contains("http://localhost:1000/dir/720/list.m3u8")
        );
        assert!(!list[0].manifest.contains("480/"));
        assert!(
            variants("#EXTM3U\n#EXTINF:2,\none.ts", &base)
                .unwrap()
                .is_empty()
        );
    }
}
