use super::*;
use crate::discover::MediaKind;
use crate::ui::widgets::cover_layer;
use futures_util::{StreamExt, stream};

#[derive(Clone, PartialEq)]
pub struct CategoryLink {
    pub kind: MediaKind,
    source: String,
    label: String,
    id: String,
}

#[derive(Clone, Default, PartialEq)]
pub struct Directory {
    generation: Option<u64>,
    pub entries: Vec<CategoryLink>,
    pub shorts: bool,
    lead: Vec<Work>,
    pub(super) by_kind: super::home_cache::Rows,
    channels: crate::catalog_channels::Channels,
    busy: bool,
    incomplete: bool,
}

fn classify(name: &str) -> Option<MediaKind> {
    if source_browse::looks_like_duanju(name) {
        return None;
    }
    if name.contains("动漫")
        || name.contains("動畫")
        || name.contains("动画")
        || name.contains("動漫")
    {
        Some(MediaKind::Anime)
    } else if name.contains("综艺") || name.contains("綜藝") {
        Some(MediaKind::Show)
    } else if name.ends_with("剧集")
        || name.ends_with("劇集")
        || name.ends_with("电视剧")
        || name.ends_with("電視劇")
        || [
            "国产剧",
            "國產劇",
            "日韩剧",
            "港台剧",
            "欧美剧",
            "韩剧",
            "日剧",
            "美剧",
            "台剧",
            "港剧",
            "泰剧",
        ]
        .contains(&name)
    {
        Some(MediaKind::Tv)
    } else if name.contains("电影") || name.contains("電影") || name.ends_with('片') {
        Some(MediaKind::Movie)
    } else {
        None
    }
}

fn links(site: &source_browse::Site, classes: &[source_browse::Category]) -> Vec<CategoryLink> {
    classes
        .iter()
        .filter(|c| {
            !classes
                .iter()
                .any(|child| child.pid == c.id && child.id != c.id)
        })
        .filter_map(|leaf| {
            let mut node = leaf;
            let mut kind = None;
            for _ in 0..classes.len() {
                if source_browse::looks_like_duanju(&node.name) {
                    return None;
                }
                kind = classify(&node.name).or(kind);
                if node.pid == "0" {
                    break;
                }
                let Some(parent) = classes.iter().find(|c| c.id == node.pid && c.id != node.id)
                else {
                    break;
                };
                node = parent;
            }
            Some(CategoryLink {
                kind: kind?,
                source: site.key.clone(),
                id: leaf.id.clone(),
                label: format!("{} · {}", site.name, leaf.name),
            })
        })
        .collect()
}

