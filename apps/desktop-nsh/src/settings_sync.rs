use crate::{
    account::account_json, api_transport::ApiError, model::Settings, source_speed::Criterion,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

pub type Data = BTreeMap<String, String>;
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub data: Data,
    pub timestamp: Option<u64>,
}
pub async fn mode(base: &str, token: &str) -> Result<String, ApiError> {
    let v = account_json(
        base,
        token,
        "api/local-settings-sync?mode=config",
        "GET",
        None,
    )
    .await?;
    Ok(if v["enabled"] == true {
        v["mode"]
            .as_str()
            .filter(|s| matches!(*s, "manual" | "auto"))
            .unwrap_or("off")
    } else {
        "off"
    }
    .into())
}
pub async fn pull(base: &str, token: &str) -> Result<Snapshot, ApiError> {
    let r = account_json(base, token, "api/local-settings-sync", "GET", None).await?;
    if r["payload"].is_null() && r["updatedAt"].is_null() {
        return Ok(Default::default());
    }
    if r["payload"]["version"] != 1 {
        return Err(ApiError::BadResponse("云端备份版本无法读取".into()));
    }
    let data = serde_json::from_value(r["payload"]["data"].clone())
        .map_err(|_| ApiError::BadResponse("云端设置格式异常".into()))?;
    Ok(Snapshot {
        data,
        timestamp: r["updatedAt"].as_u64(),
    })
}
const HOME: [(&str, &str, &str); 6] = [
    ("movie", "hotMovies", "热门电影"),
    ("short", "hotDuanju", "热播短剧"),
    ("anime", "bangumiCalendar", "新番放送"),
    ("tv", "hotTvShows", "热门剧集"),
    ("show", "hotVarietyShows", "热门综艺"),
    ("upcoming", "upcomingContent", "即将上映"),
];
fn home_wire(s: &Settings) -> String {
    let mut entries = HOME;
    entries.sort_by_key(|(id, _, _)| {
        s.home_order
            .iter()
            .position(|i| i == id)
            .unwrap_or(usize::MAX)
    });
    let rows=entries.iter().enumerate().map(|(i,(id,wire,name))|json!({"id":wire,"name":name,"order":i,"enabled":!s.hidden_home.iter().any(|v|v==id)})).collect::<Vec<_>>();
    serde_json::Value::Array(rows).to_string()
}
fn restore_home(s: &mut Settings, raw: &str) -> Option<()> {
    let mut rows: Vec<serde_json::Value> = serde_json::from_str(raw).ok()?;
    if rows.len() > 64 {
        return None;
    }
    rows.sort_by_key(|r| r["order"].as_u64().unwrap_or(u64::MAX));
    let mut order = Vec::<String>::new();
    for row in rows {
        let Some(&(id, _, _)) = HOME
            .iter()
            .find(|(_, wire, _)| row["id"].as_str() == Some(*wire))
        else {
            continue;
        };
        if order.iter().any(|v| v == id) {
            return None;
        }
        let visible = row["enabled"].as_bool()?;
        s.hidden_home.retain(|v| v != id);
        if !visible {
            s.hidden_home.push(id.into());
        }
        order.push(id.into());
    }
    // Web clients only order shared shelves. Keep each desktop-only shelf at
    // its existing position when restoring either a complete or partial backup.
    let slots = crate::model::ordered_home_sections(s);
    let shared = order.clone();
    let mut incoming = order.into_iter();
    let merged: Vec<String> = slots
        .iter()
        .map(|&(id, _)| {
            if shared.iter().any(|value| value == id) {
                incoming.next().expect("one destination per shared shelf")
            } else {
                id.to_owned()
            }
        })
        .collect();
    if !slots
        .iter()
        .map(|&(id, _)| id)
        .eq(merged.iter().map(String::as_str))
    {
        s.home_order = merged;
    }
    Some(())
}
pub fn values(s: &Settings) -> Data {
    [
        ("homeModules", home_wire(s)),
        (
            "tmdb_backdrop_disabled",
            s.tmdb_backdrop_disabled.to_string(),
        ),
        ("enableOptimization", s.source_test.automatic.to_string()),
        ("quickForwardSeconds", s.fast_seek_seconds.to_string()),
        ("seekStepSeconds", s.seek_seconds.to_string()),
        (
            "preferStrategy",
            if s.source_test.thorough {
                "full"
            } else {
                "fast"
            }
            .into(),
        ),
        (
            "preferMode",
            match s.source_test.criterion {
                Criterion::Speed => "speed",
                Criterion::Resolution => "resolution",
                Criterion::Balanced => "balanced",
            }
            .into(),
        ),
        (
            "bufferStrategy",
            serde_json::to_value(s.buffer_strategy)
                .unwrap_or_default()
                .as_str()
                .unwrap_or("medium")
                .to_owned(),
        ),
        ("nextEpisodePreCache", s.precache_next.to_string()),
        (
            "downloadMode",
            serde_json::to_value(s.download_options.mode)
                .unwrap_or_default()
                .as_str()
                .unwrap_or("indexeddb")
                .to_owned(),
        ),
        ("speedTestTimeout", s.source_test.timeout_ms.to_string()),
        (
            "maxConcurrentDownloads",
            s.download_options.parallel.to_string(),
        ),
        (
            "downloadThreadsPerTask",
            s.download_options.segments.to_string(),
        ),
        (
            "downloadSegmentTimeout",
            (s.download_options.timeout * 1000).to_string(),
        ),
        ("exactSearch", s.exact_search.to_string()),
        (
            "searchTraditionalToSimplified",
            s.simplify_search.to_string(),
        ),
        ("disableDuanjuVertical", s.disable_portrait.to_string()),
        (
            "disableEpisodeTitleFetch",
            s.disable_episode_names.to_string(),
        ),
        ("disablePlaybackThumbnail", s.disable_thumbnail.to_string()),
        ("liveAutoSpeedTest", s.live_speed.to_string()),
        (
            "saveLivePlayRecords",
            s.live_history.unwrap_or(false).to_string(),
        ),
        (
            "disableAutoLoadDanmaku",
            s.comments.disable_auto.to_string(),
        ),
        (
            "danmaku_heatmap_disabled",
            s.comments.hide_heatmap.to_string(),
        ),
        ("danmakuMaxCount", s.comments.episode_limit.to_string()),
        ("nextEpisodeDanmakuPreload", s.comments.preload.to_string()),
        (
            "danmakuTraditionalToSimplified",
            s.comments.simplify.to_string(),
        ),
        (
            "homeContinueWatchingEnabled",
            (!s.hidden_home.iter().any(|id| id == "continue")).to_string(),
        ),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v))
    .chain(s.channels.values())
    .collect()
}
pub fn apply(s: &mut Settings, changes: &Data) -> Result<(), ApiError> {
    let mut next = s.clone();
    for (k, v) in changes {
        let invalid = || ApiError::BadResponse(format!("云端字段 {k} 的值不适用于桌面"));
        let number = || {
            v.parse::<u32>()
                .ok()
                .filter(|i| (1..=3600).contains(i))
                .ok_or_else(invalid)
        };
        let boolean = || v.parse::<bool>().map_err(|_| invalid());
        match k.as_str() {
            "tmdb_backdrop_disabled" => next.tmdb_backdrop_disabled = boolean()?,
            "enableOptimization" => next.source_test.automatic = boolean()?,
            "quickForwardSeconds" => next.fast_seek_seconds = number()?,
            "seekStepSeconds" => next.seek_seconds = number()?,
            "preferStrategy" => {
                next.source_test.thorough = match v.as_str() {
                    "fast" => false,
                    "full" => true,
                    _ => return Err(invalid()),
                }
            }
            "preferMode" => {
                next.source_test.criterion = match v.as_str() {
                    "speed" => Criterion::Speed,
                    "resolution" => Criterion::Resolution,
                    "balanced" => Criterion::Balanced,
                    _ => return Err(invalid()),
                }
            }
            "bufferStrategy" => {
                next.buffer_strategy = serde_json::from_value(json!(v)).map_err(|_| invalid())?
            }
            "nextEpisodePreCache" => next.precache_next = boolean()?,
            "speedTestTimeout" => {
                next.source_test.timeout_ms = v
                    .parse()
                    .ok()
                    .filter(|n| (4000..=30000).contains(n))
                    .ok_or_else(invalid)?
            }
            "downloadMode" => {
                next.download_options.mode =
                    serde_json::from_value(json!(v)).map_err(|_| invalid())?
            }
            "maxConcurrentDownloads" => {
                next.download_options.parallel = v
                    .parse()
                    .ok()
                    .filter(|n| (1..=10).contains(n))
                    .ok_or_else(invalid)?
            }
            "downloadThreadsPerTask" => {
                next.download_options.segments = v
                    .parse()
                    .ok()
                    .filter(|n| (1..=32).contains(n))
                    .ok_or_else(invalid)?
            }
            "downloadSegmentTimeout" => {
                next.download_options.timeout = v
                    .parse::<u64>()
                    .ok()
                    .filter(|n| (10000..=300000).contains(n) && n.is_multiple_of(1000))
                    .ok_or_else(invalid)?
                    / 1000
            }
            "exactSearch" => next.exact_search = boolean()?,
            "searchTraditionalToSimplified" => next.simplify_search = boolean()?,
            "disableDuanjuVertical" => next.disable_portrait = boolean()?,
            "disableEpisodeTitleFetch" => next.disable_episode_names = boolean()?,
            "disablePlaybackThumbnail" => next.disable_thumbnail = boolean()?,
            "liveAutoSpeedTest" => next.live_speed = boolean()?,
            "saveLivePlayRecords" => next.live_history = Some(boolean()?),
            "disableAutoLoadDanmaku" => next.comments.disable_auto = boolean()?,
            "danmaku_heatmap_disabled" => next.comments.hide_heatmap = boolean()?,
            "danmakuMaxCount" => {
                next.comments.episode_limit = v.parse::<u32>().map_err(|_| invalid())?
            }
            "nextEpisodeDanmakuPreload" => next.comments.preload = boolean()?,
            "danmakuTraditionalToSimplified" => next.comments.simplify = boolean()?,
            "homeModules" => {
                restore_home(&mut next, v).ok_or_else(invalid)?;
            }
            "homeContinueWatchingEnabled" => {
                next.hidden_home.retain(|id| id != "continue");
                if !boolean()? {
                    next.hidden_home.push("continue".into());
                }
            }
            _ => {
                next.channels.set(k, v)?;
            }
        }
    }
    *s = next;
    Ok(())
}
pub async fn backup(
    base: &str,
    token: &str,
    before: &Snapshot,
    local: &Data,
) -> Result<Snapshot, ApiError> {
    let remote = pull(base, token).await?;
    if remote != *before {
        return Err(ApiError::BadResponse(
            "另一设备已更新云端设置，请重新比较".into(),
        ));
    }
    let mut checked = Settings::default();
    apply(&mut checked, local)?;
    let allowed = values(&checked);
    let mut data = remote.data;
    for (k, v) in local {
        if allowed.contains_key(k) {
            data.insert(k.clone(), v.clone());
        }
    }
    // The endpoint replaces the entire payload. Do not send a filesystem
    // path or silently erase another client's saved path when merging it.
    if data
        .get("filesystemSavePath")
        .is_some_and(|v| !v.is_empty())
    {
        return Err(ApiError::BadResponse(
            "云端副本含设备目录。此实例只接受整份备份；请先从原设备移除该目录再合并。".into(),
        ));
    }
    let response = account_json(
        base,
        token,
        "api/local-settings-sync",
        "PUT",
        Some(
            json!({"payload":{"version":1,"data":data,"updatedAt":crate::api_transport::now_ms()}}),
        ),
    )
    .await?;
    if response["ok"] != true {
        return Err(ApiError::BadResponse("实例未确认设置备份".into()));
    }
    let saved = pull(base, token).await?;
    if saved.data != data {
        return Err(ApiError::BadResponse(
            "写入后云端内容发生变化，请重新比较".into(),
        ));
    }
    Ok(saved)
}
/// Merge only portable fields. Both ends changing the same key differently
/// requires an explicit directional decision.
pub fn merge(baseline: &Data, local: &Data, remote: &Data) -> Result<Data, Vec<String>> {
    let mut result = local.clone();
    let mut conflicts = Vec::new();
    for (k, v) in local {
        let Some(other) = remote.get(k) else { continue };
        if v == other {
            continue;
        }
        if Some(v) == baseline.get(k) {
            result.insert(k.clone(), other.clone());
        } else if Some(other) != baseline.get(k) {
            conflicts.push(k.clone());
        }
    }
    if conflicts.is_empty() {
        Ok(result)
    } else {
        Err(conflicts)
    }
}

