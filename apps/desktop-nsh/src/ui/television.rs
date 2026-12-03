use super::*;
use crate::tv::{self, Device};
use serde_json::{Value, json};

#[derive(Default, Clone, PartialEq)]
struct Receive(Option<u64>);
#[derive(Default, Clone, PartialEq)]
struct ReceiverNote(String);
#[derive(Clone, Default, PartialEq)]
struct RemoteDraft(Option<(u64, u64)>);
fn receiving() -> bool {
    let owner = state::session().get();
    owner.connected()
        && owner.tv_mode
        && global::<Receive>().get().0 == Some(owner.generation)
        && crate::ui::shell::television_layout()
}
fn enable_receiver() {
    let s = state::session().get_untracked();
    if !s.connected() || !s.tv_mode {
        return;
    }
    if !crate::ui::shell::television_layout() {
        crate::ui::shell::toggle_television();
    }
    global::<Receive>().set(Receive(Some(s.generation)));
    state::home();
}
pub(crate) fn stop_receiver() {
    global::<Receive>().set(Default::default());
}
fn command(event: &str, v: Value) {
    let route = state::route();
    let media = route == Route::Player;
    let allowed = matches!(
        route,
        Route::Home
            | Route::Discover
            | Route::Detail(_)
            | Route::Search
            | Route::Favorites
            | Route::History
            | Route::Player
            | Route::Duanju
            | Route::Sources
    );
    if !allowed {
        return;
    }
    if event == "tv-remote:text" {
        if route != Route::Search {
            return;
        }
        let mut draft = state::search_state().get_untracked().draft;
        let input = v["text"].as_str().unwrap_or("");
        match v["mode"].as_str() {
            Some("replace") => draft = input.chars().take(240).collect(),
            Some("append") => draft.extend(
                input
                    .chars()
                    .take(240usize.saturating_sub(draft.chars().count())),
            ),
            Some("clear") => draft.clear(),
            Some("backspace") => {
                draft.pop();
            }
            _ => return,
        }
        state::set_draft(&draft);
        global::<RemoteDraft>().set(RemoteDraft(Some((
            state::session().get_untracked().generation,
            state::search_state().get_untracked().suggestion_generation,
        ))));
        return;
    }
    if event != "tv-remote:key" {
        return;
    }
    let search = state::search_state().get_untracked();
    match v["key"].as_str().unwrap_or("") {
        "back" if search.panel_open => state::close_search_panel(),
        "back"
            if media
                && (crate::ui::player::remote_menu_visible()
                    || state::player().get_untracked().fullscreen
                    || crate::ui::shell::mini_active()) =>
        {
            crate::ui::player::remote_escape()
        }
        "back" if media => {
            state::save_progress(true);
            state::back();
        }
        "back" => state::back(),
        "home" => {
            if media {
                state::save_progress(true);
            }
            state::home();
        }
        #[cfg(moontv_trial_media)]
        k @ ("ok" | "up" | "down" | "left" | "right" | "pageUp" | "pageDown")
            if media && crate::ui::player::remote_menu_visible() =>
        {
            navigation_key(k)
        }
        "menu" if media && crate::ui::player::remote_menu_visible() => {
            crate::ui::player::remote_escape()
        }
        _ if media && crate::ui::player::remote_menu_visible() => (),
        "menu" if media => state::player().update(|p| p.panel_open = !p.panel_open),
        "menu" => state::open_search(),
        "playPause" if media => state::toggle_play(),
        "left" if media => {
            state::seek_by(-f64::from(state::settings().get_untracked().seek_seconds))
        }
        "right" if media => {
            state::seek_by(f64::from(state::settings().get_untracked().seek_seconds))
        }
        "pageUp" if media => state::prev_episode(),
        "pageDown" if media => state::next_episode(false),
        "digit" if media => {
            if let Some(n) = v["digit"].as_str().and_then(|s| s.parse::<usize>().ok())
                && (1..=9).contains(&n)
                && n <= state::player().get_untracked().queue.len()
            {
                state::play_index(n - 1, false);
            }
        }
        "digit" if route == Route::Search => {
            if let Some(d) = v["digit"]
                .as_str()
                .filter(|d| d.len() == 1 && d.as_bytes()[0].is_ascii_digit())
            {
                command("tv-remote:text", json!({"mode":"append","text":d}));
            }
        }
        "ok" if media => state::toggle_play(),
        "ok" if route == Route::Search
            && (search.panel_open
                || global::<RemoteDraft>().get_untracked().0
                    == Some((
                        state::session().get_untracked().generation,
                        search.suggestion_generation,
                    ))) =>
        {
            global::<RemoteDraft>().set(Default::default());
            if let Some(text) = search
                .suggestion_index
                .and_then(|i| search.suggestions.get(i))
            {
                state::search_for(text.clone());
            } else {
                state::run_search();
            }
        }
        "up" | "down" if search.panel_open => {
            state::move_suggestion(if v["key"] == "up" { -1 } else { 1 })
        }
        #[cfg(moontv_trial_media)]
        k @ ("ok" | "up" | "down" | "left" | "right" | "pageUp" | "pageDown") if !media => {
            navigation_key(k)
        }
        _ => (),
    }
}
#[cfg(moontv_trial_media)]
fn navigation_key(key: &str) {
    let vk = match key {
        "ok" => 13,
        "up" | "pageUp" => 38,
        "down" | "pageDown" => 40,
        "left" => 37,
        "right" => 39,
        _ => return,
    };
    nsh_platform_windows::tv_navigation_key(vk);
}
pub(crate) fn install_receiver() {
    let active = computed(receiving);
    let serial = signal(0u64);
    effect(move || {
        let key = serial.get_untracked().wrapping_add(1);
        serial.set(key);
        if !active.get() {
            return;
        }
        let s = state::session().get_untracked();
        spawn(async move {
            while receiving() && serial.get_untracked() == key {
                global::<ReceiverNote>().set(ReceiverNote("正在连接账号遥控…".into()));
                let token =
                    crate::api_transport::current_token().unwrap_or_else(|| s.token.clone());
                match tv::TelevisionReceiver::register(&s.base, &token).await {
                    Ok(mut r) => {
                        if serial.get_untracked() != key || !receiving() {
                            return;
                        }
                        global::<ReceiverNote>().set(ReceiverNote("账号遥控已连接".into()));
                        let mut next = std::time::Instant::now();
                        while receiving() && serial.get_untracked() == key {
                            if std::time::Instant::now() >= next {
                                let route = state::route();
                                if r.state(&format!("/tv/{}", route.section()), route.label())
                                    .is_err()
                                {
                                    break;
                                }
                                next =
                                    std::time::Instant::now() + std::time::Duration::from_secs(15);
                            }
                            match tokio::time::timeout(
                                std::time::Duration::from_millis(300),
                                r.events.recv(),
                            )
                            .await
                            {
                                Ok(Some((k, v)))
                                    if receiving() && serial.get_untracked() == key =>
                                {
                                    command(&k, v)
                                }
                                Ok(None) => break,
                                _ => (),
                            }
                        }
                    }
                    Err(msg) if receiving() && serial.get_untracked() == key => {
                        global::<ReceiverNote>().set(ReceiverNote(msg))
                    }
                    Err(_) => return,
                }
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            }
        });
    });
}
pub(crate) fn receiver_badge() -> AnyElement {
    dynamic(|| {
        if receiving() {
            button(
                format!("{} · 停用", global::<ReceiverNote>().get().0),
                Btn::Ghost,
                stop_receiver,
            )
        } else {
            view().into_element()
        }
    })
    .into_element()
}