fn load_directory() {
    let session = state::session().get_untracked();
    let channels = state::settings().get_untracked().channels;
    let cache = global::<Directory>();
    let same = cache.get_untracked().generation == Some(session.generation)
        && cache.get_untracked().channels == channels;
    if same {
        if cache.get_untracked().busy {
            return;
        }
        cache.update(|data| {
            data.busy = session.can_browse();
            data.incomplete = false;
        });
    } else {
        cache.set(Directory {
            generation: Some(session.generation),
            channels: channels.clone(),
            busy: session.can_browse(),
            ..Default::default()
        });
    }
    if !session.can_browse() {
        return;
    }
    let owner = session.clone();
    let config = channels.clone();
    if owner.connected() {
        state::spawn_global(load_shorts(owner, config, cache));
    }
    state::spawn_global(async move {
        use super::home_cache as home;
        let current = || still_current(&session, &channels);
        let started = std::time::Instant::now();
        let result = home::request(6, || {
            crate::api::source_sites_scoped(&session.base, &session.token, false)
        })
        .await;
        if !current() {
            return;
        }
        let sites = match result {
            Ok(sites) => sites,
            Err(error) => {
                cache.update(|c| {
                    c.lead.clear();
                    c.entries.clear();
                    c.by_kind
                        .retain(|kind, _| matches!(kind.as_str(), "short" | "short-recommended"));
                    c.busy = false;
                    c.incomplete = true;
                });
                if error.is_auth() && session.connected() {
                    state::session_expired();
                }
                return;
            }
        };
        let allowed = sites.iter().map(|site| site.key.clone()).collect();
        let key = home::key(
            &session,
            &channels,
            "catalog",
            sites
                .iter()
                .map(|site| (site.key.clone(), site.api.clone())),
        );
        let saved = key
            .as_ref()
            .map(|key| home::load(key, &allowed))
            .unwrap_or_default();
        cache.update(|c| {
            let permitted = |w: &Work| {
                w.candidates
                    .first()
                    .is_some_and(|v| allowed.contains(&v.source))
            };
            c.lead.retain(permitted);
            c.entries.retain(|entry| allowed.contains(&entry.source));
            for (kind, cards) in &mut c.by_kind {
                if !matches!(kind.as_str(), "short" | "short-recommended") {
                    cards.retain(permitted);
                }
            }
            for (kind, rows) in &saved {
                if kind == "lead" {
                    append_unique(&mut c.lead, rows.iter().cloned());
                } else {
                    append_cards(
                        c.by_kind.entry(kind.clone()).or_default(),
                        rows.iter().cloned(),
                        8,
                    );
                }
            }
        });
        if let Some(cached) = saved.get("lead")
            && !cached.is_empty()
        {
            crate::catalog_channels::prefetch_posters(
                &session.base,
                &channels,
                cached.iter().map(|w| w.poster.as_str()),
            );
            crate::logbook::event(
                "home_first_cards",
                serde_json::json!({
                    "via":"cache","cards":cached.len(),"ms":started.elapsed().as_millis()
                }),
            );
        }
        let mut fresh = home::Rows::new();
        let mut failed = false;
        let mut denied = false;
        let mut paged = std::collections::BTreeSet::new();
        let mut jobs = stream::iter(sites.into_iter().take(32).enumerate())
            .map(|(index, site)| {
                let base = &session.base;
                let token = &session.token;
                async move {
                    let classes =
                        home::request(5, || crate::api::source_categories(base, token, &site.key))
                            .await;
                    let classes = match classes {
                        Ok(classes) => classes,
                        Err(error) => return Err((site.key, error)),
                    };
                    let rows = links(&site, &classes);
                    let early = if index < 8
                        && let Some(row) = rows.first()
                    {
                        Some((row.clone(), initial_page(base, token, row).await))
                    } else {
                        None
                    };
                    Ok((rows, early))
                }
            })
            .buffer_unordered(6);
        while let Some(result) = jobs.next().await {
            if !current() {
                return;
            }
            let (rows, early) = match result {
                Ok(result) => result,
                Err((source, error)) => {
                    failed = true;
                    denied |= reject_source(cache, &mut fresh, &source, &error);
                    continue;
                }
            };
            cache.update(|c| {
                for row in &rows {
                    if !c.entries.contains(row) {
                        c.entries.push(row.clone());
                    }
                }
            });
            if let Some((row, result)) = early {
                paged.insert((row.source.clone(), row.id.clone()));
                let (missing, revoked) = apply_page(
                    cache,
                    &mut fresh,
                    &row,
                    result,
                    started,
                    &session.base,
                    &channels,
                );
                failed |= missing;
                denied |= revoked;
            }
        }
        let mut per_kind = std::collections::BTreeMap::new();
        let extra: Vec<_> = cache
            .get_untracked()
            .entries
            .into_iter()
            .filter(|row| !paged.contains(&(row.source.clone(), row.id.clone())))
            .filter(|row| fresh.get(row.kind.key()).map_or(0, Vec::len) < 8)
            .filter(|row| {
                let count = per_kind.entry(row.kind.key()).or_insert(0);
                *count += 1;
                *count <= 2
            })
            .collect();
        let mut jobs = stream::iter(extra)
            .map(|row| {
                let base = &session.base;
                let token = &session.token;
                async move {
                    let result = initial_page(base, token, &row).await;
                    (row, result)
                }
            })
            .buffer_unordered(4);
        while let Some((row, result)) = jobs.next().await {
            if !current() {
                return;
            }
            let (missing, revoked) = apply_page(
                cache,
                &mut fresh,
                &row,
                result,
                started,
                &session.base,
                &channels,
            );
            failed |= missing;
            denied |= revoked;
        }
        if let Some(key) = key {
            if denied {
                home::invalidate(&key);
            } else if saved
                .iter()
                .all(|(kind, old)| fresh.get(kind).map_or(0, Vec::len) >= old.len())
            {
                home::save(key, &fresh);
            }
        }
        cache.update(|c| {
            c.busy = false;
            c.incomplete = failed;
        });
    });
}

pub fn directory() -> Directory {
    let session = state::session().get();
    let old = global::<Directory>().get_untracked();
    if old.generation != Some(session.generation)
        || old.channels != state::settings().get().channels
    {
        load_directory();
    }
    global::<Directory>().get()
}

fn still_current(owner: &state::Session, channels: &crate::catalog_channels::Channels) -> bool {
    state::session().get_untracked().generation == owner.generation
        && &state::settings().get_untracked().channels == channels
}

async fn initial_page(
    base: &str,
    token: &str,
    row: &CategoryLink,
) -> Result<source_browse::Page, crate::api_transport::ApiError> {
    super::home_cache::request(5, || {
        crate::api::source_videos(base, token, &row.source, &row.id, 1)
    })
    .await
}

fn reject_source(
    cache: Signal<Directory>,
    fresh: &mut super::home_cache::Rows,
    source: &str,
    error: &crate::api_transport::ApiError,
) -> bool {
    use crate::api_transport::ApiError;
    if !matches!(
        error,
        ApiError::Unauthorized | ApiError::Forbidden | ApiError::SourceStatus(404, _)
    ) {
        return false;
    }
    if error.is_auth() && state::session().get_untracked().connected() {
        state::session_expired();
    }
    let keep = |work: &Work| work.candidates.first().is_none_or(|c| c.source != source);
    cache.update(|c| {
        c.entries.retain(|entry| entry.source != source);
        c.lead.retain(keep);
        for items in c.by_kind.values_mut() {
            items.retain(keep);
        }
    });
    for items in fresh.values_mut() {
        items.retain(keep);
    }
    true
}

fn apply_page(
    cache: Signal<Directory>,
    fresh: &mut super::home_cache::Rows,
    row: &CategoryLink,
    result: Result<source_browse::Page, crate::api_transport::ApiError>,
    started: std::time::Instant,
    base: &str,
    channels: &crate::catalog_channels::Channels,
) -> (bool, bool) {
    let page = match result {
        Ok(page) => page,
        Err(error) => return (true, reject_source(cache, fresh, &row.source, &error)),
    };
    let works: Vec<_> = page
        .items
        .into_iter()
        .filter_map(|item| source_card(item, &row.source))
        .collect();
    if !works.is_empty() {
        crate::catalog_channels::prefetch_posters(
            base,
            channels,
            works.iter().take(8).map(|w| w.poster.as_str()),
        );
    }
    if !works.is_empty() && cache.get_untracked().lead.is_empty() {
        crate::logbook::event(
            "home_first_cards",
            serde_json::json!({
                "via":"network","cards":works.len().min(10),"ms":started.elapsed().as_millis()
            }),
        );
    }
    let kind = row.kind.key();
    append_unique(
        fresh.entry("lead".into()).or_default(),
        works.iter().cloned(),
    );
    append_cards(
        fresh.entry(kind.into()).or_default(),
        works.iter().cloned(),
        8,
    );
    cache.update(|c| {
        append_unique(&mut c.lead, works.iter().cloned());
        append_cards(c.by_kind.entry(kind.into()).or_default(), works, 8);
    });
    (false, false)
}

