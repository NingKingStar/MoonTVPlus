use super::*;

#[derive(Default)]
struct ShelfCache {
    generation: u64,
    channels: crate::catalog_channels::Channels,
    shelves: std::collections::BTreeMap<&'static str, (std::time::Instant, Vec<Item>)>,
}
thread_local! {static SHELVES:std::cell::RefCell<ShelfCache>=Default::default();}
pub(super) fn cache_usage() -> (usize, usize) {
    let (disk_rows, disk_bytes) = super::home_cache::usage();
    SHELVES.with_borrow(|c| {
        let data = c.shelves.values().flat_map(|(_, items)| items.iter());
        data.fold((disk_rows, disk_bytes), |(n, bytes), i| {
            (n + 1, bytes + serde_json::to_vec(i).map_or(0, |s| s.len()))
        })
    })
}
pub(super) fn clear_cache() {
    SHELVES.with_borrow_mut(|c| c.shelves.clear());
    super::home_cache::clear();
}
pub(super) fn hot_shelf_titles() -> Vec<String> {
    SHELVES.with_borrow(|c| {
        c.shelves
            .values()
            .flat_map(|(_, items)| items.iter().map(|i| i.title.trim().to_owned()))
            .filter(|t| !t.is_empty())
            .collect()
    })
}
pub fn preferences() -> AnyElement {
    view()
        .gap(px(14.0))
        .child(super::home_curation::settings_panel())
        .child(panel(
            "首页栏目与顺序",
            "选择账号首页显示的栏目和先后顺序。",
            dynamic(|| {
                let settings = state::settings().get();
                let order = crate::model::ordered_home_sections(&settings);
                view()
                    .gap(px(8.0))
                    .children(order.iter().enumerate().map(|(i, &(id, label))| {
                        let hidden = settings.hidden_home.iter().any(|s| s == id);
                        let move_up = move || {
                            state::update_settings(|s| {
                                let mut order = crate::model::ordered_home_sections(s);
                                if i > 0 {
                                    order.swap(i, i - 1);
                                }
                                s.home_order = order.into_iter().map(|(id, _)| id.into()).collect();
                            })
                        };
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(view().flex_1().child(text(label).text_color(text_color())))
                            .child(button_enabled("上移", Btn::Ghost, move || i == 0, move_up))
                            .child(switch(!hidden, move |on| {
                                state::update_settings(|s| {
                                    s.hidden_home.retain(|v| v != id);
                                    if !on {
                                        s.hidden_home.push(id.into());
                                    }
                                })
                            }))
                            .into_element()
                    }))
                    .into_element()
            }),
        ))
        .into_element()
}

pub fn connected_page() -> AnyElement {
    let settings = state::settings().get_untracked();
    let mut sections = vec![];
    if state::session().get_untracked().chat.home {
        sections.push(button("AI 问片", Btn::Secondary, || {
            state::go(Route::Chat(None))
        }));
    }
    let show_catalog = crate::model::ordered_home_sections(&settings)
        .into_iter()
        .any(|(id, _)| {
            !matches!(id, "continue" | "favorites")
                && !settings.hidden_home.iter().any(|hidden| hidden == id)
        });
    let mut posted_catalog = false;
    for (id, label) in crate::model::ordered_home_sections(&settings) {
        if settings.hidden_home.iter().any(|v| v == id) {
            continue;
        }
        if !posted_catalog && !matches!(id, "continue" | "favorites") {
            sections.push(catalog_pages::poster_library());
            posted_catalog = true;
        }
        sections.push(match id {
            "continue" => dynamic(|| {
                let lib = state::library()
                    .get()
                    .visible_for_base(&state::session().get().base)
                    .for_source_scope(false);
                let entries = lib.continue_watching();
                if entries.is_empty() {
                    view().into_element()
                } else {
                    continue_section(entries, true)
                }
            }),
            "favorites" => dynamic(|| {
                let lib = state::library()
                    .get()
                    .visible_for_base(&state::session().get().base)
                    .for_source_scope(false);
                if lib.favorites.is_empty() {
                    return view().into_element();
                }
                view()
                    .gap(px(8.0))
                    .child(section_header(
                        "我的收藏",
                        None,
                        Some(button("查看全部", Btn::Ghost, || {
                            state::go(Route::Favorites)
                        })),
                    ))
                    .child(works_grid(
                        lib.favorites
                            .iter()
                            .take(6)
                            .map(work_from_favorite)
                            .collect(),
                        195.0,
                        6,
                        false,
                    ))
                    .into_element()
            }),
            _ => shelf(id, label),
        });
    }
    if sections.is_empty() {
        sections.push(button(
            "前往设置选择首页栏目",
            Btn::Secondary,
            || state::go(Route::Settings),
        ));
    }
    let trial = crate::visual_preview::modern_shell();
    let left_pad = if trial && !crate::ui::shell::television_layout() {
        sidebar_width() + 26.0
    } else if trial {
        26.0
    } else {
        0.0
    };
    let right_pad = if trial { 26.0 } else { 0.0 };
    page_scroll(
        view()
            .gap(px(22.0))
            .children((!trial).then(|| crate::ui::site_art::banner("home")))
            .children(show_catalog.then(catalog_pages::home_focus))
            .child(
                view()
                    .pl(px(left_pad))
                    .pr(px(right_pad))
                    .gap(px(22.0))
                    .children(sections),
            ),
    )
}

