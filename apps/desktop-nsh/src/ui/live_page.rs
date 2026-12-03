use super::*;
use crate::live::{self, Channel, ChannelLibrary, Source};

#[derive(Clone, Copy)]
struct Browser {
    lifecycle: Owner,
    web: Signal<bool>,
    requested: Signal<Option<(String, String)>>,
    sources: Signal<Vec<Source>>,
    source: Signal<Source>,
    channels: Signal<Vec<Channel>>,
    channel: Signal<Channel>,
    source_generation: Signal<u64>,
    line_generation: Signal<u64>,
    line_report: Signal<String>,
    channel_generation: Signal<u64>,
    status: Signal<String>,
    guide: Signal<String>,
    programs: Signal<Vec<live::Program>>,
    url: Signal<String>,
    paused: Signal<bool>,
    muted: Signal<bool>,
    saved: Signal<ChannelLibrary>,
}

impl Browser {
    fn current(self, owner: u64) -> bool {
        state::session().get_untracked().generation == owner
            && matches!(state::route(), Route::Live | Route::Station(_, _))
    }
    fn list(self) {
        let owner = state::session().get_untracked();
        self.line_report.set(String::new());
        self.status.set("正在读取直播源…".into());
        let generation = self.source_generation.get_untracked() + 1;
        self.source_generation.set(generation);
        self.channel_generation
            .set(self.channel_generation.get_untracked() + 1);
        self.url.set(String::new());
        self.channel.set(Default::default());
        self.channels.set(vec![]);
        self.sources.set(vec![]);
        self.programs.set(vec![]);
        self.guide.set(String::new());
        self.lifecycle.run(|| {
            spawn(async move {
                if self.web.get_untracked() {
                    let result = live::rooms(&owner.base, &owner.token).await;
                    if self.current(owner.generation)
                        && self.source_generation.get_untracked() == generation
                    {
                        self.source.set(Default::default());
                        match result {
                            Ok(rooms) => {
                                self.status.set(
                                    if rooms.is_empty() {
                                        "暂无已启用的直播间"
                                    } else {
                                        "请选择直播间"
                                    }
                                    .into(),
                                );
                                let wanted = self
                                    .requested
                                    .get_untracked()
                                    .and_then(|(_, id)| rooms.iter().find(|c| c.id == id).cloned());
                                self.requested.set(None);
                                self.channels.set(rooms);
                                if let Some(c) = wanted {
                                    self.play(c);
                                }
                            }
                            Err(e) => self.status.set(e.message()),
                        }
                    }
                    return;
                }
                let result = live::sources(&owner.base, &owner.token).await;
                if !self.current(owner.generation)
                    || self.source_generation.get_untracked() != generation
                {
                    return;
                }
                match result {
                    Ok(sources) => {
                        let request = self.requested.get_untracked();
                        let first = match &request {
                            Some((s, _)) => sources.iter().find(|r| &r.key == s).cloned(),
                            None => sources.first().cloned(),
                        };
                        self.sources.set(sources);
                        if let Some(first) = first {
                            self.select_source(first)
                        } else {
                            self.requested.set(None);
                            self.status.set(
                                if request.is_some() {
                                    "原频道来源不再可用，请选择其他来源"
                                } else {
                                    "实例还没有启用的直播源"
                                }
                                .into(),
                            );
                        }
                    }
                    Err(e) => self.status.set(e.message()),
                }
            })
        });
    }
    fn select_source(self, source: Source) {
        let owner = state::session().get_untracked();
        let generation = self.source_generation.get_untracked() + 1;
        self.source_generation.set(generation);
        self.channel_generation
            .set(self.channel_generation.get_untracked() + 1);
        self.source.set(source.clone());
        self.channel.set(Default::default());
        self.channels.set(vec![]);
        self.url.set(String::new());
        self.programs.set(vec![]);
        self.guide.set(String::new());
        self.status.set("正在读取频道…".into());
        self.lifecycle.run(|| {
            spawn(async move {
                let result = live::channels(&owner.base, &owner.token, &source.key).await;
                if !self.current(owner.generation)
                    || self.source_generation.get_untracked() != generation
                {
                    return;
                }
                match result {
                    Ok(rows) => {
                        self.status.set(
                            if rows.is_empty() {
                                "此源暂无频道"
                            } else {
                                "请选择频道"
                            }
                            .into(),
                        );
                        let requested = self.requested.get_untracked();
                        self.requested.set(None);
                        let target = requested
                            .as_ref()
                            .and_then(|(_, id)| rows.iter().find(|c| &c.id == id).cloned());
                        self.channels.set(rows);
                        if let Some(c) = target {
                            self.play(c);
                        } else if requested.is_some() {
                            self.status.set("原频道已从列表移除，可选择其他频道".into());
                        }
                    }
                    Err(e) => self.status.set(e.message()),
                }
            })
        });
    }
    fn play(self, channel: Channel) {
        if state::settings().get_untracked().live_speed && self.lines(&channel).len() > 1 {
            self.test_lines(channel);
        } else {
            self.open_line(channel);
        }
    }
    fn lines(self, channel: &Channel) -> Vec<Channel> {
        let mut seen = std::collections::HashSet::new();
        self.channels
            .get_untracked()
            .into_iter()
            .filter(|c| {
                c.room.is_none()
                    && c.name.trim() == channel.name.trim()
                    && c.group == channel.group
                    && seen.insert(c.url.clone())
            })
            .collect()
    }
    fn test_lines(self, channel: Channel) {
        let lines = self.lines(&channel);
        if lines.is_empty() {
            return;
        }
        let owner = state::session().get_untracked();
        let source = self.source.get_untracked();
        let stamp = self.line_generation.get_untracked().wrapping_add(1);
        self.line_generation.set(stamp);
        let src = self.source_generation.get_untracked();
        let current = move || {
            self.current(owner.generation)
                && self.line_generation.get_untracked() == stamp
                && self.source_generation.get_untracked() == src
        };
        self.line_report
            .set(format!("正在测试 {} 条同频道线路…", lines.len()));
        self.lifecycle.run(|| {
            spawn(async move {
                let mut best = None::<(Channel, f64, u64)>;
                let mut notes = Vec::new();
                for (index, line) in lines.into_iter().enumerate() {
                    if !current() {
                        return;
                    }
                    let result = async {
                        let url = live::media(&owner.base, &owner.token, &source, &line)
                            .await
                            .map_err(|e| e.message())?;
                        crate::source_speed::sample(
                            url,
                            false,
                            state::settings().get_untracked().source_test.timeout_ms,
                        )
                        .await
                    }
                    .await;
                    if !current() {
                        return;
                    }
                    match result {
                        Ok(s) => {
                            notes.push(format!(
                                "线路 {} · {:.0} kb/s，{} ms",
                                index + 1,
                                s.kbps,
                                s.latency_ms
                            ));
                            if best.as_ref().is_none_or(|(_, speed, latency)| {
                                s.kbps > *speed || (s.kbps == *speed && s.latency_ms < *latency)
                            }) {
                                best = Some((line, s.kbps, s.latency_ms));
                            }
                        }
                        Err(e) => notes.push(format!("线路 {} · {e}", index + 1)),
                    }
                    self.line_report.set(notes.join("  "));
                }
                if let Some((line, _, _)) = best {
                    self.open_line(line);
                } else {
                    self.line_report
                        .set(format!("没有可用线路，可手动选择。{}", notes.join("  ")));
                }
            })
        });
    }
    fn open_line(self, channel: Channel) {
        self.line_generation.update(|n| *n = n.wrapping_add(1));
        let owner = state::session().get_untracked();
        let source = self.source.get_untracked();
        let generation = self.channel_generation.get_untracked() + 1;
        self.channel_generation.set(generation);
        self.channel.set(channel.clone());
        self.url.set(String::new());
        self.paused.set(false);
        self.status.set("正在连接频道…".into());
        self.programs.set(vec![]);
        self.guide.set(String::new());
        let valid = move || {
            self.current(owner.generation) && self.channel_generation.get_untracked() == generation
        };
        if channel.room.is_none() {
            let guide_owner = owner.clone();
            let guide_source = source.key.clone();
            let id = channel.tvg_id.clone();
            self.lifecycle.run(|| {
                spawn(async move {
                    let result =
                        live::programs(&guide_owner.base, &guide_owner.token, &guide_source, &id)
                            .await;
                    if !valid() {
                        return;
                    }
                    self.guide.set(match result {
                        Ok(rows) if rows.is_empty() => "此频道暂无节目单".into(),
                        Ok(rows) => {
                            self.programs.set(rows);
                            String::new()
                        }
                        Err(e) => format!("节目单：{}", e.message()),
                    });
                })
            });
        }
        self.lifecycle.run(|| {
            spawn(async move {
                let result = live::media(&owner.base, &owner.token, &source, &channel).await;
                if !valid() {
                    return;
                }
                match result {
                    Ok(url) => {
                        super::room_page::live_changed(&source, &channel);
                        self.url.set(url)
                    }
                    Err(e) => self.status.set(e.message()),
                }
            })
        });
    }
    fn save(self, lib: ChannelLibrary) {
        if lib.save(&state::session().get_untracked().profile) {
            self.saved.set(lib);
        } else {
            state::toast("本机频道资料未能保存", ToastTone::Error);
        }
    }
}

