use super::*;
use crate::api_transport::{ApiError, request, send};
use crate::model::{api_url, encode_query, group_results};

#[derive(Clone, Default, PartialEq)]
enum Feed {
    #[default]
    Trending,
    Upcoming,
    Schedule,
    Script(String),
    Custom(String, String),
}

#[derive(Clone, Default, PartialEq)]
struct Results {
    schedule: Option<discover::Schedule>,
    items: Vec<Item>,
    works: Vec<Work>,
    page: usize,
    last: usize,
}

pub(super) async fn upcoming(base: &str, token: &str) -> Result<Vec<Item>, ApiError> {
    fetch(base, token, &Feed::Upcoming, 1)
        .await
        .map(|v| v.items)
}
async fn fetch(base: &str, token: &str, feed: &Feed, page: usize) -> Result<Results, ApiError> {
    let path = match feed {
        Feed::Trending => "api/tmdb/trending".into(),
        Feed::Schedule => "api/bangumi/schedule".into(),
        Feed::Upcoming => "api/tmdb/upcoming".into(),
        Feed::Custom(kind, tag) => format!(
            "api/douban?type={}&tag={}&pageSize=25&pageStart={}",
            encode_query(kind),
            encode_query(tag),
            25 * page.saturating_sub(1)
        ),
        Feed::Script(key) => format!(
            "api/advanced-recommendation/videos?source={}&page={page}",
            encode_query(key)
        ),
    };
    let reply = send(request(api_url(base, &path), token), 30).await?;
    let data: serde_json::Value = serde_json::from_str(reply.text())
        .map_err(|_| ApiError::BadResponse("推荐数据格式异常".into()))?;
    let field = match feed {
        Feed::Schedule => {
            return Ok(Results {
                schedule: Some(
                    discover::parse_schedule(base, &data).map_err(ApiError::BadResponse)?,
                ),
                ..Default::default()
            });
        }
        Feed::Trending | Feed::Custom(_, _) => "list",
        Feed::Upcoming => "data",
        Feed::Script(_) => "results",
    };
    let list = data[field]
        .as_array()
        .ok_or_else(|| ApiError::BadResponse("实例未返回作品列表".into()))?;
    let mut result = Results {
        page,
        last: 1,
        ..Default::default()
    };
    if matches!(feed, Feed::Custom(_, _)) {
        result.items = discover::parse_list(base, &data).map_err(ApiError::BadResponse)?;
        result.last = if list.len() >= 25 { page + 1 } else { page };
    } else if matches!(feed, Feed::Script(_)) {
        result.works = group_results(
            list.iter()
                .filter_map(|r| crate::api::candidate_from(base, r, None))
                .collect(),
        );
        result.last = data["pageCount"].as_u64().unwrap_or(1) as usize;
    } else {
        for row in list {
            let title = row["title"]
                .as_str()
                .or_else(|| row["name"].as_str())
                .unwrap_or("")
                .trim();
            if title.is_empty() {
                continue;
            }
            let poster = row["poster_path"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| row["backdrop_path"].as_str())
                .unwrap_or("");
            let poster = if poster.starts_with('/') && !poster.starts_with("//") {
                format!("https://image.tmdb.org/t/p/w500{poster}")
            } else {
                poster.to_string()
            };
            let date = row["release_date"].as_str().unwrap_or_default();
            result.items.push(Item {
                title: title.into(),
                id: row["id"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| row["id"].to_string()),
                poster,
                year: date.chars().take(4).collect(),
                subtitle: date.into(),
                kind: if row["media_type"] == "tv" {
                    "剧集"
                } else {
                    "电影"
                }
                .into(),
                rate: row["vote_average"]
                    .as_f64()
                    .filter(|n| *n > 0.0)
                    .map(|n| format!("{n:.1}"))
                    .unwrap_or_default(),
                ..Default::default()
            });
        }
    }
    Ok(result)
}

#[derive(serde::Deserialize)]
struct PublicSettings {
    #[serde(rename = "CUSTOM_CATEGORIES")]
    categories: Vec<PublicCategory>,
}
#[derive(serde::Deserialize)]
struct PublicCategory {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    query: String,
}
pub(super) fn public_settings<T: serde::de::DeserializeOwned>(html: &str) -> Result<T, ApiError> {
    let (_, value) = html
        .split_once("window.RUNTIME_CONFIG = ")
        .ok_or_else(|| ApiError::Unsupported("此实例未提供公开页面配置".into()))?;
    serde_json::Deserializer::from_str(value)
        .into_iter::<T>()
        .next()
        .and_then(Result::ok)
        .ok_or_else(|| ApiError::BadResponse("公开配置格式异常".into()))
}
fn category_options(html: &str) -> Result<Vec<(String, Feed)>, ApiError> {
    let settings: PublicSettings = public_settings(html)?;
    Ok(settings
        .categories
        .into_iter()
        .filter(|c| matches!(c.kind.as_str(), "movie" | "tv") && !c.query.trim().is_empty())
        .map(|c| {
            let label = if c.name.trim().is_empty() {
                c.query.clone()
            } else {
                c.name
            };
            (
                format!(
                    "{} · {label}",
                    if c.kind == "movie" {
                        "电影"
                    } else {
                        "剧集"
                    }
                ),
                Feed::Custom(c.kind, c.query),
            )
        })
        .collect())
}