fn source_card(mut item: source_browse::Item, source: &str) -> Option<Work> {
    if !item.source.is_empty() && item.source != source {
        return None;
    }
    item.source = source.to_owned();
    item.episodes.clear();
    item.episode_titles.clear();
    Some(browse_work(&item))
}

async fn load_shorts(
    owner: state::Session,
    channels: crate::catalog_channels::Channels,
    cache: Signal<Directory>,
) {
    use super::home_cache as home;
    let base = &owner.base;
    let token = &owner.token;
    let sites = home::request(5, || crate::api::duanju_sites(base, token)).await;
    if !still_current(&owner, &channels) {
        return;
    }
    let sites = sites.unwrap_or_default();
    cache.update(|c| {
        c.shorts = !sites.is_empty();
        c.by_kind.remove("short");
        c.by_kind.remove("short-recommended");
    });
    let allowed = sites
        .iter()
        .map(|s| s.key.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let Some(key) = home::key(
        &owner,
        &channels,
        "short",
        sites.iter().map(|s| (s.key.clone(), s.api.clone())),
    ) else {
        return;
    };
    if let Some(recommendation_key) = home::key(
        &owner,
        &channels,
        "short-recommended",
        sites.iter().map(|s| (s.key.clone(), s.api.clone())),
    ) {
        state::spawn_global(load_short_recommendations(
            owner.clone(),
            channels.clone(),
            cache,
            recommendation_key,
            allowed.clone(),
        ));
    }
    let saved = home::load(&key, &allowed)
        .remove("short")
        .unwrap_or_default();
    if !saved.is_empty() {
        cache.update(|c| {
            c.by_kind.insert("short".into(), saved.clone());
        });
    }
    let mut jobs = stream::iter(sites.into_iter().filter(|s| !s.type_id.is_empty()).take(3))
        .map(|site| async move {
            let result = home::request(5, || {
                crate::api::duanju_videos(base, token, &site.key, &site.type_id, 1)
            })
            .await;
            (site.key, result)
        })
        .buffer_unordered(3);
    let mut fresh = Vec::new();
    while let Some((source, result)) = jobs.next().await {
        if !still_current(&owner, &channels) {
            return;
        }
        if let Ok(page) = result {
            let works: Vec<_> = page
                .items
                .into_iter()
                .filter_map(|item| source_card(item, &source))
                .collect();
            append_cards(&mut fresh, works.iter().cloned(), 6);
            cache.update(|c| append_cards(c.by_kind.entry("short".into()).or_default(), works, 6));
        }
    }
    if fresh.len() >= saved.len() {
        home::save(key, &[(String::from("short"), fresh)].into());
    }
}

async fn load_short_recommendations(
    owner: state::Session,
    channels: crate::catalog_channels::Channels,
    cache: Signal<Directory>,
    key: String,
    allowed: std::collections::BTreeSet<String>,
) {
    use super::home_cache as home;
    use crate::api_transport::ApiError;
    let saved = home::load(&key, &allowed)
        .remove("short-recommended")
        .unwrap_or_default();
    if !saved.is_empty() {
        cache.update(|c| {
            c.by_kind.insert("short-recommended".into(), saved);
        });
    }
    let result = home::request(6, || {
        crate::api::duanju_recommends(&owner.base, &owner.token)
    })
    .await;
    if !still_current(&owner, &channels) {
        return;
    }
    match result {
        Ok(items) => {
            let mut fresh = Vec::new();
            append_cards(
                &mut fresh,
                items.into_iter().filter_map(|item| {
                    let source = item.source.clone();
                    if allowed.contains(&source) {
                        source_card(item, &source)
                    } else {
                        None
                    }
                }),
                6,
            );
            if !fresh.is_empty() {
                cache.update(|c| {
                    append_cards(
                        c.by_kind.entry("short-recommended".into()).or_default(),
                        fresh.iter().cloned(),
                        6,
                    );
                });
                home::save(key, &[("short-recommended".into(), fresh)].into());
            }
        }
        Err(
            ApiError::Forbidden
            | ApiError::Unauthorized
            | ApiError::Http(400 | 404 | 405 | 501)
            | ApiError::Unsupported(_),
        ) => {
            cache.update(|c| {
                c.by_kind.remove("short-recommended");
            });
            home::invalidate(&key);
        }
        Err(_) => {}
    }
}

fn append_unique(lead: &mut Vec<Work>, works: impl IntoIterator<Item = Work>) {
    append_cards(lead, works, 10);
}

fn append_cards(lead: &mut Vec<Work>, works: impl IntoIterator<Item = Work>, limit: usize) {
    let mut keys: std::collections::HashSet<_> = lead.iter().map(Work::key).collect();
    lead.extend(
        works
            .into_iter()
            .filter(|work| keys.insert(work.key()))
            .take(limit.saturating_sub(lead.len())),
    );
}

fn recommendation_count(total: usize) -> usize {
    total.min(4)
}

pub fn home_focus() -> AnyElement {
    let selected = signal(0usize);
    let hero_hovered = signal(false);
    let hero_progress = signal(0.0_f32);
    let hero_count = signal(0usize);
    let _auto_rotate = set_interval(std::time::Duration::from_millis(120), move || {
        if !crate::visual_preview::modern_shell() || state::route() != Route::Home {
            return;
        }
        if hero_hovered.get_untracked() {
            return;
        }
        let count = hero_count.get_untracked();
        if count <= 1 {
            return;
        }
        let next = hero_progress.get_untracked() + 0.02;
        if next >= 1.0 {
            hero_progress.set(0.0);
            selected.update(|idx| *idx = (*idx + 1) % count);
        } else {
            hero_progress.set(next);
        }
    });
    dynamic(move || {
        let data = directory();
        let trial = crate::visual_preview::modern_shell();
        let left_pad = if trial && !crate::ui::shell::television_layout() {
            sidebar_width() + 26.
        } else if trial {
            26.
        } else {
            0.
        };
        let right_pad = if trial { 26. } else { 0. };
        let mut pool = data.lead.clone();
        for (kind, rows) in &data.by_kind {
            if !matches!(kind.as_str(), "short" | "short-recommended") {
                for work in rows {
                    if !pool.iter().any(|existing| existing.key() == work.key()) {
                        pool.push(work.clone());
                    }
                }
            }
        }
        let works = if trial {
            let ranked = super::home_curation::rank_hero_works(
                &pool,
                &super::home_shelves::hot_shelf_titles(),
            );
            super::home_curation::warm_backdrops(&ranked);
            ranked
        } else {
            data.lead.clone()
        };
        let featured = works.len().min(5);
        if hero_count.get_untracked() != featured {
            hero_count.set(featured);
        }
        if featured == 0 {
            return view()
                .pl(px(left_pad))
                .pr(px(right_pad))
                .pt(px(if trial { 68. } else { 0. }))
                .flex_row()
                .items_center()
                .gap(px(10.))
                .child(
                    text(if data.busy {
                        "正在读取频道作品…"
                    } else if data.incomplete {
                        "部分片源暂不可用"
                    } else {
                        "当前片源暂无推荐作品"
                    })
                    .text_color(muted()),
                )
                .children((!data.busy).then(|| button("刷新频道", Btn::Ghost, load_directory)))
                .into_element();
        }
        let refresh = data.incomplete && !data.busy;
        let i = selected.get().min(featured.saturating_sub(1));
        let recommendations = if trial {
            &pool[..pool.len().min(16)]
        } else {
            &works[..recommendation_count(works.len())]
        };
        view()
            .gap(px(22.))
            .child(focus_with_motion(
                &works[..featured],
                i.min(featured - 1),
                selected,
                Some((hero_hovered, hero_progress)),
            ))
            .children(refresh.then(|| {
                view().pl(px(left_pad)).pr(px(right_pad)).child(button(
                    "重试未加载的频道",
                    Btn::Ghost,
                    load_directory,
                ))
            }))
            .child(
                view()
                    .pl(px(left_pad))
                    .pr(px(right_pad))
                    .child(trial_landscape_section(recommendations)),
            )
            .children(data.busy.then(|| {
                view().pl(px(left_pad)).pr(px(right_pad)).child(
                    text("正在补充频道作品…")
                        .text_size(px(12.))
                        .text_color(muted()),
                )
            }))
            .into_element()
    })
}

pub fn focus(works: &[Work], i: usize, selected: Signal<usize>) -> AnyElement {
    focus_with_motion(works, i, selected, None)
}

fn focus_with_motion(
    works: &[Work],
    i: usize,
    selected: Signal<usize>,
    motion: Option<(Signal<bool>, Signal<f32>)>,
) -> AnyElement {
    let trial = crate::visual_preview::modern_shell();
    let work = &works[i];
    let open = work.clone();
    let play_work = work.clone();
    let image_work = work.clone();
    let blurb = if work.desc.is_empty() {
        work.genres.join(" · ")
    } else {
        work.desc.clone()
    };
    let info = [
        work.year.clone(),
        work.candidates
            .first()
            .map(|c| c.source_name.clone())
            .unwrap_or_default(),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join("  ·  ");
    let narrow = window().width.0 < 1180.;
    if trial {
        let featured_len = works.len().min(5);
        let thumb_w = if narrow { 68. } else { 78. };
        let thumb_h = if narrow { 96. } else { 110. };
        let first_cand = work.candidates.first().cloned();
        let is_fav = first_cand
            .as_ref()
            .is_some_and(|c| state::library().get().is_favorite(&c.key()));
        let hero_left_pad = if crate::ui::shell::television_layout() {
            26.
        } else {
            sidebar_width() + 28.
        };
        let hero = view()
            .w_full()
            .relative()
            .h(px(if narrow { 420. } else { 470. }))
            .overflow_hidden()
            .bg(rgb(0x0e0e10))
            .on_mouse_enter(move |_: &MouseEvent| {
                if let Some((hovered, _)) = motion {
                    hovered.set(true);
                }
            })
            .on_mouse_leave(move |_: &MouseEvent| {
                if let Some((hovered, _)) = motion {
                    hovered.set(false);
                }
            })
            .child(cover_layer(&image_work, true))
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .bg_linear_to_r()
                    .gradient_from(alpha(0x121214, 0.72))
                    .gradient_via(alpha(0x121214, 0.34))
                    .gradient_to(alpha(0x121214, 0.0))
                    .pointer_events(PointerEvents::None),
            )
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .bg_linear_to_b()
                    .gradient_from(alpha(0x121214, 0.08))
                    .gradient_via(alpha(0x121214, 0.52))
                    .gradient_to(alpha(0x121214, 0.94))
                    .pointer_events(PointerEvents::None),
            )
            .child(
                view()
                    .absolute()
                    .bottom(px(0.))
                    .left(px(0.))
                    .right(px(0.))
                    .pl(px(hero_left_pad))
                    .pr(px(26.))
                    .pb(px(24.))
                    .flex_row()
                    .items_end()
                    .justify_between()
                    .gap(px(20.))
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(0.))
                            .max_w(px(460.))
                            .gap(px(9.))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        view()
                                            .px(px(6.))
                                            .py(px(2.))
                                            .rounded(px(3.))
                                            .bg(badge_fill())
                                            .child(
                                                text(
                                                    super::home_curation::badge_for(&work.title)
                                                        .unwrap_or_else(|| {
                                                            if work.candidates.len() > 1 {
                                                                format!(
                                                                    "{} 路片源",
                                                                    work.candidates.len()
                                                                )
                                                            } else {
                                                                "热播推荐".to_owned()
                                                            }
                                                        }),
                                                )
                                                .text_size(px(11.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(0xffffff)),
                                            ),
                                    )
                                    .child(
                                        text(info)
                                            .text_size(px(13.))
                                            .text_color(alpha(0xffffff, 0.90))
                                            .number_of_lines(1),
                                    ),
                            )
                            .child(
                                text(work.title.clone())
                                    .number_of_lines(2)
                                    .text_size(px(if narrow { 32. } else { 38. }))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(0xffffff)),
                            )
                            .children((!blurb.is_empty()).then(|| {
                                text(blurb)
                                    .number_of_lines(1)
                                    .text_size(px(13.))
                                    .text_color(alpha(0xffffff, 0.85))
                            }))
                            .child(
                                view()
                                    .pt(px(6.))
                                    .flex_row()
                                    .items_center()
                                    .gap(px(10.))
                                    .child(
                                        view()
                                            .h(px(38.))
                                            .px(px(22.))
                                            .rounded_full()
                                            .bg(alpha(0xffffff, 0.18))
                                            .border_1()
                                            .border_color(alpha(0xffffff, 0.16))
                                            .flex_row()
                                            .items_center()
                                            .gap(px(7.))
                                            .focusable(true)
                                            .focus_visible(keyboard_focus)
                                            .role(AccessibilityRole::Button)
                                            .label("立即播放".to_owned())
                                            .hover(|s| s.bg(alpha(0xffffff, 0.28)))
                                            .on_press(move || {
                                                if let Some(cand) = play_work.candidates.first() {
                                                    state::play_home_recommendation(cand);
                                                } else if !play_work.title.trim().is_empty() {
                                                    state::search_for(play_work.title.clone());
                                                }
                                            })
                                            .child(icon(Icon::Play, 15.0, || rgb(0xffffff)))
                                            .child(
                                                text("立即播放")
                                                    .text_size(px(13.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(0xffffff)),
                                            ),
                                    )
                                    .child(
                                        view()
                                            .h(px(38.))
                                            .px(px(16.))
                                            .rounded_full()
                                            .bg(alpha(0xffffff, 0.14))
                                            .items_center()
                                            .justify_center()
                                            .focusable(true)
                                            .focus_visible(keyboard_focus)
                                            .role(AccessibilityRole::Button)
                                            .label("查看详情".to_owned())
                                            .hover(|s| s.bg(alpha(0xffffff, 0.24)))
                                            .on_press(move || {
                                                if open.candidates.is_empty() {
                                                    state::search_for(open.title.clone());
                                                } else {
                                                    state::open_detail(open.clone(), None);
                                                }
                                            })
                                            .child(
                                                text("详情")
                                                    .text_size(px(13.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(rgb(0xffffff)),
                                            ),
                                    )
                                    .children(first_cand.map(|cand| {
                                        view()
                                            .size(px(38.))
                                            .rounded_full()
                                            .bg(alpha(0xffffff, 0.14))
                                            .items_center()
                                            .justify_center()
                                            .focusable(true)
                                            .focus_visible(keyboard_focus)
                                            .role(AccessibilityRole::Button)
                                            .label(if is_fav {
                                                "已追剧"
                                            } else {
                                                "加入追剧"
                                            })
                                            .hover(|s| s.bg(alpha(0xffffff, 0.24)))
                                            .on_press(move || state::toggle_favorite(&cand))
                                            .child(icon(Icon::Bookmark, 16.0, move || {
                                                if is_fav {
                                                    accent()
                                                } else {
                                                    rgb(0xffffff).into()
                                                }
                                            }))
                                    })),
                            ),
                    )
                    .children((featured_len > 1).then(|| {
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                view()
                                    .w(px(24.))
                                    .h(px(thumb_h))
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(6.))
                                    .focusable(true)
                                    .focus_visible(keyboard_focus)
                                    .role(AccessibilityRole::Button)
                                    .label("上一张焦点图".to_owned())
                                    .hover(|s| s.bg(alpha(0xffffff, 0.14)))
                                    .on_press(move || {
                                        if let Some((_, progress)) = motion {
                                            progress.set(0.0);
                                        }
                                        selected.set((i + featured_len - 1) % featured_len);
                                    })
                                    .child(icon(Icon::ChevronLeft, 16.0, || alpha(0xffffff, 0.85))),
                            )
                            .children(works.iter().take(5).enumerate().map(|(j, w)| {
                                let title =
                                    if works.iter().filter(|v| v.title == w.title).count() > 1 {
                                        format!("{} · {}", w.title, w.year)
                                    } else {
                                        w.title.clone()
                                    };
                                let thumb_work = w.clone();
                                let active = i == j;
                                view()
                                    .w(px(thumb_w))
                                    .min_w(px(0.))
                                    .gap(px(5.))
                                    .focusable(true)
                                    .focus_visible(keyboard_focus)
                                    .role(AccessibilityRole::Button)
                                    .label(format!("推荐：{title}"))
                                    .accessibility_state(AccessibilityState {
                                        selected: active,
                                        ..Default::default()
                                    })
                                    .on_mouse_enter(move |_: &MouseEvent| {
                                        if i != j {
                                            if let Some((_, progress)) = motion {
                                                progress.set(0.0);
                                            }
                                            selected.set(j);
                                        }
                                    })
                                    .on_press(move || {
                                        if active {
                                            state::open_detail(thumb_work.clone(), None);
                                        } else {
                                            if let Some((_, progress)) = motion {
                                                progress.set(0.0);
                                            }
                                            selected.set(j);
                                        }
                                    })
                                    .child(
                                        view()
                                            .w(px(thumb_w))
                                            .h(px(thumb_h))
                                            .rounded(px(8.))
                                            .overflow_hidden()
                                            .relative()
                                            .border_2()
                                            .border_color(if active {
                                                rgb(0xffffff).into()
                                            } else {
                                                alpha(0x000000, 0.0)
                                            })
                                            .scale(if active { 1.04 } else { 1.0 })
                                            .transition_transform()
                                            .duration(|| {
                                                if crate::visual_preview::motion_enabled() {
                                                    160.0_f32
                                                } else {
                                                    0.0_f32
                                                }
                                            })
                                            .ease_out()
                                            .opacity(if active { 1.0 } else { 0.72 })
                                            .child(poster(w, true))
                                            .children(active.then(|| {
                                                view()
                                                    .absolute()
                                                    .left_0()
                                                    .right_0()
                                                    .bottom_0()
                                                    .h(px(3.))
                                                    .bg(alpha(0xffffff, 0.35))
                                                    .child(
                                                        view()
                                                            .w(move || {
                                                                let p = motion
                                                                    .map(|(_, s)| s.get())
                                                                    .unwrap_or(0.65);
                                                                percentage(p.clamp(0.04, 1.0))
                                                            })
                                                            .h_full()
                                                            .bg(rgb(0xffffff)),
                                                    )
                                            })),
                                    )
                                    .child(
                                        text(title)
                                            .number_of_lines(1)
                                            .truncate()
                                            .text_size(px(11.5))
                                            .font_weight(if active {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if active {
                                                rgb(0xffffff).into()
                                            } else {
                                                alpha(0xffffff, 0.76)
                                            }),
                                    )
                            }))
                            .child(
                                view()
                                    .w(px(24.))
                                    .h(px(thumb_h))
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(6.))
                                    .focusable(true)
                                    .focus_visible(keyboard_focus)
                                    .role(AccessibilityRole::Button)
                                    .label("下一张焦点图".to_owned())
                                    .hover(|s| s.bg(alpha(0xffffff, 0.14)))
                                    .on_press(move || {
                                        if let Some((_, progress)) = motion {
                                            progress.set(0.0);
                                        }
                                        selected.set((i + 1) % featured_len);
                                    })
                                    .child(icon(Icon::ChevronRight, 16.0, || {
                                        alpha(0xffffff, 0.85)
                                    })),
                            )
                    })),
            );
        return hero.into_element();
    }
    let thumb = if narrow { 76. } else { 88. };
    view()
        .w_full()
        .relative()
        .h(px(if narrow { 344. } else { 388. }))
        .rounded(px(14.))
        .overflow_hidden()
        .bg(rgb(0x292638))
        .child(cover_layer(&image_work, true))
        .child(
            view()
                .absolute()
                .inset_0()
                .bg_linear_to_b()
                .gradient_from(alpha(0x12101c, 0.02))
                .gradient_via(alpha(0x12101c, 0.17))
                .gradient_to(alpha(0x12101c, 0.94))
                .pointer_events(PointerEvents::None),
        )
        .child(
            view()
                .absolute()
                .bottom(px(0.))
                .left(px(0.))
                .right(px(0.))
                .px(px(22.))
                .pb(px(18.))
                .flex_row()
                .items_end()
                .gap(px(18.))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(7.))
                        .child(text(info).text_size(px(13.)).text_color(rgb(0xffffff)))
                        .child(
                            text(work.title.clone())
                                .number_of_lines(2)
                                .text_size(px(if narrow { 34. } else { 42. }))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(0xffffff)),
                        )
                        .children((!blurb.is_empty()).then(|| {
                            text(blurb)
                                .number_of_lines(1)
                                .text_size(px(13.))
                                .text_color(rgb(0xf4f0fa))
                        }))
                        .child(view().flex_row().child(button(
                            "查看详情",
                            Btn::Primary,
                            move || state::open_detail(open.clone(), None),
                        ))),
                )
                .children((works.len() > 1).then(|| {
                    view().flex_row().gap(px(8.)).items_end().children(
                        works.iter().take(5).enumerate().map(|(j, w)| {
                            let title = if works.iter().filter(|v| v.title == w.title).count() > 1 {
                                format!("{} · {}", w.title, w.year)
                            } else {
                                w.title.clone()
                            };
                            view()
                                .w(px(thumb + 6.))
                                .min_w(px(0.))
                                .gap(px(4.))
                                .focusable(true)
                                .focus_visible(keyboard_focus)
                                .role(AccessibilityRole::Button)
                                .label(format!("推荐：{title}"))
                                .accessibility_state(AccessibilityState {
                                    selected: i == j,
                                    ..Default::default()
                                })
                                .hover(|s| s.bg(alpha(0xffffff, 0.18)))
                                .rounded(px(8.))
                                .on_press(move || selected.set(j))
                                .child(
                                    view()
                                        .p(px(2.))
                                        .border_1()
                                        .border_color(if j == i {
                                            alpha(0xffffff, 1.)
                                        } else {
                                            alpha(0xffffff, 0.35)
                                        })
                                        .rounded(px(9.))
                                        .child(poster_thumb(w, thumb)),
                                )
                                .child(
                                    text(title)
                                        .number_of_lines(1)
                                        .truncate()
                                        .text_size(px(11.))
                                        .text_color(rgb(0xffffff)),
                                )
                        }),
                    )
                })),
        )
        .into_element()
}

