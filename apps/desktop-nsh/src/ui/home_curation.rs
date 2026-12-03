use nsh_core::{element::input, prelude::*, storage::Storage};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::{
    model::{Candidate, Work},
    state::{self, ToastTone},
    ui::{
        theme::*,
        widgets::{Btn, button, field_label},
    },
};

const CURATION_KEY: &str = "moontv.nsh.home-curation.v1";
const CURATION_URL_KEY: &str = "moontv.nsh.home-curation-url.v1";
const CURATION_DEFAULT_DISABLED_KEY: &str = "moontv.nsh.home-curation-default-disabled.v1";
const BACKDROP_CACHE_KEY: &str = "moontv.nsh.home-backdrops.v1";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CuratedItem {
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub badge: String,
    #[serde(default)]
    pub cover_url: String,
    #[serde(default, alias = "poster_url")]
    pub poster: String,
    #[serde(default)]
    pub image_fit: String,
    #[serde(default)]
    pub year: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub id: String,
    #[serde(skip)]
    account: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FeedTarget {
    url: String,
    account_generation: Option<u64>,
}

impl FeedTarget {
    fn request(&self, owner: &state::Session) -> crate::api_transport::Request {
        let token = if self.account_generation == Some(owner.generation) && owner.connected() {
            owner.token.as_str()
        } else {
            ""
        };
        crate::api_transport::request(self.url.clone(), token)
    }
}

#[derive(Clone, Default, PartialEq)]
struct CurationStore {
    loaded: bool,
    items: Vec<CuratedItem>,
    remote_items: Vec<CuratedItem>,
    remote_url: String,
    default_disabled: bool,
    request_target: Option<FeedTarget>,
    request_epoch: u64,
    backdrops: BTreeMap<String, String>,
}

fn valid_http_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    (matches!(parsed.scheme(), "http" | "https")
        && parsed.host().is_some()
        && parsed.username().is_empty()
        && parsed.password().is_none())
    .then(|| parsed.into())
}

fn ensure_loaded() {
    let store = global::<CurationStore>();
    if store.get_untracked().loaded {
        return;
    }
    let items: Vec<CuratedItem> = Storage::get_item(CURATION_KEY)
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    let remote_url = Storage::get_item(CURATION_URL_KEY).unwrap_or_default();
    let default_disabled = Storage::get_item(CURATION_DEFAULT_DISABLED_KEY).is_some();
    let backdrops: BTreeMap<String, String> = Storage::get_item(BACKDROP_CACHE_KEY)
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    store.set(CurationStore {
        loaded: true,
        items,
        remote_items: Vec::new(),
        remote_url,
        default_disabled,
        backdrops,
        ..Default::default()
    });
}

fn persist_local(items: &[CuratedItem]) {
    if let Ok(raw) = serde_json::to_string(items) {
        let _ = Storage::set_item(CURATION_KEY, raw);
    }
}

fn effective_target(store: &CurationStore, owner: &state::Session) -> Option<FeedTarget> {
    if !owner.can_browse() {
        return None;
    }
    valid_http_url(&store.remote_url)
        .map(|url| FeedTarget {
            url,
            account_generation: None,
        })
        .or_else(|| {
            (!store.default_disabled
                && crate::visual_preview::official()
                && state::public_catalog_base(&owner.base))
            .then(|| {
                let account_generation = owner.connected().then_some(owner.generation);
                let path = if account_generation.is_some() {
                    "api/home-hero/account"
                } else {
                    "api/home-hero"
                };
                FeedTarget {
                    url: crate::model::api_url(&owner.base, path),
                    account_generation,
                }
            })
        })
}

fn parse_remote_feed(raw: &str) -> Result<Vec<CuratedItem>, serde_json::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Feed {
        List(Vec<CuratedItem>),
        Object { items: Vec<CuratedItem> },
    }
    let items = match serde_json::from_str(raw)? {
        Feed::List(items) | Feed::Object { items } => items,
    };
    Ok(items
        .into_iter()
        .filter(|item| !item.title.trim().is_empty())
        .take(12)
        .collect())
}