#[derive(Clone, Copy)]
struct Remote {
    owner: Owner,
    list: Signal<Vec<Device>>,
    selected: Signal<String>,
    writing: Signal<bool>,
    note: Signal<String>,
}

impl Remote {
    fn send(self, text: bool, command: Value) {
        if self.writing.get_untracked() {
            return;
        }
        let id = self.selected.get_untracked();
        if id.is_empty() {
            return;
        }
        let s = state::session().get_untracked();
        self.writing.set(true);
        self.owner.run(|| {
            spawn(async move {
                let reply = tv::command(&s.base, &s.token, &id, text, command).await;
                if state::session().get_untracked().generation != s.generation {
                    return;
                }
                self.writing.set(false);
                self.note.set(match reply {
                    Ok(()) => "实例已转发到所选电视".into(),
                    Err(e) => e.message(),
                });
            })
        });
    }
    fn refresh(self) {
        if self.writing.get_untracked() {
            return;
        }
        self.writing.set(true);
        let s = state::session().get_untracked();
        self.owner.run(|| {
            spawn(async move {
                let reply = tv::devices(&s.base, &s.token).await;
                if state::session().get_untracked().generation != s.generation {
                    return;
                }
                self.writing.set(false);
                match reply {
                    Ok(devices) => {
                        if !devices
                            .iter()
                            .any(|d| d.device_id == self.selected.get_untracked())
                        {
                            self.selected.set(String::new());
                        }
                        self.note.set(
                            if devices.is_empty() {
                                "当前账号没有在线电视"
                            } else {
                                "选择要操作的电视"
                            }
                            .into(),
                        );
                        self.list.set(devices);
                    }
                    Err(e) => {
                        self.list.set(Vec::new());
                        self.selected.set(String::new());
                        self.note.set(e.message());
                    }
                }
            })
        });
    }
    fn controls(self) -> AnyElement {
        let draft = signal(String::new());
        let disabled = move || self.writing.get() || self.selected.get().is_empty();
        let keys = [
            ("上", "up"),
            ("下", "down"),
            ("左", "left"),
            ("右", "right"),
            ("确定", "ok"),
            ("返回", "back"),
            ("菜单", "menu"),
            ("主页", "home"),
            ("播放 / 暂停", "playPause"),
            ("上一页", "pageUp"),
            ("下一页", "pageDown"),
        ];
        view()
            .gap(px(8.0))
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children(keys.into_iter().map(|(label, key)| {
                        button_enabled(label, Btn::Secondary, disabled, move || {
                            self.send(false, json!({"key":key}))
                        })
                    })),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children((0..10).map(|i| {
                        button_enabled(i.to_string(), Btn::Ghost, disabled, move || {
                            self.send(false, json!({"key":"digit","digit":i.to_string()}))
                        })
                    })),
            )
            .child(field(
                "电视输入框",
                draft,
                "发送到所选电视",
                false,
                |_| {},
                || {},
            ))
            .child(
                view().flex_row().gap(px(6.0)).children(
                    [
                        ("替换", "replace"),
                        ("追加", "append"),
                        ("退格", "backspace"),
                        ("清空", "clear"),
                    ]
                    .into_iter()
                    .map(|(label, mode)| {
                        button_enabled(label, Btn::Secondary, disabled, move || {
                            self.send(true, json!({"mode":mode,"text":draft.get_untracked()}))
                        })
                    }),
                ),
            )
            .into_element()
    }
}