/// Desktop-only, profile-specific copy of the portable fields. Legacy global
/// preferences belong to the last logged-in profile during migration.
pub fn restore_profile(profile: &str, s: &mut Settings, legacy: bool) {
    use nsh_core::storage::Storage;
    s.episode_filter = Storage::get_item(&format!("moontv.nsh.episode-filter.{profile}"))
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default();
    let snapshot = Storage::get_item(&format!("moontv.nsh.preferences.{profile}"))
        .and_then(|v| serde_json::from_str::<Data>(&v).ok());
    let legacy_downloads = snapshot
        .as_ref()
        .is_none_or(|m| !m.contains_key("maxConcurrentDownloads"));
    match snapshot {
        Some(data) => {
            let _ = apply(s, &values(&Settings::default()));
            let _ = apply(s, &data);
        }
        None if !legacy => {
            let _ = apply(s, &values(&Settings::default()));
        }
        None => {}
    }
    if legacy_downloads {
        s.download_options = crate::offline::options(profile);
    }
    save_profile(profile, s);
}
pub fn save_profile(profile: &str, s: &Settings) {
    if profile.is_empty() {
        return;
    }
    if let Ok(data) = serde_json::to_string(&s.episode_filter) {
        let _ = nsh_core::storage::Storage::set_item(
            format!("moontv.nsh.episode-filter.{profile}"),
            data,
        );
    }
    if let Ok(data) = serde_json::to_string(&values(s)) {
        let _ =
            nsh_core::storage::Storage::set_item(format!("moontv.nsh.preferences.{profile}"), data);
    }
}

#[cfg(test)]
mod home_backup_tests {
    use super::*;
    #[test]
    fn desktop_shelves_keep_their_positions_on_web_restore() {
        let mut s = Settings::default();
        let original = home_wire(&s);
        restore_home(&mut s, &original).unwrap();
        assert!(s.home_order.is_empty());
        restore_home(&mut s, r#"[{"id":"hotTvShows","order":0,"enabled":false},{"id":"hotMovies","order":1,"enabled":true}]"#).unwrap();
        assert_eq!(
            &s.home_order[..5],
            &["tv", "continue", "short", "anime", "movie"]
        );
        assert!(s.hidden_home.iter().any(|id| id == "tv"));
    }
}