fn sync_remote_feed(notify: bool) {
    let store = global::<CurationStore>();
    let owner = state::session().get();
    let target = effective_target(&store.get_untracked(), &owner);
    let changing = store.get_untracked().request_target != target;
    if !notify && !changing {
        return;
    }
    store.update(|state| {
        state.request_epoch = state.request_epoch.wrapping_add(1);
        state.request_target = target.clone();
        if changing {
            state.remote_items.clear();
        }
    });
    let epoch = store.get_untracked().request_epoch;
    let Some(target) = target else {
        return;
    };
    state::spawn_global(async move {
        let mut notify = notify;
        let mut received = false;
        loop {
            let current = state::session().get_untracked();
            if store.get_untracked().request_epoch != epoch
                || effective_target(&store.get_untracked(), &current).as_ref() != Some(&target)
            {
                break;
            }
            let result = crate::api_transport::send(target.request(&current), 10).await;
            let current = state::session().get_untracked();
            if store.get_untracked().request_epoch != epoch
                || effective_target(&store.get_untracked(), &current).as_ref() != Some(&target)
            {
                break;
            }
            if let Some(items) = result
                .ok()
                .filter(|r| r.status() == 200)
                .and_then(|r| parse_remote_feed(r.text()).ok())
            {
                let items = items
                    .into_iter()
                    .filter(|item| {
                        crate::visual_preview::visible_source(&current.base, &item.source)
                    })
                    .filter_map(|mut item| {
                        item.account = target.account_generation.is_some();
                        (!item.account || (!item.source.is_empty() && !item.id.is_empty()))
                            .then_some(item)
                    })
                    .collect::<Vec<_>>();
                let count = items.len();
                let changed = store.get_untracked().remote_items != items;
                if !received || changed {
                    crate::logbook::event(
                        "home_hero_feed",
                        serde_json::json!({
                            "count": count,
                            "custom": !store.get_untracked().remote_url.is_empty(),
                        }),
                    );
                }
                received = true;
                if changed {
                    store.update(|s| s.remote_items = items);
                }
                if notify {
                    state::toast(
                        format!("已同步远程推荐单（共 {count} 条）"),
                        ToastTone::Success,
                    );
                }
            } else {
                if target.account_generation.is_some() {
                    store.update(|s| s.remote_items.clear());
                }
                if notify {
                    state::toast("无法读取远程推荐单或格式不合法", ToastTone::Error);
                }
            }
            notify = false;
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            if store.get_untracked().request_epoch != epoch {
                break;
            }
        }
    });
}

/// Returns active curated items (local entries first, then remote entries).
pub fn active_curated() -> Vec<CuratedItem> {
    ensure_loaded();
    sync_remote_feed(false);
    let s = global::<CurationStore>().get();
    let remote_items = current_remote(&s);
    let mut out = s.items;
    for remote in remote_items {
        if !out.iter().any(|x| x.title.trim() == remote.title.trim()) {
            out.push(remote);
        }
    }
    out
}

fn current_remote(store: &CurationStore) -> Vec<CuratedItem> {
    if store.request_target == effective_target(store, &state::session().get()) {
        store.remote_items.clone()
    } else {
        Vec::new()
    }
}

pub fn account_hero_portrait(work: &Work) -> Option<bool> {
    ensure_loaded();
    current_remote(&global::<CurationStore>().get())
        .into_iter()
        .find(|item| {
            item.account
                && work
                    .candidates
                    .iter()
                    .any(|candidate| candidate.source == item.source && candidate.id == item.id)
        })
        .map(|item| {
            item.image_fit == "poster" || (item.cover_url.is_empty() && !item.poster.is_empty())
        })
}

/// Custom cover override or cached TMDB widescreen backdrop for a title.
pub fn landscape_cover_for(title: &str) -> Option<String> {
    ensure_loaded();
    let s = global::<CurationStore>().get();
    let remote = current_remote(&s);
    if let Some(hit) = s
        .items
        .iter()
        .chain(remote.iter().filter(|entry| !entry.account))
        .find(|it| it.title.trim() == title.trim())
        && let Some(url) = valid_http_url(&hit.cover_url)
    {
        return Some(url);
    }
    s.backdrops.get(title.trim()).cloned()
}

/// Custom badge override for a curated title, if configured.
pub fn badge_for(title: &str) -> Option<String> {
    ensure_loaded();
    let s = global::<CurationStore>().get_untracked();
    let remote = current_remote(&s);
    s.items
        .iter()
        .chain(remote.iter().filter(|entry| !entry.account))
        .find(|it| it.title.trim() == title.trim() && !it.badge.trim().is_empty())
        .map(|it| it.badge.trim().to_owned())
}

