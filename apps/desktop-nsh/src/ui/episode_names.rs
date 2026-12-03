use crate::ui::{
    pages::field,
    theme::*,
    widgets::{Btn, button},
};
use crate::{account::account_json, danmaku, model::encode_query, state};
use nsh_core::{prelude::*, storage::Storage};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Correction {
    id: Option<u64>,
    season: Option<u64>,
    first: Option<usize>,
    comments: bool,
    disabled: bool,
}
#[derive(Clone, Copy)]
pub(super) struct Labels {
    values: Signal<BTreeMap<usize, String>>,
    status: Signal<String>,
    revision: Signal<u64>,
}
fn key() -> String {
    let s = state::session().get_untracked();
    let p = state::player().get_untracked();
    let identity = p.trace.as_ref().map(|t| (&t.title, &t.year));
    format!(
        "moontv.nsh.episode-names.{}",
        serde_json::json!([s.profile, identity])
    )
}
fn read() -> Correction {
    Storage::get_item(&key())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
fn season(title: &str) -> (String, u64) {
    static SUFFIX: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)\s*(?:第\s*|\bseason\s*|\bs)(\d+)\s*(?:季|部)?\s*$").unwrap()
    });
    if let Some(m) = SUFFIX.captures(title)
        && let Some(n) = m[1].parse().ok().filter(|n| *n > 0)
    {
        return (title[..m.get(0).unwrap().start()].trim().into(), n);
    }
    (title.trim().into(), 1)
}
async fn load(
    base: &str,
    token: &str,
    title: &str,
    year: &str,
    c: Correction,
) -> Result<BTreeMap<usize, String>, String> {
    let (series, season_number) = season(title);
    let start = c.first.unwrap_or(1);
    let mut names = BTreeMap::new();
    if c.comments {
        let options = danmaku::search(base, token, title)
            .await
            .map_err(|e| e.message())?;
        let exact: Vec<_> = options.iter().filter(|r| r.title.trim() == title).collect();
        let [choice] = exact.as_slice() else {
            return Err("弹幕剧集没有唯一匹配".into());
        };
        let rx = regex::Regex::new(
            r"(?i)(?:第\s*|^\s*(?:ep(?:isode)?\s*)?)(\d+)\s*(?:集|话|話|[.、:：\s]|$)",
        )
        .unwrap();
        for row in danmaku::episodes(base, token, choice.id)
            .await
            .map_err(|e| e.message())?
        {
            if let Some(i) = rx
                .captures(&row.title)
                .and_then(|m| m[1].parse::<usize>().ok())
                .and_then(|n| n.checked_sub(start))
            {
                names.insert(i, row.title);
            }
        }
    } else {
        let id = if let Some(id) = c.id {
            id
        } else {
            let v = account_json(
                base,
                token,
                &format!("api/tmdb/search?query={}", encode_query(&series)),
                "GET",
                None,
            )
            .await
            .map_err(|e| e.message())?;
            let matches: Vec<_> = v["results"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|r| {
                    r["media_type"] == "tv"
                        && [r["name"].as_str(), r["original_name"].as_str()]
                            .contains(&Some(series.as_str()))
                        && (year.is_empty()
                            || r["first_air_date"]
                                .as_str()
                                .is_some_and(|d| d.get(..4) == Some(year)))
                })
                .filter_map(|r| r["id"].as_u64())
                .collect();
            let [id] = matches.as_slice() else {
                return Err("未找到唯一剧集，可手动指定 TMDB 编号".into());
            };
            *id
        };
        let path = format!(
            "api/tmdb/episodes?id={id}&season={}",
            c.season.unwrap_or(season_number)
        );
        let v = account_json(base, token, &path, "GET", None)
            .await
            .map_err(|e| e.message())?;
        for ep in v["episodes"].as_array().into_iter().flatten() {
            if let Some(index) = ep["episode_number"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .and_then(|n| n.checked_sub(start))
                && let Some(name) = ep["name"].as_str().map(str::trim).filter(|s| !s.is_empty())
            {
                names.insert(index, name.chars().take(180).collect());
            }
        }
    }
    if names.is_empty() {
        return Err("来源没有对应分集名".into());
    }
    Ok(names)
}
impl Labels {
    pub(super) fn new() -> Self {
        let labels = Self {
            values: signal(Default::default()),
            status: signal(String::new()),
            revision: signal(0),
        };
        let work = computed(|| {
            let p = state::player().get();
            let s = state::session().get();
            (
                s.generation,
                p.trace.map(|t| (t.title, t.year)),
                state::settings().get().disable_episode_names,
            )
        });
        let stamp = signal(0u64);
        effect(move || {
            let (_, trace, disabled) = work.get();
            let _ = labels.revision.get();
            let serial = stamp.get_untracked().wrapping_add(1);
            stamp.set(serial);
            labels.values.set(Default::default());
            labels.status.set(String::new());
            let owner = state::session().get_untracked();
            let c = read();
            if disabled
                || c.disabled
                || !owner.connected()
                || state::player().get_untracked().queue.len() < 2
            {
                return;
            }
            let Some((title, year)) = trace else {
                return;
            };
            spawn(async move {
                let result = load(&owner.base, &owner.token, &title, &year, c).await;
                if serial != stamp.get_untracked()
                    || state::session().get_untracked().generation != owner.generation
                {
                    return;
                }
                match result {
                    Ok(names) => {
                        labels
                            .status
                            .set(format!("已匹配 {} 个分集名", names.len()));
                        labels.values.set(names);
                    }
                    Err(e) => labels.status.set(e),
                }
            });
        });
        labels
    }
    pub(super) fn name(self, index: usize) -> Option<String> {
        self.values.with(|m| m.get(&index).cloned())
    }
    pub(super) fn editor(self) -> AnyElement {
        let expanded = signal(false);
        let value = read();
        let id = signal(value.id.map(|n| n.to_string()).unwrap_or_default());
        let season = signal(value.season.map(|n| n.to_string()).unwrap_or_default());
        let first = signal(value.first.unwrap_or(1).to_string());
        let save = move |c: Correction| {
            if let Ok(data) = serde_json::to_string(&c)
                && Storage::set_item(key(), data).is_ok()
            {
                self.revision.update(|v| *v = v.wrapping_add(1));
            }
        };
        view()
            .gap(px(5.))
            .child(button("分集名校正", Btn::Secondary, move || {
                expanded.update(|v| *v = !*v)
            }))
            .child(when(
                move || expanded.get(),
                move || {
                    view()
                        .gap(px(5.))
                        .child(field("TMDB 剧集编号", id, "自动匹配", false, |_| {}, || {}))
                        .child(field("季号", season, "按剧名判断", false, |_| {}, || {}))
                        .child(field("首集对应编号", first, "1", false, |_| {}, || {}))
                        .child(button("按 TMDB 显示", Btn::Primary, move || {
                            let parse = |s: String| {
                                if s.trim().is_empty() {
                                    Ok(None)
                                } else {
                                    s.trim()
                                        .parse::<u64>()
                                        .ok()
                                        .filter(|v| (1..=999999999).contains(v))
                                        .map(Some)
                                        .ok_or(())
                                }
                            };
                            if let (Ok(id), Ok(season), Ok(first)) =
                                (parse(id.get()), parse(season.get()), parse(first.get()))
                            {
                                save(Correction {
                                    id,
                                    season,
                                    first: first.map(|n| n as usize),
                                    ..Default::default()
                                });
                            } else {
                                state::toast("请输入有效的正整数", state::ToastTone::Error);
                            }
                        }))
                        .child(button(
                            "按弹幕分集名显示",
                            Btn::Secondary,
                            move || {
                                save(Correction {
                                    comments: true,
                                    ..Default::default()
                                })
                            },
                        ))
                        .child(button("仅显示原集名", Btn::Ghost, move || {
                            save(Correction {
                                disabled: true,
                                ..Default::default()
                            })
                        }))
                        .child(
                            text(move || self.status.get())
                                .number_of_lines(3)
                                .text_color(muted()),
                        )
                },
            ))
            .into_element()
    }
}