pub fn poster_library() -> AnyElement {
    dynamic(|| {
        let items = directory().lead;
        if items.is_empty() {
            return view().into_element();
        }
        view()
            .gap(px(12.))
            .child(section_header(
                "片库",
                None,
                Some(button("打开筛选", Btn::Ghost, state::open_discover)),
            ))
            .child(works_grid(items, 156., 7, false))
            .into_element()
    })
}

pub fn channel(kind: MediaKind) -> AnyElement {
    let selected = signal(None::<CategoryLink>);
    let page = signal(1usize);
    let retry = signal(0usize);
    let result = signal(None::<Result<source_browse::Page, String>>);
    let seq = stored(0usize);
    let expanded = signal(false);
    let partial = signal(false);
    let filters = computed(move || {
        directory()
            .entries
            .into_iter()
            .filter(|r| r.kind == kind)
            .collect::<Vec<_>>()
    });
    let choice = computed(move || {
        let rows = filters.get();
        if let Some(row) = selected.get().filter(|r| rows.contains(r)) {
            return vec![row];
        }
        // Bound the cost of the overview even on an instance with hundreds of leaf categories.
        let mut sources = std::collections::HashSet::new();
        let (mut first, others): (Vec<_>, Vec<_>) = rows
            .into_iter()
            .partition(|r| sources.insert(r.source.clone()));
        first.extend(others);
        first.truncate(4);
        first
    });
    effect(move || {
        let rows = choice.get();
        let n = page.get();
        let _ = retry.get();
        let request = seq.get() + 1;
        seq.replace(request);
        result.set(None);
        partial.set(false);
        if rows.is_empty() {
            return;
        }
        let s = state::session().get_untracked();
        spawn(async move {
            let mut merged = source_browse::Page::default();
            let mut seen = std::collections::HashSet::new();
            let mut had_page = false;
            let mut error = None;
            for row in rows {
                let response =
                    crate::api::source_videos(&s.base, &s.token, &row.source, &row.id, n).await;
                if seq.get() != request
                    || state::session().get_untracked().generation != s.generation
                {
                    return;
                }
                match response {
                    Ok(data) => {
                        had_page = true;
                        merged.page_count = merged.page_count.max(data.page_count);
                        if n <= data.page_count.max(1) {
                            merged.items.extend(
                                data.items
                                    .into_iter()
                                    .filter(|w| seen.insert((w.source.clone(), w.id.clone()))),
                            );
                        }
                        result.set(Some(Ok(merged.clone())));
                    }
                    Err(e) => error = Some(e.message()),
                }
            }
            if let Some(e) = error {
                if had_page {
                    partial.set(true);
                } else {
                    result.set(Some(Err(e)));
                }
            }
        });
    });
    let cols = columns(175., 7);
    page_scroll(
        view()
            .gap(px(16.))
            .child(page_head(
                if kind == MediaKind::Tv {
                    "电视剧"
                } else {
                    kind.label()
                },
                "按当前实例的片源分类浏览",
                vec![],
            ))
            .child(dynamic(move || {
                let rows = filters.get();
                let active = selected.get();
                let label = active
                    .as_ref()
                    .map_or("频道精选", |r| r.label.as_str())
                    .to_owned();
                view()
                    .gap(px(8.))
                    .child(
                        view()
                            .flex_row()
                            .gap(px(10.))
                            .items_center()
                            .child(
                                text(label)
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(text_color()),
                            )
                            .child(button(
                                if expanded.get() {
                                    "收起分类"
                                } else {
                                    "筛选片源与分类"
                                },
                                Btn::Secondary,
                                move || expanded.update(|v| *v = !*v),
                            )),
                    )
                    .children(expanded.get().then(|| {
                        scroll().max_h(px(156.)).child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(5.))
                                .child(button(
                                    "频道精选",
                                    if active.is_none() {
                                        Btn::Primary
                                    } else {
                                        Btn::Secondary
                                    },
                                    move || {
                                        selected.set(None);
                                        page.set(1);
                                    },
                                ))
                                .children(rows.into_iter().map(|r| {
                                    button(
                                        r.label.clone(),
                                        if active.as_ref() == Some(&r) {
                                            Btn::Primary
                                        } else {
                                            Btn::Secondary
                                        },
                                        move || {
                                            selected.set(Some(r.clone()));
                                            page.set(1);
                                        },
                                    )
                                })),
                        )
                    }))
                    .children(partial.get().then(|| {
                        button(
                            "部分分类暂不可用 · 重试",
                            Btn::Ghost,
                            move || retry.update(|v| *v += 1),
                        )
                    }))
                    .into_element()
            }))
            .child(dynamic(move || {
                if choice.get().is_empty() {
                    return text("当前实例未提供此频道分类")
                        .text_color(muted())
                        .into_element();
                }
                match result.get() {
                    None => text("正在读取作品…").text_color(muted()).into_element(),
                    Some(Err(e)) => view()
                        .gap(px(8.))
                        .child(text(e).text_color(danger()))
                        .child(button("重试", Btn::Secondary, move || {
                            retry.update(|v| *v += 1)
                        }))
                        .into_element(),
                    Some(Ok(data)) => view()
                        .gap(px(14.))
                        .children(
                            data.items
                                .is_empty()
                                .then(|| text("这个分类暂无作品").text_color(muted())),
                        )
                        .child(
                            view().grid().grid_cols(cols.get()).gap(px(14.)).children(
                                data.items
                                    .iter()
                                    .map(|item| work_card(&browse_work(item), None)),
                            ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .gap(px(8.))
                                .items_center()
                                .children((page.get() > 1).then(|| {
                                    button("上一页", Btn::Secondary, move || {
                                        page.update(|n| *n -= 1)
                                    })
                                }))
                                .child(text(format!("第 {} 页", page.get())).text_color(muted()))
                                .children((page.get() < data.page_count).then(|| {
                                    button("下一页", Btn::Secondary, move || {
                                        page.update(|n| *n += 1)
                                    })
                                })),
                        )
                        .into_element(),
                }
            })),
    )
}