/// Requests TMDB 16:9 widescreen backdrops in background for Hero / Hot works.
pub fn warm_backdrops(works: &[Work]) {
    let session = state::session().get_untracked();
    let settings = state::settings().get_untracked();
    if !session.connected() || settings.tmdb_backdrop_disabled {
        return;
    }
    ensure_loaded();
    let known = global::<CurationStore>().get_untracked().backdrops;
    let missing: Vec<(String, String)> = works
        .iter()
        .take(8)
        .filter(|work| account_hero_portrait(work).is_none())
        .filter(|w| !w.title.trim().is_empty() && !known.contains_key(w.title.trim()))
        .map(|w| (w.title.trim().to_owned(), w.year.trim().to_owned()))
        .collect();
    if missing.is_empty() {
        return;
    }
    let base = session.base;
    let token = session.token;
    let channels = settings.channels;
    spawn(async move {
        for (title, year) in missing {
            let path = format!(
                "api/tmdb-details?title={}",
                crate::model::encode_query(&title)
            );
            let Ok(v) = crate::account::account_json(&base, &token, &path, "GET", None).await
            else {
                continue;
            };
            if v["title"].as_str().map(str::trim) != Some(title.as_str()) {
                continue;
            }
            if !year.is_empty()
                && let Some(rel) = v["releaseDate"].as_str()
                && rel.len() >= 4
                && rel[..4] != year
            {
                continue;
            }
            let Some(raw_bg) = v["backdrop"].as_str().and_then(valid_http_url) else {
                continue;
            };
            let resolved = crate::catalog_channels::artwork(&base, &raw_bg, &channels)
                .into_iter()
                .next()
                .unwrap_or(raw_bg);
            let _ = nsh_core::prelude::prefetch_image(resolved.clone()).await;
            global::<CurationStore>().update(|s| {
                if s.backdrops.len() >= 48
                    && let Some(first_k) = s.backdrops.keys().next().cloned()
                {
                    s.backdrops.remove(&first_k);
                }
                s.backdrops.insert(title.clone(), resolved);
                if let Ok(json) = serde_json::to_string(&s.backdrops) {
                    let _ = Storage::set_item(BACKDROP_CACHE_KEY, json);
                }
            });
        }
    });
}

/// Merges curated items with discovered catalog works, ranking multi-source
/// and poster-bearing works higher than single-source obscure entries.
pub fn rank_hero_works(catalog_pool: &[Work], hot_titles: &[String]) -> Vec<Work> {
    let curated = active_curated();
    rank(catalog_pool, hot_titles, &curated)
}

fn rank(catalog_pool: &[Work], hot_titles: &[String], curated: &[CuratedItem]) -> Vec<Work> {
    let mut result = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for item in curated {
        let title = item.title.trim();
        if title.is_empty() {
            continue;
        }
        let pinned = !item.source.is_empty() && !item.id.is_empty();
        let hit = catalog_pool.iter().find(|work| {
            if pinned {
                work.candidates
                    .iter()
                    .any(|candidate| candidate.source == item.source && candidate.id == item.id)
            } else {
                work.title.trim() == title && (item.year.is_empty() || item.year == work.year)
            }
        });
        let cover = valid_http_url(&item.cover_url);
        let poster = valid_http_url(&item.poster);
        if let Some(mut matched) = hit.cloned() {
            if item.account {
                matched
                    .candidates
                    .retain(|candidate| candidate.source == item.source && candidate.id == item.id);
            }
            if !item.subtitle.trim().is_empty() {
                matched.desc = item.subtitle.trim().to_owned();
            }
            if let Some(cover) = cover.or(poster) {
                matched.poster = cover;
            }
            if seen.insert(matched.key()) {
                result.push(matched);
            }
        } else {
            let synthetic = Work {
                title: title.to_owned(),
                year: item.year.trim().to_owned(),
                poster: cover.or_else(|| poster.clone()).unwrap_or_default(),
                desc: item.subtitle.trim().to_owned(),
                genres: if item.badge.trim().is_empty() {
                    vec!["自主推荐".to_owned()]
                } else {
                    vec![item.badge.trim().to_owned()]
                },
                candidates: item
                    .account
                    .then(|| Candidate {
                        source: item.source.clone(),
                        id: item.id.clone(),
                        title: title.to_owned(),
                        year: item.year.clone(),
                        poster: poster.unwrap_or_default(),
                        ..Default::default()
                    })
                    .into_iter()
                    .collect(),
                weight: 100,
            };
            if seen.insert(synthetic.key()) {
                result.push(synthetic);
            }
        }
    }

    let mut scored: Vec<(i32, &Work)> = catalog_pool
        .iter()
        .map(|w| {
            let mut score = (w.candidates.len() as i32) * 20;
            if !w.poster.trim().is_empty() {
                score += 30;
            }
            if hot_titles.iter().any(|t| t == w.title.trim()) {
                score += 50;
            }
            if let Ok(y) = w.year.trim().parse::<i32>()
                && (2023..=2028).contains(&y)
            {
                score += (y - 2022) * 5;
            }
            (score, w)
        })
        .collect();
    scored.sort_by_key(|a| std::cmp::Reverse(a.0));

    for (_, w) in scored {
        if result.len() >= 10 {
            break;
        }
        if seen.insert(w.key()) {
            result.push(w.clone());
        }
    }
    result
}

