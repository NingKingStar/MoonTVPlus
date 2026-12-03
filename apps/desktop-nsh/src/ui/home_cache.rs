use crate::{
    api_transport::{ApiError, now_ms, token_metadata},
    model::{Candidate, Work, profile_for},
    state::Session,
};
use nsh_core::storage::Storage;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

const KEY: &str = "moontv.nsh.home-metadata.v1";
const MAX_BYTES: usize = 256 * 1024;
const MAX_AGE: u64 = 12 * 60 * 60 * 1000;
const MAX_PARTITIONS: usize = 8;

pub(super) type Rows = BTreeMap<String, Vec<Work>>;

#[derive(Serialize, Deserialize)]
struct Card {
    source: String,
    id: String,
    source_name: String,
    title: String,
    year: String,
    poster: String,
}

impl Card {
    fn from_work(work: &Work) -> Option<Self> {
        let row = work.candidates.first()?;
        let field = |value: &str| value.chars().take(180).collect();
        if row.source.len() > 200 || row.id.len() > 200 {
            return None;
        }
        let poster = url::Url::parse(&work.poster)
            .ok()
            .filter(|u| {
                matches!(u.scheme(), "http" | "https")
                    && u.username().is_empty()
                    && u.password().is_none()
                    && u.query().is_none()
                    && u.fragment().is_none()
                    && u.as_str().len() <= 1000
            })
            .map(Into::into)
            .unwrap_or_default();
        Some(Self {
            source: row.source.clone(),
            id: row.id.clone(),
            source_name: field(&row.source_name),
            title: field(&work.title),
            year: field(&work.year),
            poster,
        })
    }

    fn into_work(self) -> Option<Work> {
        Work::from_candidates(vec![Candidate {
            source: self.source,
            id: self.id,
            source_name: self.source_name,
            title: self.title,
            year: self.year,
            poster: self.poster,
            ..Default::default()
        }])
    }
}

#[derive(Serialize, Deserialize)]
struct Entry {
    checked: u64,
    rows: BTreeMap<String, Vec<Card>>,
}

type Cache = BTreeMap<String, Entry>;

fn decode(raw: &str, now: u64) -> Cache {
    if raw.len() > MAX_BYTES {
        return Cache::new();
    }
    let mut entries: Cache = serde_json::from_str(raw).unwrap_or_default();
    entries.retain(|_, value| value.checked <= now && now - value.checked <= MAX_AGE);
    entries
}

fn read() -> Cache {
    Storage::get_item(KEY).map_or_else(Cache::new, |raw| decode(&raw, now_ms()))
}

pub(super) fn clear() {
    Storage::remove_item(KEY);
}

pub(super) fn invalidate(key: &str) {
    let mut entries = read();
    if entries.remove(key).is_some()
        && let Ok(raw) = serde_json::to_string(&entries)
    {
        let _ = Storage::set_item(KEY, raw);
    }
}

pub(super) fn usage() -> (usize, usize) {
    let raw = Storage::get_item(KEY).unwrap_or_default();
    let count = decode(&raw, now_ms())
        .values()
        .flat_map(|entry| entry.rows.values())
        .map(Vec::len)
        .sum();
    (count, raw.len())
}

/// The caller supplies the current authenticated source list, never a list
/// restored from disk. Include the endpoint in the fingerprint so an instance
/// reusing a source key for another provider cannot re-use its old cards.
pub(super) fn key(
    owner: &Session,
    channels: &crate::catalog_channels::Channels,
    scope: &str,
    sites: impl IntoIterator<Item = (String, String)>,
) -> Option<String> {
    if !owner.connected() {
        return None;
    }
    let sites: BTreeSet<_> = sites.into_iter().collect();
    if sites.is_empty() {
        return None;
    }
    let role = token_metadata(&owner.token).and_then(|v| v["role"].as_str().map(str::to_owned));
    let encoded = serde_json::to_string(&(&owner.profile, role, channels, scope, sites)).ok()?;
    Some(profile_for(&owner.base, &encoded))
}