pub fn following() -> AnyElement {
    let cols = columns(398., 2);
    page_scroll(
        view()
            .gap(px(18.))
            .child(page_head(
                "你正在追",
                "按最近观看排序",
                vec![button("观看历史", Btn::Secondary, || {
                    state::go(Route::History)
                })],
            ))
            .child(dynamic(move || {
                let library = state::library().get().for_source_scope(false);
                let mut entries = library.continue_watching();
                let mut seen = std::collections::HashSet::new();
                entries.retain(|entry| seen.insert(work_from_progress(entry).key()));
                if entries.is_empty() {
                    if crate::visual_preview::modern_shell() {
                        return view()
                            .w_full()
                            .py(px(80.))
                            .items_center()
                            .justify_center()
                            .gap(px(14.))
                            .child(
                                view()
                                    .w(px(86.))
                                    .h(px(64.))
                                    .rounded(px(14.))
                                    .bg(ep_cell())
                                    .items_center()
                                    .justify_center()
                                    .child(icon(Icon::Play, 26.0, muted)),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(
                                        text("暂无在追，").text_size(px(13.)).text_color(muted()),
                                    )
                                    .child(
                                        view()
                                            .focusable(true)
                                            .focus_visible(keyboard_focus)
                                            .role(AccessibilityRole::Button)
                                            .label("去片库看看".to_owned())
                                            .hover(|s| s.opacity(0.85))
                                            .on_press(state::open_discover)
                                            .child(
                                                text("去片库看看")
                                                    .text_size(px(13.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(badge_fill()),
                                            ),
                                    )
                                    .child(
                                        text("更多精彩内容").text_size(px(13.)).text_color(muted()),
                                    ),
                            )
                            .into_element();
                    }
                    return empty_state(
                        Icon::Play,
                        "还没有待续播的作品",
                        "观看后可从这里接着上次的位置播放。",
                        Some(button("浏览片库", Btn::Primary, state::open_discover)),
                    );
                }
                view()
                    .grid()
                    .grid_cols(cols.get())
                    .gap(px(14.))
                    .children(entries.iter().map(continue_card))
                    .into_element()
            })),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recommendation_count_never_shrinks_as_works_arrive() {
        for (total, expected) in [(0, 0), (1, 1), (4, 4), (5, 4), (6, 4), (8, 4), (10, 4)] {
            assert_eq!(recommendation_count(total), expected);
        }
    }

    #[test]
    fn retries_keep_existing_order_and_fill_across_duplicates() {
        let work = |title: &str, year: &str| Work {
            title: title.into(),
            year: year.into(),
            ..Default::default()
        };
        let mut lead = vec![work("A", "2025")];
        append_unique(
            &mut lead,
            [work("A", "2025"), work("A", "2026"), work("B", "2025")],
        );
        assert_eq!(
            lead.iter().map(Work::key).collect::<Vec<_>>(),
            [work("A", "2025"), work("A", "2026"), work("B", "2025")]
                .iter()
                .map(Work::key)
                .collect::<Vec<_>>()
        );
        append_unique(&mut lead, (0..20).map(|i| work(&i.to_string(), "2025")));
        assert_eq!(lead.len(), 10);
    }

    #[test]
    fn only_supported_leaf_channels_from_this_source() {
        let row = |id: &str, name: &str, pid: &str| source_browse::Category {
            id: id.into(),
            name: name.into(),
            pid: pid.into(),
        };
        let site = source_browse::Site {
            key: "native-test".into(),
            ..Default::default()
        };
        let categories = [
            row("1", "电影", "0"),
            row("2", "剧情", "1"),
            row("3", "剧集", "0"),
            row("4", "动漫", "0"),
            row("5", "综艺", "0"),
            row("6", "短剧", "3"),
            row("7", "剧情", "0"),
        ];
        let actual = links(&site, &categories);
        assert_eq!(
            actual
                .iter()
                .map(|r| (r.id.as_str(), r.kind))
                .collect::<Vec<_>>(),
            vec![
                ("2", MediaKind::Movie),
                ("4", MediaKind::Anime),
                ("5", MediaKind::Show)
            ]
        );
        assert!(actual.iter().all(|row| row.source == "native-test"));
        assert_eq!(classify("欧美剧"), Some(MediaKind::Tv));
        assert_eq!(classify("喜剧片"), Some(MediaKind::Movie));
        assert_eq!(classify("独家"), None);
    }
}