/// Settings UI panel inside "设置 -> 首页内容" for managing custom Hero covers & recommendations.
pub fn settings_panel() -> AnyElement {
    ensure_loaded();
    let title_in = signal(String::new());
    let cover_in = signal(String::new());
    let sub_in = signal(String::new());
    let badge_in = signal(String::new());
    let remote_in = signal(global::<CurationStore>().get_untracked().remote_url);

    view()
        .p(px(14.0))
        .rounded(px(RADIUS_CARD))
        .bg(surface())
        .border_1()
        .border_color(border())
        .gap(px(12.0))
        .child(
            view()
                .gap(px(3.0))
                .child(
                    text("自主焦点推荐与横版封面")
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(text_color()),
                )
                .child(note(
                    "手动置顶首页大轮播剧集并指定高清横版封面 URL；点击未缓存片源的推荐项会自动聚合全站搜索。未填封面的推荐会自动尝试匹配 TMDB 16:9 剧照。",
                )),
        )
        .child(
            view()
                .gap(px(8.0))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .child(
                            view()
                                .flex_1()
                                .gap(px(4.0))
                                .child(field_label("推荐片名 *"))
                                .child(
                                    input()
                                        .label("推荐片名")
                                        .placeholder("如：庆余年 第二季")
                                        .h(px(34.0))
                                        .px(px(10.0))
                                        .rounded(px(7.0))
                                        .bg(raised())
                                        .border_1()
                                        .border_color(border())
                                        .text_size(px(12.5))
                                        .text_color(text_color())
                                        .value(move || title_in.get())
                                        .on_change(move |v: &str| title_in.set(v.to_owned())),
                                ),
                        )
                        .child(
                            view()
                                .w(px(130.0))
                                .gap(px(4.0))
                                .child(field_label("角标文字"))
                                .child(
                                    input()
                                        .label("角标文字")
                                        .placeholder("站长推荐 / 热播")
                                        .h(px(34.0))
                                        .px(px(10.0))
                                        .rounded(px(7.0))
                                        .bg(raised())
                                        .border_1()
                                        .border_color(border())
                                        .text_size(px(12.5))
                                        .text_color(text_color())
                                        .value(move || badge_in.get())
                                        .on_change(move |v: &str| badge_in.set(v.to_owned())),
                                ),
                        ),
                )
                .child(
                    view()
                        .gap(px(4.0))
                        .child(field_label("横版高清封面 URL（16:9，留空则自动匹配片源/TMDB剧照）"))
                        .child(
                            input()
                                .label("横版高清封面 URL")
                                .placeholder("https://example.com/banner-1920x1080.jpg")
                                .h(px(34.0))
                                .px(px(10.0))
                                .rounded(px(7.0))
                                .bg(raised())
                                .border_1()
                                .border_color(border())
                                .text_size(px(12.5))
                                .text_color(text_color())
                                .value(move || cover_in.get())
                                .on_change(move |v: &str| cover_in.set(v.to_owned())),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .items_end()
                        .gap(px(8.0))
                        .child(
                            view()
                                .flex_1()
                                .gap(px(4.0))
                                .child(field_label("一句话推荐语 / 剧情看点"))
                                .child(
                                    input()
                                        .label("一句话推荐语")
                                        .placeholder("年度高分热剧，全网多源同步热播")
                                        .h(px(34.0))
                                        .px(px(10.0))
                                        .rounded(px(7.0))
                                        .bg(raised())
                                        .border_1()
                                        .border_color(border())
                                        .text_size(px(12.5))
                                        .text_color(text_color())
                                        .value(move || sub_in.get())
                                        .on_change(move |v: &str| sub_in.set(v.to_owned())),
                                ),
                        )
                        .child(button("添加至轮播", Btn::Primary, move || {
                            let t = title_in.get_untracked().trim().to_owned();
                            if t.is_empty() {
                                state::toast("请先输入推荐片名", ToastTone::Info);
                                return;
                            }
                            let c = cover_in.get_untracked().trim().to_owned();
                            if !c.is_empty() && valid_http_url(&c).is_none() {
                                state::toast("封面地址需为 http:// 或 https:// 开头", ToastTone::Error);
                                return;
                            }
                            let item = CuratedItem {
                                title: t,
                                subtitle: sub_in.get_untracked().trim().to_owned(),
                                badge: badge_in.get_untracked().trim().to_owned(),
                                cover_url: c.clone(),
                                year: String::new(),
                                ..CuratedItem::default()
                            };
                            if let Some(valid) = valid_http_url(&c) {
                                spawn(async move {
                                    let _ = nsh_core::prelude::prefetch_image(valid).await;
                                });
                            }
                            global::<CurationStore>().update(|s| {
                                s.items.retain(|x| x.title.trim() != item.title);
                                s.items.insert(0, item);
                                persist_local(&s.items);
                            });
                            title_in.set(String::new());
                            cover_in.set(String::new());
                            sub_in.set(String::new());
                            badge_in.set(String::new());
                            state::toast("已加入首页焦点推荐首位", ToastTone::Success);
                        })),
                ),
        )
        .child(dynamic(|| {
            let items = global::<CurationStore>().get().items;
            if items.is_empty() {
                return text("当前未添加手动置顶项，首页将根据多源热度与豆瓣热播自动优选")
                    .text_size(px(11.5))
                    .text_color(muted())
                    .into_element();
            }
            view()
                .gap(px(6.0))
                .children(items.into_iter().enumerate().map(|(idx, it)| {
                    let rm_title = it.title.clone();
                    view()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(7.0))
                        .bg(raised())
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.0))
                                .child(
                                    text(format!(
                                        "#{}{} · {}",
                                        idx + 1,
                                        if it.badge.is_empty() {
                                            String::new()
                                        } else {
                                            format!(" [{}]", it.badge)
                                        },
                                        it.title
                                    ))
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(text_color())
                                    .number_of_lines(1),
                                )
                                .children((!it.cover_url.is_empty()).then(|| {
                                    text(it.cover_url)
                                        .text_size(px(10.5))
                                        .text_color(muted())
                                        .truncate()
                                        .number_of_lines(1)
                                })),
                        )
                        .child(button("移除", Btn::Ghost, move || {
                            let target = rm_title.clone();
                            global::<CurationStore>().update(|s| {
                                s.items.retain(|x| x.title != target);
                                persist_local(&s.items);
                            });
                        }))
                        .into_element()
                }))
                .into_element()
        }))
        .child(
            view()
                .pt(px(6.0))
                .border_t_1()
                .border_t_color(line())
                .gap(px(6.0))
                .child(field_label("远程推荐单 JSON 地址（可选，便于服务端统一维护下发）"))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .child(
                            input()
                                .label("远程推荐单 JSON 地址")
                                .placeholder("https://your-domain.com/home-hero.json")
                                .flex_1()
                                .h(px(34.0))
                                .px(px(10.0))
                                .rounded(px(7.0))
                                .bg(raised())
                                .border_1()
                                .border_color(border())
                                .text_size(px(12.5))
                                .text_color(text_color())
                                .value(move || remote_in.get())
                                .on_change(move |v: &str| remote_in.set(v.to_owned())),
                        )
                        .child(button("保存并同步", Btn::Secondary, move || {
                            let raw = remote_in.get_untracked().trim().to_owned();
                            if raw.is_empty() {
                                Storage::remove_item(CURATION_URL_KEY);
                                Storage::remove_item(CURATION_DEFAULT_DISABLED_KEY);
                                global::<CurationStore>().update(|s| {
                                    s.remote_url.clear();
                                    s.default_disabled = false;
                                });
                                sync_remote_feed(true);
                                return;
                            }
                            let Some(valid) = valid_http_url(&raw) else {
                                state::toast("请输入有效的 http(s) JSON 地址", ToastTone::Error);
                                return;
                            };
                            let _ = Storage::set_item(CURATION_URL_KEY, valid.clone());
                            global::<CurationStore>().update(|s| s.remote_url = valid.clone());
                            sync_remote_feed(true);
                        })),
                )
                .child(button("关闭远程推荐", Btn::Secondary, move || {
                    Storage::remove_item(CURATION_URL_KEY);
                    let _ = Storage::set_item(CURATION_DEFAULT_DISABLED_KEY, "1");
                    remote_in.set(String::new());
                    global::<CurationStore>().update(|s| {
                        s.remote_url.clear();
                        s.default_disabled = true;
                    });
                    sync_remote_feed(false);
                })),
        )
        .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_both_formats_and_keeps_pinned_source_identity() {
        let array = r#"[{"title":"同名","source":"desired","id":"7","cover_url":"https://example.test/hero.webp"}]"#;
        let items = parse_remote_feed(array).unwrap();
        assert_eq!(
            items,
            parse_remote_feed(&format!(r#"{{"items":{array}}}"#)).unwrap()
        );
        assert!(parse_remote_feed(r#"{"items":null}"#).is_err());
        let work = |source: &str, year: &str| Work {
            title: "同名".into(),
            year: year.into(),
            candidates: vec![Candidate {
                source: source.into(),
                id: "7".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let wrong = work("other", "2020");
        let chosen = work("desired", "2021");
        let ranked = rank(&[wrong, chosen], &[], &items);
        assert_eq!(ranked[0].candidates[0].source, "desired");
        assert_eq!(ranked[0].poster, "https://example.test/hero.webp");
    }

    #[test]
    fn explicit_subscription_overrides_default_without_changing_instance() {
        let mut owner = state::Session {
            mode: state::Mode::Guest,
            base: "https://custom.example/".into(),
            ..Default::default()
        };
        assert!(effective_target(&CurationStore::default(), &owner).is_none());
        let custom = CurationStore {
            remote_url: "https://feed.example/hero.json".into(),
            ..Default::default()
        };
        assert_eq!(
            effective_target(&custom, &owner).unwrap().url,
            "https://feed.example/hero.json"
        );
        if crate::visual_preview::official() && !crate::model::DEFAULT_INSTANCE.is_empty() {
            owner.base = crate::model::DEFAULT_INSTANCE.into();
            assert!(
                effective_target(&CurationStore::default(), &owner)
                    .unwrap()
                    .url
                    .ends_with("/api/home-hero")
            );
            let off = CurationStore {
                default_disabled: true,
                ..Default::default()
            };
            assert!(effective_target(&off, &owner).is_none());
            owner.mode = state::Mode::Real;
            owner.token = "fixture-only".into();
            let accepts_auth = |request: crate::api_transport::Request| {
                request
                    .headers
                    .iter()
                    .any(|(name, _)| name.eq_ignore_ascii_case("authorization"))
            };
            let account = effective_target(&CurationStore::default(), &owner).unwrap();
            assert!(account.url.ends_with("/api/home-hero/account"));
            assert!(accepts_auth(account.request(&owner)));
            assert!(!accepts_auth(
                effective_target(&custom, &owner).unwrap().request(&owner)
            ));
            owner.generation += 1;
            assert_ne!(
                effective_target(&CurationStore::default(), &owner),
                Some(account.clone())
            );
            assert!(!accepts_auth(account.request(&owner)));
            owner.mode = state::Mode::Guest;
            let guest = effective_target(&CurationStore::default(), &owner).unwrap();
            assert!(!accepts_auth(guest.request(&owner)));
        }
    }

    #[test]
    fn account_card_outside_catalog_keeps_source_and_defers_media() {
        let row = CuratedItem {
            title: "新片".into(),
            source: "source".into(),
            id: "7".into(),
            poster: "https://example.test/poster.jpg".into(),
            account: true,
            ..CuratedItem::default()
        };
        let result = rank(&[], &[], &[row]);
        assert_eq!(result[0].poster, "https://example.test/poster.jpg");
        assert_eq!(result[0].candidates[0].key(), "source+7");
        assert!(result[0].candidates[0].episodes.is_empty());
    }
}