pub fn page() -> AnyElement {
    let lifecycle = Owner::current();
    let options = signal(Vec::<(String, String)>::new());
    let categories = signal(Vec::<(String, Feed)>::new());
    let category_status = signal(String::new());
    let category_busy = signal(false);
    let read_categories = move || {
        if category_busy.get_untracked() {
            return;
        }
        category_busy.set(true);
        let owner = state::session().get_untracked();
        lifecycle.run(|| {
            spawn(async move {
                let result = match send(request(owner.base.clone(), &owner.token), 20).await {
                    Ok(reply) => category_options(reply.text()),
                    Err(e) => Err(e),
                };
                if state::session().get_untracked().generation != owner.generation {
                    return;
                }
                category_busy.set(false);
                match result {
                    Ok(v) => {
                        category_status.set(if v.is_empty() {
                            "实例未配置自定义分类".into()
                        } else {
                            String::new()
                        });
                        categories.set(v);
                    }
                    Err(e) => category_status.set(e.message()),
                }
            })
        });
    };
    let scripts_error = signal(String::new());
    let scripts_busy = signal(false);
    let session = state::session().get_untracked();
    let read_scripts = move || {
        if scripts_busy.get_untracked() {
            return;
        }
        scripts_busy.set(true);
        let owner = state::session().get_untracked();
        lifecycle.run(|| {
            spawn(async move {
                let result = async {
                    let reply = send(
                        request(
                            api_url(&owner.base, "api/advanced-recommendation/sources"),
                            &owner.token,
                        ),
                        20,
                    )
                    .await?;
                    let data: serde_json::Value = serde_json::from_str(reply.text())
                        .map_err(|_| ApiError::BadResponse("推荐来源格式异常".into()))?;
                    Ok::<_, ApiError>(
                        data["sources"]
                            .as_array()
                            .ok_or_else(|| ApiError::BadResponse("缺少推荐来源列表".into()))?
                            .iter()
                            .filter_map(|r| {
                                Some((r["key"].as_str()?.into(), r["name"].as_str()?.into()))
                            })
                            .collect(),
                    )
                }
                .await;
                if state::session().get_untracked().generation != owner.generation {
                    return;
                }
                scripts_busy.set(false);
                match result {
                    Ok(rows) => {
                        options.set(rows);
                        scripts_error.set(String::new())
                    }
                    Err(e) => scripts_error.set(e.message()),
                }
            })
        });
    };
    if !session.connected() {
        return empty_state(
            Icon::Server,
            "专题推荐",
            "请连接实例读取推荐",
            Some(button("连接实例", Btn::Primary, || {
                state::go(Route::Connect)
            })),
        );
    }
    read_scripts();
    let cols = columns(182.0, 6);
    let grid_mode = signal(false);
    let day_index = signal(0usize);
    let active = signal(Feed::Trending);
    let generation = signal(0u64);
    let pending = signal(false);
    let requested_page = signal(1usize);
    let results = signal(Results::default());
    let error = signal(String::new());
    let load = move |feed: Feed, page: usize| {
        let owner = state::session().get_untracked();
        if active.get_untracked() != feed {
            results.set(Results::default());
        }
        active.set(feed.clone());
        requested_page.set(page);
        let ticket = generation.get_untracked() + 1;
        generation.set(ticket);
        error.set(String::new());
        pending.set(true);
        lifecycle.run(|| {
            spawn(async move {
                let reply = fetch(&owner.base, &owner.token, &feed, page).await;
                if generation.get_untracked() != ticket
                    || state::session().get_untracked().generation != owner.generation
                {
                    return;
                }
                pending.set(false);
                match reply {
                    Ok(value) => results.set(value),
                    Err(e) => error.set(e.message()),
                }
            })
        });
    };
    load(Feed::Trending, 1);
    let tab = move |name: String, feed: Feed| {
        button(
            name,
            if feed == active.get() {
                Btn::Primary
            } else {
                Btn::Secondary
            },
            move || load(feed.clone(), 1),
        )
    };
    page_scroll(
        view()
            .gap(px(12.0))
            .child(page_head(
                "专题推荐",
                "来自当前实例",
                vec![button("返回片库", Btn::Ghost, state::back)],
            ))
            .child(dynamic(move || {
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .child(button_enabled(
                        "实例分类",
                        Btn::Secondary,
                        move || category_busy.get(),
                        read_categories,
                    ))
                    .children(
                        categories
                            .get()
                            .into_iter()
                            .map(|(name, feed)| tab(name, feed)),
                    )
                    .child(tab("放送时刻表".into(), Feed::Schedule))
                    .child(tab("趋势".into(), Feed::Trending))
                    .child(tab("即将上映".into(), Feed::Upcoming))
                    .children(
                        options
                            .get()
                            .into_iter()
                            .map(|(key, name)| tab(name, Feed::Script(key))),
                    )
                    .into_element()
            }))
            .child(when(
                move || !category_status.get().is_empty(),
                move || text(move || category_status.get()).text_color(muted()),
            ))
            .child(dynamic(move || {
                if scripts_error.get().is_empty() {
                    view().into_element()
                } else {
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(text(scripts_error.get()).text_color(danger()))
                        .child(button("重试脚本目录", Btn::Secondary, read_scripts))
                        .into_element()
                }
            }))
            .child(dynamic(move || {
                let rows = results.get();
                let busy = pending.get();
                let error = error.get();
                let message = if busy {
                    "正在读取作品…".into()
                } else if !error.is_empty() {
                    error.clone()
                } else if rows.schedule.is_none() && rows.works.is_empty() && rows.items.is_empty()
                {
                    "暂无作品".into()
                } else {
                    String::new()
                };
                view()
                    .gap(px(12.0))
                    .children((!message.is_empty()).then(|| text(message).text_color(muted())))
                    .children((!busy && !error.is_empty()).then(|| {
                        button("重试", Btn::Secondary, move || {
                            load(active.get_untracked(), requested_page.get_untracked())
                        })
                    }))
                    .children(
                        (!rows.works.is_empty()).then(|| works_grid(rows.works, 182.0, 6, false)),
                    )
                    .children(rows.schedule.map(|schedule| {
                        let index = day_index.get().min(schedule.days.len().saturating_sub(1));
                        let grid = grid_mode.get();
                        view()
                            .gap(px(8.0))
                            .child(
                                text(format!("{} · 北京时间", schedule.season))
                                    .text_color(text_color()),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap(px(5.0))
                                    .children(schedule.days.iter().enumerate().map(
                                        |(i, (day, _))| {
                                            button(
                                                day.clone(),
                                                if i == index {
                                                    Btn::Primary
                                                } else {
                                                    Btn::Secondary
                                                },
                                                move || day_index.set(i),
                                            )
                                        },
                                    ))
                                    .child(button(
                                        if grid {
                                            "切至时间轴"
                                        } else {
                                            "切至网格"
                                        },
                                        Btn::Secondary,
                                        move || grid_mode.set(!grid),
                                    )),
                            )
                            .children(schedule.days.get(index).into_iter().flat_map(
                                |(_, slots)| {
                                    let mut blocks = Vec::new();
                                    if slots.is_empty() {
                                        blocks.push(
                                            text("当日暂无放送节目")
                                                .text_color(muted())
                                                .into_element(),
                                        );
                                    }
                                    for (time, items) in slots {
                                        blocks.push(
                                            text(time.clone()).text_color(accent()).into_element(),
                                        );
                                        if grid {
                                            blocks.push(
                                                view()
                                                    .grid()
                                                    .grid_cols(cols.get())
                                                    .gap(px(8.0))
                                                    .children(items.iter().map(discover_card))
                                                    .into_element(),
                                            );
                                        } else {
                                            blocks.push(
                                                view()
                                                    .flex_row()
                                                    .flex_wrap()
                                                    .gap(px(6.0))
                                                    .children(items.iter().cloned().map(|item| {
                                                        button(
                                                            item.title.clone(),
                                                            Btn::Secondary,
                                                            move || {
                                                                state::discover_open_item(&item)
                                                            },
                                                        )
                                                    }))
                                                    .into_element(),
                                            );
                                        }
                                    }
                                    blocks
                                },
                            ))
                    }))
                    .children((!rows.items.is_empty()).then(|| {
                        view()
                            .grid()
                            .grid_cols(cols.get())
                            .gap(px(12.0))
                            .children(rows.items.iter().map(discover_card))
                    }))
                    .children((rows.last > 1).then(|| {
                        view()
                            .flex_row()
                            .gap(px(8.0))
                            .items_center()
                            .child(button_enabled(
                                "上一页",
                                Btn::Secondary,
                                move || busy || rows.page <= 1,
                                move || {
                                    load(active.get_untracked(), rows.page.saturating_sub(1).max(1))
                                },
                            ))
                            .child(
                                text(if matches!(active.get(), Feed::Custom(_, _)) {
                                    format!("第 {} 页", rows.page)
                                } else {
                                    format!("{} / {}", rows.page, rows.last)
                                })
                                .text_color(muted()),
                            )
                            .child(button_enabled(
                                "下一页",
                                Btn::Secondary,
                                move || busy || rows.page >= rows.last,
                                move || load(active.get_untracked(), rows.page + 1),
                            ))
                    }))
                    .into_element()
            })),
    )
}