fn subscription() -> AnyElement {
    let owner = Owner::current();
    let ad = signal(false);
    let content = signal(false);
    let confirm = signal(false);
    let busy = signal(false);
    let note = signal(String::new());
    let copy = move |reset: bool| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        confirm.set(false);
        let s = state::session().get_untracked();
        let (a, c) = (ad.get_untracked(), content.get_untracked());
        owner.run(|| {
            spawn(async move {
                let reply = tv::personal_subscription(&s.base, &s.token, reset, a, c).await;
                if state::session().get_untracked().generation != s.generation {
                    return;
                }
                busy.set(false);
                match reply {
                    Ok(link) => {
                        nsh_core::element::set_clipboard(link);
                        note.set("已核对并复制个人订阅链接，请在电视端粘贴。".into());
                    }
                    Err(e) => note.set(if reset {
                        format!("请重新获取个人链接以核对重置结果。{}", e.message())
                    } else {
                        e.message()
                    }),
                }
            })
        });
    };
    view()
        .gap(px(8.0))
        .child(field_label("个人 TVBox 订阅"))
        .child(
            view().flex_row().gap(px(8.0)).children(
                [(ad, "过滤广告"), (content, "过滤成人内容")]
                    .into_iter()
                    .map(|(value, label)| {
                        dynamic(move || {
                            button_enabled(
                                format!("{} · {}", label, if value.get() { "开" } else { "关" }),
                                Btn::Secondary,
                                move || busy.get(),
                                move || value.update(|v| *v = !*v),
                            )
                        })
                    }),
            ),
        )
        .child(
            view()
                .flex_row()
                .gap(px(8.0))
                .child(button_enabled(
                    "复制个人链接",
                    Btn::Primary,
                    move || busy.get(),
                    move || copy(false),
                ))
                .child(button_enabled(
                    "重置链接",
                    Btn::Secondary,
                    move || busy.get(),
                    move || confirm.set(true),
                )),
        )
        .child(dynamic(move || {
            if confirm.get() {
                view()
                    .gap(px(6.0))
                    .child(text("重置会使所有使用旧链接的电视失去访问权限。"))
                    .child(button("确认重置并复制", Btn::Danger, move || {
                        copy(true)
                    }))
                    .child(button("取消", Btn::Ghost, move || confirm.set(false)))
                    .into_element()
            } else {
                view().into_element()
            }
        }))
        .child(text(move || note.get()).text_color(muted()))
        .into_element()
}
pub fn page() -> AnyElement {
    let r = Remote {
        owner: Owner::current(),
        list: signal(Vec::new()),
        selected: signal(String::new()),
        writing: signal(false),
        note: signal(String::new()),
    };
    r.refresh();
    page_scroll(
        view()
            .gap(px(12.0))
            .child(page_head(
                "电视设备",
                "遥控同一账号下在线的电视。个人订阅可供兼容的 TVBox 客户端使用。",
                vec![button("返回", Btn::Ghost, state::back)],
            ))
            .child(button_enabled(
                "刷新设备",
                Btn::Secondary,
                move || r.writing.get(),
                move || r.refresh(),
            ))
            .child(text(move || r.note.get()).text_color(muted()))
            .child(dynamic(move || {
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children(r.list.get().into_iter().map(|d| {
                        let chosen = r.selected.get() == d.device_id;
                        let label = format!(
                            "{} · {}",
                            d.device_name,
                            d.title.as_deref().unwrap_or(&d.current_path)
                        );
                        button_enabled(
                            label,
                            if chosen { Btn::Primary } else { Btn::Secondary },
                            move || r.writing.get(),
                            move || r.selected.set(d.device_id.clone()),
                        )
                    }))
                    .into_element()
            }))
            .child(r.controls())
            .children(state::session().get_untracked().tv_mode.then(||button("在本机开启大屏并接收账号遥控",Btn::Primary,enable_receiver)))
            .child(field_label("OrionTV 连接"))
            .child(note("在 OrionTV 的服务器设置中填写此实例地址，用自己的实例账号登录。播放记录按作品、来源和集号同步。"))
            .child(button("复制 OrionTV 实例地址",Btn::Secondary,||nsh_core::element::set_clipboard(state::session().get_untracked().base)))
            .child(subscription()),
    )
}