pub(super) fn load(key: &str, allowed: &BTreeSet<String>) -> Rows {
    read()
        .remove(key)
        .map(|entry| {
            entry
                .rows
                .into_iter()
                .map(|(kind, cards)| {
                    let limit = if kind == "lead" { 10 } else { 6 };
                    let works = cards
                        .into_iter()
                        .filter(|card| allowed.contains(&card.source))
                        .filter_map(Card::into_work)
                        .take(limit)
                        .collect();
                    (kind, works)
                })
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn save(key: String, rows: &Rows) {
    let rows: BTreeMap<_, Vec<_>> = rows
        .iter()
        .map(|(kind, works)| {
            (
                kind.clone(),
                works.iter().filter_map(Card::from_work).collect(),
            )
        })
        .filter(|(_, cards): &(String, Vec<Card>)| !cards.is_empty())
        .collect();
    if rows.is_empty() {
        return;
    }
    let mut entries = read();
    entries.insert(
        key,
        Entry {
            checked: now_ms(),
            rows,
        },
    );
    loop {
        let Ok(raw) = serde_json::to_string(&entries) else {
            return;
        };
        if entries.len() <= MAX_PARTITIONS && raw.len() <= MAX_BYTES {
            let _ = Storage::set_item(KEY, raw);
            return;
        }
        if let Some(oldest) = entries
            .iter()
            .min_by_key(|(_, v)| v.checked)
            .map(|(k, _)| k.clone())
        {
            entries.remove(&oldest);
        }
    }
}

pub(super) async fn request<T, F: Future<Output = Result<T, ApiError>>>(
    seconds: u64,
    mut run: impl FnMut() -> F,
) -> Result<T, ApiError> {
    for attempt in 0..=1 {
        let result = tokio::time::timeout(Duration::from_secs(seconds), run())
            .await
            .unwrap_or_else(|_| Err(ApiError::Network("homepage deadline".into())));
        let delay = match &result {
            Err(
                ApiError::Network(_)
                | ApiError::Http(500..=599)
                | ApiError::SourceStatus(500..=599, _),
            ) => 1,
            Err(ApiError::RateLimited(Some(delay @ 1..=3))) => *delay,
            _ => return result,
        };
        if attempt == 1 {
            return result;
        }
        tokio::time::sleep(Duration::from_secs(delay)).await;
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Mode;

    #[test]
    fn partitions_permissions_account_instance_and_configuration() {
        let mut owner = Session {
            mode: Mode::Real,
            base: "https://example.com/".into(),
            profile: "alice".into(),
            token: "test-session".into(),
            ..Default::default()
        };
        let channels = Default::default();
        let a = |owner: &Session, endpoint: &str| {
            key(owner, &channels, "catalog", [("a".into(), endpoint.into())])
        };
        let original = a(&owner, "https://provider.example/");
        let mut other_channels: crate::catalog_channels::Channels = Default::default();
        other_channels.set("animeDataSource", "direct").unwrap();
        assert_ne!(
            original,
            key(
                &owner,
                &other_channels,
                "catalog",
                [("a".into(), "https://provider.example/".into())]
            )
        );
        assert_ne!(original, a(&owner, "https://another-provider.example/"));
        assert_ne!(original, key(&owner, &channels, "catalog", []));
        assert_ne!(
            original,
            key(
                &owner,
                &channels,
                "short",
                [("a".into(), "https://provider.example/".into())]
            )
        );
        owner.profile = "bob".into();
        assert_ne!(original, a(&owner, "https://provider.example/"));
        owner.profile = "alice".into();
        owner.base = "https://different.example/".into();
        assert_ne!(original, a(&owner, "https://provider.example/"));
        owner.mode = Mode::Guest;
        assert_eq!(None, a(&owner, "https://provider.example/"));
    }

    #[test]
    fn disk_shape_discards_media_addresses_and_expired_entries() {
        let work = Work::from_candidates(vec![Candidate {
            source: "one".into(),
            id: "1".into(),
            title: "title".into(),
            poster: "https://example.com/poster.jpg?signature=private".into(),
            episodes: vec!["https://example.com/media.m3u8".into()],
            ..Default::default()
        }])
        .unwrap();
        let card = Card::from_work(&work).unwrap();
        let raw = serde_json::to_string(&BTreeMap::from([(
            "partition",
            Entry {
                checked: 10,
                rows: BTreeMap::from([("lead".into(), vec![card])]),
            },
        )]))
        .unwrap();
        assert!(!raw.contains("signature"));
        assert!(!raw.contains(".m3u8"));
        assert_eq!(decode(&raw, 11).len(), 1);
        assert!(decode(&raw, MAX_AGE + 11).is_empty());
    }

    #[tokio::test]
    async fn request_retries_transient_failure_once_and_skips_missing_and_empty_routes() {
        let mut calls = 0;
        let missing = request(1, || {
            calls += 1;
            std::future::ready(Err::<(), _>(ApiError::Http(404)))
        })
        .await;
        assert_eq!(missing, Err(ApiError::Http(404)));
        assert_eq!(calls, 1);
        let mut calls = 0;
        let empty = request(1, || {
            calls += 1;
            std::future::ready(Ok(Vec::<String>::new()))
        })
        .await;
        assert_eq!(empty, Ok(Vec::new()));
        assert_eq!(calls, 1);

        let mut calls = 0;
        let stopped = request(1, || {
            calls += 1;
            std::future::ready(Err::<(), _>(ApiError::Network("offline".into())))
        })
        .await;
        assert!(matches!(stopped, Err(ApiError::Network(_))));
        assert_eq!(calls, 2);
    }

    #[tokio::test]
    async fn a_slow_source_does_not_hold_a_fast_peer() {
        use futures_util::{StreamExt, stream};
        let mut jobs = stream::iter([true, false])
            .map(|slow| async move {
                request(1, || async move {
                    if slow {
                        tokio::time::sleep(Duration::from_secs(5)).await;
                    }
                    Ok(slow)
                })
                .await
            })
            .buffer_unordered(2);
        assert_eq!(jobs.next().await, Some(Ok(false)));
        assert!(matches!(jobs.next().await, Some(Err(ApiError::Network(_)))));
    }
}