fn shelf(id: &'static str, label: &'static str) -> AnyElement {
    use crate::api_transport::ApiError;
    let owner = state::session().get_untracked();
    let channels = state::settings().get_untracked().channels;
    let cached = SHELVES.with_borrow_mut(|c| {
        if c.generation != owner.generation || c.channels != channels {
            *c = ShelfCache {
                generation: owner.generation,
                channels: channels.clone(),
                ..Default::default()
            };
        }
        c.shelves.get(id).cloned()
    });
    let rows = signal(
        cached
            .as_ref()
            .map(|(_, rows)| rows.clone())
            .unwrap_or_default(),
    );
    let should_load =
        id != "short" && cached.is_none_or(|(time, _)| time.elapsed().as_secs() >= 600);
    if should_load {
        spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            let query = discover::Query::Categories {
                kind: if id == "movie" { "movie" } else { "tv" },
                category: if id == "movie" { "热门" } else { id }.into(),
                type_: if id == "movie" { "全部" } else { id }.into(),
                start: 0,
                limit: 6,
            };
            let current = || {
                state::session().get_untracked().generation == owner.generation
                    && state::settings().get_untracked().channels == channels
            };
            if !current() {
                return;
            }
            let answer = super::home_cache::request(7, || async {
                match id {
                    "upcoming" => super::editorial::upcoming(&owner.base, &owner.token).await,
                    "anime" => {
                        crate::catalog_channels::calendar(&owner.base, &owner.token, &channels)
                            .await
                            .map(|days| {
                                days.into_iter()
                                    .find(|d| d.en.eq_ignore_ascii_case(discover::today()))
                                    .map(|d| d.items)
                                    .unwrap_or_default()
                            })
                    }
                    _ => {
                        crate::catalog_channels::movies(
                            &owner.base,
                            &owner.token,
                            &query,
                            &channels,
                        )
                        .await
                    }
                }
            })
            .await;
            if !current() {
                return;
            }
            match answer {
                Ok(mut items) if !items.is_empty() => {
                    items.truncate(6);
                    crate::catalog_channels::prefetch_posters(
                        &owner.base,
                        &channels,
                        items.iter().map(|it| it.poster.as_str()),
                    );
                    SHELVES.with_borrow_mut(|c| {
                        if c.generation == owner.generation && c.channels == channels {
                            c.shelves
                                .insert(id, (std::time::Instant::now(), items.clone()));
                        }
                    });
                    rows.set(items);
                }
                Err(error) => {
                    let reason = match error {
                        ApiError::Http(400 | 404 | 405 | 501)
                        | ApiError::Unsupported(_)
                        | ApiError::BadResponse(_) => "unavailable",
                        ApiError::Forbidden | ApiError::Unauthorized => "access",
                        _ => "temporary",
                    };
                    if reason != "temporary" {
                        SHELVES.with_borrow_mut(|c| {
                            c.shelves.remove(id);
                        });
                        rows.set(Vec::new());
                    }
                    crate::logbook::event(
                        "home_shelf_skipped",
                        serde_json::json!({"shelf":id,"reason":reason}),
                    );
                }
                Ok(_) => {
                    crate::logbook::event(
                        "home_shelf_skipped",
                        serde_json::json!({"shelf":id,"reason":"empty"}),
                    );
                }
            }
        });
    }

    let columns = columns(182.0, 6);
    dynamic(move || {
        let items = rows.get();
        if !items.is_empty() {
            return view()
                .gap(px(10.0))
                .child(section_header(label, None, None))
                .child(
                    view()
                        .grid()
                        .grid_cols(columns.get())
                        .gap(px(12.0))
                        .children(items.iter().map(discover_card)),
                )
                .into_element();
        }
        let mut fallback_label = match id {
            "movie" => "片库电影",
            "tv" => "片库剧集",
            "show" => "片库综艺",
            "anime" => "片库动漫",
            "short" => "片库短剧",
            _ => return view().into_element(),
        };
        let mut data = catalog_pages::directory();
        let mut fallback = data.by_kind.remove(id).unwrap_or_default();
        if id == "short"
            && let Some(recommended) = data.by_kind.remove("short-recommended")
            && !recommended.is_empty()
        {
            fallback = recommended;
            fallback_label = label;
        }
        if fallback.is_empty() {
            return view().into_element();
        }
        let cards = if id == "short" {
            view()
                .grid()
                .grid_cols(columns.get())
                .gap(px(12.0))
                .children(fallback.into_iter().filter_map(|work| {
                    let candidate = work.candidates.into_iter().next()?;
                    Some(browse_card(
                        source_browse::Item {
                            source: candidate.source,
                            id: candidate.id,
                            source_name: candidate.source_name,
                            title: work.title,
                            year: work.year,
                            poster: work.poster,
                            ..Default::default()
                        },
                        true,
                    ))
                }))
                .into_element()
        } else {
            works_grid(fallback, 182.0, 6, false)
        };
        view()
            .gap(px(10.0))
            .child(section_header(fallback_label, None, None))
            .child(cards)
            .into_element()
    })
}