pub fn page(requested: Option<(String, String)>) -> AnyElement {
    let owner = state::session().get_untracked();
    if !owner.connected() {
        return page_scroll(empty_state(
            Icon::Server,
            "电视直播",
            "连接实例后可浏览已授权的直播源。",
            Some(button("连接实例", Btn::Primary, || {
                state::go(Route::Connect)
            })),
        ));
    }
    let b = Browser {
        lifecycle: Owner::current(),
        web: signal(requested.as_ref().is_some_and(|(s, _)| s == "@web")),
        requested: signal(requested),
        sources: signal(vec![]),
        source: signal(Default::default()),
        channels: signal(vec![]),
        channel: signal(Default::default()),
        source_generation: signal(0),
        line_generation: signal(0),
        line_report: signal(String::new()),
        channel_generation: signal(0),
        status: signal(String::new()),
        guide: signal(String::new()),
        programs: signal(vec![]),
        url: signal(String::new()),
        paused: signal(false),
        muted: signal(false),
        saved: signal(ChannelLibrary::load(&owner.profile)),
    };
    let query = signal(String::new());
    let group = signal(String::new());
    let mode = signal(0u8);
    let clock = signal(crate::api_transport::now_ms() as i64 / 1000);
    set_interval(std::time::Duration::from_secs(30), move || {
        clock.set(crate::api_transport::now_ms() as i64 / 1000)
    });
    b.list();
    page_scroll(
        view()
            .gap(px(12.0))
            .child(page_head(
                "直播",
                "电视频道、节目单与网络直播间",
                vec![button("刷新直播源", Btn::Secondary, move || b.list())],
            ))
            .child(dynamic(move || {
                view()
                    .flex_row()
                    .gap(px(6.0))
                    .children([(false, "电视直播"), (true, "网络直播")].into_iter().map(
                        |(web, label)| {
                            button(
                                label,
                                if web == b.web.get() {
                                    Btn::Primary
                                } else {
                                    Btn::Secondary
                                },
                                move || {
                                    if web != b.web.get_untracked() {
                                        b.web.set(web);
                                        group.set(String::new());
                                        query.set(String::new());
                                        mode.set(0);
                                        b.list();
                                    }
                                },
                            )
                        },
                    ))
                    .into_element()
            }))
            .child(dynamic(move || {
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children(b.sources.get().into_iter().map(|s| {
                        button(
                            s.name.clone(),
                            if b.source.get().key == s.key {
                                Btn::Primary
                            } else {
                                Btn::Secondary
                            },
                            move || {
                                group.set(String::new());
                                b.select_source(s.clone())
                            },
                        )
                    }))
                    .into_element()
            }))
            .child(text(move || b.status.get()).text_color(muted()))
            .child(dynamic(move || {
                let url = b.url.get();
                if url.is_empty() {
                    return view().into_element();
                }
                let generation = b.channel_generation.get_untracked();
                view()
                    .h(px(320.0))
                    .w_full()
                    .bg(rgb(0))
                    .child(
                        video(url)
                            .w_full()
                            .h_full()
                            .paused(move || b.paused.get())
                            .muted(move || b.muted.get())
                            .volume(move || state::settings().get().volume)
                            .on_load(move |_: &VideoInfo| {
                                if b.channel_generation.get_untracked() != generation {
                                    return;
                                }
                                let c = b.channel.get_untracked();
                                b.status.set(format!("正在收看 · {}", c.name));
                                let mut lib = b.saved.get_untracked();
                                let source = b.source.get_untracked();
                                if state::settings()
                                    .get_untracked()
                                    .live_history
                                    .unwrap_or(lib.save_history)
                                    && c.room.is_none()
                                {
                                    state::visit_station(&source, &c);
                                }
                                lib.visit((source.key, c.id));
                                b.save(lib);
                            })
                            .on_error(move |_: &str| {
                                if b.channel_generation.get_untracked() == generation {
                                    b.status.set("频道播放失败，可重新选择频道重试".into());
                                }
                            }),
                    )
                    .into_element()
            }))
            .child(dynamic(move || {
                let channel = b.channel.get();
                if channel.id.is_empty() {
                    return view().into_element();
                }
                let station = b.source.get();
                let key = (station.key.clone(), channel.id.clone());
                let entry = live::favorite(&station, &channel);
                let shared = channel.room.is_none();
                let favorite = b.saved.get().favorites.contains(&key)
                    || (shared && state::library().get().is_favorite(&entry.key));
                view()
                    .flex_row()
                    .gap(px(6.0))
                    .child(button(
                        if b.paused.get() { "播放" } else { "暂停" },
                        Btn::Secondary,
                        move || b.paused.set(!b.paused.get()),
                    ))
                    .child(button(
                        if b.muted.get() {
                            "取消静音"
                        } else {
                            "静音"
                        },
                        Btn::Secondary,
                        move || b.muted.set(!b.muted.get()),
                    ))
                    .child(button(
                        if favorite {
                            "取消频道收藏"
                        } else {
                            "收藏频道"
                        },
                        Btn::Secondary,
                        move || {
                            let mut lib = b.saved.get();
                            if shared {
                                if favorite {
                                    if state::library().get_untracked().is_favorite(&entry.key) {
                                        state::remove_favorite(&entry.key);
                                    }
                                } else {
                                    state::toggle_favorite_entry(entry.clone());
                                }
                                lib.favorites.retain(|k| k != &key);
                                b.save(lib);
                                return;
                            }
                            if favorite {
                                lib.favorites.retain(|k| k != &key)
                            } else {
                                lib.favorites.push(key.clone());
                            }
                            b.save(lib)
                        },
                    ))
                    .into_element()
            }))
            .child(dynamic(move || {
                let mut guide = b.guide.get();
                let programs = b.programs.get();
                if !programs.is_empty() {
                    guide = live::guide_text(&programs, clock.get());
                    if guide.is_empty() {
                        guide = "节目单中没有当前或后续节目".into();
                    }
                }
                if guide.is_empty() {
                    return view().into_element();
                }
                scroll()
                    .max_h(px(120.0))
                    .child(text(guide).text_color(muted()))
                    .into_element()
            }))
            .child(dynamic(move || {
                if b.web.get() {
                    view().into_element()
                } else {
                    let save = state::settings()
                        .get()
                        .live_history
                        .unwrap_or(b.saved.get().save_history);
                    button(
                        if save {
                            "收看记录：同步到观看历史"
                        } else {
                            "收看记录：仅最近频道"
                        },
                        Btn::Secondary,
                        move || {
                            let mut lib = b.saved.get_untracked();
                            lib.save_history = !save;
                            state::update_settings(|prefs| prefs.live_history = Some(!save));
                            b.save(lib);
                        },
                    )
                }
            }))
            .child(dynamic(move || {
                if b.web.get() {
                    return view().into_element();
                }
                let current = b.channel.get();
                let has = !current.id.is_empty();
                view()
                    .gap(px(5.))
                    .child(button(
                        if state::settings().get().live_speed {
                            "自动测速选线 · 开"
                        } else {
                            "自动测速选线 · 关"
                        },
                        Btn::Secondary,
                        || state::update_settings(|s| s.live_speed = !s.live_speed),
                    ))
                    .children(has.then(|| {
                        button(
                            "测速并选择当前频道线路",
                            Btn::Secondary,
                            move || b.test_lines(current.clone()),
                        )
                    }))
                    .child(text(move || b.line_report.get()).text_color(muted()))
                    .into_element()
            }))
            .child(field(
                "搜索频道",
                query,
                "输入频道名或分组",
                false,
                |_| {},
                || {},
            ))
            .child(dynamic(move || {
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children(
                        ["全部频道", "收藏频道", "最近收看"]
                            .into_iter()
                            .enumerate()
                            .map(|(i, label)| {
                                button(
                                    label,
                                    if mode.get() == i as u8 {
                                        Btn::Primary
                                    } else {
                                        Btn::Secondary
                                    },
                                    move || mode.set(i as u8),
                                )
                            }),
                    )
                    .into_element()
            }))
            .child(dynamic(move || {
                let mut groups = std::collections::BTreeSet::new();
                for c in b.channels.get() {
                    if !c.group.is_empty() {
                        groups.insert(c.group);
                    }
                }
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(5.0))
                    .child(button(
                        "全部分组",
                        if group.get().is_empty() {
                            Btn::Primary
                        } else {
                            Btn::Secondary
                        },
                        move || group.set(String::new()),
                    ))
                    .children(groups.into_iter().map(|g| {
                        button(
                            g.clone(),
                            if group.get() == g {
                                Btn::Primary
                            } else {
                                Btn::Secondary
                            },
                            move || group.set(g.clone()),
                        )
                    }))
                    .into_element()
            }))
            .child(dynamic(move || {
                let q = query.get().trim().to_lowercase();
                let group = group.get();
                let source = b.source.get().key;
                let lib = b.saved.get();
                let mode = mode.get();
                let mut rows: Vec<_> = b
                    .channels
                    .get()
                    .into_iter()
                    .filter(|c| {
                        let key = (source.clone(), c.id.clone());
                        (group.is_empty() || group == c.group)
                            && (q.is_empty()
                                || c.name.to_lowercase().contains(&q)
                                || c.group.to_lowercase().contains(&q))
                            && match mode {
                                1 => {
                                    lib.favorites.contains(&key)
                                        || (!b.web.get()
                                            && state::library().get().is_favorite(&format!(
                                                "live_{}+live_{}",
                                                source, c.id
                                            )))
                                }
                                2 => lib.recent.contains(&key),
                                _ => true,
                            }
                    })
                    .collect();
                if mode == 2 {
                    rows.sort_by_key(|c| {
                        lib.recent.iter().position(|k| k.0 == source && k.1 == c.id)
                    });
                }
                if rows.is_empty() {
                    return text("当前列表没有频道").text_color(muted()).into_element();
                }
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children(rows.into_iter().map(|c| {
                        let active = b.channel.get().id == c.id;
                        let failed = signal(false);
                        let logo = c.logo.clone();
                        view()
                            .w(px(164.0))
                            .h(px(42.0))
                            .px(px(8.0))
                            .rounded(px(RADIUS_CONTROL))
                            .bg(if active { selected() } else { raised() })
                            .flex_row()
                            .items_center()
                            .gap(px(7.0))
                            .focusable(true)
                            .focus_visible(keyboard_focus)
                            .role(AccessibilityRole::Button)
                            .label(c.name.clone())
                            .hover(|s| s.bg(hover()))
                            .active(|s| s.bg(selected()))
                            .child(
                                view()
                                    .w(px(35.0))
                                    .h(px(27.0))
                                    .relative()
                                    .items_center()
                                    .justify_center()
                                    .child(icon(Icon::Film, 16.0, muted))
                                    .children((!logo.is_empty()).then(|| {
                                        when(
                                            move || !failed.get(),
                                            move || {
                                                image(logo.clone())
                                                    .absolute()
                                                    .size_full()
                                                    .bg(raised())
                                                    .object_fit(ResizeMode::Contain)
                                                    .on_error(move |_: &str| failed.set(true))
                                            },
                                        )
                                    })),
                            )
                            .child(
                                text(c.name.clone())
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .number_of_lines(1)
                                    .text_color(text_color()),
                            )
                            .on_press(move || b.play(c.clone()))
                            .into_element()
                    }))
                    .into_element()
            })),
    )
}
